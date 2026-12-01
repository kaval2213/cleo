//! Armida's chord view: the pattern's steps against the 12 rows above the key, each chord a block
//! over its steps with its set rows filled under a header naming it.

use super::gestures::{Editing, Gesture, Press, pressed};
use super::scroll_bar::{self, Scroll};
use super::{Zoom, ZoomWheel, black, edge_scroll, notes_text, row_height, zoomed_offset};
use crate::theme::palette;
use crate::tool_bar::flats;
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::{Model, Song};
use cleo_modules::{ArmidaChord, ArmidaPattern, ChordMode, Pattern, PatternNotes};
use cleo_theory::chordname::{self, CHORD_TYPES};
use egui::{
    Align, Align2, CursorIcon, FontId, Popup, PopupKind, Pos2, Rangef, Rect, Role, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use std::cmp::Reverse;

const ROWS: u8 = 12;
const ROW: f32 = 5.0;
/// The key strip left of the steps.
const KEYS: f32 = 16.0;
/// A chord's header: three lines over its steps.
const LINE: f32 = 8.0;
const HEADER: f32 = 3.0 * LINE;
const BAR: f32 = 10.0;
/// A step's width, points.
const STEP_WIDTHS: (f32, f32) = (4.0, 12.0);
/// A chord's start or end takes a press this near its edge, at most a third of the chord.
const EDGE: f32 = 6.0;

/// What the panel keeps of its chord view between frames.
pub(crate) struct ChordView {
    /// In steps.
    scroll: Scroll,
    step: f32,
    wheel: ZoomWheel,
    /// The frame time of the last edge scroll, while a drag is past the steps' edge.
    edge: Option<f64>,
    /// The pattern shown last: another one scrolls back to the start.
    shown: Option<u8>,
    editing: Editing,
    menu: Option<Menu>,
}

/// A header menu: the chord by its start, the header line clicked, where.
#[derive(Clone, Copy)]
struct Menu {
    start: u16,
    line: u8,
    at: Pos2,
}

impl Default for ChordView {
    fn default() -> Self {
        Self {
            scroll: Scroll {
                offset: 0.0,
                view: 0.0,
                content: 0.0,
            },
            step: STEP_WIDTHS.0,
            wheel: ZoomWheel::default(),
            edge: None,
            shown: None,
            editing: Editing::default(),
            menu: None,
        }
    }
}

/// The chord view, `width` points wide, over `uid`'s current pattern, each change written
/// through the model; whether a Shift+click asks for the pattern in the piano roll.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut ChordView,
    model: &mut Model,
    uid: NodeId,
    width: f32,
) -> bool {
    let Some(mut shown) = view.editing.begin(model, uid) else {
        return false;
    };
    if view.shown.replace(shown.index) != Some(shown.index) {
        view.scroll.offset = 0.0;
    }
    let flats = spelled_with_flats(model.song(), uid, shown.index);
    let Pattern::Armida(pattern) = &mut shown.pattern else {
        unreachable!("Armida's panel shows Armida's pattern")
    };
    let asked = chords(ui, strings, view, pattern, (shown.step, flats), width);
    view.editing.end(model, uid, shown);
    asked
}

/// Whether Beatrice's key at the first bar the pattern plays on its track has flats; C major's
/// has none where the pattern is in no bar.
fn spelled_with_flats(song: &Song, uid: NodeId, index: u8) -> bool {
    (song.track(uid).pattern_score.iter())
        .position(|&entry| entry == Some(index))
        .is_some_and(|bar| flats(song.beatrice.step_at(bar, 0)))
}

/// A point of the view: its step from the pattern's start (unheld, fractional), its row from
/// the bottom, and its header line in the headers' band.
#[derive(Clone, Copy)]
struct Point {
    step: f32,
    row: u8,
    line: Option<u8>,
}

/// The view's parts.
#[derive(Clone, Copy)]
struct Layout {
    keys: Rect,
    headers: Rect,
    grid: Rect,
    bar: Rect,
}

impl Layout {
    fn new(rect: Rect) -> Self {
        let grid = Rect::from_min_max(
            pos2(rect.left() + KEYS, rect.top() + HEADER),
            pos2(rect.right(), rect.bottom() - BAR),
        );
        Self {
            keys: Rect::from_x_y_ranges(rect.left()..=grid.left(), grid.y_range()),
            headers: Rect::from_x_y_ranges(grid.x_range(), rect.top()..=grid.top()),
            grid,
            bar: Rect::from_x_y_ranges(grid.x_range(), grid.bottom()..=rect.bottom()),
        }
    }
}

