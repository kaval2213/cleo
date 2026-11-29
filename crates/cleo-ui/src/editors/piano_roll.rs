//! The bottom panel's Piano roll tab: one MIDI sequence at a time, its notes against the keys.

use super::{MIN_WIDTH, Zoom, ZoomWheel, visible, zoom_buttons, zoomed_offset};
use crate::dialogs::{bar_name, note_name};
use crate::state::{PianoZoom, UiState};
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::{NodeId, SeqEvent, SeqKind, Sequence};
use cleo_model::Song;
use egui::{
    Align2, ComboBox, FontId, Rect, Response, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
    WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::ops::Range;

/// The key column's width, and with a percussion name a row.
const KEYS: f32 = 32.0;
const NAMED_KEYS: f32 = 120.0;
const RULER: f32 = 16.0;
/// A sequence's keys 0–127.
const ROWS: u8 = 128;
/// The least row height that shows a key's name.
const NAMES: f32 = 10.0;
/// A bar's width and a row's height, each zoomed in × 2 steps.
const BAR: (f32, f32) = (32.0, 1024.0);
const ROW: (f32, f32) = (4.0, 32.0);
/// The gap after a note, taken from the gap, never from the note.
const GAP: f32 = 1.0;
/// The least grid spacing drawn.
const GRID_LINES: f32 = 4.0;
/// MIDI channel 10, the percussion channel.
const PERCUSSION: u8 = 9;
/// The key shown centred when a sequence without notes is shown.
const MIDDLE_C: u8 = 60;

/// What the piano roll shows: a track's sequence by its first bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Sequence { uid: NodeId, first_bar: u16 },
}

impl Target {
    fn sequence(self, song: &Song) -> Option<&Sequence> {
        let Self::Sequence { uid, first_bar } = self;
        let track = song.tracks.iter().find(|track| track.uid == uid)?;
        (track.sequences.iter()).find(|sequence| sequence.first_bar() == first_bar)
    }

    fn name(self, song: &Song, strings: &Strings) -> String {
        let Self::Sequence { uid, first_bar } = self;
        let track = song.track(uid).name.clone();
        let bar = bar_name(first_bar);
        strings.format(
            keys::PIANO_SEQUENCE,
            &[("track", track.into()), ("bar", bar.into())],
        )
    }
}

/// The grid's step, which snaps edits and is a new note's length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Grid {
    Bar,
    Half,
    Quarter,
    Eighth,
    EighthTriplet,
    #[default]
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
    ThirtySecondTriplet,
    SixtyFourth,
}

impl Grid {
    const ALL: [Self; 10] = [
        Self::Bar,
        Self::Half,
        Self::Quarter,
        Self::Eighth,
        Self::EighthTriplet,
        Self::Sixteenth,
        Self::SixteenthTriplet,
        Self::ThirtySecond,
        Self::ThirtySecondTriplet,
        Self::SixtyFourth,
    ];

    /// Its step's share of a bar of four quarters.
    fn share(self) -> f32 {
        match self {
            Self::Bar => 1.0,
            Self::Half => 1.0 / 2.0,
            Self::Quarter => 1.0 / 4.0,
            Self::Eighth => 1.0 / 8.0,
            Self::EighthTriplet => 1.0 / 12.0,
            Self::Sixteenth => 1.0 / 16.0,
            Self::SixteenthTriplet => 1.0 / 24.0,
            Self::ThirtySecond => 1.0 / 32.0,
            Self::ThirtySecondTriplet => 1.0 / 48.0,
            Self::SixtyFourth => 1.0 / 64.0,
        }
    }

