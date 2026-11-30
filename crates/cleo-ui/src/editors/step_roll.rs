//! The step roll of a pattern module's panel: the pattern's first 16 steps against its keys, a
//! row a key, scrolled by the editors' own scroll bar.

use super::scroll_bar::{self, Scroll};
use super::{MIN_WIDTH, black, playing_step};
use crate::dialogs::note_name;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::{Pattern, PatternNote, PatternNotes};
use egui::{
    Color32, EventFilter, Id, Key, Pos2, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2,
    vec2,
};
use std::ops::RangeInclusive;

pub const STEPS: u16 = 16;
const STEP: f32 = 11.0;
const KEYS: f32 = 28.0;
const BAR: f32 = 10.0;
/// The rows shown unless the module's thumb resizes them.
pub const ROWS: f32 = 24.0;
/// A placed note's velocity.
const VELOCITY: u8 = 96;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Edit,
    Link,
}

/// A press's gesture, until the release.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    /// The note placed last, by its first step and key.
    Add {
        at: (u16, u8),
    },
    /// The pressed note, at its key now.
    Pitch {
        at: (u16, u8),
        velocity: u8,
    },
    Erase,
}

impl Gesture {
    /// The key and velocity the gesture's note sounds at.
    fn sounding(self) -> Option<(u8, u8)> {
        match self {
            Self::Add { at } => Some((at.1, VELOCITY)),
            Self::Pitch { at, velocity } => Some((at.1, velocity)),
            Self::Erase => None,
        }
    }
}

/// What the panel keeps of its step roll between frames.
pub struct StepRoll {
    scroll: Scroll,
    rows: RangeInclusive<f32>,
    pub mode: Mode,
    gesture: Option<Gesture>,
    /// The pattern a gesture edits, by its index, as it is now: taken at the press.
    held: Option<(u8, Pattern)>,
    sounding: Option<u8>,
    /// The cell the arrows move and Enter fills.
    cursor: Option<(u16, u8)>,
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
            gesture: None,
            held: None,
            sounding: None,
            cursor: None,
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

/// The step roll over `uid`'s current pattern, each change written through the model, the
/// gesture's note sounding while stopped; whether a Shift+click asks for the pattern in the
/// piano roll.
pub fn show(
    ui: &mut Ui,
    strings: &Strings,
    roll: &mut StepRoll,
    model: &mut Model,
    uid: NodeId,
    height: f32,
) -> bool {
    let transport = model.remote().transport();
    let (position, playing) = (transport.position(), transport.playing());
    let track = model.song().track(uid);
    let current = || (track.module.pattern(track.pattern)).map(|pattern| (track.pattern, pattern));
    let Some((index, mut pattern)) = roll.held.take().or_else(current) else {
        return false;
    };
    let step = (playing_step(track, index, position))
        .filter(|_| playing)
        .and_then(|step| u16::try_from(step).ok());
    let before = pattern.clone();
    let piano_roll = view(ui, strings, roll, pattern.notes_mut(), step, height);
    if pattern != before {
        model.set_pattern(uid, index, pattern.clone());
    }
    sound(model, roll, uid, playing);
    if roll.gesture.is_some() {
        roll.held = Some((index, pattern));
    }
    piano_roll
}

/// Sounds the gesture's note while stopped, ending the one sounding before when it differs.
fn sound(model: &mut Model, roll: &mut StepRoll, uid: NodeId, playing: bool) {
    let wanted = (roll.gesture)
        .and_then(Gesture::sounding)
        .filter(|_| !playing);
    if wanted.map(|(key, _)| key) == roll.sounding {
        return;
    }
    if let Some(key) = roll.sounding.take() {
        model.release_note(uid, key);
    }
    if let Some((key, velocity)) = wanted {
        model.play_note(uid, key, velocity);
        roll.sounding = Some(key);
    }
}

/// The step roll `height` points high over `notes`, edited by the pointer and, when focused,
/// the keyboard, the notes under the `playing` step lit; whether a Shift+click asks for the
/// pattern in the piano roll.
pub fn view(
    ui: &mut Ui,
    strings: &Strings,
    roll: &mut StepRoll,
    notes: &mut dyn PatternNotes,
    playing: Option<u16>,
    height: f32,
) -> bool {
    let range = notes.keys();
    let count = f32::from(*range.end()) - f32::from(*range.start()) + 1.0;
    let id = ui.scope_id().with("step roll");
    let focused = ui.memory(|memory| memory.has_focus(id));
    roll.scroll.content = count;
    if focused {
        keyboard(ui, id, roll, notes);
    }
    roll.scroll = whole_rows(roll.scroll);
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
    let shown = (top, rows as u8);
    let response = ui.interact(layout.steps, id, Sense::click_and_drag());
    let piano_roll = edit(ui, &response, roll, notes, |pos| cell(layout, shown, pos));
    draw(ui, layout, shown, notes, playing);
    if let (true, Some(at)) = (response.has_focus(), roll.cursor) {
        draw_cursor(ui, layout, shown, at);
    }
    let text = notes_text(notes, strings);
    response.widget_info(|| WidgetInfo {
        current_text_value: text.clone(),
        ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::STEP_ROLL))
    });
    piano_roll
}