/// The chord view over `pattern`, edited by the pointer, the `playing` step lit, the names
/// spelled with `flats`; whether a Shift+click asks for the pattern in the piano roll.
fn chords(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut ChordView,
    pattern: &mut ArmidaPattern,
    (playing, flats): (Option<u16>, bool),
    width: f32,
) -> bool {
    let size = vec2(width, HEADER + f32::from(ROWS) * ROW + BAR);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let layout = Layout::new(rect);
    let steps = pattern.steps();
    zoom(ui, view, layout.grid);
    view.scroll.view = layout.grid.width() / view.step;
    view.scroll.content = f32::from(steps);
    let label = strings.get(keys::NOTE_BARS);
    (_, view.scroll) = scroll_bar::horizontal(ui, layout.bar, &label, view.scroll);
    let id = ui.scope_id().with("chord view");
    let body = Rect::from_x_y_ranges(
        layout.grid.x_range(),
        layout.headers.top()..=layout.grid.bottom(),
    );
    let response = ui.interact(body, id, Sense::click_and_drag());
    let (down, pointer, now) = ui.input(|input| {
        let pointer = &input.pointer;
        (pointer.any_down(), pointer.latest_pos(), input.time)
    });
    let dragged = pointer.filter(|_| view.editing.gesture.is_some());
    let by = edge_scroll(
        &mut view.edge,
        dragged.map(|pos| pos.x),
        layout.grid.x_range(),
        now,
    );
    if view.edge.is_some() {
        ui.ctx().request_repaint();
    }
    view.scroll.offset += by / view.step;
    view.scroll = view.scroll.clamped();
    let (offset, step) = (view.scroll.offset, view.step);
    let grid = layout.grid;
    let at = |pos: Pos2| Point {
        step: offset + (pos.x - grid.left()) / step,
        row: ((grid.bottom() - pos.y) / ROW).clamp(0.0, f32::from(ROWS - 1)) as u8,
        line: (pos.y < grid.top())
            .then(|| ((pos.y - (grid.top() - HEADER)) / LINE).clamp(0.0, 2.0) as u8),
    };
    let gesture = &mut view.editing.gesture;
    match pressed(ui, &response) {
        Some(Press::PianoRoll) => return true,
        Some(Press::At { pos, secondary }) => {
            *gesture = press(pattern, at(pos), secondary, EDGE / step);
        }
        None => {}
    }
    let clicked = (response.clicked())
        .then(|| response.interact_pointer_pos())
        .flatten();
    if let Some(pos) = clicked {
        let point = at(pos);
        if let (Some(line), Some(index)) = (point.line, chord_at(pattern, point.step)) {
            let start = pattern.chords[index].start;
            view.menu = Some(Menu {
                start,
                line,
                at: pos,
            });
        }
    }
    if let (Some(dragged), Some(pos)) = (gesture.as_mut(), pointer) {
        drag(dragged, pattern, at(pos));
    }
    if !down {
        *gesture = None;
    }
    let hovered = (response.hover_pos())
        .filter(|_| gesture.is_none())
        .map(at)
        .and_then(|point| chord_at(pattern, point.step).map(|index| (index, point)));
    if let Some((index, point)) = hovered {
        let chord = pattern.chords[index];
        if point.line.is_none() {
            match grab(&chord, steps, point, EDGE / step) {
                Grab::Start | Grab::End => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
                Grab::Row(true) => ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical),
                Grab::Row(false) => {}
            }
        }
    }
    if let Some(menu) = view.menu {
        let open = header_menu_popup(ui, strings, pattern, menu, id.with("header menu"));
        if !open {
            view.menu = None;
        }
    }
    draw(ui, layout, view, pattern, (playing, flats), strings);
    let text = notes_text(pattern, strings, 0..steps);
    response.widget_info(|| WidgetInfo {
        current_text_value: text.clone(),
        ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::CHORD_VIEW))
    });
    if let Some((index, _)) = hovered {
        response.on_hover_text_at_pointer(tooltip(strings, &pattern.chords[index], flats));
    }
    false
}

/// The header menu over its chord; whether it stays open. A chord gone or moved closes it.
fn header_menu_popup(
    ui: &Ui,
    strings: &Strings,
    pattern: &mut ArmidaPattern,
    menu: Menu,
    id: egui::Id,
) -> bool {
    let Some(chord) = (pattern.chords.iter_mut()).find(|chord| chord.start == menu.start) else {
        return false;
    };
    let mut open = true;
    Popup::new(id, ui.ctx().clone(), menu.at, ui.layer_id())
        .kind(PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(Align::Min))
        .open_bool(&mut open)
        .show(|ui| header_menu(ui, strings, chord, menu.line));
    open
}

