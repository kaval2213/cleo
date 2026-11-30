//! The note roll of a pattern module's panel: the pattern's bars against the keys C0 to C8, a
//! row a key, both axes zoomed and scrolled by the editors' own scroll bars.

use super::scroll_bar::{self, Scroll};
use super::{
    MIN_WIDTH, ROW_STEP, Zoom, ZoomWheel, black, notes_text, playing_step, row_height, visible,
    zoomed_offset,
};
use crate::dialogs::note_name;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::PatternNotes;
use egui::{Color32, FontId, Rangef, Rect, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};

pub const LOWEST: u8 = 12;
pub const HIGHEST: u8 = 108;
const ROWS: f32 = (HIGHEST - LOWEST + 1) as f32;
const STEPS_A_BAR: u16 = 16;
const KEYS: f32 = 28.0;
const BAR: f32 = 10.0;
/// The playing step's strip above the grid.
const STRIP: f32 = 3.0;
/// A row's height, points.
const ROW_HEIGHTS: (f32, f32) = (2.0, 10.0);
/// The share of the pattern's steps the grid shows.
const SHARES: (f32, f32) = (0.1, 1.0);
/// The key a new roll centres.
const MIDDLE_C: u8 = 60;

/// What the panel keeps of its note roll between frames.
pub struct NoteRoll {
    /// In steps.
    columns: Scroll,
    /// In rows from the highest key.
    rows: Scroll,
    /// The zoomed row height; a taller grid fills with taller rows.
    row: f32,
    /// The share of the pattern's steps shown across.
    share: f32,
    wheel: ZoomWheel,
}

impl Default for NoteRoll {
    /// The whole pattern across, rows of 6 points about C4.
    fn default() -> Self {
        let none = Scroll {
            offset: 0.0,
            view: 0.0,
            content: 0.0,
        };
        Self {
            columns: none,
            rows: none,
            row: 6.0,
            share: SHARES.1,
            wheel: ZoomWheel::default(),
        }
    }
}

/// The roll's parts and the size of a row and of a step.
#[derive(Clone, Copy, Debug)]
struct Layout {
    keys: Rect,
    strip: Rect,
    grid: Rect,
    rows_bar: Rect,
    columns_bar: Rect,
    row: f32,
    step: f32,
}

impl Layout {
    fn new(rect: Rect, roll: &NoteRoll, steps: u16) -> Self {
        let grid = Rect::from_min_max(
            pos2(rect.left() + KEYS, rect.top() + STRIP),
            pos2(rect.right() - BAR, rect.bottom() - BAR),
        );
        // Never more rows than the keys: none outside them, whatever the height.
        let rows = (grid.height() / roll.row).clamp(1.0, ROWS);
        Self {
            keys: Rect::from_x_y_ranges(rect.left()..=grid.left(), grid.y_range()),
            strip: Rect::from_x_y_ranges(grid.x_range(), rect.top()..=grid.top()),
            grid,
            rows_bar: Rect::from_x_y_ranges(grid.right()..=rect.right(), grid.y_range()),
            columns_bar: Rect::from_x_y_ranges(grid.x_range(), grid.bottom()..=rect.bottom()),
            row: grid.height() / rows,
            step: grid.width() / (f32::from(steps) * roll.share),
        }
    }
}

/// The note roll over `uid`'s current pattern, each change written through the model.
pub fn show(
    ui: &mut Ui,
    strings: &Strings,
    roll: &mut NoteRoll,
    model: &mut Model,
    uid: NodeId,
    size: Vec2,
) {
    let transport = model.remote().transport();
    let (position, playing) = (transport.position(), transport.playing());
    let track = model.song().track(uid);
    let index = track.pattern;
    let Some(mut pattern) = track.module.pattern(index) else {
        return;
    };
    let step = (playing_step(track, index, position))
        .filter(|_| playing)
        .and_then(|step| u16::try_from(step).ok());
    let before = pattern.clone();
    view(ui, strings, roll, pattern.notes_mut(), step, size);
    if pattern != before {
        model.set_pattern(uid, index, pattern);
    }
}