    fn name(self, strings: &Strings) -> String {
        match self {
            Self::Bar => strings.get(keys::PIANO_GRID_BAR),
            Self::Half => "1/2".to_owned(),
            Self::Quarter => "1/4".to_owned(),
            Self::Eighth => "1/8".to_owned(),
            Self::EighthTriplet => "1/8T".to_owned(),
            Self::Sixteenth => "1/16".to_owned(),
            Self::SixteenthTriplet => "1/16T".to_owned(),
            Self::ThirtySecond => "1/32".to_owned(),
            Self::ThirtySecondTriplet => "1/32T".to_owned(),
            Self::SixtyFourth => "1/64".to_owned(),
        }
    }
}

/// The view's own state: what it shows, the history, the grid, the scroll.
#[derive(Default)]
pub(crate) struct PianoRoll {
    shown: Option<Target>,
    /// Shown before, the latest last.
    back: Vec<Target>,
    /// Left by Previous, the nearest last.
    forward: Vec<Target>,
    pub(crate) grid: Grid,
    offset: Vec2,
    /// The bar to scroll to at the next draw, with the notes' keys centred.
    pending: Option<u16>,
    wheel: ZoomWheel,
}

impl PianoRoll {
    pub(crate) fn shown(&self) -> Option<Target> {
        self.shown
    }

    /// Shows `target` scrolled to `bar` (its first when `None`); the one shown before goes to
    /// the history.
    pub(crate) fn show(&mut self, target: Target, bar: Option<u16>) {
        let Target::Sequence { first_bar, .. } = target;
        self.pending = Some(bar.unwrap_or(first_bar));
        if self.shown == Some(target) {
            return;
        }
        self.back.extend(self.shown.replace(target));
        self.forward.clear();
    }

    pub(crate) fn previous(&mut self) {
        if let Some(target) = self.back.pop() {
            self.forward.extend(self.shown.replace(target));
            self.pending = Some(first_bar(target));
        }
    }

    pub(crate) fn next(&mut self) {
        if let Some(target) = self.forward.pop() {
            self.back.extend(self.shown.replace(target));
            self.pending = Some(first_bar(target));
        }
    }

    /// The history oldest first, the shown one at `self.back.len()`.
    fn history(&self) -> impl Iterator<Item = Target> + '_ {
        let forward = self.forward.iter().rev();
        (self.back.iter().chain(&self.shown).chain(forward)).copied()
    }

    /// Shows the history's entry `index`, the entries passed moving to the other list in order.
    fn pick(&mut self, index: usize) {
        while self.back.len() > index {
            self.previous();
        }
        while (self.back.len() < index) && (!self.forward.is_empty()) {
            self.next();
        }
    }

    /// Forgets what the song no longer holds.
    fn forget_gone(&mut self, song: &Song) {
        let held = |target: &Target| target.sequence(song).is_some();
        self.back.retain(held);
        self.forward.retain(held);
        if !self.shown.as_ref().is_some_and(held) {
            self.shown = self.back.pop();
        }
    }
}

fn first_bar(target: Target) -> u16 {
    let Target::Sequence { first_bar, .. } = target;
    first_bar
}

