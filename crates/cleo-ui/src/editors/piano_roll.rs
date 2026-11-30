//! The bottom panel's Piano roll tab: one MIDI sequence or pattern at a time, its notes against
//! the keys.

mod control_lane;
mod velocity;

use super::{
    MIN_WIDTH, Zoom, ZoomWheel, draw_cursor, edge_scroll, visible, zoom_buttons, zoomed_offset,
};
use crate::browser::module_name;
use crate::dialogs::{bar_name, note_name};
use crate::state::{PianoZoom, UiState};
use crate::theme::palette;
use crate::tool_bar::LAST;
use crate::widgets::pattern_name;
use crate::{Strings, keys};
use cleo_engine::{
    BARS, Command, Control, NodeId, SeqEvent, SeqKind, Sequence, StripId, TransportValues,
};
use cleo_model::clipboard::Owner;
use cleo_model::undo::{self, StepName};
use cleo_model::{Model, Song, Track};
use cleo_modules::{PATTERNS, PatternNote, PatternNotes};
use control_lane::{Chosen, Message, Shown};
use egui::{
    Align2, ComboBox, FontId, Id, Key, Pos2, Rect, Response, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, Vec2, WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::borrow::Cow;
use std::cmp::{Ordering, Reverse};
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

/// The key column's width, and with a key's or a line's name a row.
const KEYS: f32 = 32.0;
const NAMED_KEYS: f32 = 120.0;
const RULER: f32 = 16.0;
/// A sequence's keys, the lowest and the highest.
const ALL_KEYS: (u8, u8) = (0, 127);
/// A pattern's steps as ticks: a sixteenth at 4 ticks a quarter.
const STEP_RESOLUTION: u16 = 4;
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
/// A drawn note's velocity.
const VELOCITY: u8 = 112;
/// A note's resize zone at its right end: at most these points and this share of the note.
const RESIZE: f32 = 6.0;
const RESIZE_SHARE: f32 = 1.0 / 3.0;

/// What the piano roll shows: a track's sequence by its first bar, a pattern by its index, or
/// a strip's lane over the song with no notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Sequence { uid: NodeId, first_bar: u16 },
    Pattern { uid: NodeId, index: u8 },
    Lane { strip: StripId, control: Control },
}

impl Target {
    /// Its track's; the master's lane has none.
    fn uid(self) -> Option<NodeId> {
        match self {
            Self::Sequence { uid, .. }
            | Self::Pattern { uid, .. }
            | Self::Lane {
                strip: StripId::Node(uid),
                ..
            } => Some(uid),
            Self::Lane {
                strip: StripId::Master,
                ..
            } => None,
        }
    }

    /// The strip its control lane draws on.
    fn strip(self) -> StripId {
        match self {
            Self::Lane { strip, .. } => strip,
            Self::Sequence { uid, .. } | Self::Pattern { uid, .. } => StripId::Node(uid),
        }
    }

    /// What the song holds of it; `None` once gone.
    fn content(self, song: &Song) -> Option<Content<'_>> {
        match self {
            Self::Sequence { uid, first_bar } => {
                Some(Content::sequence(sequence(track(song, uid)?, first_bar)?))
            }
            Self::Pattern { uid, index } => Some(Content::pattern(
                track(song, uid)?.module.pattern(index)?.notes(),
            )),
            Self::Lane { .. } => self
                .uid()
                .is_none_or(|uid| track(song, uid).is_some())
                .then(Content::lane),
        }
    }

    fn name(self, song: &Song, strings: &Strings) -> String {
        let strip = match self.uid() {
            Some(uid) => song.track(uid).name.clone(),
            None => strings.get(keys::MASTER),
        };
        match self {
            Self::Sequence { first_bar, .. } => strings.format(
                keys::PIANO_SEQUENCE,
                &[("track", strip.into()), ("bar", bar_name(first_bar).into())],
            ),
            Self::Pattern { index, .. } => strings.format(
                keys::PIANO_PATTERN,
                &[
                    ("track", strip.into()),
                    ("pattern", pattern_name(index).into()),
                ],
            ),
            Self::Lane { strip: id, control } => strings.format(
                keys::PIANO_LANE,
                &[
                    ("track", strip.into()),
                    (
                        "lane",
                        control_lane::name(song, strings, id, control).into(),
                    ),
                ],
            ),
        }
    }

    /// The bar it shows first: a sequence's first bar, a pattern's and a lane's 0.
    fn first_bar(self) -> u16 {
        match self {
            Self::Sequence { first_bar, .. } => first_bar,
            Self::Pattern { .. } | Self::Lane { .. } => 0,
        }
    }
}

fn track(song: &Song, uid: NodeId) -> Option<&Track> {
    song.tracks.iter().find(|track| track.uid == uid)
}

fn sequence(track: &Track, first_bar: u16) -> Option<&Sequence> {
    (track.sequences.iter()).find(|sequence| sequence.first_bar() == first_bar)
}

/// The track's sequences with `written` in place of the one at its first bar.
fn with_sequence(track: &Track, written: Sequence) -> Vec<Sequence> {
    let mut sequences = track.sequences.clone();
    let first_bar = written.first_bar();
    if let Some(sequence) = (sequences.iter_mut()).find(|held| held.first_bar() == first_bar) {
        *sequence = written;
    }
    sequences
}

/// A target's notes as a sequence the tools edit, and what bounds them.
struct Content<'a> {
    /// A pattern's from bar 0, a step a tick.
    sequence: Cow<'a, Sequence>,
    /// Its length: a pattern's steps.
    ticks: u32,
    /// The lowest and the highest key, the top row's.
    keys: (u8, u8),
    /// A drum machine's line names' catalogue keys, from the lowest key up.
    names: Option<&'static [&'static str]>,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Sequence,
    Pattern,
    /// No notes and no rows: the song's bars over which the control lane shows the lane.
    Lane,
}

impl<'a> Content<'a> {
    fn sequence(sequence: &'a Sequence) -> Self {
        Self {
            sequence: Cow::Borrowed(sequence),
            ticks: ticks(sequence),
            keys: ALL_KEYS,
            names: None,
            kind: Kind::Sequence,
        }
    }

    fn lane() -> Self {
        let bars = BARS as u16;
        Self {
            sequence: Cow::Owned(Sequence::new(0, bars, STEP_RESOLUTION, Vec::new())),
            ticks: u32::from(bars) * 16,
            keys: ALL_KEYS,
            names: None,
            kind: Kind::Lane,
        }
    }

    fn pattern(notes: &dyn PatternNotes) -> Self {
        let events = (notes.notes().into_iter())
            .map(|note| {
                Note {
                    tick: note.step.into(),
                    channel: 0,
                    key: note.key,
                    velocity: note.velocity,
                    length: note.length.into(),
                }
                .event()
            })
            .collect();
        let steps = notes.steps();
        let bars = steps.div_ceil(16).max(1);
        Self {
            sequence: Cow::Owned(Sequence::new(0, bars, STEP_RESOLUTION, events)),
            ticks: steps.into(),
            keys: (*notes.keys().start(), *notes.keys().end()),
            names: notes.names(),
            kind: Kind::Pattern,
        }
    }

    /// A pattern's grid is its steps.
    fn grid(&self, chosen: Grid) -> Grid {
        if self.kind == Kind::Pattern {
            Grid::Sixteenth
        } else {
            chosen
        }
    }

    /// Its kind's zoom.
    fn zoom<'s>(&self, state: &'s mut UiState) -> &'s mut PianoZoom {
        match (self.kind, self.names) {
            (Kind::Sequence, _) => &mut state.piano_sequence,
            (Kind::Pattern, None) => &mut state.piano_pattern,
            (Kind::Pattern, Some(_)) => &mut state.piano_lines,
            (Kind::Lane, _) => &mut state.piano_lane,
        }
    }

    fn scale(&self, state: &mut UiState) -> Scale {
        Scale::new(*self.zoom(state), self.sequence.resolution(), self.keys)
    }

    /// What its key column names on a track of MIDI channel `channel`.
    fn names(&self, channel: Option<u8>) -> Names {
        match self.names {
            Some(lines) => Names::Lines(lines, self.keys.0),
            None if (self.kind == Kind::Sequence) && (channel == Some(PERCUSSION)) => {
                Names::Percussion
            }
            None => Names::Keys,
        }
    }
}

/// What the key column names: each C, or from a row of `NAMES` points a percussion key's or a
/// drum line's name.
#[derive(Clone, Copy, Debug)]
enum Names {
    Keys,
    Percussion,
    /// Catalogue keys from the lowest key up.
    Lines(&'static [&'static str], u8),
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

/// The note area's tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tool {
    #[default]
    Draw,
    Erase,
    Select,
}

/// A note event of a sequence as the tools read and write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Note {
    tick: u32,
    channel: u8,
    key: u8,
    velocity: u8,
    length: u32,
}

impl Note {
    fn of(event: &SeqEvent) -> Option<Self> {
        match event.kind {
            SeqKind::Note {
                channel,
                key,
                velocity,
                length,
            } => Some(Self {
                tick: event.tick,
                channel,
                key,
                velocity,
                length,
            }),
            SeqKind::Midi(_) => None,
        }
    }

    fn event(self) -> SeqEvent {
        SeqEvent {
            tick: self.tick,
            kind: SeqKind::Note {
                channel: self.channel,
                key: self.key,
                velocity: self.velocity,
                length: self.length,
            },
        }
    }

    fn end(self) -> i64 {
        i64::from(self.tick) + i64::from(self.length)
    }
}

/// A sequence's notes and its other events, which only the control lane edits.
fn split(sequence: &Sequence) -> (Vec<Note>, Vec<SeqEvent>) {
    let (notes, others): (Vec<&SeqEvent>, _) =
        (sequence.events().iter()).partition(|event| matches!(event.kind, SeqKind::Note { .. }));
    let notes = notes.into_iter().filter_map(Note::of).collect();
    (notes, others.into_iter().copied().collect())
}

/// The note area's scale: points a bar and a row, ticks a bar, the lowest and highest key.
#[derive(Clone, Copy, Debug)]
struct Scale {
    zoom: PianoZoom,
    per_bar: f32,
    keys: (u8, u8),
}

impl Scale {
    fn new(zoom: PianoZoom, resolution: u16, keys: (u8, u8)) -> Self {
        Self {
            zoom,
            per_bar: 4.0 * f32::from(resolution),
            keys,
        }
    }

    fn x(self, tick: i64) -> f32 {
        tick as f32 / self.per_bar * self.zoom.bar
    }

    fn row(self, y: f32) -> i64 {
        (y / self.zoom.row).floor() as i64
    }

    /// The key of the row at a content point, clamped to the keys.
    fn key(self, y: f32) -> u8 {
        let (low, high) = self.keys;
        (i64::from(high) - self.row(y)).clamp(low.into(), high.into()) as u8
    }

    /// A note as drawn, in content points.
    fn rect(self, note: Note) -> Rect {
        let top = f32::from(self.keys.1 - note.key) * self.zoom.row;
        let (left, right) = note_span(self.x(note.tick.into()), self.x(note.end()));
        Rect::from_x_y_ranges(left..=right, top..=top + self.zoom.row - GAP)
    }
}

/// The grid over a sequence: a cell's width in points and in ticks.
#[derive(Clone, Copy, Debug)]
struct Cells {
    width: f32,
    ticks: f64,
}

impl Cells {
    fn new(grid: Grid, scale: Scale) -> Self {
        let share = grid.share();
        Self {
            width: scale.zoom.bar * share,
            ticks: f64::from(scale.per_bar) * f64::from(share),
        }
    }

    /// The cell holding a content point.
    fn at(self, x: f32) -> i64 {
        (x / self.width).floor() as i64
    }

    /// A cell's first tick, rounded: edits move by whole cells, so the ticks off the grid stay.
    fn tick(self, cell: i64) -> i64 {
        (cell as f64 * self.ticks).round() as i64
    }
}

/// Where a press lands on a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Body,
    /// The resize zone.
    End,
}

/// The part of a drawn note at `x`.
fn part(note: Rect, x: f32) -> Part {
    let zone = (note.width() * RESIZE_SHARE).min(RESIZE);
    if x >= note.right() - zone {
        Part::End
    } else {
        Part::Body
    }
}

/// The note drawn under a content point, the last drawn first.
fn hit(notes: &[Note], scale: Scale, at: Pos2) -> Option<(Note, Part)> {
    (notes.iter().rev())
        .map(|&note| (note, scale.rect(note)))
        .find(|(_, rect)| rect.contains(at))
        .map(|(note, rect)| (note, part(rect, at.x)))
}