/// The pointer's press, drag and release on the steps; whether a Shift+click asks for the
/// piano roll.
fn edit(
    ui: &Ui,
    response: &Response,
    roll: &mut StepRoll,
    notes: &mut dyn PatternNotes,
    cell_at: impl Fn(Pos2) -> (u16, u8),
) -> bool {
    let (primary, secondary, shift, down, pointer) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.primary_pressed(),
            pointer.secondary_pressed(),
            input.modifiers.shift,
            pointer.any_down(),
            pointer.latest_pos(),
        )
    });
    let pressed = ((primary) || (secondary)) && (response.is_pointer_button_down_on());
    if let (true, Some(pos)) = (pressed, response.interact_pointer_pos()) {
        if (primary) && (shift) {
            return true;
        }
        let at = cell_at(pos);
        response.request_focus();
        roll.cursor = Some(at);
        roll.gesture = if secondary {
            Some(Gesture::Erase)
        } else if roll.mode == Mode::Edit {
            Some(press(notes, at))
        } else {
            None
        };
    }
    if let (Some(gesture), Some(pos)) = (roll.gesture.as_mut(), pointer) {
        drag(gesture, notes, cell_at(pos));
    }
    if !down {
        roll.gesture = None;
    }
    false
}

/// A press on a note takes its pitch; on an empty cell it places a note.
fn press(notes: &mut dyn PatternNotes, at: (u16, u8)) -> Gesture {
    if let Some(note) = note_at(notes, at) {
        Gesture::Pitch {
            at: (note.step, note.key),
            velocity: note.velocity,
        }
    } else {
        notes.add(placed(at));
        Gesture::Add { at }
    }
}

/// The gesture with the pointer over the cell `(step, key)`.
fn drag(gesture: &mut Gesture, notes: &mut dyn PatternNotes, (step, key): (u16, u8)) {
    match gesture {
        Gesture::Add { at } if key != at.1 => {
            if note_at(notes, (step, key)).is_none() {
                notes.add(placed((step, key)));
                *at = (step, key);
            }
        }
        Gesture::Add { at } if notes.lengths() => {
            notes.resize(*at, step.saturating_sub(at.0) + 1);
        }
        Gesture::Pitch { at, .. }
            if (key != at.1)
                && (!(notes.notes().iter()).any(|note| (note.step, note.key) == (at.0, key))) =>
        {
            notes.move_note(*at, (at.0, key));
            at.1 = key;
        }
        Gesture::Erase => {
            if let Some(note) = note_at(notes, (step, key)) {
                notes.delete((note.step, note.key));
            }
        }
        Gesture::Add { .. } | Gesture::Pitch { .. } => {}
    }
}

/// The arrows move the cursor, scrolling its row into view; Enter on an empty cell places a
/// note.
fn keyboard(ui: &Ui, id: Id, roll: &mut StepRoll, notes: &mut dyn PatternNotes) {
    let arrows = EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..EventFilter::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
    let range = notes.keys();
    let scroll = &mut roll.scroll;
    let rows = scroll.view.min(scroll.content);
    let bottom = f32::from(*range.end()) - (scroll.offset + rows - 1.0);
    let bottom = bottom.clamp(f32::from(*range.start()), f32::from(*range.end())) as u8;
    let (mut step, mut key) = roll.cursor.unwrap_or((0, bottom));
    let pressed = |key| ui.input(|input| input.key_pressed(key));
    if pressed(Key::ArrowLeft) {
        step = step.saturating_sub(1);
    }
    if pressed(Key::ArrowRight) {
        step = (step + 1).min(STEPS - 1);
    }
    if pressed(Key::ArrowUp) {
        key = key.saturating_add(1).min(*range.end());
    }
    if pressed(Key::ArrowDown) {
        key = key.saturating_sub(1).max(*range.start());
    }
    if (pressed(Key::Enter)) && (note_at(notes, (step, key)).is_none()) {
        notes.add(placed((step, key)));
    }
    if roll.cursor.is_some_and(|(_, old)| old != key) {
        let row = f32::from(*range.end() - key);
        scroll.offset = scroll.offset.min(row).max(row - rows + 1.0);
    }
    roll.cursor = Some((step, key));
}