/// The note roll of `size` over `notes`, its length button above, the notes under the
/// `playing` step lit.
pub fn view(
    ui: &mut Ui,
    strings: &Strings,
    roll: &mut NoteRoll,
    notes: &mut dyn PatternNotes,
    playing: Option<u16>,
    size: Vec2,
) {
    let top = ui.cursor().top();
    if let Some(lengths) = notes.bars() {
        ui.horizontal(|ui| length_button(ui, strings, notes, lengths));
    }
    let height = (size.y - (ui.cursor().top() - top)).max(0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(size.x, height), Sense::hover());
    let steps = notes.steps();
    zoom(ui, roll, rect, steps);
    let layout = Layout::new(rect, roll, steps);
    let first = roll.rows.content == 0.0;
    roll.rows.view = layout.grid.height() / layout.row;
    roll.rows.content = ROWS;
    if first {
        roll.rows.offset = f32::from(HIGHEST - MIDDLE_C) + 0.5 - roll.rows.view / 2.0;
    }
    roll.columns.view = layout.grid.width() / layout.step;
    roll.columns.content = f32::from(steps);
    let rows_label = strings.get(keys::STEP_ROWS);
    (_, roll.rows) = scroll_bar::vertical(ui, layout.rows_bar, &rows_label, roll.rows, None);
    let columns_label = strings.get(keys::NOTE_BARS);
    (_, roll.columns) =
        scroll_bar::horizontal(ui, layout.columns_bar, &columns_label, roll.columns);
    let response = ui.interact(layout.grid, ui.scope_id().with("note roll"), Sense::hover());
    let shown = visible(
        points(roll.columns, layout.step),
        layout.step,
        usize::from(steps),
    );
    let text = notes_text(notes, strings, shown.start as u16..shown.end as u16);
    response.widget_info(|| WidgetInfo {
        current_text_value: text.clone(),
        ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::NOTE_ROLL))
    });
    draw(ui, layout, roll, notes, playing);
}

/// The pattern's length in bars; a click steps on to the next length it can take.
fn length_button(ui: &mut Ui, strings: &Strings, notes: &mut dyn PatternNotes, lengths: &[u8]) {
    let bars = notes.steps() / STEPS_A_BAR;
    let text = strings.format(keys::NOTE_LENGTH, &[("bars", bars.into())]);
    if ui.button(text).clicked() {
        let next = (lengths.iter())
            .find(|&&length| u16::from(length) > bars)
            .or(lengths.first());
        if let Some(&next) = next {
            notes.set_steps(u16::from(next) * STEPS_A_BAR);
        }
    }
}

/// Alt+wheel over the grid zooms the steps, Alt+Shift+wheel the rows, about the pointer.
fn zoom(ui: &Ui, roll: &mut NoteRoll, rect: Rect, steps: u16) {
    let old = Layout::new(rect, roll, steps);
    let Some(zoom) = roll.wheel.take(ui, old.grid) else {
        return;
    };
    match zoom {
        Zoom::Rows(by) => roll.row = row_height(old.row, by, ROW_HEIGHTS),
        Zoom::Time(by) => {
            roll.share = (roll.share / ROW_STEP.powi(by)).clamp(SHARES.0, SHARES.1);
        }
    }
    let new = Layout::new(rect, roll, steps);
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let anchor = pointer.unwrap_or(old.grid.center()) - old.grid.min;
    let anchored = |scroll: &mut Scroll, anchor: f32, old: f32, new: f32| {
        scroll.offset = zoomed_offset(scroll.offset * old, anchor, old, new) / new;
    };
    anchored(&mut roll.rows, anchor.y, old.row, new.row);
    anchored(&mut roll.columns, anchor.x, old.step, new.step);
}

/// The points a scroll shows, items of `size` each.
fn points(scroll: Scroll, size: f32) -> Rangef {
    Rangef::new(scroll.offset * size, (scroll.offset + scroll.view) * size)
}