/// Draw's note from cell `first` to cell `last`, both included; a tick at least.
fn drawn(cells: Cells, (first, last): (i64, i64), key: u8, channel: u8) -> Note {
    let tick = cells.tick(first);
    Note {
        tick: tick as u32,
        channel,
        key,
        velocity: VELOCITY,
        length: (cells.tick(last + 1) - tick).max(1) as u32,
    }
}

/// Each selected note through `change`; also the selection changed with them.
fn changed(
    notes: &[Note],
    selected: &HashSet<Note>,
    change: impl Fn(Note) -> Note,
) -> (Vec<Note>, HashSet<Note>) {
    let mut now = HashSet::new();
    let notes = (notes.iter())
        .map(|&note| {
            if !selected.contains(&note) {
                return note;
            }
            let note = change(note);
            now.insert(note);
            note
        })
        .collect();
    (notes, now)
}

/// The selected notes `ticks` later and `keys` higher, clamped to the `range` of keys and to
/// `total` ticks with their intervals kept.
fn moved(
    notes: &[Note],
    selected: &HashSet<Note>,
    (ticks, keys): (i64, i64),
    total: u32,
    range: (u8, u8),
) -> (Vec<Note>, HashSet<Note>) {
    let chosen = || notes.iter().filter(|note| selected.contains(note));
    let first = chosen().map(|note| note.tick).min();
    let last = chosen().map(|note| note.tick).max();
    let low = chosen().map(|note| note.key).min();
    let high = chosen().map(|note| note.key).max();
    let (Some(first), Some(last), Some(low), Some(high)) = (first, last, low, high) else {
        return (notes.to_vec(), HashSet::new());
    };
    let ticks = (ticks.min(i64::from(total) - 1 - i64::from(last))).max(-i64::from(first));
    let keys = keys.clamp(
        i64::from(range.0) - i64::from(low),
        i64::from(range.1) - i64::from(high),
    );
    changed(notes, selected, |note| Note {
        tick: (i64::from(note.tick) + ticks) as u32,
        key: (i64::from(note.key) + keys) as u8,
        ..note
    })
}

/// The notes in every cell from the pressed one to the pointer's, both included.
fn in_rectangle(
    notes: &[Note],
    (scale, cells): (Scale, Cells),
    press: Pos2,
    at: Pos2,
) -> impl Iterator<Item = Note> + '_ {
    let (from, to) = (cells.at(press.x), cells.at(at.x));
    let (start, end) = (cells.tick(from.min(to)), cells.tick(from.max(to) + 1));
    let (pressed, pointed) = (scale.key(press.y), scale.key(at.y));
    let keys = pressed.min(pointed)..=pressed.max(pointed);
    (notes.iter().copied()).filter(move |note| {
        (keys.contains(&note.key)) && (i64::from(note.tick) < end) && (note.end() > start)
    })
}

/// A gesture on the note area from its press to its release.
struct Editing {
    /// What it edits, whatever is shown meanwhile, and its ticks.
    target: Target,
    total: u32,
    /// The sequence's notes at the press, and its other events, which no tool touches.
    before: Vec<Note>,
    others: Vec<SeqEvent>,
    /// The notes as the gesture leaves them so far, in drawing order.
    notes: Vec<Note>,
    /// In content points.
    press: Pos2,
    gesture: Gesture,
    /// The pressed note's index in `before` and `notes`, which Move and Resize keep in order.
    pressed: Option<usize>,
}

enum Gesture {
    /// Draw lengthening its last note, from the note's first cell.
    Draw {
        cell: i64,
    },
    /// The selection at the press, moved by whole cells and rows.
    Move {
        selected: HashSet<Note>,
    },
    /// The selection at the press, given the pressed note's dragged length.
    Resize {
        selected: HashSet<Note>,
        pressed: Note,
    },
    Erase,
    /// A rectangle from the pressed cell, added to what Mod or Shift kept.
    Select {
        kept: HashSet<Note>,
    },
}

impl Editing {
    /// The pointer at `at` in content points.
    fn drag(&mut self, selection: &mut HashSet<Note>, (scale, cells): (Scale, Cells), at: Pos2) {
        let moved_cells = cells.at(at.x) - cells.at(self.press.x);
        match &mut self.gesture {
            Gesture::Draw { cell } => {
                let (key, pointed) = (scale.key(at.y), cells.at(at.x));
                let last = self.notes.last_mut().expect("Draw's press drew a note");
                let channel = last.channel;
                if key == last.key {
                    *last = drawn(cells, (*cell, pointed.max(*cell)), key, channel);
                } else {
                    *cell = pointed;
                    self.notes
                        .push(drawn(cells, (pointed, pointed), key, channel));
                }
            }
            Gesture::Move { selected } => {
                let rows = scale.row(self.press.y) - scale.row(at.y);
                let by = (cells.tick(moved_cells), rows);
                let total = self.total;
                (self.notes, *selection) = moved(&self.before, selected, by, total, scale.keys);
            }
            Gesture::Resize { selected, pressed } => {
                let length = (i64::from(pressed.length) + cells.tick(moved_cells)).max(1) as u32;
                (self.notes, *selection) =
                    changed(&self.before, selected, |note| Note { length, ..note });
            }
            Gesture::Erase => {
                if let Some((note, _)) = hit(&self.notes, scale, at) {
                    self.notes.retain(|held| *held != note);
                    selection.remove(&note);
                }
            }
            Gesture::Select { kept } => {
                let framed = in_rectangle(&self.before, (scale, cells), self.press, at);
                *selection = kept.iter().copied().chain(framed).collect();
            }
        }
    }

    /// The note that sounds while the button is held: the one drawn, moved or resized.
    fn sounding(&self) -> Option<Note> {
        match self.gesture {
            Gesture::Draw { .. } => self.notes.last().copied(),
            Gesture::Move { .. } | Gesture::Resize { .. } => self.pressed.map(|i| self.notes[i]),
            Gesture::Erase | Gesture::Select { .. } => None,
        }
    }

    /// The step the release makes: its name and count; `None` when no note changed.
    fn finished(&self) -> Option<StepName> {
        let changed = || {
            (self.before.iter().zip(&self.notes))
                .filter(|(before, after)| before != after)
                .count()
        };
        let (key, count) = match self.gesture {
            Gesture::Draw { .. } => (undo::DRAW_NOTES, self.notes.len() - self.before.len()),
            Gesture::Move { .. } => (undo::MOVE_NOTES, changed()),
            Gesture::Resize { .. } => (undo::RESIZE_NOTES, changed()),
            Gesture::Erase => (undo::DELETE_NOTES, self.before.len() - self.notes.len()),
            Gesture::Select { .. } => return None,
        };
        (count > 0).then_some(step_name(key, count))
    }
}

fn step_name(key: &'static str, count: usize) -> StepName {
    StepName {
        key,
        pattern: None,
        count: Some(count),
    }
}

/// A finished gesture's notes into what it edits, as one step.
struct Commit {
    target: Target,
    name: StepName,
    /// The notes before and after, and a sequence's other events.
    before: Vec<Note>,
    notes: Vec<Note>,
    others: Vec<SeqEvent>,
}

impl Commit {
    fn apply(self, model: &mut Model) {
        let Some(track) = (self.target.uid()).and_then(|uid| track(model.song(), uid)) else {
            return;
        };
        match self.target {
            Target::Sequence { uid, first_bar } => {
                let Some(sequence) = sequence(track, first_bar) else {
                    return;
                };
                let events = (self.notes.into_iter().map(Note::event))
                    .chain(self.others)
                    .collect();
                let written =
                    Sequence::new(first_bar, sequence.bars(), sequence.resolution(), events);
                model.edit_sequences(uid, self.name, with_sequence(track, written));
            }
            Target::Pattern { uid, index } => {
                let Some(held) = track.module.pattern(index) else {
                    return;
                };
                let mut pattern = held.clone();
                write(pattern.notes_mut(), &self.before, &self.notes);
                if pattern != held {
                    model.edit_pattern(uid, index, self.name, pattern);
                }
            }
            Target::Lane { .. } => unreachable!("a lane shows no notes to edit"),
        }
    }
}

/// A gesture's notes into a pattern: those it added, moved, resized or deleted.
fn write(pattern: &mut dyn PatternNotes, before: &[Note], after: &[Note]) {
    let at = |note: &Note| (note.tick as u16, note.key);
    match after.len().cmp(&before.len()) {
        Ordering::Greater => {
            for note in &after[before.len()..] {
                pattern.add(PatternNote {
                    step: note.tick as u16,
                    key: note.key,
                    length: note.length as u16,
                    velocity: note.velocity,
                    flags: 0,
                });
            }
        }
        Ordering::Less => {
            for note in before.iter().filter(|note| !after.contains(note)) {
                pattern.delete(at(note));
            }
        }
        Ordering::Equal => {
            let mut changed: Vec<_> = (before.iter().zip(after))
                .filter(|(before, after)| before != after)
                .collect();
            // A move shifts every note alike: the one furthest in its direction moves first, so
            // none lands on a note still to move.
            let ahead =
                |from: u32, to: u32| (i64::from(to) - i64::from(from)).signum() * i64::from(from);
            changed.sort_by_key(|(from, to)| {
                Reverse((
                    ahead(from.tick, to.tick),
                    ahead(from.key.into(), to.key.into()),
                ))
            });
            for (from, to) in changed {
                if at(from) != at(to) {
                    pattern.move_note(at(from), at(to));
                }
                if from.length != to.length {
                    pattern.resize(at(to), to.length as u16);
                }
                if from.velocity != to.velocity {
                    pattern.set_velocity(at(to), to.velocity);
                }
            }
        }
    }
}

fn ticks(sequence: &Sequence) -> u32 {
    u32::from(sequence.bars()) * 4 * u32::from(sequence.resolution())
}

/// Delete: the shown selected notes, as one step.
pub(crate) fn delete(model: &mut Model, view: &mut PianoRoll) {
    remove_selected(model, view, undo::DELETE_NOTES);
}

fn remove_selected(model: &mut Model, view: &mut PianoRoll, key: &'static str) {
    let Some(target) = view.shown else {
        return;
    };
    let Some(content) = target.content(model.song()) else {
        return;
    };
    let (before, others) = split(&content.sequence);
    let notes: Vec<Note> = (before.iter().copied())
        .filter(|note| !view.selection.contains(note))
        .collect();
    view.selection.clear();
    let count = before.len() - notes.len();
    if count > 0 {
        let name = step_name(key, count);
        Commit {
            target,
            name,
            before,
            notes,
            others,
        }
        .apply(model);
    }
}

/// Copy: the shown sequence's selected notes; whether there were any.
// shortcut: the clipboard's notes are a sequence's, so Copy, Cut and Paste do nothing on a
// pattern, until the clipboard holds a pattern's notes.
pub(crate) fn copy(model: &mut Model, view: &PianoRoll) -> bool {
    let Some(Target::Sequence { uid, first_bar }) = view.shown else {
        return false;
    };
    let Some(sequence) = track(model.song(), uid).and_then(|track| sequence(track, first_bar))
    else {
        return false;
    };
    let notes: Vec<SeqEvent> = view.selected(sequence).map(Note::event).collect();
    model.copy_notes(uid, first_bar, &notes);
    !notes.is_empty()
}

/// Cut: copies the selected notes and deletes them as one step.
pub(crate) fn cut(model: &mut Model, view: &mut PianoRoll) -> bool {
    let copied = copy(model, view);
    if copied {
        remove_selected(model, view, undo::CUT);
    }
    copied
}

/// Paste: the copied notes at the selection's start, else at the first cell the view shows,
/// selected.
pub(crate) fn paste(model: &mut Model, view: &mut PianoRoll, state: &mut UiState) {
    let Some(target @ Target::Sequence { uid, first_bar }) = view.shown else {
        return;
    };
    let Some(content) = target.content(model.song()) else {
        return;
    };
    let start = view.selected(&content.sequence).map(|note| note.tick).min();
    let cells = Cells::new(view.grid, content.scale(state));
    let at = start.unwrap_or_else(|| cells.tick(cells.at(view.offset.x)) as u32);
    let pasted = model.paste_notes(uid, first_bar, at);
    view.selection = pasted.iter().filter_map(Note::of).collect();
}