/// Alt+wheel over the steps zooms them about the pointer.
fn zoom(ui: &Ui, view: &mut ChordView, grid: Rect) {
    let Some(Zoom::Time(by)) = view.wheel.take(ui, grid) else {
        return;
    };
    let old = view.step;
    view.step = row_height(old, by, STEP_WIDTHS);
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let anchor = pointer.map_or(grid.width() / 2.0, |pos| pos.x - grid.left());
    view.scroll.offset =
        zoomed_offset(view.scroll.offset * old, anchor, old, view.step) / view.step;
}

/// The chord covering the step, by its place in the pattern's chords.
fn chord_at(pattern: &ArmidaPattern, step: f32) -> Option<usize> {
    let shown = f32::from(pattern.steps());
    (pattern.chords.iter()).position(|chord| {
        (f32::from(chord.start)..f32::from(end(chord)).min(shown)).contains(&step)
    })
}

fn end(chord: &ArmidaChord) -> u16 {
    chord.start.saturating_add(chord.length)
}

/// What a press on a chord takes: an edge, else its row, set or not.
enum Grab {
    Start,
    End,
    Row(bool),
}

/// The edges take `edge` steps, at most a third of the shown chord, before the rows.
fn grab(chord: &ArmidaChord, steps: u16, point: Point, edge: f32) -> Grab {
    let (start, end) = (f32::from(chord.start), f32::from(end(chord).min(steps)));
    let zone = edge.min((end - start) / 3.0);
    if point.step < start + zone {
        Grab::Start
    } else if point.step > end - zone {
        Grab::End
    } else {
        Grab::Row((chord.rows & (1 << point.row)) != 0)
    }
}

/// A press at `point`, `edge` steps the edges' zone: on an empty step it adds a chord and takes
/// its end; on a chord's edge it takes that edge, on a set row that row, on an unset row it adds
/// the row and takes it. A right press removes a set row, on an unset row the chord.
fn press(pattern: &mut ArmidaPattern, point: Point, secondary: bool, edge: f32) -> Option<Gesture> {
    let steps = pattern.steps();
    if (point.line.is_some()) || (point.step < 0.0) || (point.step >= f32::from(steps)) {
        return None;
    }
    let Some(index) = chord_at(pattern, point.step) else {
        if secondary {
            return None;
        }
        let start = point.step as u16;
        let at = (pattern.chords).partition_point(|chord| chord.start < start);
        let chord = ArmidaChord {
            start,
            ..ArmidaChord::default()
        };
        pattern.chords.insert(at, chord);
        return Some(Gesture::ChordEnd { start });
    };
    let chord = &mut pattern.chords[index];
    let (start, row) = (chord.start, 1 << point.row);
    match grab(chord, steps, point, edge) {
        _ if secondary => {
            if (chord.rows & row) != 0 {
                edit_rows(chord, 0, row);
            } else {
                pattern.chords.remove(index);
            }
            None
        }
        Grab::Start => Some(Gesture::ChordStart { start }),
        Grab::End => Some(Gesture::ChordEnd { start }),
        Grab::Row(set) => {
            if !set {
                edit_rows(chord, row, 0);
            }
            Some(Gesture::ChordRow {
                start,
                index: usize::from(point.row),
            })
        }
    }
}

/// The gesture with the pointer at `point`: a row moves to the pointer's unless it is set, a
/// start or an end moves to its step, held between the neighbouring chords, the pattern's end
/// and the chord's other end.
fn drag(gesture: &mut Gesture, pattern: &mut ArmidaPattern, point: Point) {
    let steps = pattern.steps();
    let chords = &mut pattern.chords;
    let (Gesture::ChordRow { start, .. }
    | Gesture::ChordStart { start }
    | Gesture::ChordEnd { start }) = *gesture
    else {
        return;
    };
    let Some(index) = chords.iter().position(|chord| chord.start == start) else {
        return;
    };
    let pointed = point.step.floor().max(0.0) as u16;
    match gesture {
        Gesture::ChordRow { index: row, .. } => {
            let chord = &mut chords[index];
            let (from, to) = (1 << *row, 1 << point.row);
            if (chord.rows & to) == 0 {
                edit_rows(chord, to, from);
                *row = usize::from(point.row);
            }
        }
        Gesture::ChordStart { start } => {
            let fixed = end(&chords[index]);
            let first = (chords.iter())
                .filter(|before| before.start < *start)
                .map(end)
                .max()
                .unwrap_or(0)
                .min(*start);
            let to = pointed.clamp(first, fixed - 1);
            let chord = &mut chords[index];
            chord.start = to;
            chord.length = fixed - to;
            *start = to;
        }
        Gesture::ChordEnd { start } => {
            let last = (chords.iter())
                .filter(|after| after.start > *start)
                .map(|after| after.start)
                .min()
                .unwrap_or(steps)
                .min(steps)
                .max(*start + 1);
            let to = pointed.saturating_add(1).clamp(*start + 1, last);
            chords[index].length = to - *start;
        }
        _ => {}
    }
}