pub(crate) fn show(
    ui: &mut Ui,
    song: &Song,
    strings: &Strings,
    view: &mut PianoRoll,
    state: &mut UiState,
) {
    view.forget_gone(song);
    ui.horizontal(|ui| tool_bar(ui, song, strings, view));
    let full = ui.available_rect_before_wrap();
    let target = view.shown;
    let channel = target.and_then(|Target::Sequence { uid, .. }| song.track(uid).channel);
    let percussion = channel == Some(PERCUSSION);
    let zoom = &mut state.piano_sequence;
    let named = (percussion) && (zoom.row >= NAMES);
    let keys = if named { NAMED_KEYS } else { KEYS };
    let bottom = ui.spacing().interact_size.y;
    let notes = Rect::from_min_max(
        pos2(full.left() + keys, full.top() + RULER),
        pos2(full.right(), full.bottom() - bottom),
    );
    let sequence = target.and_then(|target| target.sequence(song));
    let scroll_to = scroll(ui, strings, view, zoom, notes, full, sequence);
    let zoom = *zoom;
    let mut area = ScrollArea::both()
        .id_salt("piano notes")
        .auto_shrink([false, false]);
    if let Some(offset) = scroll_to {
        area = area.scroll_offset(offset);
    }
    let bars = sequence.map_or(0, Sequence::bars);
    let output = ui.scope_builder(UiBuilder::new().max_rect(notes), |ui| {
        area.show_viewport(ui, |ui, viewport| {
            let content = vec2(f32::from(bars) * zoom.bar, f32::from(ROWS) * zoom.row);
            let (rect, response) = ui.allocate_exact_size(content, Sense::click_and_drag());
            describe(&response, strings);
            let painter = ui.painter();
            painter.rect_filled(painter.clip_rect(), 0.0, ui.visuals().extreme_bg_color);
            if let Some(sequence) = sequence {
                draw_rows(ui, rect, viewport, zoom.row);
                draw_grid(ui, rect, viewport, zoom.bar, view.grid);
                draw_notes(ui, rect, viewport, zoom, sequence);
            }
        })
    });
    view.offset = output.inner.state.clamped_offset();
    let column = Rect::from_x_y_ranges(full.left()..=notes.left(), notes.y_range());
    draw_keys(ui, column, view.offset.y, zoom.row, percussion);
    let ruled = Rect::from_x_y_ranges(notes.x_range(), full.top()..=notes.top());
    if let Some(sequence) = sequence {
        draw_ruler(
            ui,
            ruled,
            view.offset.x,
            zoom.bar,
            sequence.first_bar(),
            bars,
        );
    }
}

/// The view as one AccessKit grid node.
fn describe(response: &Response, strings: &Strings) {
    response.widget_info(|| WidgetInfo::labeled(Role::Grid, true, strings.get(keys::PIANO_ROLL)));
}

/// The grid, Previous, the history, Next, the track chooser.
fn tool_bar(ui: &mut Ui, song: &Song, strings: &Strings, view: &mut PianoRoll) {
    let grid = view.grid;
    let picked = ComboBox::from_id_salt("piano grid")
        .selected_text(grid.name(strings))
        .show_ui(ui, |ui| {
            (Grid::ALL.into_iter())
                .filter(|&each| {
                    ui.selectable_label(each == grid, each.name(strings))
                        .clicked()
                })
                .last()
        });
    label(ui, &picked.response, &strings.get(keys::PIANO_GRID));
    if let Some(Some(picked)) = picked.inner {
        view.grid = picked;
    }
    if (ui.add_enabled(!view.back.is_empty(), egui::Button::new("<")))
        .on_hover_text(strings.get(keys::PIANO_PREVIOUS))
        .clicked()
    {
        view.previous();
    }
    let at = view.back.len();
    let name = |target: Option<Target>| target.map(|target| target.name(song, strings));
    let history: Vec<String> = view
        .history()
        .map(|target| target.name(song, strings))
        .collect();
    let picked = ComboBox::from_id_salt("piano history")
        .selected_text(strings.get(keys::PIANO_HISTORY))
        .show_ui(ui, |ui| {
            (history.iter().enumerate())
                .filter(|&(index, name)| ui.selectable_label(index == at, name).clicked())
                .map(|(index, _)| index)
                .last()
        });
    label(ui, &picked.response, &strings.get(keys::PIANO_HISTORY));
    if let Some(Some(index)) = picked.inner {
        view.pick(index);
    }
    if (ui.add_enabled(!view.forward.is_empty(), egui::Button::new(">")))
        .on_hover_text(strings.get(keys::PIANO_NEXT))
        .clicked()
    {
        view.next();
    }
    let shown = view.shown;
    let picked = ComboBox::from_id_salt("piano track")
        .selected_text(name(shown).unwrap_or_default())
        .show_ui(ui, |ui| {
            let mut picked = None;
            for track in &song.tracks {
                ui.label(&track.name);
                for sequence in &track.sequences {
                    let target = Target::Sequence {
                        uid: track.uid,
                        first_bar: sequence.first_bar(),
                    };
                    let text = format!("    MIDI {}", bar_name(sequence.first_bar()));
                    if ui.selectable_label(shown == Some(target), text).clicked() {
                        picked = Some(target);
                    }
                }
            }
            picked
        });
    label(ui, &picked.response, &strings.get(keys::PIANO_TRACK));
    if let Some(Some(target)) = picked.inner {
        view.show(target, None);
    }
}

