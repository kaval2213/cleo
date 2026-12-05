//! The note roll of a pattern module's panel: the pattern's bars against the keys C0 to C8, a
//! row a key, both axes zoomed and scrolled by the editors' own scroll bars.

use super::gestures::{Editing, Placed, Press, drag, drag_value, grab_value, press, pressed};
use super::scroll_bar::{self, Scroll};
use super::{
    MIN_WIDTH, ROW_STEP, Zoom, ZoomWheel, black, draw_lane_name, notes_text, row_height, visible,
    zoomed_offset,
};
use crate::dialogs::note_name;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::{PatternNote, PatternNotes};
use egui::{
    Color32, FontId, Pos2, Rangef, Rect, Response, Role, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2,
    vec2,
};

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
/// A placed note: its velocity and every value at the middle.
const PLACED: Placed = Placed {
    velocity: 64,
    values: Some(64),
};
/// A value bar's drag: units a point.
const VALUE_SPEED: f32 = 1.0;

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
    /// Whether the value lane shows, and its lane, the last one chosen.
    open: bool,
    lane: usize,
    editing: Editing,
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
            open: false,
            lane: 0,
            editing: Editing::default(),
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

/// The note roll over `uid`'s current pattern, each change written through the model, the
/// gesture's note sounding while stopped; whether a Shift+click asks for the pattern in the
/// piano roll.
pub fn show(
    ui: &mut Ui,
    strings: &Strings,
    roll: &mut NoteRoll,
    model: &mut Model,
    uid: NodeId,
    size: Vec2,
) -> bool {
    let Some(mut shown) = roll.editing.begin(model, uid) else {
        return false;
    };
    let piano_roll = view(
        ui,
        strings,
        roll,
        (shown.pattern.notes_mut()).expect("a roll edits a pattern of notes"),
        shown.step,
        size,
    );
    roll.editing.end(model, uid, shown);
    piano_roll
}

/// The note roll of `size` over `notes`, its length and lane buttons above and its value lane
/// under it, edited by the pointer, the notes under the `playing` step lit; whether a
/// Shift+click asks for the pattern in the piano roll.
pub fn view(
    ui: &mut Ui,
    strings: &Strings,
    roll: &mut NoteRoll,
    notes: &mut dyn PatternNotes,
    playing: Option<u16>,
    size: Vec2,
) -> bool {
    let top = ui.cursor().top();
    let (lengths, lanes) = (notes.bars(), notes.lanes());
    if (lengths.is_some()) || (!lanes.is_empty()) {
        ui.horizontal(|ui| {
            if let Some(lengths) = lengths {
                length_button(ui, strings, notes, lengths);
            }
            if !lanes.is_empty() {
                ui.toggle_value(&mut roll.open, strings.get(keys::NOTE_VALUES));
            }
        });
    }
    let height = (size.y - (ui.cursor().top() - top)).max(0.0);
    let lane = ((roll.open) && (!lanes.is_empty())).then(|| roll.lane.min(lanes.len() - 1));
    let spacing = ui.spacing().item_spacing.y;
    let lane_height = if lane.is_some() {
        ((height - spacing) / 3.0).max(0.0)
    } else {
        0.0
    };
    let grid_height = if lane.is_some() {
        (height - spacing - lane_height).max(0.0)
    } else {
        height
    };
    let (rect, _) = ui.allocate_exact_size(vec2(size.x, grid_height), Sense::hover());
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
    let id = ui.scope_id().with("note roll");
    let response = ui.interact(layout.grid, id, Sense::click_and_drag());
    let offsets = (roll.columns.offset, roll.rows.offset);
    let piano_roll = edit(ui, &response, roll, notes, |pos| cell(layout, offsets, pos));
    if let Some(index) = lane {
        let (rect, _) = ui.allocate_exact_size(vec2(size.x, lane_height), Sense::hover());
        value_lane(ui, strings, roll, notes, index, layout, rect);
    }
    if !ui.input(|input| input.pointer.any_down()) {
        roll.editing.gesture = None;
    }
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
    piano_roll
}