/// The arrows: the selection `right` cells and `up` rows further, bars and octaves when
/// `shifted`, clamped with its intervals kept, as one step.
pub(crate) fn nudge(
    model: &mut Model,
    view: &mut PianoRoll,
    state: &mut UiState,
    (right, up): (i64, i64),
    shifted: bool,
) {
    let Some(target) = view.shown else {
        return;
    };
    let Some(content) = target.content(model.song()) else {
        return;
    };
    let scale = content.scale(state);
    let (cell, row) = if shifted {
        (scale.per_bar as i64, 12)
    } else {
        (Cells::new(content.grid(view.grid), scale).tick(1), 1)
    };
    let (before, others) = split(&content.sequence);
    let by = (right * cell, up * row);
    let (notes, selection) = moved(&before, &view.selection, by, content.ticks, content.keys);
    let count = (before.iter().zip(&notes))
        .filter(|(before, after)| before != after)
        .count();
    if count == 0 {
        return;
    }
    view.selection = selection;
    let name = step_name(undo::MOVE_NOTES, count);
    Commit {
        target,
        name,
        before,
        notes,
        others,
    }
    .apply(model);
}

/// The view's own state: what it shows, the history, the tool, the grid, the selection, the
/// gesture, the scroll.
#[derive(Default)]
pub(crate) struct PianoRoll {
    shown: Option<Target>,
    /// Shown before, the latest last.
    back: Vec<Target>,
    /// Left by Previous, the nearest last.
    forward: Vec<Target>,
    pub(crate) tool: Tool,
    pub(crate) grid: Grid,
    /// The shown notes selected; they stay selected while what is shown holds them.
    selection: HashSet<Note>,
    /// What the selection is of: another shown clears it.
    selected_in: Option<Target>,
    editing: Option<Editing>,
    velocity: Option<velocity::Dragging>,
    lanes: control_lane::State,
    /// The key the piano roll sounds through a track.
    sounding: Option<(NodeId, u8)>,
    /// The frame time of the last edge scroll, while a gesture is past the view's edge.
    edge: Option<f64>,
    offset: Vec2,
    /// The note area's size last frame, which the scroll area clamps a scroll to.
    size: Vec2,
    /// The bar to scroll to once the note area keeps its size, with the notes' keys centred.
    pending: Option<u16>,
    wheel: ZoomWheel,
}

impl PianoRoll {
    pub(crate) fn shown(&self) -> Option<Target> {
        self.shown
    }

    /// The control lane, its selection the clipboard's while it owns it.
    pub(crate) fn lane(&self) -> &control_lane::State {
        &self.lanes
    }

    /// Shows `target` scrolled to `bar` (its first when `None`); the one shown before goes to
    /// the history.
    pub(crate) fn show(&mut self, target: Target, bar: Option<u16>) {
        self.pending = Some(bar.unwrap_or(target.first_bar()));
        if self.shown == Some(target) {
            return;
        }
        self.back.extend(self.shown.replace(target));
        self.forward.clear();
    }

    pub(crate) fn previous(&mut self) {
        if let Some(target) = self.back.pop() {
            self.forward.extend(self.shown.replace(target));
            self.pending = Some(target.first_bar());
        }
    }