/// The key strip, the grid with its notes, the playing step's strip.
fn draw(ui: &Ui, layout: Layout, roll: &NoteRoll, notes: &dyn PatternNotes, playing: Option<u16>) {
    let painter = ui.painter().with_clip_rect(layout.grid);
    let key_strip = ui.painter().with_clip_rect(layout.keys);
    let visuals = ui.visuals();
    let line = visuals.widgets.noninteractive.bg_stroke;
    let beat = Stroke::new(line.width, visuals.text_color().gamma_multiply(0.5));
    let bar = Stroke::new(line.width, visuals.text_color());
    let y_of = |row: f32| layout.grid.top() + (row - roll.rows.offset) * layout.row;
    let x_of = |step: f32| layout.grid.left() + (step - roll.columns.offset) * layout.step;
    painter.rect_filled(layout.grid, 0.0, visuals.extreme_bg_color);
    let rows = visible(points(roll.rows, layout.row), layout.row, ROWS as usize);
    for row in rows.clone() {
        let key = HIGHEST - row as u8;
        let y = y_of(row as f32);
        let band = |x: Rangef| Rect::from_x_y_ranges(x, y..=y + layout.row);
        let fill = if black(key) {
            painter.rect_filled(band(layout.grid.x_range()), 0.0, visuals.faint_bg_color);
            Color32::from_gray(30)
        } else {
            Color32::from_gray(235)
        };
        let shrink = (layout.row / 8.0).min(0.5);
        key_strip.rect_filled(
            band(layout.keys.x_range()).shrink2(vec2(0.0, shrink)),
            0.0,
            fill,
        );
        if key.is_multiple_of(12) {
            painter.hline(layout.grid.x_range(), y + layout.row, line);
        }
    }
    // After every row's fill, as a C's name is taller than its row at the least heights.
    for row in rows.filter(|row| (HIGHEST - *row as u8).is_multiple_of(12)) {
        let at = pos2(
            layout.keys.right() - 2.0,
            y_of(row as f32) + layout.row / 2.0,
        );
        let (name, font) = (note_name(HIGHEST - row as u8), FontId::proportional(9.0));
        let ink = Color32::from_gray(20);
        key_strip.text(at, egui::Align2::RIGHT_CENTER, name, font, ink);
    }
    let steps = notes.steps();
    let columns = visible(
        points(roll.columns, layout.step),
        layout.step,
        usize::from(steps),
    );
    for step in columns.start..=columns.end {
        let stroke = match step as u16 {
            step if step % STEPS_A_BAR == 0 => bar,
            step if step % 4 == 0 => beat,
            _ if layout.step >= 4.0 => line,
            _ => continue,
        };
        painter.vline(x_of(step as f32), layout.grid.y_range(), stroke);
    }
    let (fill, lit) = (palette(ui).accent, palette(ui).led_on);
    for note in notes.notes() {
        if !(LOWEST..=HIGHEST).contains(&note.key) {
            continue;
        }
        let end = note.step + note.length.max(1);
        let left = x_of(f32::from(note.step));
        let right = x_of(f32::from(end)).max(left + MIN_WIDTH);
        let y = y_of(f32::from(HIGHEST - note.key));
        let rect = Rect::from_x_y_ranges(left..=right, y..=y + layout.row).shrink(0.5);
        let sounding = playing.is_some_and(|step| (note.step..end).contains(&step));
        painter.rect_filled(rect, 1.0, if sounding { lit } else { fill });
    }
    let strip = ui.painter().with_clip_rect(layout.strip);
    strip.rect_filled(layout.strip, 0.0, visuals.faint_bg_color);
    if let Some(step) = playing {
        let stroke = Stroke::new(2.0, palette(ui).accent);
        strip.vline(x_of(f32::from(step)), layout.strip.y_range(), stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_modules::PatternNote;
    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchPhase};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::ops::RangeInclusive;

    /// A pattern of 1, 2, 4 or 8 bars without notes.
    struct Notes {
        steps: u16,
    }

    impl PatternNotes for Notes {
        fn notes(&self) -> Vec<PatternNote> {
            Vec::new()
        }

        fn steps(&self) -> u16 {
            self.steps
        }

        fn keys(&self) -> RangeInclusive<u8> {
            LOWEST..=HIGHEST
        }

        fn bars(&self) -> Option<&'static [u8]> {
            Some(&[1, 2, 4, 8])
        }

        fn set_steps(&mut self, steps: u16) {
            self.steps = steps;
        }

        fn add(&mut self, _note: PatternNote) {}
        fn move_note(&mut self, _from: (u16, u8), _to: (u16, u8)) {}
        fn resize(&mut self, _at: (u16, u8), _length: u16) {}
        fn set_velocity(&mut self, _at: (u16, u8), _velocity: u8) {}
        fn delete(&mut self, _at: (u16, u8)) {}
    }

    struct Bench {
        roll: NoteRoll,
        strings: Strings,
        notes: Notes,
    }

    fn harness(steps: u16, size: Vec2) -> Harness<'static, Bench> {
        let bench = Bench {
            roll: NoteRoll::default(),
            strings: Strings::english(),
            notes: Notes { steps },
        };
        let mut harness = Harness::builder()
            .with_size(size + vec2(40.0, 40.0))
            .build_ui_state(
                move |ui, bench: &mut Bench| {
                    let Bench {
                        roll,
                        strings,
                        notes,
                    } = bench;
                    view(ui, strings, roll, notes, None, size);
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

    fn grid(harness: &Harness<'_, Bench>) -> Rect {
        harness
            .get_by_role_and_label(Role::Grid, "Note roll")
            .rect()
    }

    #[test]
    fn length_button_shows_the_shown_patterns_length() {
        let mut harness = harness(32, vec2(300.0, 300.0));
        harness.get_by_label("2 bars");
        // Another pattern shown, of 1 bar.
        harness.state_mut().notes.steps = 16;
        harness.run();
        let button = harness.get_by_label("1 bar").rect().center();
        click(&mut harness, button);
        assert_eq!(harness.state().notes.steps, 32, "on from the shown length");
        harness.get_by_label("2 bars");
        let button = harness.get_by_label("2 bars").rect().center();
        for expected in [64, 128, 16] {
            click(&mut harness, button);
            assert_eq!(harness.state().notes.steps, expected);
        }
    }

    #[test]
    fn note_roll_scroll_covers_exactly_12_to_108() {
        for height in [150.0, 400.0, 1400.0] {
            for row in [2.0, 6.0, 10.0] {
                let mut harness = harness(64, vec2(300.0, height));
                harness.state_mut().roll.row = row;
                for (offset, edge) in [(0.0, HIGHEST), (f32::MAX, LOWEST)] {
                    harness.state_mut().roll.rows.offset = offset;
                    harness.run();
                    let grid = grid(&harness);
                    let rows = harness.state().roll.rows;
                    let points = grid.height() / rows.view;
                    let key_at = |y: f32| {
                        let row = rows.offset + (y - grid.top()) / points;
                        i32::from(HIGHEST) - row.floor() as i32
                    };
                    let (top, bottom) = (key_at(grid.top() + 0.1), key_at(grid.bottom() - 0.1));
                    let case = format!("{height} high, rows of {row}, scrolled to {edge}");
                    assert_eq!(rows.content, ROWS, "{case}");
                    assert!(bottom >= i32::from(LOWEST), "{case}: {bottom} shown");
                    assert!(top <= i32::from(HIGHEST), "{case}: {top} shown");
                    let shown = if edge == HIGHEST { top } else { bottom };
                    assert_eq!(shown, i32::from(edge), "{case}");
                }
            }
        }
    }

    #[test]
    fn alt_wheel_zooms_each_axis_within_its_range() {
        let mut harness = harness(64, vec2(300.0, 300.0));
        harness.hover_at(grid(&harness).center());
        let mut turn = |modifiers: Modifiers, y: f32| {
            for _ in 0..20 {
                harness.event(Event::ModifiersChanged(modifiers));
                harness.event(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, y),
                    phase: TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers,
                });
                harness.run();
            }
            harness.event(Event::ModifiersChanged(Modifiers::NONE));
            harness.run();
            let roll = &harness.state().roll;
            (roll.share, roll.row)
        };
        assert_eq!(turn(Modifiers::ALT, 80.0), (SHARES.0, 6.0));
        let rows_in = Modifiers::ALT | Modifiers::SHIFT;
        assert_eq!(turn(rows_in, 80.0), (SHARES.0, ROW_HEIGHTS.1));
        assert_eq!(turn(Modifiers::ALT, -80.0), (SHARES.1, ROW_HEIGHTS.1));
        assert_eq!(turn(rows_in, -80.0), (SHARES.1, ROW_HEIGHTS.0));
    }
}
