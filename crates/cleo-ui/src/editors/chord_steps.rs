//! Angelica's chord steps: the pattern's 16 steps against the scale's eight degrees, each chord a
//! block over its steps with its three rows filled.

use super::gestures::{Editing, Gesture, Press, pressed};
use super::notes_text;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::{ANGELICA_ROWS, AngelicaPattern, AngelicaStep, Pattern};
use egui::{
    Align2, CursorIcon, FontId, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, vec2,
};

const STEP: f32 = 11.0;
const ROW: f32 = 10.0;
/// The degrees' strip left of the steps.
const DEGREES: f32 = 17.0;
/// A chord's first and last step take its start or end within this of its edge.
const EDGE: f32 = 5.0;
/// A new chord's rows: the triad on the scale's first degree.
const TRIAD: [u8; 3] = [0, 2, 4];

/// What the panel keeps of its chord steps between frames.
#[derive(Default)]
pub(crate) struct ChordSteps {
    editing: Editing,
}

/// The chord steps over `uid`'s current pattern, each change written through the model; whether
/// a Shift+click asks for the pattern in the piano roll.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    steps: &mut ChordSteps,
    model: &mut Model,
    uid: NodeId,
) -> bool {
    let Some(mut shown) = steps.editing.begin(model, uid) else {
        return false;
    };
    let Pattern::Angelica(pattern) = &mut shown.pattern else {
        unreachable!("Angelica's panel shows Angelica's pattern")
    };
    let asked = view(ui, strings, &mut steps.editing.gesture, pattern, shown.step);
    steps.editing.end(model, uid, shown);
    asked
}

/// The chord steps over `pattern`, edited by the pointer, the chord under the `playing` step lit;
/// whether a Shift+click asks for the pattern in the piano roll.
fn view(
    ui: &mut Ui,
    strings: &Strings,
    gesture: &mut Option<Gesture>,
    pattern: &mut AngelicaPattern,
    playing: Option<u16>,
) -> bool {
    let count = pattern.steps.len();
    let size = vec2(
        DEGREES + count as f32 * STEP,
        f32::from(ANGELICA_ROWS) * ROW,
    );
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let degrees = Rect::from_min_size(rect.min, vec2(DEGREES, rect.height()));
    let cells = Rect::from_min_max(degrees.right_top(), rect.max);
    let id = ui.scope_id().with("chord steps");
    let response = ui.interact(cells, id, Sense::click_and_drag());
    let at = |pos: Pos2| -> Cell {
        let x = (pos.x - cells.left()).clamp(0.0, cells.width() - 1.0);
        let row = ((cells.bottom() - pos.y) / ROW).clamp(0.0, f32::from(ANGELICA_ROWS - 1));
        Cell {
            step: (x / STEP) as usize,
            row: row as u8,
            offset: x % STEP,
        }
    };
    match pressed(ui, &response) {
        Some(Press::PianoRoll) => return true,
        Some(Press::At { pos, secondary }) => {
            let cell = at(pos);
            *gesture = match chord_at(pattern, cell.step) {
                Some((start, _)) if secondary => {
                    pattern.steps[start] = None;
                    None
                }
                Some((start, chord)) => grab(start, chord, cell),
                None if secondary => None,
                None => {
                    pattern.steps[cell.step] = Some(AngelicaStep {
                        rows: TRIAD,
                        length: 1,
                    });
                    Some(Gesture::ChordEnd {
                        start: cell.step as u16,
                    })
                }
            };
        }
        None => {}
    }
    let (down, pointer) = ui.input(|input| (input.pointer.any_down(), input.pointer.latest_pos()));
    if let (Some(dragged), Some(pos)) = (gesture.as_mut(), pointer) {
        drag(dragged, pattern, at(pos));
    }
    if (response.double_clicked())
        && let Some(pos) = pointer
        && let Some((start, _)) = chord_at(pattern, at(pos).step)
    {
        pattern.steps[start] = None;
    }
    if !down {
        *gesture = None;
    }
    let hovered = (response.hover_pos())
        .filter(|_| gesture.is_none())
        .and_then(|pos| {
            let cell = at(pos);
            chord_at(pattern, cell.step).and_then(|(start, chord)| grab(start, chord, cell))
        });
    match hovered {
        Some(Gesture::ChordRow { .. }) => ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical),
        Some(_) => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
        None => {}
    }
    draw(ui, degrees, cells, pattern, playing);
    let text = notes_text(pattern, strings, 0..count as u16);
    response.widget_info(|| WidgetInfo {
        current_text_value: text.clone(),
        ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::CHORD_STEPS))
    });
    false
}

/// A point of the steps: its step, its row from the bottom and its points into the step.
#[derive(Clone, Copy)]
struct Cell {
    step: usize,
    row: u8,
    offset: f32,
}

/// The chord covering `step`, by its start.
fn chord_at(pattern: &AngelicaPattern, step: usize) -> Option<(usize, AngelicaStep)> {
    (0..=step).rev().find_map(|start| {
        (pattern.steps[start])
            .filter(|chord| chord.end(start) > step)
            .map(|chord| (start, chord))
    })
}