    pub(crate) fn next(&mut self) {
        if let Some(target) = self.forward.pop() {
            self.back.extend(self.shown.replace(target));
            self.pending = Some(target.first_bar());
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

    /// The sequence's notes that are selected.
    fn selected<'a>(&'a self, sequence: &'a Sequence) -> impl Iterator<Item = Note> + 'a {
        (sequence.events().iter())
            .filter_map(Note::of)
            .filter(|note| self.selection.contains(note))
    }

    /// "3 notes, C3 to G3, bar 2": the selection's lowest and highest key and its first note's
    /// bar, counted from 1.
    fn selection_text(&self, sequence: &Sequence, strings: &Strings) -> Option<String> {
        let first = self.selected(sequence).map(|note| note.tick).min()?;
        let low = self.selected(sequence).map(|note| note.key).min()?;
        let high = self.selected(sequence).map(|note| note.key).max()?;
        let bar = u32::from(sequence.first_bar()) + first / (4 * u32::from(sequence.resolution()));
        Some(strings.format(
            keys::PIANO_SELECTION,
            &[
                ("count", self.selected(sequence).count().into()),
                ("low", note_name(low).into()),
                ("high", note_name(high).into()),
                ("bar", (bar + 1).into()),
            ],
        ))
    }

    /// The selection as text, for the system clipboard.
    pub(crate) fn text(&self, song: &Song, strings: &Strings) -> Option<String> {
        let content = self.shown?.content(song)?;
        self.selection_text(&content.sequence, strings)
    }

    /// Mod+A: every note shown.
    pub(crate) fn select_all(&mut self, song: &Song) {
        let content = self.shown.and_then(|target| target.content(song));
        let events = content
            .as_ref()
            .map_or(&[][..], |content| content.sequence.events());
        self.selection = events.iter().filter_map(Note::of).collect();
    }

    /// Forgets what the song no longer holds, and the selection of a target no longer shown.
    fn forget_gone(&mut self, song: &Song) {
        let held = |target: &Target| target.content(song).is_some();
        self.back.retain(held);
        self.forward.retain(held);
        if !self.shown.as_ref().is_some_and(held) {
            self.shown = self.back.pop();
        }
        if self.selected_in != self.shown {
            self.selection.clear();
            self.selected_in = self.shown;
        }
    }
}

/// The clipboard's owner a press focused: the notes or the control lane.
pub(crate) fn show(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    view: &mut PianoRoll,
    state: &mut UiState,
) -> Option<Owner> {
    let transport = Arc::clone(model.remote().transport());
    let song = model.song();
    view.forget_gone(song);
    let fixed_grid = matches!(view.shown, Some(Target::Pattern { .. }));
    let velocity_shown = &mut state.piano_velocity;
    ui.horizontal(|ui| tool_bar(ui, song, strings, (view, velocity_shown), fixed_grid));
    let lane_shown = state.piano_velocity;
    let target = view.shown;
    let control = shown_lane(song, target, view.lanes.chosen);
    let content = target.and_then(|target| target.content(song));
    let empty = content
        .as_ref()
        .is_some_and(|content| content.kind == Kind::Lane);
    let full = ui.available_rect_before_wrap();
    let channel = (target.and_then(Target::uid)).and_then(|uid| song.track(uid).channel);
    // shortcut: a drawn note takes the track's MIDI input channel, else channel 1, until a
    // sequence knows its own channel.
    let drawn_channel = channel.unwrap_or(0);
    let names = (content.as_ref()).map_or(Names::Keys, |content| content.names(channel));
    let zoom = match &content {
        Some(content) => content.zoom(state),
        None => &mut state.piano_sequence,
    };
    let labelled = (!matches!(names, Names::Keys)) && (zoom.row >= NAMES);
    let key_width = if labelled { NAMED_KEYS } else { KEYS };
    let [notes, lane, control_rect, buttons] =
        areas(ui, full, key_width, (lane_shown, control.is_some()));
    let text =
        (content.as_ref()).and_then(|content| view.selection_text(&content.sequence, strings));
    let enter = (model.owner() == Some(Owner::Notes))
        && (ui.memory(|memory| memory.focused().is_none()))
        && (ui.input(|input| input.key_pressed(Key::Enter)));
    let keys = content.as_ref().map_or(ALL_KEYS, |content| content.keys);
    let (scale, size) = measured(content.as_ref(), *zoom, keys);
    let sized = size == std::mem::replace(&mut view.size, size);
    let scroll_to = scroll(
        ui,
        strings,
        view,
        zoom,
        (notes, buttons),
        (content.as_ref(), sized),
    );
    let zoom = *zoom;
    let mut area = ScrollArea::both()
        .id_salt("piano notes")
        .auto_shrink([false, false]);
    if let Some(offset) = scroll_to {
        area = area.scroll_offset(offset);
    }
    let output = ui.scope_builder(UiBuilder::new().max_rect(notes), |ui| {
        area.show_viewport(ui, |ui, viewport| {
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            describe(&response, strings, text.as_deref());
            let painter = ui.painter();
            painter.rect_filled(painter.clip_rect(), 0.0, ui.visuals().extreme_bg_color);
            let (Some(target), Some(content), Some(scale)) = (target, &content, scale) else {
                return (false, None);
            };
            let shown = (target, content, scale);
            note_area(
                ui,
                (&response, rect, viewport),
                view,
                shown,
                (enter, drawn_channel),
            )
        })
    });
    view.offset = output.inner.state.clamped_offset();
    let column = Rect::from_x_y_ranges(full.left()..=notes.left(), notes.y_range());
    let held_key = held_key(ui, column, view.offset.y, zoom.row, keys).filter(|_| !empty);
    if !empty {
        draw_keys(ui, strings, column, (view.offset.y, zoom.row), keys, names);
    }
    let below = match (target, &content, scale) {
        (Some(target), Some(content), Some(scale)) => {
            let shown = (target, &*content.sequence, scale);
            let rects = (full.top(), [column, notes, lane, control_rect]);
            below(ui, (song, strings), view, shown, control, rects, &transport)
        }
        _ => Below::default(),
    };
    drop(content);
    if let Some(position) = below.located {
        model.remote().send(Command::Locate(position));
    }
    let (pressed, commit) = output.inner.inner;
    for commit in [commit, below.commit].into_iter().flatten() {
        commit.apply(model);
    }
    if let Some(drawing) = below.drawing {
        drawing.finish(model);
    }
    sound(model, view, target, held_key);
    below.pressed.or(pressed.then_some(Owner::Notes))
}

/// The tools on the shown notes, Enter's note on the hovered cell, and the notes drawn over
/// their rows and grid: whether pressed, and the release's step.
fn note_area(
    ui: &Ui,
    (response, rect, viewport): (&Response, Rect, Rect),
    view: &mut PianoRoll,
    (target, content, scale): (Target, &Content<'_>, Scale),
    (enter, channel): (bool, u8),
) -> (bool, Option<Commit>) {
    let cells = Cells::new(content.grid(view.grid), scale);
    let hovered = response.hover_pos().filter(|_| view.editing.is_none());
    let edited = if let (true, Some(pos)) = (enter, hovered) {
        let at = (pos - rect.min).to_pos2();
        let entered = entered(view, (target, content), (scale, cells), at, channel);
        (false, entered)
    } else {
        let shown = (target, content);
        edit(ui, response, rect, view, shown, (scale, cells), channel)
    };
    if content.kind != Kind::Lane {
        draw_rows(ui, rect, viewport, scale.zoom.row, content.keys);
    }
    draw_grid(ui, rect, viewport, scale.zoom.bar, cells.width);
    draw_notes(ui, rect, viewport, scale, &content.sequence, view);
    edited
}

/// What the ruler and the lanes ask once the song is no longer borrowed.
#[derive(Default)]
struct Below {
    located: Option<f64>,
    /// The editor a press on a lane focused.
    pressed: Option<Owner>,
    commit: Option<Commit>,
    drawing: Option<control_lane::Drawing>,
}

/// The ruler from `top` with the cursor, the velocity lane and the control lane, each lane's
/// name in the key `column`.
fn below(
    ui: &Ui,
    (song, strings): (&Song, &Strings),
    view: &mut PianoRoll,
    shown: (Target, &Sequence, Scale),
    control: Option<Shown>,
    (top, [column, notes, lane, control_rect]): (f32, [Rect; 4]),
    transport: &TransportValues,
) -> Below {
    let located = timeline(
        ui,
        song,
        shown,
        (top, notes, control_rect),
        view.offset.x,
        transport,
    );
    let beside = |lane: Rect| {
        (
            lane,
            Rect::from_x_y_ranges(column.x_range(), lane.y_range()),
        )
    };
    let (pressed, commit) = velocity::show(ui, strings, view, beside(lane), shown);
    let (_, sequence, scale) = shown;
    let control = control.map(|control| {
        let span = control_lane::Span::new(control, sequence, scale, view.grid);
        (control, span)
    });
    view.lanes.keep_selection(control);
    let (drawn, drawing) = match control {
        Some((control, span)) => {
            let gesture = (&mut view.lanes, view.tool);
            let rects = beside(control_rect);
            let lane = (control, span);
            control_lane::show(ui, (song, strings), gesture, rects, lane, view.offset.x)
        }
        None => (false, None),
    };
    let pressed = match (pressed, drawn) {
        (_, true) => Some(Owner::Lane),
        (true, false) => Some(Owner::Notes),
        (false, false) => None,
    };
    Below {
        located,
        pressed,
        commit,
        drawing,
    }
}

/// The note area right of the key column and under the ruler, the velocity lane and the
/// control lane under it (no height when hidden), the zoom buttons' row at the bottom.
fn areas(ui: &Ui, full: Rect, key_width: f32, (velocity, control): (bool, bool)) -> [Rect; 4] {
    let velocity = if velocity { velocity::HEIGHT } else { 0.0 };
    let control = if control { control_lane::HEIGHT } else { 0.0 };
    let bottom = ui.spacing().interact_size.y;
    let top = full.top() + RULER;
    let notes = Rect::from_min_max(
        pos2(full.left() + key_width, top),
        pos2(
            full.right(),
            (full.bottom() - bottom - velocity - control).max(top),
        ),
    );
    let below = |rect: Rect, height: f32| {
        Rect::from_x_y_ranges(rect.x_range(), rect.bottom()..=rect.bottom() + height)
    };
    let lane = below(notes, velocity);
    let control = below(lane, control);
    let buttons = Rect::from_min_max(pos2(notes.left(), control.bottom()), full.max);
    [notes, lane, control, buttons]
}

/// What the control lane shows: a lane target's lane, else the chooser's pick while the shown
/// strip has the control, or the shown sequence its messages.
fn shown_lane(song: &Song, target: Option<Target>, chosen: Option<Chosen>) -> Option<Shown> {
    match (target?, chosen) {
        (Target::Lane { strip, control }, _) => Some(Shown::Lane(strip, control)),
        (target, Some(Chosen::Strip(control))) => {
            let strip = target.strip();
            let held = control_lane::controls(song, strip).contains(&control);
            held.then_some(Shown::Lane(strip, control))
        }
        (Target::Sequence { uid, first_bar }, Some(Chosen::Message(message))) => {
            Some(Shown::Messages {
                uid,
                first_bar,
                message,
            })
        }
        (Target::Pattern { .. }, Some(Chosen::Message(_))) | (_, None) => None,
    }
}

/// The scale of what is shown and the note area's size.
fn measured(
    content: Option<&Content<'_>>,
    zoom: PianoZoom,
    keys: (u8, u8),
) -> (Option<Scale>, Vec2) {
    let scale = content.map(|content| Scale::new(zoom, content.sequence.resolution(), keys));
    let width = (scale.zip(content)).map_or(0.0, |(scale, content)| scale.x(content.ticks.into()));
    let empty = content.is_some_and(|content| content.kind == Kind::Lane);
    let rows = if empty { 0 } else { rows(keys) };
    (scale, vec2(width, rows as f32 * zoom.row))
}

/// The number of keys from `low` to `high`.
fn rows((low, high): (u8, u8)) -> usize {
    usize::from(high - low) + 1
}

/// The key column's key under the held button.
fn held_key(ui: &Ui, column: Rect, offset: f32, row: f32, keys: (u8, u8)) -> Option<u8> {
    let response = ui.interact(column, egui::Id::unique("piano keys"), Sense::drag());
    let pos = response
        .interact_pointer_pos()
        .filter(|_| response.is_pointer_button_down_on())?;
    key_at(
        ((pos.y - column.top() + offset) / row).max(0.0) as usize,
        keys,
    )
}

/// Sounds the key column's `held_key`, else while stopped the note a gesture places, through
/// the target's track, ending the key sounding before when it differs.
fn sound(model: &mut Model, view: &mut PianoRoll, target: Option<Target>, held_key: Option<u8>) {
    let playing = model.remote().transport().playing();
    let placed = (view.editing.as_ref())
        .filter(|_| !playing)
        .and_then(Editing::sounding)
        .map(|note| (note.key, note.velocity));
    let wanted = (target.and_then(Target::uid)).zip(held_key.map(|key| (key, VELOCITY)).or(placed));
    let wanted = wanted.map(|(uid, (key, velocity))| (uid, key, velocity));
    if wanted.map(|(uid, key, _)| (uid, key)) == view.sounding {
        return;
    }
    if let Some((uid, key)) = view.sounding.take() {
        model.release_note(uid, key);
    }
    if let Some((uid, key, velocity)) = wanted {
        model.play_note(uid, key, velocity);
        view.sounding = Some((uid, key));
    }
}

/// The tools' press, drag and release on the notes: whether pressed, and the release's step.
fn edit(
    ui: &Ui,
    response: &Response,
    rect: Rect,
    view: &mut PianoRoll,
    (target, content): (Target, &Content<'_>),
    measures: (Scale, Cells),
    channel: u8,
) -> (bool, Option<Commit>) {
    let inside = (rect.size() - Vec2::splat(0.5)).to_pos2();
    let content_point = |pos: Pos2| (pos - rect.min).to_pos2().clamp(Pos2::ZERO, inside);
    let (pressed, modifiers, down, pointer) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.primary_pressed(),
            input.modifiers,
            pointer.primary_down(),
            pointer.latest_pos(),
        )
    });
    let pressed = (pressed) && (response.is_pointer_button_down_on());
    if let (true, Some(pos)) = (pressed, response.interact_pointer_pos()) {
        let keep = (modifiers.command) || (modifiers.shift);
        view.editing = Some(press(
            view,
            (target, content),
            measures,
            content_point(pos),
            keep,
            channel,
        ));
    }
    if let (Some(editing), Some(pos)) = (view.editing.as_mut(), pointer) {
        editing.drag(&mut view.selection, measures, content_point(pos));
    }
    if down {
        return (pressed, None);
    }
    let commit = view.editing.take().and_then(|editing| {
        let name = editing.finished()?;
        Some(Commit {
            target: editing.target,
            name,
            before: editing.before,
            notes: editing.notes,
            others: editing.others,
        })
    });
    (pressed, commit)
}

/// A press's gesture by the tool and what it lands on; the selection as the press leaves it.
fn press(
    view: &mut PianoRoll,
    (target, content): (Target, &Content<'_>),
    (scale, cells): (Scale, Cells),
    at: Pos2,
    keep: bool,
    channel: u8,
) -> Editing {
    let (before, others) = split(&content.sequence);
    let mut notes = before.clone();
    let selection = &mut view.selection;
    let pointed = hit(&before, scale, at);
    let pressed = pointed.and_then(|(note, _)| before.iter().position(|held| *held == note));
    let gesture = match (view.tool, pointed) {
        (Tool::Draw, Some((note, part))) => {
            if !selection.contains(&note) {
                if !keep {
                    selection.clear();
                }
                selection.insert(note);
            }
            let selected = selection.clone();
            match part {
                Part::Body => Gesture::Move { selected },
                Part::End => Gesture::Resize {
                    selected,
                    pressed: note,
                },
            }
        }
        (Tool::Draw, None) => {
            if !keep {
                selection.clear();
            }
            let cell = cells.at(at.x);
            notes.push(drawn(cells, (cell, cell), scale.key(at.y), channel));
            Gesture::Draw { cell }
        }
        (Tool::Erase, Some((note, _))) if selection.contains(&note) => {
            notes.retain(|note| !selection.contains(note));
            selection.clear();
            Gesture::Erase
        }
        (Tool::Erase, _) => Gesture::Erase,
        (Tool::Select, _) => Gesture::Select {
            kept: if keep {
                selection.clone()
            } else {
                HashSet::new()
            },
        },
    };
    Editing {
        target,
        total: content.ticks,
        before,
        others,
        notes,
        press: at,
        gesture,
        pressed,
    }
}

/// Enter: a note a grid step long on the empty cell at `at`, selected.
fn entered(
    view: &mut PianoRoll,
    (target, content): (Target, &Content<'_>),
    (scale, cells): (Scale, Cells),
    at: Pos2,
    channel: u8,
) -> Option<Commit> {
    let (before, others) = split(&content.sequence);
    if in_rectangle(&before, (scale, cells), at, at)
        .next()
        .is_some()
    {
        return None;
    }
    let cell = cells.at(at.x);
    let note = drawn(cells, (cell, cell), scale.key(at.y), channel);
    let mut notes = before.clone();
    notes.push(note);
    view.selection = HashSet::from([note]);
    Some(Commit {
        target,
        name: step_name(undo::DRAW_NOTES, 1),
        before,
        notes,
        others,
    })
}

/// The view as one AccessKit grid node, its value the selection's text.
fn describe(response: &Response, strings: &Strings, text: Option<&str>) {
    response.widget_info(|| WidgetInfo {
        current_text_value: text.map(str::to_owned),
        ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::PIANO_ROLL))
    });
}

/// The tools, the velocity lane's toggle, the grid (a pattern's `fixed` to its steps),
/// Previous, the history, Next, the track chooser.
fn tool_bar(
    ui: &mut Ui,
    song: &Song,
    strings: &Strings,
    (view, velocity): (&mut PianoRoll, &mut bool),
    fixed: bool,
) {
    for (tool, key) in [
        (Tool::Draw, keys::PIANO_DRAW),
        (Tool::Erase, keys::PIANO_ERASE),
        (Tool::Select, keys::PIANO_SELECT),
    ] {
        ui.selectable_value(&mut view.tool, tool, strings.get(key));
    }
    ui.toggle_value(velocity, strings.get(keys::PIANO_VELOCITY));
    let grid = if fixed { Grid::Sixteenth } else { view.grid };
    let picked = ui.add_enabled_ui(!fixed, |ui| {
        ComboBox::from_id_salt("piano grid")
            .selected_text(grid.name(strings))
            .show_ui(ui, |ui| {
                (Grid::ALL.into_iter())
                    .filter(|&each| {
                        ui.selectable_label(each == grid, each.name(strings))
                            .clicked()
                    })
                    .last()
            })
    });
    let picked = picked.inner;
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
            let mut choose = |ui: &mut Ui, target: Target, text: String| {
                if ui.selectable_label(shown == Some(target), text).clicked() {
                    picked = Some(target);
                }
            };
            for track in &song.tracks {
                ui.label(&track.name);
                for index in listed_patterns(track) {
                    let target = Target::Pattern {
                        uid: track.uid,
                        index,
                    };
                    choose(ui, target, format!("    {}", pattern_name(index)));
                }
                for sequence in &track.sequences {
                    let target = Target::Sequence {
                        uid: track.uid,
                        first_bar: sequence.first_bar(),
                    };
                    let text = format!("    MIDI {}", bar_name(sequence.first_bar()));
                    choose(ui, target, text);
                }
                for (target, text) in lane_targets(song, strings, StripId::Node(track.uid)) {
                    choose(ui, target, text);
                }
            }
            if !song.master.lanes.is_empty() {
                ui.label(strings.get(keys::MASTER));
                for (target, text) in lane_targets(song, strings, StripId::Master) {
                    choose(ui, target, text);
                }
            }
            picked
        });
    label(ui, &picked.response, &strings.get(keys::PIANO_TRACK));
    if let Some(Some(target)) = picked.inner {
        view.show(target, None);
    }
    lane_chooser(ui, song, strings, view);
}

/// The track chooser's lanes of a strip: those with entries.
fn lane_targets(song: &Song, strings: &Strings, strip: StripId) -> Vec<(Target, String)> {
    (control_lane::lanes(song, strip).iter())
        .map(|&(control, _)| {
            let name = control_lane::name(song, strings, strip, control);
            (Target::Lane { strip, control }, format!("    {name}"))
        })
        .collect()
}

/// The lane chooser: None, the shown strip's mixer controls, then its module's; on a lane target
/// another lane of its strip shows that lane.
fn lane_chooser(ui: &mut Ui, song: &Song, strings: &Strings, view: &mut PianoRoll) {
    let target = view.shown;
    let shown = shown_lane(song, target, view.lanes.chosen);
    let none = strings.get(keys::PIANO_LANE_NONE);
    let text = shown.map_or(none.clone(), |shown| shown.name(song, strings));
    let picked = ui.add_enabled_ui(target.is_some(), |ui| {
        ComboBox::from_id_salt("piano lane")
            .selected_text(text)
            .show_ui(ui, |ui| {
                let target = target?;
                let strip = target.strip();
                let mut module = (target.uid())
                    .map(|uid| module_name(strings, song.track(uid).module.module_type().id));
                let mut picked = None;
                let current = shown.map(Shown::chosen);
                if ui.selectable_label(current.is_none(), none).clicked() {
                    picked = Some(None);
                }
                ui.label(strings.get(keys::PIANO_MIXER_AUTOMATION));
                for control in control_lane::controls(song, strip) {
                    if let (Control::Param(_), Some(module)) = (control, &mut module) {
                        ui.label(std::mem::take(module));
                    }
                    let name = control_lane::name(song, strings, strip, control);
                    let chosen = Chosen::Strip(control);
                    let item = ui.selectable_label(current == Some(chosen), format!("    {name}"));
                    if item.clicked() {
                        picked = Some(Some(chosen));
                    }
                }
                if let Target::Sequence { uid, first_bar } = target {
                    let shown = (uid, first_bar, current);
                    picked = message_items(ui, song, strings, shown).map(Some).or(picked);
                }
                picked
            })
    });
    let picked = picked.inner;
    label(ui, &picked.response, &strings.get(keys::PIANO_LANES));
    let Some(Some(picked)) = picked.inner else {
        return;
    };
    match (target, picked) {
        (Some(Target::Lane { strip, .. }), Some(Chosen::Strip(control))) => {
            view.show(Target::Lane { strip, control }, None);
        }
        _ => view.lanes.chosen = picked,
    }
}