fn placed((step, key): (u16, u8)) -> PatternNote {
    PatternNote {
        step,
        key,
        length: 1,
        velocity: VELOCITY,
        flags: 0,
    }
}

/// The note covering the cell, the last drawn where several do.
fn note_at(notes: &dyn PatternNotes, (step, key): (u16, u8)) -> Option<PatternNote> {
    (notes.notes().into_iter().rev()).find(|note| {
        (note.key == key) && ((note.step..note.step + note.length.max(1)).contains(&step))
    })
}

/// The shown cell under a point, the point held to the shown steps and rows.
fn cell(layout: Layout, (top, rows): (u8, u8), pos: Pos2) -> (u16, u8) {
    let step = ((pos.x - layout.steps.left()) / STEP).clamp(0.0, f32::from(STEPS - 1));
    let row = ((pos.y - layout.steps.top()) / layout.row).clamp(0.0, f32::from(rows) - 1.0);
    (step as u16, top - row as u8)
}

fn draw_cursor(ui: &Ui, layout: Layout, (top, rows): (u8, u8), (step, key): (u16, u8)) {
    if (key > top) || (top - key >= rows) {
        return;
    }
    let left = layout.steps.left() + f32::from(step) * STEP;
    let y = layout.steps.top() + f32::from(top - key) * layout.row;
    let rect = Rect::from_x_y_ranges(left..=left + STEP, y..=y + layout.row);
    let stroke = ui.visuals().selection.stroke;
    (ui.painter()).rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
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
    use cleo_engine::{Command, Engine};
    use egui::{Event, Modifiers, PointerButton};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// A module's 37 keys, from 24, its notes in a `Vec`.
    #[derive(Default)]
    struct Notes {
        notes: Vec<PatternNote>,
        lengths: bool,
    }

    impl Notes {
        fn find(&mut self, at: (u16, u8)) -> Option<&mut PatternNote> {
            (self.notes.iter_mut()).find(|note| (note.step, note.key) == at)
        }
    }

    impl PatternNotes for Notes {
        fn notes(&self) -> Vec<PatternNote> {
            let mut notes = self.notes.clone();
            notes.sort_by_key(|note| (note.step, note.key));
            notes
        }

        fn steps(&self) -> u16 {
            STEPS
        }

        fn keys(&self) -> RangeInclusive<u8> {
            24..=60
        }

        fn lengths(&self) -> bool {
            self.lengths
        }

        fn add(&mut self, note: PatternNote) {
            self.delete((note.step, note.key));
            self.notes.push(note);
        }

        fn move_note(&mut self, from: (u16, u8), (step, key): (u16, u8)) {
            if let Some(note) = self.find(from) {
                (note.step, note.key) = (step, key);
            }
        }

        fn resize(&mut self, at: (u16, u8), length: u16) {
            if let Some(note) = self.find(at) {
                note.length = length;
            }
        }

        fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
            if let Some(note) = self.find(at) {
                note.velocity = velocity;
            }
        }

        fn delete(&mut self, at: (u16, u8)) {
            self.notes.retain(|note| (note.step, note.key) != at);
        }
    }

    struct Bench {
        roll: StepRoll,
        strings: Strings,
        notes: Notes,
        piano_roll: bool,
    }

    fn harness(rows: RangeInclusive<f32>) -> Harness<'static, Bench> {
        bench_harness(rows, Notes::default())
    }

    fn bench_harness(rows: RangeInclusive<f32>, notes: Notes) -> Harness<'static, Bench> {
        let bench = Bench {
            roll: StepRoll::new(rows),
            strings: Strings::english(),
            notes,
            piano_roll: false,
        };
        let mut harness = Harness::builder().with_step_dt(1.0 / 60.0).build_ui_state(
            |ui, bench: &mut Bench| {
                let Bench {
                    roll,
                    strings,
                    notes,
                    piano_roll,
                } = bench;
                *piano_roll |= view(ui, strings, roll, notes, None, 300.0);
            },
            bench,
        );
        harness.run();
        harness
    }

    fn button<S>(harness: &mut Harness<'_, S>, pos: Pos2, button: PointerButton, pressed: bool) {
        harness.event(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    /// A press at the first point, the pointer at each next one a frame, the release at the
    /// last.
    fn drag<S>(harness: &mut Harness<'_, S>, points: &[Pos2], pressed: PointerButton) {
        harness.hover_at(points[0]);
        button(harness, points[0], pressed, true);
        harness.run();
        for &pos in &points[1..] {
            harness.hover_at(pos);
            harness.run();
        }
        let last = points[points.len() - 1];
        button(harness, last, pressed, false);
        harness.run();
    }

    /// The middle of the shown cell `(step, key)`; `top` is the highest key shown.
    fn cell_point(grid: Rect, top: u8, (step, key): (u16, u8)) -> Pos2 {
        let row = grid.height() / ROWS;
        pos2(
            grid.left() + (f32::from(step) + 0.5) * STEP,
            grid.top() + (f32::from(top - key) + 0.5) * row,
        )
    }

    /// A cell of the bench's roll, scrolled to its lowest keys: 24 to 47 shown.
    fn at(harness: &Harness<'_, Bench>, cell: (u16, u8)) -> Pos2 {
        cell_point(grid(harness), 47, cell)
    }

    fn note(step: u16, key: u8, length: u16) -> PatternNote {
        PatternNote {
            step,
            key,
            length,
            velocity: VELOCITY,
            flags: 0,
        }
    }

    fn click<S>(harness: &mut Harness<'_, S>, pos: Pos2) {
        drag(harness, &[pos], PointerButton::Primary);
    }

    /// The shown row under a point of the steps, from the top.
    fn row_at(layout: Layout, pos: Pos2) -> f32 {
        assert!(layout.steps.contains(pos), "{pos:?} off the steps");
        ((pos.y - layout.steps.top()) / layout.row).floor()
    }

    fn grid<S>(harness: &Harness<'_, S>) -> Rect {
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

    #[test]
    fn drag_add_to_another_pitch_starts_a_new_note() {
        let notes = Notes {
            lengths: true,
            ..Notes::default()
        };
        let mut harness = bench_harness(ROWS..=ROWS, notes);
        // Three rows and steps in one frame, then on along the new row.
        let points = [(2, 30), (5, 33), (7, 33)].map(|cell| at(&harness, cell));
        drag(&mut harness, &points, PointerButton::Primary);
        assert_eq!(
            harness.state().notes.notes(),
            [note(2, 30, 1), note(5, 33, 3)]
        );
    }

    #[test]
    fn new_note_length_follows_the_drag_both_ways() {
        for (lengths, expected) in [(true, [5, 2, 1]), (false, [1, 1, 1])] {
            let notes = Notes {
                lengths,
                ..Notes::default()
            };
            let mut harness = bench_harness(ROWS..=ROWS, notes);
            let pressed = at(&harness, (2, 30));
            harness.hover_at(pressed);
            button(&mut harness, pressed, PointerButton::Primary, true);
            harness.run();
            for (step, length) in [6, 3, 0].into_iter().zip(expected) {
                harness.hover_at(at(&harness, (step, 30)));
                harness.run();
                assert_eq!(
                    harness.state().notes.notes(),
                    [note(2, 30, length)],
                    "lengths {lengths}, at step {step}"
                );
            }
            button(&mut harness, pressed, PointerButton::Primary, false);
            harness.run();
        }
    }

    #[test]
    fn arrows_move_the_cell_and_enter_places_a_note() {
        let mut harness = harness(ROWS..=ROWS);
        let pressed = at(&harness, (2, 30));
        click(&mut harness, pressed);
        for key in [
            Key::ArrowRight,
            Key::ArrowUp,
            Key::Enter,
            Key::ArrowDown,
            Key::Enter,
        ] {
            harness.key_press(key);
            harness.run();
        }
        assert_eq!(
            harness.state().notes.notes(),
            [note(2, 30, 1), note(3, 30, 1), note(3, 31, 1)]
        );
    }

    #[test]
    fn shift_click_asks_for_the_piano_roll() {
        let mut harness = harness(ROWS..=ROWS);
        let pos = at(&harness, (2, 30));
        harness.hover_at(pos);
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::SHIFT,
            };
            harness.event_modifiers(event, Modifiers::SHIFT);
            harness.run();
        }
        assert!(harness.state().piano_roll);
        assert!(harness.state().notes.notes.is_empty(), "nothing placed");
    }

    struct ShowBench {
        roll: StepRoll,
        strings: Strings,
        model: Model,
    }

    /// Probe's track showing its current pattern 0, which holds `steps`, unmodified, scrolled to
    /// keys 0 to 23; the engine kept, not driven.
    fn show_harness(steps: [Option<u8>; 16]) -> (Engine, Harness<'static, ShowBench>, NodeId) {
        let (model, engine) = crate::app::tests::model(|song| {
            song.tracks[0].module.set_pattern(0, Pattern::Probe(steps));
        });
        let uid = model.song().tracks[0].uid;
        let bench = ShowBench {
            roll: StepRoll::new(ROWS..=ROWS),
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
                show(ui, strings, roll, model, uid, 300.0);
            },
            bench,
        );
        harness.run();
        (engine, harness, uid)
    }

    fn probe_at(harness: &Harness<'_, ShowBench>, cell: (u16, u8)) -> Pos2 {
        cell_point(grid(harness), 23, cell)
    }

    fn probe_steps(harness: &Harness<'_, ShowBench>, index: u8) -> [Option<u8>; 16] {
        match harness.state().model.song().tracks[0].module.pattern(index) {
            Some(Pattern::Probe(steps)) => steps,
            None => panic!("Probe has patterns"),
        }
    }

    #[test]
    fn every_step_editor_edit_marks_the_song_modified() {
        let mut steps = [None; 16];
        steps[2] = Some(5);
        let gestures = [
            ("add", vec![(8, 5)], PointerButton::Primary),
            ("pitch drag", vec![(2, 5), (2, 7)], PointerButton::Primary),
            ("right delete", vec![(2, 5)], PointerButton::Secondary),
            ("right drag", vec![(0, 9), (2, 5)], PointerButton::Secondary),
        ];
        for (gesture, cells, pressed) in gestures {
            let (_engine, mut harness, _) = show_harness(steps);
            assert!(!harness.state().model.modified());
            let points: Vec<_> = (cells.iter())
                .map(|&cell| probe_at(&harness, cell))
                .collect();
            drag(&mut harness, &points, pressed);
            assert_ne!(probe_steps(&harness, 0), steps, "{gesture} edits");
            assert!(harness.state().model.modified(), "{gesture} marks");
        }
    }

    #[test]
    fn placed_note_sounds_while_held_when_stopped() {
        let (mut engine, mut harness, _) = show_harness([None; 16]);
        // A UI frame, then a block of the engine: whether the Probe track sounds at its end.
        let mut sounds = |harness: &mut Harness<'_, ShowBench>| {
            harness.run();
            let mut outputs = [[0.0; 256]; 2];
            let mut outputs: Vec<&mut [f32]> = outputs.iter_mut().map(|o| &mut o[..]).collect();
            engine.process(&[], &mut outputs, 256, std::time::Instant::now());
            outputs[0][255] != 0.0
        };
        let pressed = probe_at(&harness, (3, 5));
        harness.hover_at(pressed);
        button(&mut harness, pressed, PointerButton::Primary, true);
        assert!(sounds(&mut harness), "on at the press");
        assert_eq!(harness.state().roll.sounding, Some(5));
        harness.hover_at(probe_at(&harness, (3, 8)));
        assert!(sounds(&mut harness), "the new pitch sounds");
        assert_eq!(harness.state().roll.sounding, Some(8), "a new note");
        button(&mut harness, pressed, PointerButton::Primary, false);
        assert!(!sounds(&mut harness), "off at the release");

        harness.state_mut().model.remote().send(Command::Play);
        sounds(&mut harness);
        let pressed = probe_at(&harness, (6, 5));
        harness.hover_at(pressed);
        button(&mut harness, pressed, PointerButton::Primary, true);
        harness.run();
        assert_eq!(probe_steps(&harness, 0)[6], Some(5), "placed while playing");
        assert_eq!(harness.state().roll.sounding, None, "silent while playing");
        button(&mut harness, pressed, PointerButton::Primary, false);
        harness.run();
    }

    #[test]
    fn drag_edits_the_pattern_it_started_in() {
        let mut steps = [None; 16];
        steps[2] = Some(5);
        let (_engine, mut harness, uid) = show_harness(steps);
        let other = probe_steps(&harness, 1);
        let pressed = probe_at(&harness, (2, 5));
        harness.hover_at(pressed);
        button(&mut harness, pressed, PointerButton::Primary, true);
        harness.run();
        harness.state_mut().model.select_pattern(uid, 1);
        let to = probe_at(&harness, (2, 7));
        harness.hover_at(to);
        harness.run();
        button(&mut harness, to, PointerButton::Primary, false);
        harness.run();
        assert_eq!(probe_steps(&harness, 0)[2], Some(7));
        assert_eq!(probe_steps(&harness, 1), other);
    }
}