fn label(ui: &Ui, response: &Response, label: &str) {
    (ui.ctx()).accesskit_node_builder(response.id, |node| node.set_label(label));
}

/// The scroll a zoom or a newly shown sequence asks.
fn scroll(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut PianoRoll,
    zoom: &mut PianoZoom,
    notes: Rect,
    full: Rect,
    sequence: Option<&Sequence>,
) -> Option<Vec2> {
    let mut asked = view.wheel.take(ui, notes).map(|zoom| {
        let pointer = ui.ctx().pointer_hover_pos().unwrap_or(notes.center());
        (zoom, pointer - notes.min)
    });
    let buttons = Rect::from_min_max(pos2(notes.left(), notes.bottom()), full.max);
    if let (Some(zoomed), _) = zoom_buttons(ui, strings, buttons) {
        asked = Some((zoomed, notes.size() / 2.0));
    }
    let old = *zoom;
    let mut offset = match asked {
        Some((Zoom::Time(steps), anchor)) => {
            zoom.bar = doubled(zoom.bar, steps, BAR);
            let x = zoomed_offset(view.offset.x, anchor.x, old.bar, zoom.bar);
            Some(vec2(x, view.offset.y))
        }
        Some((Zoom::Rows(steps), anchor)) => {
            zoom.row = doubled(zoom.row, steps, ROW);
            let y = zoomed_offset(view.offset.y, anchor.y, old.row, zoom.row);
            Some(vec2(view.offset.x, y))
        }
        None => None,
    };
    if let (Some(bar), Some(sequence)) = (view.pending.take(), sequence) {
        let x = f32::from(bar.saturating_sub(sequence.first_bar())) * zoom.bar;
        let (low, high) = keys(sequence).unwrap_or((MIDDLE_C, MIDDLE_C));
        let middle = f32::from(ROWS - 1) - f32::midpoint(f32::from(low), f32::from(high));
        let y = ((middle + 0.5) * zoom.row - notes.height() / 2.0).max(0.0);
        offset = Some(vec2(x, y));
    }
    offset
}

/// `size` × 2 `steps` times (÷ 2 when negative), clamped.
fn doubled(size: f32, steps: i32, (least, most): (f32, f32)) -> f32 {
    (size * 2f32.powi(steps)).clamp(least, most)
}

/// The lowest and highest key of the sequence's notes.
fn keys(sequence: &Sequence) -> Option<(u8, u8)> {
    (sequence.events().iter())
        .filter_map(|event| match event.kind {
            SeqKind::Note { key, .. } => Some(key),
            SeqKind::Midi(_) => None,
        })
        .fold(None, |range, key| {
            let (low, high) = range.unwrap_or((key, key));
            Some((low.min(key), high.max(key)))
        })
}

/// The key a row shows, key 127 the top row; `None` below the last.
fn key_at(row: usize) -> Option<u8> {
    (usize::from(ROWS - 1))
        .checked_sub(row)
        .map(|key| key as u8)
}

/// A row's text: a percussion name from a row of `NAMES` points, else each C's name.
fn key_label(key: u8, row: f32, percussion: bool) -> Option<String> {
    let name = (percussion && (row >= NAMES)).then(|| cleo_theory::gm::percussion_name(key));
    match name.flatten() {
        Some(name) => Some(name.to_owned()),
        None => (key.is_multiple_of(12)).then(|| note_name(key)),
    }
}