/// The lane chooser's items of a sequence's channel messages: the controllers it holds and the
/// one shown, any other from a submenu, pitch bend, channel pressure; the one picked.
fn message_items(
    ui: &mut Ui,
    song: &Song,
    strings: &Strings,
    (uid, first_bar, current): (NodeId, u16, Option<Chosen>),
) -> Option<Chosen> {
    let mut picked = None;
    let mut item = |ui: &mut Ui, message: Message, indent: &str| {
        let chosen = Chosen::Message(message);
        let name = message.name(strings);
        let item = ui.selectable_label(current == Some(chosen), format!("{indent}{name}"));
        if item.clicked() {
            picked = Some(chosen);
        }
    };
    ui.label(strings.get(keys::PIANO_MESSAGES));
    let mut held = control_lane::controllers(song, uid, first_bar);
    if let Some(Chosen::Message(Message::Controller(number))) = current {
        held.insert(number);
    }
    for number in held {
        item(ui, Message::Controller(number), "    ");
    }
    let other = format!("    {}", strings.get(keys::PIANO_OTHER_CONTROLLER));
    ui.menu_button(other, |ui| {
        ScrollArea::vertical().show(ui, |ui| {
            for number in 0..=control_lane::CONTROLLERS {
                item(ui, Message::Controller(number), "");
            }
        });
    });
    item(ui, Message::Bend, "    ");
    item(ui, Message::Pressure, "    ");
    picked
}

/// The track chooser's patterns: those not cleared, and the current one.
fn listed_patterns(track: &Track) -> impl Iterator<Item = u8> + '_ {
    let module = &track.module;
    let cleared = module.cleared_pattern();
    (0..PATTERNS).filter(move |&index| {
        let pattern = module.pattern(index);
        (pattern.is_some()) && ((index == track.pattern) || (pattern != cleared))
    })
}

fn label(ui: &Ui, response: &Response, label: &str) {
    (ui.ctx()).accesskit_node_builder(response.id, |node| node.set_label(label));
}