/// The pointer's press, drag and release on the grid; whether a Shift+click asks for the piano
/// roll. A press off the pattern's steps or keys does nothing; a drag is held to them.
fn edit(
    ui: &Ui,
    response: &Response,
    roll: &mut NoteRoll,
    notes: &mut dyn PatternNotes,
    cell_at: impl Fn(Pos2) -> (f32, f32),
) -> bool {
    let steps = f32::from(notes.steps());
    let range = notes.keys();
    let keys = f32::from((*range.start()).max(LOWEST))..=f32::from((*range.end()).min(HIGHEST));
    match pressed(ui, response) {
        Some(Press::PianoRoll) => return true,
        Some(Press::At { pos, secondary }) => {
            let (step, key) = cell_at(pos);
            let inside = ((0.0..steps).contains(&step)) && (keys.contains(&key));
            roll.editing.gesture =
                inside.then(|| press(notes, (step as u16, key as u8), secondary, PLACED));
        }
        None => {}
    }
    let pointer = ui.input(|input| input.pointer.latest_pos());
    if let (Some(gesture), Some(pos)) = (roll.editing.gesture.as_mut(), pointer) {
        let (step, key) = cell_at(response.rect.clamp(pos));
        let step = step.clamp(0.0, steps - 1.0) as u16;
        let key = key.clamp(*keys.start(), *keys.end()) as u8;
        drag(gesture, notes, (step, key), PLACED);
    }
    false
}

/// The whole step and key under a point of the grid, scrolled to `(columns, rows)`, unheld.
fn cell(layout: Layout, (columns, rows): (f32, f32), pos: Pos2) -> (f32, f32) {
    let step = columns + (pos.x - layout.grid.left()) / layout.step;
    let row = rows + (pos.y - layout.grid.top()) / layout.row;
    (step.floor(), f32::from(HIGHEST) - row.floor())
}

/// The value lane at `rect` showing the pattern's lane `index`, its label column cycling the
/// lanes; a drag on a bar's top sets the value, 1 a point.
fn value_lane(
    ui: &Ui,
    strings: &Strings,
    roll: &mut NoteRoll,
    notes: &mut dyn PatternNotes,
    index: usize,
    layout: Layout,
    rect: Rect,
) {
    let lanes = notes.lanes();
    let lane = &lanes[index];
    let label = Rect::from_x_y_ranges(rect.left()..=layout.grid.left(), rect.y_range());
    let cells = Rect::from_x_y_ranges(layout.grid.x_range(), rect.y_range());
    let name = strings.get(lane.label);
    let cycle = ui.interact(label, ui.scope_id().with("note lane name"), Sense::click());
    cycle.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    if cycle.clicked() {
        roll.lane = (index + 1) % lanes.len();
    }
    let response = ui.interact(
        cells,
        ui.scope_id().with("note lane"),
        Sense::click_and_drag(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Group, true, &name));
    if let Some(Press::At {
        pos,
        secondary: false,
    }) = pressed(ui, &response)
    {
        let bars = bars(notes, index, (layout, roll.columns.offset), cells);
        roll.editing.gesture = grab_value(notes, index, &bars, pos);
    }
    let latest = ui.input(|input| input.pointer.latest_pos());
    if let (Some(gesture), Some(pos)) = (roll.editing.gesture, latest) {
        drag_value(gesture, notes, (index, lane), pos.y, VALUE_SPEED);
    }
    let painter = ui.painter().with_clip_rect(cells);
    painter.rect_filled(cells, 0.0, ui.visuals().extreme_bg_color);
    for (_, bar) in bars(notes, index, (layout, roll.columns.offset), cells) {
        painter.rect_filled(bar, 0.0, palette(ui).accent);
    }
    draw_lane_name(ui, label, &strings.get(&format!("{}-short", lane.label)));
}