/// The notes sounding in the ticks: from the ticks' start less the longest note, by binary
/// search; each its start, key and length.
fn visible_notes(
    events: &[SeqEvent],
    ticks: Range<u64>,
    longest: u64,
) -> impl Iterator<Item = (u64, u8, u64)> + '_ {
    let from = ticks.start.saturating_sub(longest);
    let first = events.partition_point(|event| u64::from(event.tick) < from);
    (events[first..].iter())
        .take_while(move |event| u64::from(event.tick) < ticks.end)
        .filter_map(move |event| match event.kind {
            SeqKind::Note { key, length, .. } => {
                let (tick, length) = (u64::from(event.tick), u64::from(length));
                (tick + length > ticks.start).then_some((tick, key, length))
            }
            SeqKind::Midi(_) => None,
        })
}

/// A note's drawn span from its start's and end's points: the gap from the gap, at least
/// `MIN_WIDTH`.
fn note_span(left: f32, right: f32) -> (f32, f32) {
    (left, left + (right - left - GAP).max(MIN_WIDTH))
}

fn draw_notes(ui: &Ui, rect: Rect, viewport: Rect, zoom: PianoZoom, sequence: &Sequence) {
    let per_bar = 4.0 * f32::from(sequence.resolution());
    let tick = |x: f32| (x.max(0.0) / zoom.bar * per_bar) as u64;
    let ticks = tick(viewport.left())..tick(viewport.right()) + 1;
    let rows = viewport.y_range();
    let longest = (sequence.events().iter())
        .filter_map(|event| match event.kind {
            SeqKind::Note { length, .. } => Some(u64::from(length)),
            SeqKind::Midi(_) => None,
        })
        .max()
        .unwrap_or(0);
    let painter = ui.painter();
    let (fill, stroke) = (palette(ui).accent, ui.visuals().text_color());
    for (start, key, length) in visible_notes(sequence.events(), ticks, longest) {
        let top = f32::from(ROWS - 1 - key) * zoom.row;
        if (top > rows.max) || (top + zoom.row < rows.min) {
            continue;
        }
        let x = |tick: u64| tick as f32 / per_bar * zoom.bar;
        let (left, right) = note_span(x(start), x(start + length));
        let note = Rect::from_x_y_ranges(left..=right, top..=top + zoom.row - GAP)
            .translate(rect.min.to_vec2());
        painter.rect_filled(note, 1.0, fill);
        painter.rect_stroke(
            note,
            1.0,
            Stroke::new(0.5, stroke),
            egui::StrokeKind::Inside,
        );
    }
}

/// Each black key's row shaded, a line under each C.
fn draw_rows(ui: &Ui, rect: Rect, viewport: Rect, row: f32) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    for index in visible(viewport.y_range(), row, usize::from(ROWS)) {
        let Some(key) = key_at(index) else {
            continue;
        };
        let top = rect.top() + index as f32 * row;
        let shown = Rect::from_x_y_ranges(rect.x_range(), top..=top + row);
        if black(key) {
            painter.rect_filled(shown, 0.0, visuals.faint_bg_color);
        }
        if key.is_multiple_of(12) {
            painter.hline(
                rect.x_range(),
                shown.bottom(),
                visuals.widgets.noninteractive.bg_stroke,
            );
        }
    }
}

/// A line each bar, and each grid step while they stand `GRID_LINES` points apart.
fn draw_grid(ui: &Ui, rect: Rect, viewport: Rect, bar: f32, grid: Grid) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    let step = bar * grid.share();
    let steps = if step >= GRID_LINES { step } else { bar };
    for index in visible(
        viewport.x_range(),
        steps,
        (rect.width() / steps) as usize + 1,
    ) {
        let x = index as f32 * steps;
        let stroke = if (x / bar).fract() == 0.0 {
            visuals.widgets.noninteractive.fg_stroke
        } else {
            visuals.widgets.noninteractive.bg_stroke
        };
        painter.vline(rect.left() + x, rect.y_range(), stroke);
    }
}