/// A row edit adding the rows `add` and removing `remove`; Major, Dominant 7th and Major 7th
/// turn to Auto, which snaps the edit.
fn edit_rows(chord: &mut ArmidaChord, add: u16, remove: u16) {
    if chord.mode.rows().is_some() {
        chord.mode = ChordMode::Auto;
    }
    let edited = (chord.rows & !remove) | add;
    if chord.mode == ChordMode::Auto {
        chord.set_rows(snapped(edited, add, remove));
    } else {
        chord.set_rows(edited);
    }
}

/// The chord type on row 0 holding `held` and not `removed` that shares the most rows with
/// `rows`, then has the fewest others, then comes first in the table; `rows` when none shares
/// any.
fn snapped(rows: u16, held: u16, removed: u16) -> u16 {
    (CHORD_TYPES.iter())
        .map(|chord_type| chord_type.intervals)
        .filter(|&type_rows| {
            ((type_rows & held) == held)
                && ((type_rows & removed) == 0)
                && ((type_rows & rows) != 0)
        })
        .min_by_key(|&type_rows| {
            (
                Reverse((type_rows & rows).count_ones()),
                (type_rows & !rows).count_ones(),
            )
        })
        .unwrap_or(rows)
}

const MODES: [ChordMode; 5] = [
    ChordMode::Major,
    ChordMode::DominantSeventh,
    ChordMode::MajorSeventh,
    ChordMode::Auto,
    ChordMode::Custom,
];

/// The header's menus, a click applying its item: on line 0 the modes, on line 1 the octaves
/// each with the inversions of the chord's rows, on line 2 the bass.
fn header_menu(ui: &mut Ui, strings: &Strings, chord: &mut ArmidaChord, line: u8) {
    match line {
        0 => {
            for mode in MODES {
                let name = strings.get(mode_key(mode));
                if ui.selectable_label(chord.mode == mode, name).clicked() {
                    if let Some(rows) = mode.rows() {
                        chord.set_rows(rows);
                    }
                    chord.mode = mode;
                }
            }
        }
        1 => {
            let inversions = (chord.rows.count_ones() as u8).max(1);
            let place = (chord.octave, inversion(chord));
            for octave in 0..=4 {
                let name = strings.format(keys::CHORD_OCTAVE, &[("octave", octave.into())]);
                ui.menu_button(name, |ui| {
                    for inversion in 0..inversions {
                        let current = place == (octave, inversion);
                        let name = strings
                            .format(keys::CHORD_INVERSION, &[("inversion", inversion.into())]);
                        if ui.selectable_label(current, name).clicked() {
                            (chord.octave, chord.inversion) = (octave, inversion);
                        }
                    }
                });
            }
        }
        _ => {
            for bass in 0..=2 {
                let name = strings.format(keys::CHORD_BASS_DOWN, &[("bass", bass.into())]);
                if ui.selectable_label(chord.bass == bass, name).clicked() {
                    chord.bass = bass;
                }
            }
        }
    }
}

/// The catalogue key of a mode's name.
pub(crate) fn mode_key(mode: ChordMode) -> &'static str {
    match mode {
        ChordMode::Major => keys::CHORD_MAJOR,
        ChordMode::DominantSeventh => keys::CHORD_DOMINANT_7TH,
        ChordMode::MajorSeventh => keys::CHORD_MAJOR_7TH,
        ChordMode::Auto => keys::CHORD_AUTO,
        ChordMode::Custom => keys::CHORD_CUSTOM,
    }
}

/// "C7/E" over the chord's keys, its lowest the bass; the mode's name where no type matches.
fn name(strings: &Strings, chord: &ArmidaChord, flats: bool) -> String {
    let keys = chord.keys();
    let classes = (keys.iter()).fold(0, |set, key| set | (1 << (key % 12)));
    chordname::name(classes, keys.first().copied(), flats).map_or_else(
        || strings.get(mode_key(chord.mode)),
        |name| name.to_string(),
    )
}