/// Each note's bar over `cells` in the lane `index`, a step wide, the notes begun before the
/// shown steps and reaching into them at its left edge.
fn bars(
    notes: &dyn PatternNotes,
    index: usize,
    (layout, offset): (Layout, f32),
    cells: Rect,
) -> Vec<(PatternNote, Rect)> {
    let range = &notes.lanes()[index].range;
    let x_of = |step: u16| cells.left() + (f32::from(step) - offset) * layout.step;
    (notes.notes().into_iter())
        .filter(|note| {
            (x_of(note.step + note.length.max(1)) > cells.left())
                && (x_of(note.step) < cells.right())
        })
        .map(|note| {
            let left = x_of(note.step).max(cells.left());
            let share =
                f32::from(notes.value((note.step, note.key), index)) / f32::from(*range.end());
            let top = cells.bottom() - share * cells.height();
            let width = layout.step.max(MIN_WIDTH);
            let gap = (width / 8.0).min(1.0);
            let bar = Rect::from_x_y_ranges(left + gap..=left + width - gap, top..=cells.bottom());
            (note, bar)
        })
        .collect()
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
    use cleo_engine::{Command, Engine};
    use cleo_modules::{Lane, Pattern};
    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, TouchPhase};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::ops::RangeInclusive;

    const LANES: &[Lane] = &[Lane::VOLUME, Lane::CUTOFF, Lane::BALANCE];

    /// A pattern of 1, 2, 4 or 8 bars, its notes with their Vol, Cut and Bal in a `Vec`.
    struct Notes {
        steps: u16,
        list: Vec<(PatternNote, [u8; 3])>,
        lanes: bool,
    }

    impl Notes {
        fn new(steps: u16) -> Self {
            Self {
                steps,
                list: Vec::new(),
                lanes: true,
            }
        }

        fn find(&mut self, at: (u16, u8)) -> Option<&mut (PatternNote, [u8; 3])> {
            (self.list.iter_mut()).find(|(note, _)| (note.step, note.key) == at)
        }
    }

    impl PatternNotes for Notes {
        fn notes(&self) -> Vec<PatternNote> {
            let mut notes: Vec<_> = self.list.iter().map(|(note, _)| *note).collect();
            notes.sort_by_key(|note| (note.step, note.key));
            notes
        }

        fn steps(&self) -> u16 {
            self.steps
        }

        fn keys(&self) -> RangeInclusive<u8> {
            LOWEST..=HIGHEST
        }

        fn lengths(&self) -> bool {
            true
        }

        fn lanes(&self) -> &'static [Lane] {
            if self.lanes { LANES } else { &[] }
        }

        fn value(&self, at: (u16, u8), lane: usize) -> u8 {
            (self.list.iter())
                .find(|(note, _)| (note.step, note.key) == at)
                .map_or(0, |(_, values)| values[lane])
        }

        fn set_value(&mut self, at: (u16, u8), lane: usize, value: u8) {
            if let Some((_, values)) = self.find(at) {
                values[lane] = value;
            }
        }

        fn bars(&self) -> Option<&'static [u8]> {
            Some(&[1, 2, 4, 8])
        }

        fn set_steps(&mut self, steps: u16) {
            self.steps = steps;
        }

        fn add(&mut self, note: PatternNote) {
            self.delete((note.step, note.key));
            self.list.push((note, [0; 3]));
        }

        fn move_note(&mut self, from: (u16, u8), (step, key): (u16, u8)) {
            if let Some((note, _)) = self.find(from) {
                (note.step, note.key) = (step, key);
            }
        }

        fn resize(&mut self, at: (u16, u8), length: u16) {
            if let Some((note, _)) = self.find(at) {
                note.length = length;
            }
        }

        fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
            if let Some((note, _)) = self.find(at) {
                note.velocity = velocity;
            }
        }

        fn delete(&mut self, at: (u16, u8)) {
            self.list.retain(|(note, _)| (note.step, note.key) != at);
        }
    }

    struct Bench {
        roll: NoteRoll,
        strings: Strings,
        notes: Notes,
    }

    fn harness(notes: Notes, size: Vec2) -> Harness<'static, Bench> {
        let bench = Bench {
            roll: NoteRoll::default(),
            strings: Strings::english(),
            notes,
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

    /// A press at the first point, the pointer at each next one a frame, the release at the
    /// last.
    fn drag<S>(harness: &mut Harness<'_, S>, points: &[Pos2], button: PointerButton) {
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

    fn click<S>(harness: &mut Harness<'_, S>, pos: Pos2) {
        drag(harness, &[pos], PointerButton::Primary);
    }

    fn grid<S>(harness: &Harness<'_, S>) -> Rect {
        harness
            .get_by_role_and_label(Role::Grid, "Note roll")
            .rect()
    }

    /// The middle of the cell `(step, key)` as `roll` shows it in `grid`.
    fn cell_point(grid: Rect, roll: &NoteRoll, (step, key): (u16, u8)) -> Pos2 {
        let (columns, rows) = (roll.columns, roll.rows);
        pos2(
            grid.left() + (f32::from(step) + 0.5 - columns.offset) * grid.width() / columns.view,
            grid.top() + (f32::from(HIGHEST - key) + 0.5 - rows.offset) * grid.height() / rows.view,
        )
    }

    fn note(step: u16, key: u8, length: u16) -> PatternNote {
        PatternNote {
            step,
            key,
            length,
            velocity: PLACED.velocity,
            flags: 0,
        }
    }

    #[test]
    fn length_button_shows_the_shown_patterns_length() {
        let mut harness = harness(Notes::new(32), vec2(300.0, 300.0));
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
        for open in [false, true] {
            for height in [150.0, 400.0, 1400.0] {
                for row in [2.0, 6.0, 10.0] {
                    let mut harness = harness(Notes::new(64), vec2(300.0, height));
                    harness.state_mut().roll.row = row;
                    harness.state_mut().roll.open = open;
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
                        let case = format!(
                            "lane open {open}, {height} high, rows of {row}, scrolled to {edge}"
                        );
                        assert_eq!(
                            harness
                                .query_by_role_and_label(Role::Group, "Volume")
                                .is_some(),
                            open,
                            "{case}"
                        );
                        assert_eq!(rows.content, ROWS, "{case}");
                        assert!(bottom >= i32::from(LOWEST), "{case}: {bottom} shown");
                        assert!(top <= i32::from(HIGHEST), "{case}: {top} shown");
                        let shown = if edge == HIGHEST { top } else { bottom };
                        assert_eq!(shown, i32::from(edge), "{case}");
                    }
                }
            }
        }
    }

    #[test]
    fn alt_wheel_zooms_each_axis_within_its_range() {
        let mut harness = harness(Notes::new(64), vec2(300.0, 300.0));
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

    #[test]
    fn click_right_of_the_last_bar_adds_nothing() {
        let mut harness = harness(Notes::new(16), vec2(300.0, 300.0));
        let grid = grid(&harness);
        click(&mut harness, pos2(grid.right(), grid.center().y));
        assert!(
            harness.state().notes.list.is_empty(),
            "right of the last bar"
        );
        let last = cell_point(grid, &harness.state().roll, (15, 60));
        click(&mut harness, last);
        let placed = [(note(15, 60, 1), [64; 3])];
        assert_eq!(harness.state().notes.list, placed, "its values at 64");
    }

    #[test]
    fn values_show_only_with_lanes_and_the_label_cycles_them() {
        let notes = Notes {
            lanes: false,
            ..Notes::new(16)
        };
        let mut harness = harness(notes, vec2(300.0, 300.0));
        assert!(harness.query_by_label("Values").is_none(), "no lanes");
        harness.state_mut().notes.lanes = true;
        harness.run();
        let values = harness.get_by_label("Values").rect().center();
        click(&mut harness, values);
        for name in ["Volume", "Cutoff", "Balance", "Volume"] {
            harness.get_by_role_and_label(Role::Group, name);
            let label = (harness.get_by_role_and_label(Role::Button, name))
                .rect()
                .center();
            click(&mut harness, label);
        }
    }

    #[test]
    fn a_lane_drag_on_a_note_begun_in_the_bar_before_sets_its_value() {
        let mut notes = Notes::new(32);
        notes.list.push((note(12, 60, 8), [64; 3]));
        let mut harness = harness(notes, vec2(300.0, 300.0));
        let roll = &mut harness.state_mut().roll;
        (roll.open, roll.share, roll.columns.offset) = (true, 0.5, 16.0);
        harness.run();
        assert_eq!(harness.state().roll.columns.offset, 16.0, "bar 2 shown");
        let lane = (harness.get_by_role_and_label(Role::Group, "Volume")).rect();
        let top = lane.bottom() - lane.height() * 64.0 / 127.0;
        let x = lane.left() + 2.0;
        drag(
            &mut harness,
            &[pos2(x, top + 1.0), pos2(x, top - 9.0)],
            PointerButton::Primary,
        );
        assert_eq!(harness.state().notes.list[0].1, [74, 64, 64]);
    }

    struct ShowBench {
        roll: NoteRoll,
        strings: Strings,
        model: Model,
    }

    /// Probe's track showing its current pattern 0, which holds `steps`, unmodified, about C4;
    /// the engine kept, not driven.
    fn show_harness(steps: [Option<u8>; 16]) -> (Engine, Harness<'static, ShowBench>) {
        let (model, engine) = crate::app::tests::model(|song| {
            song.tracks[0].module.set_pattern(0, Pattern::Probe(steps));
        });
        let uid = model.song().tracks[0].uid;
        let bench = ShowBench {
            roll: NoteRoll::default(),
            strings: Strings::english(),
            model,
        };
        let mut harness = Harness::builder().with_step_dt(1.0 / 60.0).build_ui_state(
            move |ui, bench: &mut ShowBench| {
                let ShowBench {
                    roll,
                    strings,
                    model,
                } = bench;
                show(ui, strings, roll, model, uid, vec2(300.0, 300.0));
            },
            bench,
        );
        harness.run();
        (engine, harness)
    }

    fn probe_at(harness: &Harness<'_, ShowBench>, cell: (u16, u8)) -> Pos2 {
        cell_point(grid(harness), &harness.state().roll, cell)
    }

    fn probe_steps(harness: &Harness<'_, ShowBench>) -> [Option<u8>; 16] {
        match harness.state().model.song().tracks[0].module.pattern(0) {
            Some(Pattern::Probe(steps)) => steps,
            _ => panic!("Probe has its patterns"),
        }
    }

    /// The step roll's test of the same name, through the note roll.
    #[test]
    fn every_step_editor_edit_marks_the_song_modified() {
        let mut steps = [None; 16];
        steps[2] = Some(60);
        let gestures = [
            ("add", vec![(8, 60)], PointerButton::Primary),
            ("pitch drag", vec![(2, 60), (2, 62)], PointerButton::Primary),
            ("right delete", vec![(2, 60)], PointerButton::Secondary),
            (
                "right drag",
                vec![(0, 64), (2, 60)],
                PointerButton::Secondary,
            ),
        ];
        for (gesture, cells, pressed) in gestures {
            let (_engine, mut harness) = show_harness(steps);
            assert!(!harness.state().model.modified());
            let points: Vec<_> = (cells.iter())
                .map(|&cell| probe_at(&harness, cell))
                .collect();
            drag(&mut harness, &points, pressed);
            assert_ne!(probe_steps(&harness), steps, "{gesture} edits");
            assert!(harness.state().model.modified(), "{gesture} marks");
        }
    }

    /// The step roll's test of the same name, through the note roll.
    #[test]
    fn placed_note_sounds_while_held_when_stopped() {
        let (mut engine, mut harness) = show_harness([None; 16]);
        // A UI frame, then a block of the engine: whether the Probe track sounds at its end.
        let mut sounds = |harness: &mut Harness<'_, ShowBench>| {
            harness.run();
            let mut outputs = [[0.0; 256]; 2];
            let mut outputs: Vec<&mut [f32]> = outputs.iter_mut().map(|o| &mut o[..]).collect();
            engine.process(&[], &mut outputs, 256, std::time::Instant::now());
            outputs[0][255] != 0.0
        };
        let button = |harness: &mut Harness<'_, ShowBench>, pos, pressed| {
            harness.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        };
        let pressed = probe_at(&harness, (3, 60));
        harness.hover_at(pressed);
        button(&mut harness, pressed, true);
        assert!(sounds(&mut harness), "on at the press");
        assert_eq!(harness.state().roll.editing.sounding, Some(60));
        harness.hover_at(probe_at(&harness, (3, 63)));
        assert!(sounds(&mut harness), "the new pitch sounds");
        assert_eq!(
            harness.state().roll.editing.sounding,
            Some(63),
            "a new note"
        );
        button(&mut harness, pressed, false);
        assert!(!sounds(&mut harness), "off at the release");

        harness.state_mut().model.remote().send(Command::Play);
        sounds(&mut harness);
        let pressed = probe_at(&harness, (6, 60));
        harness.hover_at(pressed);
        button(&mut harness, pressed, true);
        harness.run();
        assert_eq!(probe_steps(&harness)[6], Some(60), "placed while playing");
        assert_eq!(
            harness.state().roll.editing.sounding,
            None,
            "silent while playing"
        );
        button(&mut harness, pressed, false);
        harness.run();
    }
}