fn black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

/// The keys beside their rows, scrolled with them.
fn draw_keys(ui: &Ui, rect: Rect, offset: f32, row: f32, percussion: bool) {
    let painter = ui.painter().with_clip_rect(rect);
    let font = FontId::proportional((row - 1.0).min(11.0));
    let shown = (offset..=offset + rect.height()).into();
    for index in visible(shown, row, usize::from(ROWS)) {
        let Some(key) = key_at(index) else {
            continue;
        };
        let top = rect.top() + index as f32 * row - offset;
        let key_rect =
            Rect::from_x_y_ranges(rect.x_range(), top..=top + row).shrink2(vec2(0.0, 0.5));
        let (fill, ink) = if black(key) {
            (egui::Color32::from_gray(30), egui::Color32::from_gray(230))
        } else {
            (egui::Color32::from_gray(235), egui::Color32::from_gray(20))
        };
        painter.rect_filled(key_rect, 0.0, fill);
        if let Some(text) = key_label(key, row, percussion) {
            let at = pos2(key_rect.left() + 2.0, key_rect.center().y);
            painter.text(at, Align2::LEFT_CENTER, text, font.clone(), ink);
        }
    }
}

/// Each bar's name from the sequence's first bar.
fn draw_ruler(ui: &Ui, rect: Rect, offset: f32, bar: f32, first: u16, bars: u16) {
    let painter = ui.painter().with_clip_rect(rect);
    let visuals = ui.visuals();
    let shown = (offset..=offset + rect.width()).into();
    for index in visible(shown, bar, usize::from(bars)) {
        let x = rect.left() + index as f32 * bar - offset;
        painter.vline(x, rect.y_range(), visuals.widgets.noninteractive.fg_stroke);
        let name = bar_name(first + index as u16);
        let font = FontId::proportional(11.0);
        painter.text(
            pos2(x + 3.0, rect.top()),
            Align2::LEFT_TOP,
            name,
            font,
            visuals.text_color(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tab;
    use crate::app::tests::harness;
    use egui::{Event, Modifiers, PointerButton};
    use egui_kittest::kittest::{NodeT, Queryable};

    fn sequence(uid: NodeId, first_bar: u16) -> Target {
        Target::Sequence { uid, first_bar }
    }

    /// Probe's sequences at the bars, 40 bars each, the piano roll's tab shown.
    fn sequences_harness(
        bars: &[u16],
    ) -> (
        Option<cleo_engine::Engine>,
        egui_kittest::Harness<'static, crate::App>,
        NodeId,
    ) {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown) = (false, false);
        let mut harness = harness(&mut engine, state);
        let model = harness.state_mut().model_mut();
        let uid = model.song().tracks[0].uid;
        let sequences = (bars.iter())
            .map(|&first| Sequence::new(first, 40, 4, Vec::new()))
            .collect();
        model.set_sequences(uid, sequences);
        harness.run();
        (engine, harness, uid)
    }

    fn chooser(harness: &egui_kittest::Harness<'static, crate::App>) -> String {
        let node = harness.get_by_role_and_label(Role::ComboBox, "Track");
        node.accesskit_node().value().unwrap_or_default().clone()
    }

    #[test]
    fn history_after_previous_and_next() {
        let (_engine, mut harness, uid) = sequences_harness(&[0, 40]);
        harness.state_mut().state_mut().tab = Tab::PianoRoll;
        let roll = &mut harness.state_mut().piano_roll;
        roll.show(sequence(uid, 0), None);
        roll.show(sequence(uid, 40), None);
        harness.run();
        assert_eq!(chooser(&harness), "Probe · MIDI 11:1");
        harness.get_by_label("<").click();
        harness.run();
        assert_eq!(chooser(&harness), "Probe · MIDI 1:1", "Previous");
        harness.get_by_label(">").click();
        harness.run();
        assert_eq!(chooser(&harness), "Probe · MIDI 11:1", "Next");
        assert_eq!(harness.state().piano_roll.back, [sequence(uid, 0)]);
    }

    #[test]
    fn pick_from_a_history_list_moves_the_passed_entries() {
        let uid = NodeId(1);
        let [a, b, c, d] = [0, 40, 80, 120].map(|bar| sequence(uid, bar));
        let mut roll = PianoRoll::default();
        for target in [a, b, c, d] {
            roll.show(target, None);
        }
        roll.pick(1);
        assert_eq!((roll.back.as_slice(), roll.shown), (&[a][..], Some(b)));
        assert_eq!(roll.forward, [d, c], "C the next");
        roll.next();
        assert_eq!(roll.shown, Some(c));
        roll.pick(0);
        assert_eq!(roll.history().collect::<Vec<_>>(), [a, b, c, d]);
        assert_eq!(roll.shown, Some(a));
        roll.pick(3);
        assert_eq!((roll.shown, roll.forward.len()), (Some(d), 0));
    }

    #[test]
    fn sequence_shows_key_127() {
        assert_eq!(key_at(0), Some(127));
        assert_eq!(key_at(127), Some(0));
        assert_eq!(key_at(128), None);
        let rows = visible((0.0..=f32::from(ROWS) * 4.0).into(), 4.0, usize::from(ROWS));
        assert_eq!(rows, 0..128);
    }

    #[test]
    fn note_20_bars_long_shows_12_bars_past_its_start() {
        let note = |tick, key, length| SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel: 0,
                key,
                velocity: 100,
                length,
            },
        };
        // 16 ticks a bar.
        let events = [note(0, 60, 320), note(16, 62, 4), note(220, 64, 4)];
        let bar_12 = 12 * 16..13 * 16;
        let shown: Vec<_> = visible_notes(&events, bar_12, 320).collect();
        assert_eq!(shown, [(0, 60, 320)]);
    }

    #[test]
    fn every_note_is_visible_at_any_zoom() {
        let mut bar = BAR.0;
        while bar <= BAR.1 {
            // A tick of 96 a quarter.
            let tick = bar / 384.0;
            let (left, right) = note_span(0.0, tick);
            assert!(right - left >= MIN_WIDTH, "at {bar} points a bar");
            bar *= 2.0;
        }
        // Two sixteenths in a row at 128 points a bar: the gap after each from the gap.
        assert_eq!(note_span(0.0, 8.0), (0.0, 7.0));
        assert_eq!(note_span(8.0, 16.0), (8.0, 15.0));
    }

    #[test]
    fn percussion_names_show_from_a_row_of_10_points() {
        assert_eq!(key_label(38, 10.0, true).as_deref(), Some("Acoustic Snare"));
        assert_eq!(key_label(38, 9.0, true), None);
        assert_eq!(key_label(36, 9.0, true).as_deref(), Some("C2"));
        assert_eq!(key_label(38, 10.0, false), None);
        assert_eq!(key_label(0, 4.0, false).as_deref(), Some("C-1"));
    }

    #[test]
    fn edit_on_a_sequence_bar_shows_it_scrolled_to_the_bar() {
        let (_engine, mut harness, uid) = sequences_harness(&[4]);
        let grid = harness
            .get_by_role_and_label(Role::Grid, "Tracks")
            .rect()
            .min;
        // Bar 8 of the first row, 20 by 15 points a cell.
        let pos = grid + vec2(8.5 * 20.0, 7.5);
        let secondary = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(secondary(pressed));
            harness.run();
        }
        harness.get_by_label("Edit").click();
        harness.run();
        assert_eq!(harness.state().state().tab, Tab::PianoRoll);
        let roll = &harness.state().piano_roll;
        assert_eq!(roll.shown(), Some(sequence(uid, 4)));
        assert_eq!(roll.offset.x, 4.0 * 128.0, "bar 8 at the left");
    }
}