/// The inversion as it sounds: clamped to the rows less one.
fn inversion(chord: &ArmidaChord) -> u8 {
    let highest = (chord.rows.count_ones() as u8).saturating_sub(1);
    chord.inversion.min(highest)
}

/// The header's three lines: the name, "oct 2 · inv 1", "bass 1".
fn header(strings: &Strings, chord: &ArmidaChord, flats: bool) -> [String; 3] {
    [
        name(strings, chord, flats),
        strings.format(
            keys::CHORD_PLACE,
            &[
                ("octave", chord.octave.into()),
                ("inversion", inversion(chord).into()),
            ],
        ),
        strings.format(keys::CHORD_BASS, &[("bass", chord.bass.into())]),
    ]
}

/// "C7/E · Auto · octave 2, inversion 1, bass 1 octave below".
fn tooltip(strings: &Strings, chord: &ArmidaChord, flats: bool) -> String {
    strings.format(
        keys::CHORD_TOOLTIP,
        &[
            ("name", name(strings, chord, flats).into()),
            ("mode", strings.get(mode_key(chord.mode)).into()),
            ("octave", chord.octave.into()),
            ("inversion", inversion(chord).into()),
            ("bass", chord.bass.into()),
        ],
    )
}

/// The key strip, the steps with their beat and bar lines and the playing step, each chord's
/// block, set rows and header.
fn draw(
    ui: &Ui,
    layout: Layout,
    view: &ChordView,
    pattern: &ArmidaPattern,
    (playing, flats): (Option<u16>, bool),
    strings: &Strings,
) {
    let Layout {
        keys,
        headers,
        grid,
        ..
    } = layout;
    let visuals = ui.visuals();
    let (accent, lit) = (palette(ui).accent, palette(ui).led_on);
    let painter = ui.painter().with_clip_rect(grid);
    let x_of = |step: u16| grid.left() + (f32::from(step) - view.scroll.offset) * view.step;
    let row_y = |row: u8| {
        let bottom = grid.bottom() - f32::from(row) * ROW;
        bottom - ROW..=bottom
    };
    let steps = pattern.steps();
    painter.rect_filled(grid, 0.0, visuals.faint_bg_color);
    let shown = Rect::from_x_y_ranges(x_of(0)..=x_of(steps), grid.y_range());
    painter.rect_filled(shown, 0.0, visuals.extreme_bg_color);
    ui.painter().rect_filled(keys, 0.0, visuals.faint_bg_color);
    for row in 0..ROWS {
        let band = |x: Rangef| Rect::from_x_y_ranges(x, row_y(row));
        if black(row) {
            painter.rect_filled(band(shown.x_range()), 0.0, visuals.faint_bg_color);
            ui.painter().rect_filled(
                band(keys.x_range()).shrink2(vec2(0.0, 0.5)),
                0.0,
                visuals.text_color().gamma_multiply(0.6),
            );
        } else {
            ui.painter().rect_filled(
                band(keys.x_range()).shrink2(vec2(0.0, 0.5)),
                0.0,
                visuals.extreme_bg_color,
            );
        }
    }
    let line = visuals.widgets.noninteractive.bg_stroke;
    let bar_line = Stroke::new(line.width, visuals.text_color().gamma_multiply(0.5));
    let first = view.scroll.offset.floor() as u16;
    let last = ((view.scroll.offset + view.scroll.view).ceil() as u16).min(steps);
    for step in (first..=last).filter(|step| step.is_multiple_of(4)) {
        let stroke = if step.is_multiple_of(16) {
            bar_line
        } else {
            line
        };
        painter.vline(x_of(step), grid.y_range(), stroke);
    }
    if let Some(step) = playing {
        let column = Rect::from_x_y_ranges(x_of(step)..=x_of(step + 1), grid.y_range());
        painter.rect_filled(column, 0.0, lit.gamma_multiply(0.3));
    }
    let headers_painter = ui.painter().with_clip_rect(headers);
    headers_painter.rect_filled(headers, 0.0, visuals.faint_bg_color);
    let font = FontId::proportional(LINE - 1.0);
    for chord in pattern.chords.iter().filter(|chord| chord.start < steps) {
        let end = end(chord).min(steps);
        let x = x_of(chord.start)..=x_of(end);
        let block = Rect::from_x_y_ranges(x.clone(), grid.y_range());
        painter.rect_filled(block, 0.0, accent.gamma_multiply(0.15));
        painter.rect_stroke(
            block,
            0.0,
            Stroke::new(1.0, visuals.text_color()),
            StrokeKind::Inside,
        );
        let sounding = playing.is_some_and(|step| (chord.start..end).contains(&step));
        for row in (0..ROWS).filter(|row| (chord.rows & (1 << row)) != 0) {
            let rect = Rect::from_x_y_ranges(x.clone(), row_y(row)).shrink(1.0);
            painter.rect_filled(rect, 1.0, if sounding { lit } else { accent });
        }
        let head = Rect::from_x_y_ranges(x.clone(), headers.y_range()).intersect(headers);
        let cut = ui.painter().with_clip_rect(head.shrink2(vec2(1.0, 0.0)));
        cut.rect_stroke(head, 0.0, line, StrokeKind::Inside);
        for (index, text) in header(strings, chord, flats).into_iter().enumerate() {
            let at = pos2(*x.start() + 2.0, headers.top() + index as f32 * LINE);
            cut.text(
                at,
                Align2::LEFT_TOP,
                text,
                font.clone(),
                visuals.text_color(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    const WIDTH: f32 = 300.0;

    struct Bench {
        strings: Strings,
        view: ChordView,
        pattern: ArmidaPattern,
    }

    fn harness(pattern: ArmidaPattern) -> Harness<'static, Bench> {
        let bench = Bench {
            strings: Strings::english(),
            view: ChordView::default(),
            pattern,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, bench: &mut Bench| {
                let flats = false;
                chords(
                    ui,
                    &bench.strings,
                    &mut bench.view,
                    &mut bench.pattern,
                    (None, flats),
                    WIDTH,
                );
            },
            bench,
        );
        harness.run();
        harness
    }

    fn chord(start: u16, length: u16) -> ArmidaChord {
        ArmidaChord {
            start,
            length,
            ..ArmidaChord::default()
        }
    }

    fn pattern(bars: u8, chords: &[ArmidaChord]) -> ArmidaPattern {
        ArmidaPattern {
            bars,
            chords: chords.to_vec(),
        }
    }

    /// The point `offset` points into `step` on `row`, from the bottom.
    fn point(harness: &Harness<'_, Bench>, step: u16, row: u8, offset: f32) -> Pos2 {
        let body = harness
            .get_by_role_and_label(Role::Grid, "Chord view")
            .rect();
        pos2(
            body.left() + f32::from(step) * STEP_WIDTHS.0 + offset,
            body.bottom() - (f32::from(row) + 0.5) * ROW,
        )
    }

    /// A press at the first point, the pointer at each next one a frame, the release at the
    /// last.
    fn drag(harness: &mut Harness<'_, Bench>, points: &[Pos2], button: PointerButton) {
        let event = |pos, pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        harness.hover_at(points[0]);
        harness.event(event(points[0], true));
        harness.run();
        for &pos in &points[1..] {
            harness.hover_at(pos);
            harness.run();
        }
        harness.event(event(points[points.len() - 1], false));
        harness.run();
    }

    #[test]
    fn press_and_drag_add_a_major_chord_of_that_length_at_octave_2() {
        let mut harness = harness(pattern(1, &[]));
        let points = [point(&harness, 2, 3, 2.0), point(&harness, 5, 3, 2.0)];
        drag(&mut harness, &points, PointerButton::Primary);
        let added = chord(2, 4);
        assert_eq!(added.mode, ChordMode::Major);
        assert_eq!(added.octave, 2);
        assert_eq!((added.inversion, added.bass), (0, 0));
        assert_eq!(harness.state().pattern.chords, [added]);
    }

    #[test]
    fn each_edge_holds_at_a_neighbour_and_at_the_end() {
        let mut harness = harness(pattern(1, &[chord(0, 4), chord(8, 4)]));
        let start = [point(&harness, 8, 5, 0.5), point(&harness, 1, 5, 2.0)];
        drag(&mut harness, &start, PointerButton::Primary);
        assert_eq!(harness.state().pattern.chords[1], chord(4, 8), "start held");
        let end = [point(&harness, 11, 5, 3.5), point(&harness, 30, 5, 2.0)];
        drag(&mut harness, &end, PointerButton::Primary);
        assert_eq!(harness.state().pattern.chords[1], chord(4, 12), "end held");
        let first = [point(&harness, 3, 5, 3.5), point(&harness, 10, 5, 2.0)];
        drag(&mut harness, &first, PointerButton::Primary);
        assert_eq!(harness.state().pattern.chords[0], chord(0, 4), "end held");
    }

    #[test]
    fn dragged_chord_start_leaves_one_chord() {
        let mut harness = harness(pattern(2, &[chord(17, 4)]));
        let start = [point(&harness, 17, 5, 0.5), point(&harness, 15, 5, 2.0)];
        drag(&mut harness, &start, PointerButton::Primary);
        let pattern = &harness.state().pattern;
        assert_eq!(pattern.chords, [chord(15, 6)]);
        let notes = pattern.notes();
        let keys: Vec<u8> = notes.iter().map(|note| note.key).collect();
        assert_eq!(keys, chord(15, 6).keys());
        assert!(notes.iter().all(|note| (note.step, note.length) == (15, 6)));
    }

    #[test]
    fn a_right_press_on_a_set_row_removes_it_on_an_unset_row_the_chord() {
        let mut harness = harness(pattern(1, &[chord(0, 8)]));
        let set = [point(&harness, 4, 4, 2.0)];
        drag(&mut harness, &set, PointerButton::Secondary);
        let left = harness.state().pattern.chords[0];
        assert_eq!(left.rows, 0b1000_0001);
        assert_eq!(left.mode, ChordMode::Auto, "an edit in Major");
        let unset = [point(&harness, 4, 5, 2.0)];
        drag(&mut harness, &unset, PointerButton::Secondary);
        assert_eq!(harness.state().pattern.chords, []);
    }

    #[test]
    fn a_set_row_moves_and_an_unset_row_is_added() {
        let custom = ArmidaChord {
            mode: ChordMode::Custom,
            ..chord(0, 8)
        };
        let mut harness = harness(pattern(1, &[custom]));
        let moved = [point(&harness, 4, 7, 2.0), point(&harness, 4, 9, 2.0)];
        drag(&mut harness, &moved, PointerButton::Primary);
        let onto_set = [point(&harness, 4, 9, 2.0), point(&harness, 4, 4, 2.0)];
        drag(&mut harness, &onto_set, PointerButton::Primary);
        assert_eq!(harness.state().pattern.chords[0].rows, 0b10_0001_0001);
        let added = [point(&harness, 4, 10, 2.0), point(&harness, 4, 11, 2.0)];
        drag(&mut harness, &added, PointerButton::Primary);
        let chord = harness.state().pattern.chords[0];
        assert_eq!(chord.rows, 0b1010_0001_0001);
        assert_eq!(chord.mode, ChordMode::Custom);
    }

    #[test]
    fn header_names_the_chord_and_its_place() {
        let strings = Strings::english();
        let seventh = ArmidaChord {
            rows: 0b100_1001_0001,
            inversion: 1,
            bass: 1,
            mode: ChordMode::Auto,
            ..ArmidaChord::default()
        };
        // Bass 1 under four rows leaves row 0 out: E G Bb C over the bass C.
        assert_eq!(
            header(&strings, &seventh, false),
            ["C7", "oct 2 · inv 1", "bass 1"]
        );
        let first = ArmidaChord { bass: 0, ..seventh };
        assert_eq!(header(&strings, &first, false)[0], "C7/E");
        assert_eq!(
            tooltip(&strings, &first, false),
            "C7/E · Auto · octave 2, inversion 1, no bass"
        );
        let d_flat = ArmidaChord {
            rows: 0b1_0010_0010,
            ..ArmidaChord::default()
        };
        assert_eq!(header(&strings, &d_flat, true)[0], "Db");
        assert_eq!(header(&strings, &d_flat, false)[0], "C#");
        let none = ArmidaChord {
            rows: 0b11,
            mode: ChordMode::Custom,
            ..ArmidaChord::default()
        };
        assert_eq!(header(&strings, &none, false)[0], "Custom");
    }

    /// A primary click at `pos`, pressed and released in one frame.
    fn click(harness: &mut Harness<'_, Bench>, pos: Pos2) {
        harness.hover_at(pos);
        harness.run();
        for pressed in [true, false] {
            harness.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        harness.run();
    }

    /// The point on the header's `line` over `step`.
    fn header_line(harness: &Harness<'_, Bench>, step: u16, line: u8) -> Pos2 {
        let body = harness
            .get_by_role_and_label(Role::Grid, "Chord view")
            .rect();
        pos2(
            body.left() + f32::from(step) * STEP_WIDTHS.0 + 2.0,
            body.top() + (f32::from(line) + 0.5) * LINE,
        )
    }

    #[test]
    fn escape_on_the_mode_menu_leaves_the_chord_whole() {
        let whole = chord(0, 8);
        let mut harness = harness(pattern(1, &[whole]));
        let menu = header_line(&harness, 2, 0);
        click(&mut harness, menu);
        harness.get_by_label("Dominant 7th").hover();
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert!(harness.query_by_label("Dominant 7th").is_none(), "closed");
        assert_eq!(harness.state().pattern.chords, [whole]);
        click(&mut harness, menu);
        click(&mut harness, pos2(WIDTH + 100.0, 10.0));
        assert!(harness.query_by_label("Dominant 7th").is_none(), "closed");
        assert_eq!(harness.state().pattern.chords, [whole]);
        click(&mut harness, menu);
        harness.get_by_label("Dominant 7th").click();
        harness.run();
        let applied = harness.state().pattern.chords[0];
        assert_eq!(applied.mode, ChordMode::DominantSeventh);
        assert_eq!(applied.rows, 0b100_1001_0001);
        assert!(harness.query_by_label("Dominant 7th").is_none(), "closed");
    }

    #[test]
    fn auto_snaps_each_edit_holding_the_added_row_without_the_removed_one() {
        let auto = ArmidaChord {
            mode: ChordMode::Auto,
            ..chord(0, 8)
        };
        let mut harness = harness(pattern(1, &[auto]));
        let added = point(&harness, 4, 10, 2.0);
        click(&mut harness, added);
        assert_eq!(
            harness.state().pattern.chords[0].rows,
            0b100_1001_0001,
            "C7"
        );
        harness.state_mut().pattern.chords[0] = auto;
        let removed = [point(&harness, 4, 4, 2.0)];
        drag(&mut harness, &removed, PointerButton::Secondary);
        assert_eq!(harness.state().pattern.chords[0].rows, 0b1000_0001, "power");
        harness.state_mut().pattern.chords[0] = auto;
        let moved = [point(&harness, 4, 4, 2.0), point(&harness, 4, 5, 2.0)];
        drag(&mut harness, &moved, PointerButton::Primary);
        assert_eq!(harness.state().pattern.chords[0].rows, 0b1010_0001, "sus4");
        harness.state_mut().pattern.chords[0] = auto;
        let added = point(&harness, 4, 1, 2.0);
        click(&mut harness, added);
        let rows = harness.state().pattern.chords[0].rows;
        assert_ne!(rows & 0b10, 0, "the added row held: {rows:#b}");
        // Major 9th comes before Dominant 9th in the table; both share {0, 2, 4, 7}.
        harness.state_mut().pattern.chords[0] = ArmidaChord {
            rows: 0b1000_1001_0101,
            ..auto
        };
        let removed = [point(&harness, 4, 11, 2.0)];
        drag(&mut harness, &removed, PointerButton::Secondary);
        let rows = harness.state().pattern.chords[0].rows;
        assert_eq!(rows, 0b100_1001_0101, "the 9th, not the major 9th back");
    }

    #[test]
    fn the_octave_menu_offers_the_inversions_of_the_chords_rows() {
        let seventh = ArmidaChord {
            rows: 0b100_1001_0001,
            mode: ChordMode::Custom,
            ..chord(0, 8)
        };
        let mut harness = harness(pattern(1, &[seventh]));
        let octave = header_line(&harness, 2, 1);
        click(&mut harness, octave);
        harness.get_by_label("Octave 3").hover();
        harness.run();
        for inversion in 0..4 {
            assert!(
                harness
                    .query_by_label(&format!("Inversion {inversion}"))
                    .is_some()
            );
        }
        assert!(harness.query_by_label("Inversion 4").is_none());
        harness.get_by_label("Inversion 2").click();
        harness.run();
        let placed = harness.state().pattern.chords[0];
        assert_eq!((placed.octave, placed.inversion), (3, 2));
        let bass = header_line(&harness, 2, 2);
        click(&mut harness, bass);
        harness.get_by_label("2 octaves down").click();
        harness.run();
        assert_eq!(harness.state().pattern.chords[0].bass, 2);
    }

    #[test]
    fn alt_wheel_zooms_the_steps_within_their_widths() {
        let mut harness = harness(pattern(8, &[]));
        let over = point(&harness, 10, 5, 0.0);
        harness.hover_at(over);
        harness.event(Event::ModifiersChanged(Modifiers::ALT));
        for _ in 0..12 {
            harness.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, 40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::ALT,
            });
            harness.run();
        }
        assert_eq!(harness.state().view.step, STEP_WIDTHS.1);
    }
}