/// A press on the chord at `start`: on one of its rows takes that row, at its first step's left
/// edge its start, at its last step's right edge its end; elsewhere nothing.
fn grab(start: usize, chord: AngelicaStep, cell: Cell) -> Option<Gesture> {
    let start16 = start as u16;
    if let Some(index) = (chord.rows.iter()).position(|&row| row.min(ANGELICA_ROWS - 1) == cell.row)
    {
        Some(Gesture::ChordRow {
            start: start16,
            index,
        })
    } else if (cell.step == start) && (cell.offset < EDGE) {
        Some(Gesture::ChordStart { start: start16 })
    } else if (cell.step + 1 == chord.end(start)) && (cell.offset > STEP - EDGE) {
        Some(Gesture::ChordEnd { start: start16 })
    } else {
        None
    }
}

/// The gesture with the pointer over `cell`: a row follows it, a start or an end moves to its
/// step, held between the neighbouring chords and the chord's other end.
fn drag(gesture: &mut Gesture, pattern: &mut AngelicaPattern, cell: Cell) {
    let steps = &mut pattern.steps;
    match *gesture {
        Gesture::ChordRow { start, index } => {
            if let Some(chord) = &mut steps[usize::from(start)] {
                chord.rows[index] = cell.row;
            }
        }
        Gesture::ChordStart { start } => {
            let start = usize::from(start);
            let Some(chord) = steps[start] else {
                return;
            };
            let end = chord.end(start);
            let first = (0..start)
                .rev()
                .find_map(|before| steps[before].map(|held| held.end(before)))
                .unwrap_or(0)
                .min(start);
            let to = cell.step.clamp(first, end - 1);
            if to != start {
                steps[start] = None;
                steps[to] = Some(AngelicaStep {
                    length: (end - to) as u8,
                    ..chord
                });
                *gesture = Gesture::ChordStart { start: to as u16 };
            }
        }
        Gesture::ChordEnd { start } => {
            let start = usize::from(start);
            let next = (start + 1..steps.len())
                .find(|&after| steps[after].is_some())
                .unwrap_or(steps.len());
            if let Some(chord) = &mut steps[start] {
                chord.length = (cell.step.clamp(start, next - 1) - start + 1) as u8;
            }
        }
        _ => {}
    }
}

