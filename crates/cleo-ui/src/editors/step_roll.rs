//! The step roll of a pattern module's panel: the pattern's first 16 steps against its keys, a
//! row a key, scrolled by the editors' own scroll bar.

use super::scroll_bar::{self, Scroll};
use super::{MIN_WIDTH, black};
use crate::dialogs::note_name;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_modules::PatternNotes;
use egui::{Color32, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use std::ops::RangeInclusive;

pub const STEPS: u16 = 16;
const STEP: f32 = 11.0;
const KEYS: f32 = 28.0;
const BAR: f32 = 10.0;
/// The rows shown unless the module's thumb resizes them.
pub const ROWS: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Edit,
    Link,
}

/// What the panel keeps of its step roll between frames.
pub struct StepRoll {
    scroll: Scroll,
    rows: RangeInclusive<f32>,
    pub mode: Mode,
}

impl StepRoll {
    /// Showing the most of `rows` (a range of one where the thumb does not resize), scrolled
    /// to the lowest keys.
    pub fn new(rows: RangeInclusive<f32>) -> Self {
        Self {
            scroll: Scroll {
                offset: f32::MAX,
                view: *rows.end(),
                content: 0.0,
            },
            rows,
            mode: Mode::Edit,
        }
    }
}

/// The grid's parts: the key strip, the steps, the scroll bar, each row's height.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    keys: Rect,
    steps: Rect,
    bar: Rect,
    row: f32,
}

impl Layout {
    fn new(rect: Rect, rows: f32) -> Self {
        let keys = Rect::from_min_size(rect.min, vec2(KEYS, rect.height()));
        let steps = Rect::from_min_size(
            keys.right_top(),
            vec2(f32::from(STEPS) * STEP, rect.height()),
        );
        let bar = Rect::from_min_size(steps.right_top(), vec2(BAR, rect.height()));
        Self {
            keys,
            steps,
            bar,
            row: rect.height() / rows,
        }
    }
}

/// The step roll `height` points high over `notes`, the notes under the `playing` step lit;
/// the steps' response.
pub fn view(
    ui: &mut Ui,
    strings: &Strings,
    roll: &mut StepRoll,
    notes: &dyn PatternNotes,
    playing: Option<u16>,
    height: f32,
) -> Response {
    let range = notes.keys();
    let count = f32::from(*range.end()) - f32::from(*range.start()) + 1.0;
    roll.scroll = whole_rows(Scroll {
        content: count,
        ..roll.scroll
    });
    let modes = ui.horizontal(|ui| {
        ui.selectable_value(&mut roll.mode, Mode::Edit, strings.get(keys::STEP_EDIT));
        ui.selectable_value(&mut roll.mode, Mode::Link, strings.get(keys::STEP_LINK));
    });
    let width = KEYS + f32::from(STEPS) * STEP + BAR;
    let taken = modes.response.rect.height() + ui.spacing().item_spacing.y;
    let grid_height = (height - taken).max(0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, grid_height), Sense::hover());
    let rows = roll.scroll.view.min(count);
    let layout = Layout::new(rect, rows);
    let (_, scrolled) = scroll_bar::vertical(
        ui,
        layout.bar,
        &strings.get(keys::STEP_ROWS),
        roll.scroll,
        Some(&roll.rows),
    );
    roll.scroll = whole_rows(scrolled);
    let top = *range.end() - roll.scroll.offset as u8;
    draw(ui, layout, (top, rows as u8), notes, playing);
    let response = ui.interact(
        layout.steps,
        ui.scope_id().with("step roll"),
        Sense::click_and_drag(),
    );
    let text = notes_text(notes, strings);
    response.widget_info(|| WidgetInfo {
        current_text_value: text.clone(),
        ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::STEP_ROLL))
    });
    response
}

/// A step roll scrolls and shows whole rows only, so each row is one key.
fn whole_rows(scroll: Scroll) -> Scroll {
    Scroll {
        offset: scroll.offset.round(),
        view: scroll.view.round(),
        ..scroll
    }
    .clamped()
}

fn draw(
    ui: &Ui,
    layout: Layout,
    (top, rows): (u8, u8),
    notes: &dyn PatternNotes,
    playing: Option<u16>,
) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    let line = visuals.widgets.noninteractive.bg_stroke;
    let beat = Stroke::new(line.width, visuals.text_color().gamma_multiply(0.5));
    painter.rect_filled(layout.steps, 0.0, visuals.extreme_bg_color);
    for row in 0..rows {
        let key = top - row;
        let y = layout.steps.top() + f32::from(row) * layout.row;
        let rows_rect = |x: egui::Rangef| Rect::from_x_y_ranges(x, y..=y + layout.row);
        let fill = if black(key) {
            Color32::from_gray(30)
        } else {
            Color32::from_gray(235)
        };
        painter.rect_filled(
            rows_rect(layout.keys.x_range()).shrink2(vec2(0.0, 0.5)),
            0.0,
            fill,
        );
        if key % 12 == 0 {
            let ink = Color32::from_gray(20);
            let font = egui::FontId::proportional((layout.row - 1.0).clamp(1.0, 9.0));
            let at = pos2(layout.keys.left() + 2.0, y + layout.row / 2.0);
            painter.text(at, egui::Align2::LEFT_CENTER, note_name(key), font, ink);
        }
        painter.hline(layout.steps.x_range(), y, line);
    }
    for step in 0..=STEPS {
        let x = layout.steps.left() + f32::from(step) * STEP;
        let stroke = if step % 4 == 0 { beat } else { line };
        painter.vline(x, layout.steps.y_range(), stroke);
    }
    let (first, last) = (top, top + 1 - rows);
    let (fill, lit) = (palette(ui).accent, palette(ui).led_on);
    for note in notes.notes() {
        if (note.step >= STEPS) || (note.key > first) || (note.key < last) {
            continue;
        }
        let end = (note.step + note.length.max(1)).min(STEPS);
        let left = layout.steps.left() + f32::from(note.step) * STEP;
        let right = (layout.steps.left() + f32::from(end) * STEP).max(left + MIN_WIDTH);
        let y = layout.steps.top() + f32::from(first - note.key) * layout.row;
        let rect = Rect::from_x_y_ranges(left..=right, y..=y + layout.row).shrink(1.0);
        let sounding = playing.is_some_and(|step| (note.step..end).contains(&step));
        painter.rect_filled(rect, 1.0, if sounding { lit } else { fill });
    }
}