/// The scroll a zoom or a newly shown sequence or pattern asks; the latter once the note
/// area is `sized` as last frame.
fn scroll(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut PianoRoll,
    zoom: &mut PianoZoom,
    (notes, buttons): (Rect, Rect),
    (content, sized): (Option<&Content<'_>>, bool),
) -> Option<Vec2> {
    let mut asked = view.wheel.take(ui, notes).map(|zoom| {
        let pointer = ui.ctx().pointer_hover_pos().unwrap_or(notes.center());
        (zoom, pointer - notes.min)
    });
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
    let dragged = ui.input(|input| input.pointer.latest_pos());
    let dragged = dragged.filter(|_| view.editing.is_some()).map(|pos| pos.x);
    let now = ui.input(|input| input.time);
    let by = edge_scroll(&mut view.edge, dragged, notes.x_range(), now);
    if view.edge.is_some() {
        ui.ctx().request_repaint();
    }
    let sequence = content.map(|content| &*content.sequence);
    if (offset.is_none()) && (by != 0.0) {
        let width = f32::from(sequence.map_or(0, Sequence::bars)) * zoom.bar;
        let end = (width - notes.width()).max(0.0);
        offset = Some(vec2((view.offset.x + by).clamp(0.0, end), view.offset.y));
    }
    if !sized {
        ui.ctx().request_repaint();
    } else if let (Some(bar), Some(content)) = (view.pending.take(), content) {
        let sequence = &content.sequence;
        let x = f32::from(bar.saturating_sub(sequence.first_bar())) * zoom.bar;
        let (low, high) = content.keys;
        let middle = MIDDLE_C.clamp(low, high);
        let (lowest, highest) = notes_keys(sequence).unwrap_or((middle, middle));
        let middle = f32::from(high) - f32::midpoint(f32::from(lowest), f32::from(highest));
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
fn notes_keys(sequence: &Sequence) -> Option<(u8, u8)> {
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

/// The key a row shows, the highest key the top row; `None` below the lowest.
fn key_at(row: usize, (low, high): (u8, u8)) -> Option<u8> {
    let key = usize::from(high).checked_sub(row)?;
    (key >= usize::from(low)).then_some(key as u8)
}

/// A row's text: from a row of `NAMES` points a percussion key's or a drum line's name, else
/// each C's name (a drum line has none).
fn key_label(key: u8, row: f32, names: Names, strings: &Strings) -> Option<String> {
    let tall = row >= NAMES;
    match names {
        Names::Lines(lines, low) => (tall)
            .then(|| lines.get(usize::from(key - low)))
            .flatten()
            .map(|line| strings.get(line)),
        Names::Percussion if tall => match cleo_theory::gm::percussion_name(key) {
            Some(name) => Some(name.to_owned()),
            None => c_name(key),
        },
        Names::Percussion | Names::Keys => c_name(key),
    }
}

fn c_name(key: u8) -> Option<String> {
    (key.is_multiple_of(12)).then(|| note_name(key))
}

/// The notes sounding in the ticks: from the ticks' start less the longest note, by binary
/// search.
fn visible_notes(
    events: &[SeqEvent],
    ticks: Range<u64>,
    longest: u64,
) -> impl Iterator<Item = Note> + '_ {
    let from = ticks.start.saturating_sub(longest);
    let first = events.partition_point(|event| u64::from(event.tick) < from);
    (events[first..].iter())
        .take_while(move |event| u64::from(event.tick) < ticks.end)
        .filter_map(Note::of)
        .filter(move |note| note.end() > ticks.start.cast_signed())
}

/// A note's drawn span from its start's and end's points: the gap from the gap, at least
/// `MIN_WIDTH`.
fn note_span(left: f32, right: f32) -> (f32, f32) {
    (left, left + (right - left - GAP).max(MIN_WIDTH))
}

/// The sequence's visible notes, or the gesture's while one edits it; the selected ones in
/// the selection's colour.
fn draw_notes(
    ui: &Ui,
    rect: Rect,
    viewport: Rect,
    scale: Scale,
    sequence: &Sequence,
    view: &PianoRoll,
) {
    let tick = |x: f32| (x.max(0.0) / scale.zoom.bar * scale.per_bar) as u64;
    let ticks = tick(viewport.left())..tick(viewport.right()) + 1;
    let longest = (sequence.events().iter())
        .filter_map(|event| match event.kind {
            SeqKind::Note { length, .. } => Some(u64::from(length)),
            SeqKind::Midi(_) => None,
        })
        .max()
        .unwrap_or(0);
    let editing = (view.editing.as_ref()).filter(|editing| Some(editing.target) == view.shown);
    let painter = ui.painter();
    let (fill, selected) = (palette(ui).accent, ui.visuals().selection.bg_fill);
    let stroke = ui.visuals().text_color();
    let draw = |note: Note| {
        let shown = scale.rect(note);
        if !shown.intersects(viewport) {
            return;
        }
        let fill = if view.selection.contains(&note) {
            selected
        } else {
            fill
        };
        let note = shown.translate(rect.min.to_vec2());
        painter.rect_filled(note, 1.0, fill);
        painter.rect_stroke(
            note,
            1.0,
            Stroke::new(0.5, stroke),
            egui::StrokeKind::Inside,
        );
    };
    match editing {
        Some(editing) => editing.notes.iter().copied().for_each(draw),
        None => visible_notes(sequence.events(), ticks, longest).for_each(draw),
    }
}

/// Each black key's row shaded, a line under each C.
fn draw_rows(ui: &Ui, rect: Rect, viewport: Rect, row: f32, keys: (u8, u8)) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    for index in visible(viewport.y_range(), row, rows(keys)) {
        let Some(key) = key_at(index, keys) else {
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

/// A line each bar, and each grid step of `step` points while they stand `GRID_LINES` points
/// apart.
fn draw_grid(ui: &Ui, rect: Rect, viewport: Rect, bar: f32, step: f32) {
    let painter = ui.painter();
    let visuals = ui.visuals();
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

/// The keys beside their rows, scrolled with them by `offset`, each `row` points high.
fn draw_keys(
    ui: &Ui,
    strings: &Strings,
    rect: Rect,
    (offset, row): (f32, f32),
    keys: (u8, u8),
    names: Names,
) {
    let painter = ui.painter().with_clip_rect(rect);
    let font = FontId::proportional((row - 1.0).min(11.0));
    let shown = (offset..=offset + rect.height()).into();
    for index in visible(shown, row, rows(keys)) {
        let Some(key) = key_at(index, keys) else {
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
        if let Some(text) = key_label(key, row, names, strings) {
            let at = pos2(key_rect.left() + 2.0, key_rect.center().y);
            painter.text(at, Align2::LEFT_CENTER, text, font.clone(), ink);
        }
    }
}

/// A lane's name in the key column beside it.
fn draw_lane_name(ui: &Ui, rect: Rect, name: &str) {
    let painter = ui.painter().with_clip_rect(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, 0.0, visuals.faint_bg_color);
    let at = pos2(rect.left() + 2.0, rect.top() + 2.0);
    let font = FontId::proportional(11.0);
    painter.text(at, Align2::LEFT_TOP, name, font, visuals.text_color());
}

/// The ruler from `top` to the notes and the cursor down through the lowest lane; the song
/// position a press on the ruler asks.
fn timeline(
    ui: &Ui,
    song: &Song,
    (target, sequence, scale): (Target, &Sequence, Scale),
    (top, notes, lane): (f32, Rect, Rect),
    offset: f32,
    transport: &TransportValues,
) -> Option<f64> {
    let ruled = Rect::from_x_y_ranges(notes.x_range(), top..=notes.top());
    let across = Rect::from_x_y_ranges(notes.x_range(), top..=lane.bottom());
    draw_ruler(ui, ruled, offset, scale.zoom.bar, sequence);
    let now = (transport.position(), transport.playing());
    if let Some(x) = cursor(song, target, scale, now) {
        draw_cursor(ui, across, across.left() + x - offset);
    }
    locate(ui, ruled, offset, scale.zoom.bar, target)
}

/// The song position a press or drag on a sequence's or a lane's ruler asks, unsnapped; a
/// pattern's ruler asks none.
fn locate(ui: &Ui, rect: Rect, offset: f32, bar: f32, target: Target) -> Option<f64> {
    if let Target::Pattern { .. } = target {
        return None;
    }
    let first_bar = target.first_bar();
    let response = ui.interact(rect, Id::unique("piano ruler"), Sense::click_and_drag());
    let primary = ui.input(|input| input.pointer.primary_down());
    let pos = (response.interact_pointer_pos())
        .filter(|_| (response.is_pointer_button_down_on()) && (primary))?;
    let bars = ((pos.x - rect.left() + offset) / bar).max(0.0);
    Some((f64::from(first_bar) + f64::from(bars)).min(LAST))
}

/// The cursor's content x: a sequence's and a lane's at the song position less the first bar,
/// a pattern's at its playing step while it plays.
fn cursor(
    song: &Song,
    target: Target,
    scale: Scale,
    (position, playing): (f64, bool),
) -> Option<f32> {
    match target {
        Target::Sequence { .. } | Target::Lane { .. } => {
            Some((position - f64::from(target.first_bar())) as f32 * scale.zoom.bar)
        }
        Target::Pattern { uid, index } => (track(song, uid))
            .and_then(|track| playing_step(track, index, position))
            .filter(|_| playing)
            .map(|step| scale.x(step)),
    }
}

/// The shown pattern's step at a song position: the pattern playing the position's bar at
/// that bar's sixteenth, `None` while another one plays there.
// shortcut: the step comes from the score, not the module: a pattern running in its own time,
// or the one the engine goes on playing in a bar no score entry precedes, needs
// `IndicatorDesc`'s playing step, its module's stage.
fn playing_step(track: &Track, index: u8, position: f64) -> Option<i64> {
    let (playing, pattern_bar) = track.pattern_at(position as usize)?;
    let sixteenth = (position.fract() * 16.0) as i64;
    (playing == index).then_some(i64::from(pattern_bar) * 16 + sixteenth)
}

/// Each bar's name from the sequence's first bar.
fn draw_ruler(ui: &Ui, rect: Rect, offset: f32, bar: f32, sequence: &Sequence) {
    let painter = ui.painter().with_clip_rect(rect);
    let visuals = ui.visuals();
    let shown = (offset..=offset + rect.width()).into();
    let first = sequence.first_bar();
    for index in visible(shown, bar, usize::from(sequence.bars())) {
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
    use crate::app::tests::{harness, harness_with};
    use cleo_module::Midi;
    use cleo_modules::Pattern;
    use egui::{Event, Key, Modifiers, PointerButton};
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::ops::RangeInclusive;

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
        assert_eq!(key_at(0, ALL_KEYS), Some(127));
        assert_eq!(key_at(127, ALL_KEYS), Some(0));
        assert_eq!(key_at(128, ALL_KEYS), None);
        let shown = visible((0.0..=128.0 * 4.0).into(), 4.0, rows(ALL_KEYS));
        assert_eq!(shown, 0..128);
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
        let shown: Vec<_> = (visible_notes(&events, bar_12, 320))
            .map(|note| (note.tick, note.key, note.length))
            .collect();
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
        let strings = Strings::english();
        let label = |key, row, names| key_label(key, row, names, &strings);
        let percussion = Names::Percussion;
        assert_eq!(
            label(38, 10.0, percussion).as_deref(),
            Some("Acoustic Snare")
        );
        assert_eq!(label(38, 9.0, percussion), None);
        assert_eq!(label(36, 9.0, percussion).as_deref(), Some("C2"));
        assert_eq!(label(38, 10.0, Names::Keys), None);
        assert_eq!(label(0, 4.0, Names::Keys).as_deref(), Some("C-1"));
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
    /// 128 points a bar and 4 a row, 4 ticks a quarter: a tick and a sixteenth are 8 points.
    const SCALE: Scale = Scale {
        zoom: PianoZoom {
            bar: 128.0,
            row: 4.0,
        },
        per_bar: 16.0,
        keys: ALL_KEYS,
    };

    fn note(tick: u32, key: u8, length: u32) -> Note {
        Note {
            tick,
            channel: 0,
            key,
            velocity: 100,
            length,
        }
    }

    /// The content point `x` points into a tick, in a key's row.
    fn point(tick: f32, key: u8) -> Pos2 {
        pos2(tick * 8.0, (f32::from(127 - key) + 0.5) * 4.0)
    }

    #[test]
    fn move_within_a_cell_moves_nothing() {
        let cells = Cells::new(Grid::Sixteenth, SCALE);
        // A note 4 sixteenths long: its first cell is all body.
        let held = note(3, 60, 4);
        let sequence = Sequence::new(0, 4, 4, vec![held.event()]);
        let target = sequence_target();
        for step in 0..8 {
            let at = point(3.0, 60) + vec2(step as f32 + 0.5, 0.0);
            let mut view = PianoRoll::default();
            let content = Content::sequence(&sequence);
            let measures = (SCALE, cells);
            let mut editing = press(&mut view, (target, &content), measures, at, false, 0);
            editing.drag(&mut view.selection, (SCALE, cells), at + vec2(1.0, 0.0));
            let tick = if step == 7 { 4 } else { 3 };
            assert_eq!(
                editing.notes,
                [note(tick, 60, 4)],
                "pressed {step} points in"
            );
        }
    }

    fn sequence_target() -> Target {
        Target::Sequence {
            uid: NodeId(1),
            first_bar: 0,
        }
    }

    #[test]
    fn move_above_the_range_is_clamped() {
        let notes = [note(4, 120, 2), note(10, 125, 2), note(0, 60, 2)];
        let selected = HashSet::from([notes[0], notes[1]]);
        let (moved_up, now) = moved(&notes, &selected, (-20, 10), 64, ALL_KEYS);
        assert_eq!(
            moved_up,
            [note(0, 122, 2), note(6, 127, 2), notes[2]],
            "the intervals kept"
        );
        assert_eq!(now, HashSet::from([moved_up[0], moved_up[1]]));
        let (moved_late, _) = moved(&notes, &selected, (100, -130), 64, ALL_KEYS);
        assert_eq!(moved_late[..2], [note(57, 0, 2), note(63, 5, 2)]);
    }

    #[test]
    fn rectangle_holds_the_pressed_cell() {
        let cells = Cells::new(Grid::Sixteenth, SCALE);
        let notes = [note(5, 60, 1), note(9, 60, 1)];
        let press = point(5.5, 60);
        for (ticks, keys) in [(2.0, 2), (2.0, -2), (-2.0, 2), (-2.0, -2)] {
            let at = point(5.5 + ticks, 60u8.saturating_add_signed(keys));
            let framed: Vec<_> = in_rectangle(&notes, (SCALE, cells), press, at).collect();
            assert_eq!(framed, [notes[0]], "to {ticks} ticks and {keys} keys");
        }
    }

    #[test]
    fn grid_change_keeps_every_tick() {
        // 96 ticks a quarter: a sixteenth is 24 ticks, an eighth triplet 32.
        let scale = Scale::new(SCALE.zoom, 96, ALL_KEYS);
        let off_grid = note(5, 60, 30);
        let selected = HashSet::from([off_grid]);
        let sixteenth = Cells::new(Grid::Sixteenth, scale);
        let (once, now) = moved(
            &[off_grid],
            &selected,
            (sixteenth.tick(1), 0),
            1536,
            ALL_KEYS,
        );
        assert_eq!(once, [note(29, 60, 30)], "a step later, not snapped");
        let triplet = Cells::new(Grid::EighthTriplet, scale);
        let (twice, _) = moved(&once, &now, (triplet.tick(1), 0), 1536, ALL_KEYS);
        assert_eq!(twice, [note(61, 60, 30)]);
    }

    #[test]
    fn middle_of_any_note_moves_it() {
        for width in [MIN_WIDTH, 4.0, 9.0, 18.0, 60.0, 500.0] {
            let drawn = Rect::from_x_y_ranges(10.0..=10.0 + width, 0.0..=3.0);
            assert_eq!(part(drawn, drawn.center().x), Part::Body, "{width} points");
            assert_eq!(
                part(drawn, drawn.right() - 0.01),
                Part::End,
                "{width} points"
            );
            let zone = (width / 3.0).min(RESIZE);
            assert_eq!(part(drawn, drawn.right() - zone - 0.01), Part::Body);
        }
    }

    type AppHarness = egui_kittest::Harness<'static, crate::App>;

    #[test]
    fn a_drawn_curve_sets_the_lane_at_each_sixteenth_passed() {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown) = (false, false);
        (state.tab, state.piano_velocity, state.bottom.size) = (Tab::PianoRoll, false, 320.0);
        let mut harness = harness(&mut engine, state);
        let uid = harness.state_mut().model_mut().song().tracks[0].uid;
        let control = Control::Volume;
        let strip = StripId::Node(uid);
        let roll = &mut harness.state_mut().piano_roll;
        roll.show(Target::Lane { strip, control }, None);
        harness.run();
        assert_eq!(chooser(&harness), "Probe · Volume");
        let lane = harness.get_by_role_and_label(Role::Group, "Volume").rect();
        // 64 points a bar: 4 a sixteenth.
        let from = pos2(lane.left() + 1.0, lane.top() + 0.5);
        let to = pos2(lane.left() + 4.0 * 4.0 + 1.0, lane.bottom() - 0.5);
        harness.event(Event::PointerMoved(from));
        harness.event(button(from, true));
        harness.run();
        harness.event(Event::PointerMoved(to));
        harness.run();
        harness.event(button(to, false));
        harness.run();
        let model = harness.state_mut().model_mut();
        let lanes = &model.song().track(uid).lanes;
        assert_eq!(lanes[0].0, control);
        let drawn = [Some(127), Some(95), Some(64), Some(32), Some(0), None];
        assert_eq!(lanes[0].1[..6], drawn);
        assert!(model.modified());
    }

    /// A harness showing Probe's Volume lane at 64 points a bar, with Select, and its strip.
    fn lane_harness() -> (Option<cleo_engine::Engine>, AppHarness, StripId) {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown) = (false, false);
        (state.tab, state.piano_velocity, state.bottom.size) = (Tab::PianoRoll, false, 320.0);
        let mut harness = harness(&mut engine, state);
        let strip = StripId::Node(harness.state_mut().model_mut().song().tracks[0].uid);
        let roll = &mut harness.state_mut().piano_roll;
        roll.tool = Tool::Select;
        let control = Control::Volume;
        roll.show(Target::Lane { strip, control }, None);
        harness.run();
        (engine, harness, strip)
    }

    /// Select's drag over the shown lane's sixteenths `from` to `to`, 4 points each.
    fn select_sixteenths(harness: &mut AppHarness, name: &str, (from, to): (usize, usize)) {
        let lane = harness.get_by_role_and_label(Role::Group, name).rect();
        let at =
            |sixteenth: usize| pos2(lane.left() + 4.0 * sixteenth as f32 + 1.0, lane.center().y);
        harness.event(Event::PointerMoved(at(from)));
        harness.event(button(at(from), true));
        harness.run();
        harness.event(Event::PointerMoved(at(to)));
        harness.run();
        harness.event(button(at(to), false));
        harness.run();
    }

    fn lane(harness: &mut AppHarness, strip: StripId, control: Control) -> Vec<Option<u8>> {
        let song = harness.state_mut().model_mut().song();
        let lanes = control_lane::lanes(song, strip).iter();
        let mut held = lanes.filter(|(held, _)| *held == control);
        held.next().map_or_else(Vec::new, |(_, lane)| lane.to_vec())
    }

    #[test]
    fn four_sixteenths_copied_paste_into_another_lane() {
        let (_engine, mut harness, strip) = lane_harness();
        let copied = vec![Some(10), Some(20), None, Some(40)];
        let model = harness.state_mut().model_mut();
        model.set_lane(strip, Control::Volume, 0, copied.clone());
        select_sixteenths(&mut harness, "Volume", (0, 3));
        harness.event(Event::Copy);
        harness.run();
        let roll = &mut harness.state_mut().piano_roll;
        let control = Control::Pan;
        roll.show(Target::Lane { strip, control }, None);
        harness.run();
        select_sixteenths(&mut harness, "Pan", (8, 8));
        harness.event(Event::Paste("x".to_owned()));
        harness.run();
        let pan = lane(&mut harness, strip, Control::Pan);
        assert_eq!(pan[7..13], [None, Some(10), Some(20), None, Some(40), None]);
        let volume = lane(&mut harness, strip, Control::Volume);
        assert_eq!(volume[..4], copied, "copy leaves the lane");
    }

    #[test]
    fn a_cut_leaves_the_lane_holding_its_last_value() {
        let (_engine, mut harness, strip) = lane_harness();
        let entries = vec![Some(50), None, Some(60), Some(70), Some(80)];
        let model = harness.state_mut().model_mut();
        model.set_lane(strip, Control::Volume, 0, entries);
        select_sixteenths(&mut harness, "Volume", (4, 2));
        harness.event(Event::Cut);
        harness.run();
        let volume = lane(&mut harness, strip, Control::Volume);
        assert_eq!(volume[..6], [Some(50), None, None, None, None, None]);
        let model = harness.state_mut().model_mut();
        assert_eq!(
            model.copied_points(127),
            Some(vec![Some(60), Some(70), Some(80)])
        );
        assert_eq!(model.undo_name(), None, "not an undo step");
    }

    fn midi(tick: u32, midi: Midi) -> SeqEvent {
        SeqEvent {
            tick,
            kind: SeqKind::Midi(midi),
        }
    }

    const VOLUME_CC: Midi = Midi::Control {
        channel: 0,
        controller: 7,
        value: 90,
    };

    #[test]
    fn a_note_moved_leaves_the_sequences_cc_7_where_it_was() {
        let (_engine, mut harness, uid) = editing_harness();
        let events = vec![HELD.event(), midi(8, VOLUME_CC)];
        let model = harness.state_mut().model_mut();
        model.set_sequences(uid, vec![Sequence::new(0, 40, 4, events)]);
        let held = point(8.25, 60);
        gesture(&mut harness, Tool::Select, held, held);
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert_eq!(notes(&mut harness), [Note { tick: 9, ..HELD }]);
        let song = harness.state_mut().model_mut().song();
        let others = split(&song.tracks[0].sequences[0]).1;
        assert_eq!(others, [midi(8, VOLUME_CC)]);
    }

    /// `editing_harness`'s sequence with a CC 7 at tick 8, its control lane shown under the
    /// notes without the velocity lane.
    fn messages_harness() -> (Option<cleo_engine::Engine>, AppHarness, NodeId) {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown) = (false, false);
        (state.tab, state.piano_velocity, state.bottom.size) = (Tab::PianoRoll, false, 320.0);
        let mut harness = harness_with(&mut engine, state, |song| {
            let events = vec![HELD.event(), midi(8, VOLUME_CC)];
            song.tracks[0].sequences = vec![Sequence::new(0, 40, 4, events)];
        });
        let uid = harness.state_mut().model_mut().song().tracks[0].uid;
        harness.state_mut().piano_roll.show(sequence(uid, 0), None);
        harness.run();
        (engine, harness, uid)
    }

    #[test]
    fn a_drawn_bend_goes_into_the_sequence_without_a_step() {
        let (_engine, mut harness, _uid) = messages_harness();
        harness.state_mut().piano_roll.lanes.chosen = Some(Chosen::Message(Message::Bend));
        harness.run();
        let lane = harness
            .get_by_role_and_label(Role::Group, "Pitch bend")
            .rect();
        // 128 points a bar on the 1/16 grid: a cell of 8 points, a tick.
        let from = pos2(lane.left() + 1.0, lane.top() + 0.01);
        let to = pos2(lane.left() + 2.0 * 8.0 + 1.0, lane.bottom() - 0.01);
        harness.event(Event::PointerMoved(from));
        harness.event(button(from, true));
        harness.run();
        harness.event(Event::PointerMoved(to));
        harness.run();
        harness.event(button(to, false));
        harness.run();
        let model = harness.state_mut().model_mut();
        let others = split(&model.song().tracks[0].sequences[0]).1;
        let bends: Vec<(u32, u16)> = (others.iter())
            .filter_map(|event| match event.kind {
                SeqKind::Midi(Midi::PitchBend { channel: 0, value }) => Some((event.tick, value)),
                _ => None,
            })
            .collect();
        // The pointer lands within a point's fraction of the lane's edges.
        let [(0, top), (1, 8192), (2, bottom)] = bends[..] else {
            panic!("a bend at each cell passed: {bends:?}");
        };
        assert!((top > 16300) && (bottom < 80), "{bends:?}");
        assert_eq!(others[3..], [midi(8, VOLUME_CC)]);
        assert_eq!(notes(&mut harness), [HELD]);
        let model = harness.state_mut().model_mut();
        assert!(model.modified());
        assert_eq!(model.undo_name(), None, "not an undo step");
    }

    #[test]
    fn a_controller_from_the_submenu_shows_its_lane() {
        let (_engine, mut harness, _uid) = messages_harness();
        harness.get_by_label("Lane").click();
        harness.run();
        assert!(harness.query_by_label("    Controller 7").is_some(), "held");
        harness.get_by_label("    Other controller").hover();
        harness.run();
        harness.get_by_label("Controller 3").click();
        harness.run();
        assert!(
            harness
                .query_by_role_and_label(Role::Group, "Controller 3")
                .is_some()
        );
    }

    /// Probe's sequence of 40 bars at bar 1 with a note of channel 4 and velocity 77 at tick
    /// 8, key 60, 2 ticks long, shown in the piano roll; the song unmodified.
    fn editing_harness() -> (Option<cleo_engine::Engine>, AppHarness, NodeId) {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown) = (false, false);
        state.tab = Tab::PianoRoll;
        let mut harness = harness_with(&mut engine, state, |song| {
            let events = vec![HELD.event()];
            song.tracks[0].sequences = vec![Sequence::new(0, 40, 4, events)];
            song.add(cleo_modules::ModuleState::new("probe").unwrap(), "Other");
            song.tracks[1].sequences = vec![Sequence::new(0, 4, 4, Vec::new())];
        });
        let uid = harness.state_mut().model_mut().song().tracks[0].uid;
        harness.state_mut().piano_roll.show(sequence(uid, 0), None);
        harness.run();
        (engine, harness, uid)
    }

    const HELD: Note = Note {
        tick: 8,
        channel: 3,
        key: 60,
        velocity: 77,
        length: 2,
    };

    fn notes(harness: &mut AppHarness) -> Vec<Note> {
        let song = harness.state_mut().model_mut().song();
        split(&song.tracks[0].sequences[0]).0
    }

    /// The screen point of a content point.
    fn screen(harness: &AppHarness, at: Pos2) -> Pos2 {
        let grid = harness.get_by_role_and_label(Role::Grid, "Piano roll");
        grid.rect().min + at.to_vec2()
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Presses with `tool` at a content point, moves to another and releases.
    fn gesture(harness: &mut AppHarness, tool: Tool, from: Pos2, to: Pos2) {
        harness.state_mut().piano_roll.tool = tool;
        let (from, to) = (screen(harness, from), screen(harness, to));
        harness.event(Event::PointerMoved(from));
        harness.event(button(from, true));
        harness.run();
        harness.event(Event::PointerMoved(to));
        harness.run();
        harness.event(button(to, false));
        harness.run();
    }

    type Step = fn(&mut AppHarness);

    /// Drawn over three cells, moved, resized, erased, each with the notes it leaves.
    fn gestures() -> [(Step, Vec<Note>); 4] {
        let drawn = Note {
            tick: 2,
            channel: 0,
            key: 62,
            velocity: VELOCITY,
            length: 3,
        };
        let moved = Note {
            tick: 11,
            key: 61,
            ..HELD
        };
        let resized = Note { length: 4, ..moved };
        [
            (
                |harness| gesture(harness, Tool::Draw, point(2.5, 62), point(4.5, 62)),
                vec![drawn, HELD],
            ),
            (
                |harness| gesture(harness, Tool::Draw, point(8.25, 60), point(11.25, 61)),
                vec![drawn, moved],
            ),
            (
                // The moved note spans 88 to 103 points, its resize zone the last 5.
                |harness| gesture(harness, Tool::Draw, point(12.5, 61), point(14.5, 61)),
                vec![drawn, resized],
            ),
            (
                |harness| gesture(harness, Tool::Erase, point(11.25, 61), point(11.25, 61)),
                vec![drawn],
            ),
        ]
    }

    #[test]
    fn undo_restores_a_note_whole() {
        let (_engine, mut harness, _) = editing_harness();
        let mut states = vec![vec![HELD]];
        for (step, after) in gestures() {
            step(&mut harness);
            assert_eq!(notes(&mut harness), after);
            states.push(after);
        }
        for before in states.iter().rev().skip(1) {
            harness.state_mut().model_mut().undo();
            assert_eq!(&notes(&mut harness), before);
        }
    }

    #[test]
    fn redo_restores_a_note_whole() {
        let (_engine, mut harness, _) = editing_harness();
        let mut states = Vec::new();
        for (step, after) in gestures() {
            step(&mut harness);
            states.push(after);
        }
        let model = harness.state_mut().model_mut();
        for _ in &states {
            model.undo();
        }
        for after in states {
            harness.state_mut().model_mut().redo();
            assert_eq!(notes(&mut harness), after);
        }
    }

    #[test]
    fn every_piano_roll_edit_marks_the_song_modified() {
        let held = point(8.25, 60);
        let edits: [(&str, Step); 6] = [
            ("Draw 1 note", |harness| {
                gesture(harness, Tool::Draw, point(2.5, 62), point(4.5, 62));
            }),
            ("Move 1 note", |harness| {
                gesture(harness, Tool::Draw, point(8.25, 60), point(8.25, 50));
            }),
            ("Resize 1 note", |harness| {
                gesture(harness, Tool::Draw, point(9.75, 60), point(20.0, 60));
            }),
            ("Delete 1 note", |harness| {
                gesture(harness, Tool::Erase, point(0.5, 60), point(9.0, 60));
            }),
            ("Set velocity of 1 note", |harness| {
                let lane = harness
                    .get_by_role_and_label(Role::Group, "Velocity")
                    .rect();
                let grid = harness
                    .get_by_role_and_label(Role::Grid, "Piano roll")
                    .rect();
                let top = velocity::HEIGHT * (1.0 - f32::from(HELD.velocity) / 127.0);
                let from = pos2(grid.left() + 8.0 * 8.0 + 1.0, lane.top() + top + 1.0);
                harness.event(Event::PointerMoved(from));
                harness.event(button(from, true));
                harness.run();
                let to = from - vec2(0.0, 10.0);
                harness.event(Event::PointerMoved(to));
                harness.run();
                harness.event(button(to, false));
                harness.run();
                assert_eq!(notes(harness)[0].velocity, HELD.velocity + 10);
            }),
            ("Delete 1 note", |harness| {
                harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
                harness.key_press(Key::Delete);
                harness.run();
            }),
        ];
        for (name, edit) in edits {
            let (_engine, mut harness, _) = editing_harness();
            // A click on the note selects it, focuses the view and edits nothing.
            gesture(&mut harness, Tool::Draw, held, held);
            let model = harness.state_mut().model_mut();
            assert!(!model.modified(), "{name}: unmodified first");
            edit(&mut harness);
            let model = harness.state_mut().model_mut();
            assert!(model.modified(), "{name}");
            let label = crate::tool_bar::undo_label(&Strings::english(), model);
            assert_eq!(label, format!("Undo {name}"));
        }
    }

    #[test]
    fn selection_clears_on_another_track() {
        let (_engine, mut harness, uid) = editing_harness();
        let held = point(8.25, 60);
        gesture(&mut harness, Tool::Select, held, held);
        assert_eq!(harness.state().piano_roll.selection, HashSet::from([HELD]));
        let other = harness.state_mut().model_mut().song().tracks[1].uid;
        harness
            .state_mut()
            .piano_roll
            .show(sequence(other, 0), None);
        harness.run();
        assert!(harness.state().piano_roll.selection.is_empty());
        harness.state_mut().piano_roll.show(sequence(uid, 0), None);
        harness.run();
        assert!(
            harness.state().piano_roll.selection.is_empty(),
            "not restored"
        );
    }

    fn notes_of(harness: &mut AppHarness, track: usize) -> Vec<Note> {
        let song = harness.state_mut().model_mut().song();
        split(&song.tracks[track].sequences[0]).0
    }

    #[test]
    fn paste_undo_acts_on_the_sequence_pasted_into() {
        let (_engine, mut harness, uid) = editing_harness();
        let held = point(8.25, 60);
        gesture(&mut harness, Tool::Select, held, held);
        harness.event(Event::Copy);
        harness.run();
        let other = harness.state_mut().model_mut().song().tracks[1].uid;
        harness
            .state_mut()
            .piano_roll
            .show(sequence(other, 0), None);
        harness.run();
        harness.event(Event::Paste("x".to_owned()));
        harness.run();
        let pasted = Note { tick: 0, ..HELD };
        assert_eq!(
            notes_of(&mut harness, 1),
            [pasted],
            "at the view's first cell"
        );
        harness.state_mut().piano_roll.show(sequence(uid, 0), None);
        harness.run();
        harness.state_mut().model_mut().undo();
        assert_eq!(notes_of(&mut harness, 1), []);
        assert_eq!(notes_of(&mut harness, 0), [HELD], "the shown one untouched");
        harness.state_mut().model_mut().redo();
        assert_eq!(notes_of(&mut harness, 1), [pasted]);
        assert_eq!(notes_of(&mut harness, 0), [HELD]);
    }

    /// Track 0's notes replaced by `held`, all selected.
    fn holding(harness: &mut AppHarness, uid: NodeId, held: &[Note]) {
        let events = held.iter().map(|note| note.event()).collect();
        let model = harness.state_mut().model_mut();
        model.set_sequences(uid, vec![Sequence::new(0, 40, 4, events)]);
        let app = harness.state_mut();
        let song = app.model_mut().song().clone();
        app.piano_roll.select_all(&song);
        harness.run();
    }

    #[test]
    fn selection_text_counts_its_notes_keys_and_bar() {
        let (_engine, mut harness, uid) = editing_harness();
        let grid = |harness: &AppHarness| {
            let node = harness.get_by_role_and_label(Role::Grid, "Piano roll");
            node.accesskit_node().value().clone()
        };
        assert_eq!(grid(&harness), None);
        holding(
            &mut harness,
            uid,
            &[note(16, 48, 1), note(20, 55, 1), note(30, 52, 1)],
        );
        assert_eq!(grid(&harness).as_deref(), Some("3 notes, C3 to G3, bar 2"));
        holding(&mut harness, uid, &[HELD]);
        assert_eq!(grid(&harness).as_deref(), Some("1 note, C4, bar 1"));
    }

    #[test]
    fn shift_up_moves_the_selection_an_octave_clamped() {
        let (_engine, mut harness, uid) = editing_harness();
        let held = point(8.25, 60);
        gesture(&mut harness, Tool::Select, held, held);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
        harness.run();
        assert_eq!(notes(&mut harness), [Note { key: 72, ..HELD }]);
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert_eq!(
            notes(&mut harness),
            [Note {
                tick: 9,
                key: 72,
                ..HELD
            }],
            "a cell"
        );
        holding(&mut harness, uid, &[note(4, 120, 2), note(10, 125, 2)]);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
        harness.run();
        assert_eq!(notes(&mut harness), [note(4, 122, 2), note(10, 127, 2)]);
    }

    #[test]
    fn enter_on_an_empty_cell_adds_a_selected_note() {
        let (_engine, mut harness, _) = editing_harness();
        let held = point(8.25, 60);
        gesture(&mut harness, Tool::Select, held, held);
        let empty = screen(&harness, point(2.5, 62));
        harness.event(Event::PointerMoved(empty));
        harness.key_press(Key::Enter);
        harness.run();
        let drawn = Note {
            tick: 2,
            channel: 0,
            key: 62,
            velocity: VELOCITY,
            length: 1,
        };
        assert_eq!(notes(&mut harness), [drawn, HELD]);
        assert_eq!(harness.state().piano_roll.selection, HashSet::from([drawn]));
        harness.event(Event::PointerMoved(screen(&harness, held)));
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(notes(&mut harness).len(), 2, "not on a note");
    }

    #[test]
    fn a_drag_past_the_left_edge_scrolls() {
        let (_engine, mut harness, uid) = editing_harness();
        harness
            .state_mut()
            .piano_roll
            .show(sequence(uid, 0), Some(10));
        harness.run();
        let scrolled = harness.state().piano_roll.offset.x;
        assert_eq!(scrolled, 10.0 * 128.0);
        let from = screen(&harness, point(10.0 * 16.0 + 2.5, 62));
        // Over the key column.
        let to = pos2(from.x - 30.0, from.y);
        harness.event(Event::PointerMoved(from));
        harness.event(button(from, true));
        harness.run();
        harness.event(Event::PointerMoved(to));
        harness.run_steps(4);
        harness.event(button(to, false));
        harness.run();
        assert!(harness.state().piano_roll.offset.x < scrolled);
    }

    #[test]
    fn key_sounds_while_pressed() {
        let (mut engine, mut harness, _) = editing_harness();
        let key = screen(&harness, point(0.0, 60)) - vec2(KEYS / 2.0, 0.0);
        // A UI frame, then a block of the engine: whether the Probe track sounds at its end.
        let mut sounds = |harness: &mut AppHarness| {
            harness.run();
            let mut outputs = [[0.0; 256]; 2];
            let mut outputs: Vec<&mut [f32]> = outputs.iter_mut().map(|o| &mut o[..]).collect();
            let engine = engine.as_mut().expect("the harness keeps the engine");
            engine.process(&[], &mut outputs, 256, std::time::Instant::now());
            outputs[0][255] != 0.0
        };
        harness.event(Event::PointerMoved(key));
        assert!(!sounds(&mut harness), "silent before the press");
        harness.event(button(key, true));
        assert!(sounds(&mut harness), "on at the press");
        harness.event(button(key, false));
        assert!(!sounds(&mut harness), "off at the release");
        harness.event(button(key, true));
        // Past the original's 1 s note, which the first click's timer ended early.
        for _ in 0..200 {
            assert!(sounds(&mut harness), "the second click sounds while held");
        }
        harness.event(button(key, false));
        assert!(!sounds(&mut harness), "off at the second release");
    }

    /// A drum machine's pattern: three named lines, each hit kept whole.
    struct Lines(Vec<PatternNote>);

    impl Lines {
        fn take(&mut self, (step, key): (u16, u8)) -> Option<PatternNote> {
            let at = (self.0.iter()).position(|note| (note.step, note.key) == (step, key))?;
            Some(self.0.remove(at))
        }
    }

    impl PatternNotes for Lines {
        fn notes(&self) -> Vec<PatternNote> {
            let mut notes = self.0.clone();
            notes.sort_by_key(|note| (note.step, note.key));
            notes
        }

        fn steps(&self) -> u16 {
            16
        }

        fn keys(&self) -> RangeInclusive<u8> {
            0..=2
        }

        fn names(&self) -> Option<&'static [&'static str]> {
            Some(&["Kick", "Snare", "Hat"])
        }

        fn add(&mut self, note: PatternNote) {
            self.take((note.step, note.key));
            self.0.push(note);
        }

        fn move_note(&mut self, from: (u16, u8), (step, key): (u16, u8)) {
            if let Some(note) = self.take(from) {
                self.add(PatternNote { step, key, ..note });
            }
        }

        fn resize(&mut self, at: (u16, u8), length: u16) {
            if let Some(note) = self.take(at) {
                self.add(PatternNote { length, ..note });
            }
        }

        fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
            if let Some(note) = self.take(at) {
                self.add(PatternNote { velocity, ..note });
            }
        }

        fn delete(&mut self, at: (u16, u8)) {
            self.take(at);
        }
    }

    fn hit(step: u16, key: u8, velocity: u8, flags: u8) -> PatternNote {
        PatternNote {
            step,
            key,
            length: 1,
            velocity,
            flags,
        }
    }

    #[test]
    fn a_drum_lines_name_shows_from_a_row_height_of_10_points() {
        let content = Content::pattern(&Lines(Vec::new()));
        let names = content.names(None);
        let strings = Strings::english();
        assert_eq!(
            key_label(1, 10.0, names, &strings).as_deref(),
            Some("Snare")
        );
        assert_eq!(key_label(1, 9.0, names, &strings), None);
        assert_eq!(key_label(0, 9.0, names, &strings), None, "no C's name");
        let zoom = *content.zoom(&mut UiState::default());
        assert_eq!((zoom.bar, zoom.row), (512.0, 16.0));
    }

    #[test]
    fn hits_moved_onto_each_other_keep_their_values() {
        let mut lines = Lines(vec![hit(0, 1, 90, 1), hit(1, 1, 60, 0), hit(5, 2, 30, 0)]);
        let content = Content::pattern(&lines);
        let (before, _) = split(&content.sequence);
        let selected = (before.iter().copied())
            .filter(|note| note.key == 1)
            .collect();
        let (after, _) = moved(&before, &selected, (1, 0), content.ticks, content.keys);
        write(&mut lines, &before, &after);
        assert_eq!(
            lines.notes(),
            [hit(1, 1, 90, 1), hit(2, 1, 60, 0), hit(5, 2, 30, 0)]
        );
        let (after, _) = moved(&before, &selected, (-1, 5), content.ticks, content.keys);
        let mut lines = Lines(vec![hit(0, 1, 90, 1), hit(1, 1, 60, 0), hit(5, 2, 30, 0)]);
        write(&mut lines, &before, &after);
        assert_eq!(
            lines.notes(),
            [hit(0, 2, 90, 1), hit(1, 2, 60, 0), hit(5, 2, 30, 0)],
            "clamped to the top line"
        );
    }

    /// Probe's pattern 0 holding key 60 at step 8, shown in the piano roll; the song unmodified.
    fn pattern_harness() -> (Option<cleo_engine::Engine>, AppHarness, NodeId) {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown) = (false, false);
        state.tab = Tab::PianoRoll;
        let mut harness = harness_with(&mut engine, state, |song| {
            let mut steps = [None; 16];
            steps[8] = Some(60);
            song.tracks[0].module.set_pattern(0, Pattern::Probe(steps));
        });
        let uid = harness.state_mut().model_mut().song().tracks[0].uid;
        let target = Target::Pattern { uid, index: 0 };
        harness.state_mut().piano_roll.show(target, None);
        harness.run();
        (engine, harness, uid)
    }

    fn probe_steps(harness: &mut AppHarness) -> [Option<u8>; 16] {
        let song = harness.state_mut().model_mut().song();
        let Some(Pattern::Probe(steps)) = song.tracks[0].module.pattern(0) else {
            panic!("Probe has patterns");
        };
        steps
    }

    /// A content point of a pattern at 512 points a bar and 8 a row: a step is 32 points.
    fn step_point(step: f32, key: u8) -> Pos2 {
        pos2(step * 32.0, (f32::from(127 - key) + 0.5) * 8.0)
    }

    #[test]
    fn a_patterns_undo_restores_a_note_whole() {
        let (_engine, mut harness, _) = pattern_harness();
        let with = |held: &[(usize, u8)]| {
            let mut steps = [None; 16];
            for &(step, key) in held {
                steps[step] = Some(key);
            }
            steps
        };
        let (empty, moved) = (step_point(2.5, 62), step_point(11.5, 61));
        let gestures = [
            (
                Tool::Draw,
                empty,
                step_point(4.5, 62),
                with(&[(2, 62), (8, 60)]),
            ),
            (
                Tool::Draw,
                step_point(8.5, 60),
                moved,
                with(&[(2, 62), (11, 61)]),
            ),
            (Tool::Erase, moved, moved, with(&[(2, 62)])),
        ];
        let mut states = vec![probe_steps(&mut harness)];
        for (tool, from, to, after) in gestures {
            gesture(&mut harness, tool, from, to);
            assert_eq!(probe_steps(&mut harness), after, "{tool:?}");
            states.push(after);
        }
        assert!(harness.state_mut().model_mut().modified());
        for before in states.iter().rev().skip(1) {
            harness.state_mut().model_mut().undo();
            assert_eq!(&probe_steps(&mut harness), before);
        }
    }

    /// The ruler's middle above a content x of the shown target.
    fn ruler_point(harness: &AppHarness, x: f32) -> Pos2 {
        let grid = harness.get_by_role_and_label(Role::Grid, "Piano roll");
        let top = grid.rect().min.y + harness.state().piano_roll.offset.y;
        pos2(grid.rect().min.x + x, top - RULER / 2.0)
    }

    fn click(harness: &mut AppHarness, pos: Pos2) {
        harness.event(Event::PointerMoved(pos));
        harness.event(button(pos, true));
        harness.run();
        harness.event(button(pos, false));
        harness.run();
    }

    #[test]
    fn pattern_cursor_runs_in_the_patterns_time() {
        let mut song = Song::new(125);
        song.add(cleo_modules::ModuleState::new("probe").unwrap(), "Probe");
        let track = &mut song.tracks[0];
        track.pattern_score[2] = Some(3);
        assert_eq!(
            playing_step(track, 3, 5.5),
            Some(8),
            "a one-bar pattern from bar 2"
        );
        assert_eq!(playing_step(track, 0, 5.5), None, "another pattern plays");
        assert_eq!(playing_step(track, 3, 1.5), None, "before the entry");

        let (mut engine, mut harness, _) = pattern_harness();
        crate::app::tests::process(&mut engine);
        let pressed = ruler_point(&harness, 200.0);
        click(&mut harness, pressed);
        crate::app::tests::process(&mut engine);
        let transport = harness.state_mut().model_mut().remote().transport();
        assert_eq!(transport.position(), 0.0, "a pattern's ruler moves nothing");

        let (mut engine, mut harness, uid) = sequences_harness(&[3]);
        harness.state_mut().state_mut().tab = Tab::PianoRoll;
        harness.state_mut().piano_roll.show(sequence(uid, 3), None);
        harness.run();
        let bar = harness.state().state().piano_sequence.bar;
        let pressed = ruler_point(&harness, 1.5 * bar);
        click(&mut harness, pressed);
        crate::app::tests::process(&mut engine);
        let transport = harness.state_mut().model_mut().remote().transport();
        assert!(
            (transport.position() - 4.5).abs() < 1e-3,
            "the first bar added"
        );
    }
}