fn draw(ui: &Ui, degrees: Rect, cells: Rect, pattern: &AngelicaPattern, playing: Option<u16>) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    let line = visuals.widgets.noninteractive.bg_stroke;
    let beat = Stroke::new(line.width, visuals.text_color().gamma_multiply(0.5));
    painter.rect_filled(degrees, 0.0, visuals.faint_bg_color);
    painter.rect_filled(cells, 0.0, visuals.extreme_bg_color);
    let row_rect = |x: egui::Rangef, row: u8| {
        let bottom = cells.bottom() - f32::from(row) * ROW;
        Rect::from_x_y_ranges(x, bottom - ROW..=bottom)
    };
    let font = FontId::proportional(9.0);
    for row in 0..ANGELICA_ROWS {
        let at = row_rect(degrees.x_range(), row).center();
        let degree = (row + 1).to_string();
        painter.text(
            at,
            Align2::CENTER_CENTER,
            degree,
            font.clone(),
            visuals.text_color(),
        );
        painter.hline(cells.x_range(), row_rect(cells.x_range(), row).top(), line);
    }
    for step in 0..=pattern.steps.len() {
        let x = cells.left() + step as f32 * STEP;
        let stroke = if step % 4 == 0 { beat } else { line };
        painter.vline(x, cells.y_range(), stroke);
    }
    let (fill, lit) = (palette(ui).accent, palette(ui).led_on);
    for (start, chord) in (pattern.steps.iter().enumerate())
        .filter_map(|(start, held)| held.map(|chord| (start, chord)))
    {
        let end = chord.end(start);
        let x = cells.left() + start as f32 * STEP..=cells.left() + end as f32 * STEP;
        let block = Rect::from_x_y_ranges(x.clone(), cells.y_range());
        painter.rect_filled(block, 0.0, fill.gamma_multiply(0.25));
        painter.rect_stroke(
            block,
            0.0,
            Stroke::new(1.0, visuals.text_color()),
            StrokeKind::Inside,
        );
        let sounding = playing.is_some_and(|step| (start..end).contains(&usize::from(step)));
        for row in chord.rows {
            let rect = row_rect(x.clone().into(), row.min(ANGELICA_ROWS - 1)).shrink(1.0);
            painter.rect_filled(rect, 1.0, if sounding { lit } else { fill });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, pos2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct Bench {
        strings: Strings,
        gesture: Option<Gesture>,
        pattern: AngelicaPattern,
    }

    fn harness(pattern: AngelicaPattern) -> Harness<'static, Bench> {
        let bench = Bench {
            strings: Strings::english(),
            gesture: None,
            pattern,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, bench: &mut Bench| {
                view(
                    ui,
                    &bench.strings,
                    &mut bench.gesture,
                    &mut bench.pattern,
                    None,
                );
            },
            bench,
        );
        harness.run();
        harness
    }

    fn chord(rows: [u8; 3], length: u8) -> AngelicaStep {
        AngelicaStep { rows, length }
    }

    /// The point `offset` points into `step` on `row`, from the bottom.
    fn point(harness: &Harness<'_, Bench>, step: usize, row: u8, offset: f32) -> Pos2 {
        let grid = harness
            .get_by_role_and_label(Role::Grid, "Chord steps")
            .rect();
        pos2(
            grid.left() + step as f32 * STEP + offset,
            grid.bottom() - (f32::from(row) + 0.5) * ROW,
        )
    }

    fn button(harness: &mut Harness<'_, Bench>, pos: Pos2, button: PointerButton, pressed: bool) {
        harness.event(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    /// A press at the first point, the pointer at each next one a frame, the release at the
    /// last.
    fn drag(harness: &mut Harness<'_, Bench>, points: &[Pos2], pressed: PointerButton) {
        harness.hover_at(points[0]);
        button(harness, points[0], pressed, true);
        harness.run();
        for &pos in &points[1..] {
            harness.hover_at(pos);
            harness.run();
        }
        button(harness, points[points.len() - 1], pressed, false);
        harness.run();
    }

    #[test]
    fn right_drag_leaves_no_end_flag() {
        let mut pattern = AngelicaPattern::default();
        pattern.steps[2] = Some(chord(TRIAD, 2));
        let mut removed = harness(pattern);
        let points = [
            point(&removed, 2, 0, 5.5),
            point(&removed, 6, 0, 5.5),
            point(&removed, 9, 3, 5.5),
        ];
        drag(&mut removed, &points, PointerButton::Secondary);
        assert_eq!(removed.state().pattern, AngelicaPattern::default());

        let mut pattern = AngelicaPattern::default();
        pattern.steps[0] = Some(chord(TRIAD, 4));
        pattern.steps[8] = Some(chord(TRIAD, 4));
        let mut harness = harness(pattern);
        let moved = [point(&harness, 1, 2, 5.5), point(&harness, 1, 5, 5.5)];
        drag(&mut harness, &moved, PointerButton::Primary);
        let blank = [
            point(&harness, 9, 7, 5.5),
            point(&harness, 9, 1, 5.5),
            point(&harness, 13, 3, 5.5),
        ];
        drag(&mut harness, &blank, PointerButton::Primary);
        let steps = harness.state().pattern.steps;
        assert_eq!(steps[0], Some(chord([0, 5, 4], 4)), "the edited chord");
        assert_eq!(steps[8], Some(chord(TRIAD, 4)), "the blank body's chord");
        assert_eq!(steps.iter().flatten().count(), 2);
    }

    #[test]
    fn press_adds_a_triad_and_the_drag_sets_its_end() {
        let mut pattern = AngelicaPattern::default();
        pattern.steps[6] = Some(chord(TRIAD, 2));
        let mut harness = harness(pattern);
        let points = [point(&harness, 1, 6, 5.5), point(&harness, 4, 6, 5.5)];
        drag(&mut harness, &points, PointerButton::Primary);
        assert_eq!(harness.state().pattern.steps[1], Some(chord(TRIAD, 4)));
        let past = [point(&harness, 12, 6, 5.5), point(&harness, 18, 6, 5.5)];
        drag(&mut harness, &past, PointerButton::Primary);
        assert_eq!(
            harness.state().pattern.steps[12],
            Some(chord(TRIAD, 4)),
            "held at the end"
        );
        let into = [point(&harness, 4, 6, 9.0), point(&harness, 10, 6, 5.5)];
        drag(&mut harness, &into, PointerButton::Primary);
        assert_eq!(
            harness.state().pattern.steps[1],
            Some(chord(TRIAD, 5)),
            "held before the next"
        );
    }

    #[test]
    fn edges_move_the_start_and_the_end() {
        let mut pattern = AngelicaPattern::default();
        pattern.steps[0] = Some(chord(TRIAD, 2));
        pattern.steps[6] = Some(chord(TRIAD, 2));
        let mut harness = harness(pattern);
        let start = [point(&harness, 6, 6, 1.0), point(&harness, 0, 6, 5.5)];
        drag(&mut harness, &start, PointerButton::Primary);
        let steps = harness.state().pattern.steps;
        assert_eq!(
            steps[2],
            Some(chord(TRIAD, 6)),
            "held after the chord before"
        );
        assert_eq!(steps[6], None);
        let end = [point(&harness, 7, 6, 10.0), point(&harness, 9, 6, 5.5)];
        drag(&mut harness, &end, PointerButton::Primary);
        assert_eq!(harness.state().pattern.steps[2], Some(chord(TRIAD, 8)));
        let middle = [point(&harness, 5, 6, 5.5), point(&harness, 12, 6, 5.5)];
        drag(&mut harness, &middle, PointerButton::Primary);
        assert_eq!(
            harness.state().pattern.steps[2],
            Some(chord(TRIAD, 8)),
            "a body press moves nothing"
        );
    }
}