/// "3 notes, C3 to G3, bar 1": the notes the roll's 16 steps hold.
fn notes_text(notes: &dyn PatternNotes, strings: &Strings) -> Option<String> {
    let shown: Vec<_> = (notes.notes().into_iter())
        .filter(|note| note.step < STEPS)
        .collect();
    let low = shown.iter().map(|note| note.key).min()?;
    let high = shown.iter().map(|note| note.key).max()?;
    Some(strings.format(
        keys::PIANO_SELECTION,
        &[
            ("count", shown.len().into()),
            ("low", note_name(low).into()),
            ("high", note_name(high).into()),
            ("bar", 1.into()),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_modules::PatternNote;
    use egui::{Event, Modifiers, PointerButton, Pos2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// A module's 37 keys, from 24, with one note on the lowest and one on the highest.
    struct Notes;

    impl PatternNotes for Notes {
        fn notes(&self) -> Vec<PatternNote> {
            let note = |step, key| PatternNote {
                step,
                key,
                length: 1,
                velocity: 96,
                flags: 0,
            };
            vec![note(0, 24), note(15, 60)]
        }

        fn steps(&self) -> u16 {
            STEPS
        }

        fn keys(&self) -> RangeInclusive<u8> {
            24..=60
        }

        fn add(&mut self, _: PatternNote) {}
        fn move_note(&mut self, _: (u16, u8), _: (u16, u8)) {}
        fn resize(&mut self, _: (u16, u8), _: u16) {}
        fn set_velocity(&mut self, _: (u16, u8), _: u8) {}
        fn delete(&mut self, _: (u16, u8)) {}
    }

    struct Bench {
        roll: StepRoll,
        strings: Strings,
    }

    fn harness(rows: RangeInclusive<f32>) -> Harness<'static, Bench> {
        let bench = Bench {
            roll: StepRoll::new(rows),
            strings: Strings::english(),
        };
        let mut harness = Harness::builder().with_step_dt(1.0 / 60.0).build_ui_state(
            |ui, bench: &mut Bench| {
                view(ui, &bench.strings, &mut bench.roll, &Notes, None, 300.0);
            },
            bench,
        );
        harness.run();
        harness
    }

    fn click(harness: &mut Harness<'_, Bench>, pos: Pos2) {
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            harness.run();
        }
    }

    /// The shown row under a point of the steps, from the top.
    fn row_at(layout: Layout, pos: Pos2) -> f32 {
        assert!(layout.steps.contains(pos), "{pos:?} off the steps");
        ((pos.y - layout.steps.top()) / layout.row).floor()
    }

    fn grid(harness: &Harness<'_, Bench>) -> Rect {
        harness
            .get_by_role_and_label(Role::Grid, "Step roll")
            .rect()
    }

    #[test]
    fn row_height_does_not_depend_on_the_mode() {
        let mut harness = harness(ROWS..=ROWS);
        let before = grid(&harness);
        let link = harness.get_by_label("Link").rect().center();
        click(&mut harness, link);
        assert_eq!(harness.state().roll.mode, Mode::Link);
        let after = grid(&harness);
        assert_eq!(before, after);
        // The rows drawn are the rows the scroll covers: the top and bottom points of the grid
        // are its first and last shown row, each a key, scrolled to the lowest keys.
        let roll = &harness.state().roll;
        let layout = Layout::new(after.with_min_x(after.left() - KEYS), roll.scroll.view);
        assert_eq!(roll.scroll.view, ROWS);
        assert_eq!(roll.scroll.offset, 37.0 - ROWS);
        let top = pos2(after.center().x, after.top() + 0.1);
        let bottom = pos2(after.center().x, after.bottom() - 0.1);
        assert_eq!(row_at(layout, top), 0.0);
        assert_eq!(row_at(layout, bottom), ROWS - 1.0);
        assert_eq!(layout.row * ROWS, after.height());
    }

    #[test]
    fn a_resized_thumb_shows_whole_rows_within_its_range() {
        let mut harness = harness(12.0..=24.0);
        let bar = harness.get_by_label("Rows").rect();
        // The thumb's top end, at the bottom of the track since the roll shows the lowest keys.
        let height = bar.height();
        let top = pos2(bar.center().x, bar.bottom() - height * 24.0 / 37.0 + 2.0);
        harness.hover_at(top);
        let press = |pressed| Event::PointerButton {
            pos: top,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        harness.event(press(true));
        harness.run();
        harness.hover_at(top + vec2(0.0, height));
        harness.run();
        harness.event(press(false));
        harness.run();
        let scroll = harness.state().roll.scroll;
        assert_eq!(scroll.view, 12.0);
        assert_eq!(scroll.offset, 37.0 - 12.0, "the bottom end stays");
    }
}
