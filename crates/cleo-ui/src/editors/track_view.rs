//! The central panel: the song's tracks against its bars.

use super::{
    MIN_WIDTH, Zoom, ZoomWheel, draw_cursor, edge_scroll, row_height, visible, zoom_buttons,
    zoomed_offset,
};
use crate::dialogs::{self, Buttons, bar_name};
use crate::shortcuts::Action;
use crate::state::UiState;
use crate::theme::palette;
use crate::tool_bar::{COLOURS, LAST, colour_key, key_title, static_item};
use crate::widgets::{self, Axis, METER_RANGE, Param, Size, pattern_name};
use crate::{Strings, keys, mixer};
use cleo_engine::{
    BARS, Command, Control, Lane, NodeId, PatternScore, SeqKind, Sequence, StripControl, StripId,
    StripSettings, TEMPO,
};
pub(crate) use cleo_model::clipboard::Row;
use cleo_model::{Colour, ImportedKey, Job, JobId, Loop, Model, Overview, SampleWorker, Song};
use cleo_module::{Kind, SampleData};
use cleo_modules::{MemoriaEntry, MemoriaState, ModuleState, PatternNote};
use egui::{
    Align, Align2, Button, Color32, ComboBox, Context, FontId, Id, Label, Layout, Painter,
    PointerButton, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2, WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;
use std::sync::Arc;

/// The track headers' width.
pub(crate) const HEADER: f32 = 100.0;
const LOOP_BAR: f32 = 8.0;
const RULER: f32 = 18.0;
const OVERVIEW: f32 = 15.0;
/// A cell is `10 × zoom` points wide.
pub(crate) const ZOOM: (u8, u8) = (2, 15);
pub(crate) const ROWS: (f32, f32) = (15.0, 150.0);
/// The least cell that shows its notes or curve.
const PREVIEW: Vec2 = vec2(20.0, 30.0);
/// A changed cell's outline, in seconds.
const CHANGED: f64 = 0.8;
const SIXTEENTHS: usize = 16;
/// A cell wide enough for each bar's name on the ruler.
const BAR_NAMES: f32 = 40.0;
/// The width of a loop end's triangle.
const LOOP_END: f32 = 8.0;

/// The song's tracks in its order, then Beatrice, then the master.
pub(crate) fn rows(song: &Song) -> Vec<Row> {
    let tracks = song.tracks.iter().map(|track| Row::Track(track.uid));
    tracks.chain([Row::Beatrice, Row::Master]).collect()
}

fn row_name(song: &Song, strings: &Strings, row: Row) -> String {
    match row {
        Row::Track(uid) => song.track(uid).name.clone(),
        Row::Beatrice => strings.get(keys::BEATRICE),
        Row::Master => strings.get(keys::MASTER),
    }
}

/// The rectangle of rows and bars between the pressed cell and the last one, every cell
/// between them included in every direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TrackSelection {
    anchor: (Row, usize),
    head: (Row, usize),
}

impl TrackSelection {
    /// Every bar of the row.
    pub(crate) fn row(row: Row) -> Self {
        Self {
            anchor: (row, 0),
            head: (row, BARS - 1),
        }
    }

    /// Every bar of every row from the first.
    pub(crate) fn all(rows: &[Row]) -> Self {
        Self {
            anchor: (rows[0], 0),
            head: (rows[rows.len() - 1], BARS - 1),
        }
    }

    /// The rows' indices in `rows` and the bars; `None` once a selected row is gone.
    pub(crate) fn ranges(
        &self,
        rows: &[Row],
    ) -> Option<(RangeInclusive<usize>, RangeInclusive<usize>)> {
        let index = |row| rows.iter().position(|&at| at == row);
        let (first, last) = (index(self.anchor.0)?, index(self.head.0)?);
        let (start, end) = (self.anchor.1, self.head.1);
        Some((
            first.min(last)..=first.max(last),
            start.min(end)..=start.max(end),
        ))
    }

    /// Moved by `down` rows and `right` bars, as far as the rectangle stays in the view.
    pub(crate) fn moved(&self, rows: &[Row], down: isize, right: isize) -> Option<Self> {
        let (tracks, bars) = self.ranges(rows)?;
        let step = |by: isize, range: &RangeInclusive<usize>, count: usize| {
            by.clamp(
                -range.start().cast_signed(),
                (count - 1 - range.end()).cast_signed(),
            )
        };
        let (down, right) = (step(down, &tracks, rows.len()), step(right, &bars, BARS));
        let at = |(row, bar): (Row, usize)| {
            let index = rows
                .iter()
                .position(|&at| at == row)
                .expect("a selected row");
            (
                rows[index.strict_add_signed(down)],
                bar.strict_add_signed(right),
            )
        };
        Some(Self {
            anchor: at(self.anchor),
            head: at(self.head),
        })
    }

    /// "Probe, bars 5–8 of 2 tracks", bars counted from 1.
    pub(crate) fn text(&self, song: &Song, strings: &Strings, rows: &[Row]) -> Option<String> {
        let (tracks, bars) = self.ranges(rows)?;
        let name = row_name(song, strings, rows[*tracks.start()]);
        Some(strings.format(
            keys::TRACK_SELECTION,
            &[
                ("name", name.into()),
                ("first", (bars.start() + 1).into()),
                ("last", (bars.end() + 1).into()),
                ("bars", bars.count().into()),
                ("tracks", tracks.count().into()),
            ],
        ))
    }

    /// The selected tracks (not Beatrice or the master) and bars.
    pub(crate) fn tracks(&self, rows: &[Row]) -> Option<(Vec<NodeId>, RangeInclusive<usize>)> {
        let (tracks, bars) = self.ranges(rows)?;
        let uids = (rows[tracks].iter())
            .filter_map(|&row| match row {
                Row::Track(uid) => Some(uid),
                Row::Beatrice | Row::Master => None,
            })
            .collect();
        Some((uids, bars))
    }

    fn contains(&self, rows: &[Row], (row, bar): (Row, usize)) -> bool {
        let index = rows.iter().position(|&at| at == row);
        self.ranges(rows).is_some_and(|(tracks, bars)| {
            (index.is_some_and(|index| tracks.contains(&index))) && (bars.contains(&bar))
        })
    }

    /// The selected rows' strips (Beatrice has none) and bars, the end not included.
    pub(crate) fn stems(&self, rows: &[Row]) -> Option<(Vec<StripId>, u16, u16)> {
        let (tracks, bars) = self.ranges(rows)?;
        let strips = (rows[tracks].iter())
            .filter_map(|&row| match row {
                Row::Track(uid) => Some(StripId::Node(uid)),
                Row::Beatrice => None,
                Row::Master => Some(StripId::Master),
            })
            .collect();
        Some((strips, *bars.start() as u16, *bars.end() as u16 + 1))
    }
}

/// What a bar's cell shows.
#[derive(Debug, PartialEq)]
pub(crate) struct Cell<'s> {
    pub(crate) colour: Option<Colour>,
    /// Sixteenths played, 16 a whole bar.
    pub(crate) length: u8,
    pub(crate) muted: bool,
    pub(crate) label: Option<String>,
    /// A sequence starts at the bar.
    pub(crate) starts: bool,
    pub(crate) content: Content<'s>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Content<'s> {
    Empty,
    Sequence(&'s Sequence),
    /// The playing pattern's key range and its notes starting in the bar.
    Pattern(RangeInclusive<u8>, Vec<PatternNote>),
    /// Memoria's takes, each one's steps, and the bar's entries.
    Take(
        &'s BTreeMap<u32, u32>,
        &'s [Option<MemoriaEntry>; SIXTEENTHS],
    ),
    /// The track's first lane with entries.
    Lane(&'s Lane),
}

/// The bar's cell by the precedence of a sequence, the pattern's notes, Memoria's takes, the
/// first lane.
pub(crate) fn cell(song: &Song, row: Row, bar: usize) -> Cell<'_> {
    let length = song.transport.timeline.bar_lengths[bar];
    match row {
        Row::Track(uid) => {
            let track = song.track(uid);
            let sequence = sequence_at(&track.sequences, bar);
            let starts = sequence.is_some_and(|sequence| usize::from(sequence.first_bar()) == bar);
            // A sequence hides the pattern under it.
            let label = match (starts, sequence) {
                (true, _) => Some("MIDI".to_owned()),
                (false, None) if track.module.module_type().uses_patterns => {
                    pattern_label(&track.pattern_score, bar)
                }
                (false, _) => None,
            };
            let muted = track.mute_score[bar];
            let pattern = (track.pattern_notes(bar)).filter(|(_, notes)| !notes.is_empty());
            let take = match &track.module {
                ModuleState::Memoria(state) => taken(state, bar),
                _ => None,
            };
            let content = match (muted, sequence, pattern, take, first_lane(&track.lanes)) {
                (true, ..) | (false, None, None, None, None) => Content::Empty,
                (false, Some(sequence), ..) => Content::Sequence(sequence),
                (false, None, Some((keys, notes)), ..) => Content::Pattern(keys, notes),
                (false, None, None, Some(take), _) => take,
                (false, None, None, None, Some(lane)) => Content::Lane(lane),
            };
            Cell {
                colour: track.colours[bar],
                length,
                muted,
                label,
                starts,
                content,
            }
        }
        Row::Beatrice => Cell {
            colour: None,
            length,
            muted: false,
            label: pattern_label(&song.beatrice.score, bar),
            starts: false,
            content: Content::Empty,
        },
        Row::Master => Cell {
            colour: None,
            length,
            muted: false,
            label: song.transport.timeline.bar_tempos[bar].map(|tempo| tempo.to_string()),
            starts: false,
            content: first_lane(&song.master.lanes).map_or(Content::Empty, Content::Lane),
        },
    }
}

/// The sequence playing the bar.
pub(crate) fn sequence_at(sequences: &[Sequence], bar: usize) -> Option<&Sequence> {
    sequences.iter().find(|sequence| {
        let first = usize::from(sequence.first_bar());
        (first..first + usize::from(sequence.bars())).contains(&bar)
    })
}

/// Memoria's bar; `None` where no entry names a take.
fn taken(state: &MemoriaState, bar: usize) -> Option<Content<'_>> {
    let entries = state.score.get(&u16::try_from(bar).ok()?)?;
    let named = |entry: &MemoriaEntry| state.takes.contains_key(&entry.take);
    (entries.iter().flatten().any(named)).then_some(Content::Take(&state.takes, entries))
}

/// The first lane with entries.
fn first_lane<C>(lanes: &[(C, Box<Lane>)]) -> Option<&Lane> {
    lanes.first().map(|(_, lane)| &**lane)
}

/// The pattern's name where an entry starts it; an entry continuing it shows none.
fn pattern_label(score: &PatternScore, bar: usize) -> Option<String> {
    let pattern = score[bar]?;
    let before = score[..bar].iter().rev().find_map(|&entry| entry);
    (before != Some(pattern)).then(|| pattern_name(pattern))
}

/// What a change of the cell changes; a sequence's notes by their count.
fn signature(cell: &Cell, bar: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    (cell.colour.map(|colour| colour as u8)).hash(&mut hasher);
    (cell.length, cell.muted, &cell.label, cell.starts).hash(&mut hasher);
    match cell.content {
        Content::Empty => 0.hash(&mut hasher),
        Content::Sequence(sequence) => {
            (
                sequence.first_bar(),
                sequence.bars(),
                sequence.events().len(),
            )
                .hash(&mut hasher);
        }
        Content::Pattern(ref keys, ref notes) => (keys, notes).hash(&mut hasher),
        Content::Take(_, entries) => entries.hash(&mut hasher),
        Content::Lane(lane) => lane[bar * SIXTEENTHS..][..SIXTEENTHS].hash(&mut hasher),
    }
    hasher.finish()
}

/// The waveform overview of each song sample a Memoria take names, with the data it was made
/// of, kept up to date by [`update`](Self::update) on the sample worker.
#[derive(Default)]
pub(crate) struct Overviews {
    held: BTreeMap<u32, (Arc<SampleData>, Overview)>,
    /// The overview jobs under way: the sample and the data each reads.
    asked: BTreeMap<JobId, (u32, Arc<SampleData>)>,
}

impl Overviews {
    /// Asks for the overview of each named sample whose data it lacks, keeping the one before
    /// drawn until it comes, and drops the others; true while jobs are under way.
    pub(crate) fn update(&mut self, song: &Song, worker: &mut SampleWorker) -> bool {
        let named: BTreeSet<u32> = (song.tracks.iter())
            .filter_map(|track| match &track.module {
                ModuleState::Memoria(state) => Some(state.takes.keys().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        let current = |id: &u32| song.samples.get(id).map(|sample| &sample.data);
        self.held.retain(|id, _| named.contains(id));
        self.asked.retain(|&job, (id, data)| {
            let wanted =
                named.contains(id) && current(id).is_some_and(|now| Arc::ptr_eq(now, data));
            if !wanted {
                worker.cancel(job);
            }
            wanted
        });
        for id in named {
            let Some(data) = current(&id) else { continue };
            let held = (self.held.get(&id)).is_some_and(|(held, _)| Arc::ptr_eq(held, data));
            let asked = (self.asked.values()).any(|(_, asked)| Arc::ptr_eq(asked, data));
            if held || asked {
                continue;
            }
            if data.frames() == 0 {
                // A decoding file's frames grow it.
                self.held
                    .insert(id, (Arc::clone(data), Overview::default()));
            } else {
                let job = worker.submit(Job::Overview(Arc::clone(data)));
                self.asked.insert(job, (id, Arc::clone(data)));
            }
        }
        !self.asked.is_empty()
    }

    /// An overview job's result; one no longer asked for is dropped.
    pub(crate) fn done(&mut self, job: JobId, overview: Overview) {
        if let Some((id, data)) = self.asked.remove(&job) {
            self.held.insert(id, (data, overview));
        }
    }

    /// The next frames of the sample's decoding file.
    pub(crate) fn grow(&mut self, id: u32, frames: &[Vec<f32>]) {
        if let Some((_, overview)) = self.held.get_mut(&id) {
            overview.push(frames, |x| x);
        }
    }
}

/// The view's own state: the scroll, the zoom wheel, the cells seen, the takes' overviews.
#[derive(Default)]
pub(crate) struct TrackView {
    pub(crate) offset: Vec2,
    wheel: ZoomWheel,
    /// Each drawn cell's signature and when it last changed.
    seen: HashMap<(Row, usize), (u64, f64)>,
    drag: Option<Drag>,
    /// The frame time of the last edge scroll, while a drag is past the lanes' edge.
    edge: Option<f64>,
    /// The view pages after the play position.
    pub(crate) follow: bool,
    pub(crate) overviews: Overviews,
}

impl TrackView {
    /// A new song's cells are not changes, and the old song's overviews are not its.
    pub(crate) fn forget_song(&mut self) {
        self.seen.clear();
        self.overviews = Overviews::default();
    }

    /// The seconds the cell's outline still shows, when it changed lately.
    fn changed(&mut self, row: Row, bar: usize, signature: u64, now: f64) -> Option<f64> {
        let seen = self
            .seen
            .entry((row, bar))
            .or_insert((signature, f64::NEG_INFINITY));
        if seen.0 != signature {
            *seen = (signature, now);
        }
        let left = CHANGED - (now - seen.1);
        (left > 0.0).then_some(left)
    }
}

/// The view's gesture under way, until its release.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A press in the lanes extending the selection.
    Select,
    /// A press on the ruler moving the cursor.
    Locate,
    /// A right press on the ruler extending the column selection.
    Columns,
    /// The loop bar's, with the loop's ends as last dragged, in bars.
    Loop(LoopDrag, (f32, f32)),
}

/// A loop being dragged, in bars from the song's start.
#[derive(Clone, Copy, Debug, PartialEq)]
enum LoopDrag {
    /// Between a fixed end and the pointer: an end's drag, or a new loop from the press.
    Ends { fixed: f32 },
    /// The whole loop by the pointer's travel from `grab`.
    Move { start: f32, length: f32, grab: f32 },
}

impl LoopDrag {
    /// The loop's ends with the pointer at bar `at`, within the song.
    fn ends(self, at: f32) -> (f32, f32) {
        let song = BARS as f32;
        match self {
            Self::Ends { fixed } => {
                let at = at.clamp(0.0, song);
                (fixed.min(at), fixed.max(at))
            }
            Self::Move {
                start,
                length,
                grab,
            } => {
                let start = (start + at - grab).clamp(0.0, song - length);
                (start, start + length)
            }
        }
    }
}

/// Each end at the nearest bar, the loop at least one bar and within the song.
fn snapped((start, end): (f32, f32)) -> (u16, u16) {
    let song = BARS as u16;
    let start = (start.round() as u16).min(song - 1);
    (start, (end.round() as u16).clamp(start + 1, song))
}

/// What the view's gestures ask of the app.
pub(crate) struct Shown {
    /// A selection gesture ended, which focuses the view.
    pub(crate) focused: bool,
    /// The track a header selected, for the rack.
    pub(crate) picked: Option<NodeId>,
    /// A context menu item the app carries out.
    pub(crate) asked: Option<Asked>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// The piano roll shows the sequence or the pattern playing the track's bar.
    Edit {
        uid: NodeId,
        bar: u16,
    },
    Set(BarValue),
    /// Copy, Cut or Paste.
    Clipboard(Action),
    ExportRange,
    /// Create MIDI sequence, or with `convert` Convert to MIDI.
    NewSequence {
        convert: bool,
    },
    /// Begin or end static recording.
    Static,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BarValue {
    Tempo,
    Length,
}

/// `selected` is the rack's selection.
pub(crate) fn show(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    view: &mut TrackView,
    state: &mut UiState,
    selection: &mut Option<TrackSelection>,
    selected: Option<NodeId>,
) -> Shown {
    let full = ui.available_rect_before_wrap();
    let bottom = ui.spacing().interact_size.y;
    let top = full.top() + LOOP_BAR + RULER;
    let lanes = Rect::from_min_max(
        pos2(full.left() + HEADER, top),
        pos2(full.right(), full.bottom() - bottom),
    );
    let (scroll_to, overview, position) = scroll(ui, model, strings, view, state, lanes, full);
    let rows = rows(model.song());
    let size = vec2(cell_width(state), state.row_height);
    let song = model.song();
    let now = ui.input(|input| input.time);
    let mut area = ScrollArea::both()
        .id_salt("track lanes")
        .auto_shrink([false, false]);
    if let Some(offset) = scroll_to {
        area = area.scroll_offset(offset);
    }
    let output = ui.scope_builder(UiBuilder::new().max_rect(lanes), |ui| {
        area.show_viewport(ui, |ui, viewport| {
            let content = vec2(BARS as f32 * size.x, rows.len() as f32 * size.y);
            let (rect, response) = ui.allocate_exact_size(content, Sense::click_and_drag());
            let released = select(ui, &response, rect, size, &rows, view, selection);
            let text = selection.and_then(|selection| selection.text(song, strings, &rows));
            response.widget_info(|| WidgetInfo {
                current_text_value: text.clone(),
                ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::TRACKS))
            });
            let response = response.clone();
            let painter = ui.painter();
            painter.rect_filled(painter.clip_rect(), 0.0, ui.visuals().extreme_bg_color);
            let bars = visible(viewport.x_range(), size.x, BARS);
            for index in visible(viewport.y_range(), size.y, rows.len()) {
                let row = rows[index];
                for bar in bars.clone() {
                    let min = rect.min + vec2(bar as f32 * size.x, index as f32 * size.y);
                    let cell = cell(song, row, bar);
                    let changed = view.changed(row, bar, signature(&cell, bar), now);
                    if let Some(left) = changed {
                        ui.ctx().request_repaint_after_secs(left as f32);
                    }
                    let shown = Rect::from_min_size(min, size);
                    let clipped = painter.with_clip_rect(shown.intersect(painter.clip_rect()));
                    let changed = changed.is_some();
                    draw_cell(ui, &clipped, shown, &cell, bar, changed, &view.overviews);
                }
            }
            if let Some(ranges) = selection.and_then(|selection| selection.ranges(&rows)) {
                outline(ui, painter, model, rect.min, size, ranges);
            }
            (released, response)
        })
    });
    let offset = output.inner.state.clamped_offset();
    if (scroll_to.is_none()) && (offset != view.offset) {
        view.follow = false;
    }
    view.offset = offset;
    let (released, response) = output.inner.inner;
    let fit = (lanes.height() / rows.len() as f32).floor();
    // The press before it selected the cell.
    let double = (response.double_clicked()).then_some(*selection).flatten();
    let mut asked = double.and_then(|current| edit(model.song(), &rows, current));
    if let Some(current) = *selection {
        response.context_menu(|ui| {
            asked = menu(ui, model, strings, state, &rows, current, fit);
        });
    }
    let ruled = Rect::from_x_y_ranges(lanes.x_range(), full.top() + LOOP_BAR..=lanes.top());
    let columns = ruler(ui, model, ruled, view, size.x, &rows, selection);
    let looped = Rect::from_x_y_ranges(lanes.x_range(), full.top()..=ruled.top());
    loop_bar(ui, model, looped, view, size.x);
    let across = ruled.union(lanes);
    let at = across.left() + position * size.x - view.offset.x;
    draw_cursor(ui, across, at);
    draw_overview(
        ui,
        overview,
        view.offset.x / size.x,
        lanes.width() / size.x,
        position,
    );
    let column = Rect::from_x_y_ranges(full.left()..=lanes.left(), lanes.y_range());
    let (y, height) = (view.offset.y, size.y);
    let picked = headers(ui, model, strings, &rows, column, y, height, selected);
    if let Some(row) = picked {
        *selection = Some(TrackSelection::row(row));
    }
    Shown {
        focused: released || columns || picked.is_some(),
        picked: picked.and_then(|row| match row {
            Row::Track(uid) => Some(uid),
            Row::Beatrice | Row::Master => None,
        }),
        asked,
    }
}

/// Static mode's strip across the track view's top while it is on; its End asks to end it.
pub(crate) fn static_strip(ui: &mut Ui, model: &Model, strings: &Strings) -> Option<Asked> {
    model.static_target()?;
    ui.horizontal(|ui| {
        let ended = ui.button(strings.get(keys::STATIC_END)).clicked();
        let text = RichText::new(strings.get(keys::STATIC_STRIP)).color(palette(ui).error);
        ui.add(Label::new(text).truncate());
        ended.then_some(Asked::Static)
    })
    .inner
}

/// What a MIDI import did to Beatrice, shown until closed, the next edit or the next import.
pub(crate) struct KeyStrip {
    key: ImportedKey,
    /// The model's revision when first shown, which any later edit changes.
    revision: Option<(u64, Option<u64>)>,
}

impl KeyStrip {
    pub(crate) const fn new(key: ImportedKey) -> Self {
        Self {
            key,
            revision: None,
        }
    }
}

/// The key strip across the track view's top; Use takes the runner-up.
pub(crate) fn key_strip(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    strip: &mut Option<KeyStrip>,
) {
    let Some(shown) = strip else { return };
    if *shown.revision.get_or_insert(model.revision()) != model.revision() {
        *strip = None;
        return;
    }
    let title = |key| key_title(strings, key);
    let gone = ui.horizontal(|ui| {
        let used = match shown.key {
            ImportedKey::Set {
                pattern,
                key,
                runner_up,
            } => {
                ui.label(strings.format(keys::KEY_SET, &[("key", title(key).into())]));
                let used = ui
                    .button(strings.format(keys::KEY_USE, &[("key", title(runner_up).into())]))
                    .clicked();
                if used {
                    model.use_runner_up(pattern, runner_up);
                }
                used
            }
            ImportedKey::NotFound => {
                ui.label(strings.get(keys::KEY_NOT_FOUND));
                false
            }
            ImportedKey::NoFreePattern { key } => {
                let text = strings.format(keys::KEY_NO_FREE_PATTERN, &[("key", title(key).into())]);
                ui.label(text);
                false
            }
        };
        used || ui.button(strings.get(keys::CLOSE)).clicked()
    });
    if gone.inner {
        *strip = None;
    }
}

/// The lanes' context menu over the selection; the item the app carries out.
fn menu(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    state: &mut UiState,
    rows: &[Row],
    selection: TrackSelection,
    fit: f32,
) -> Option<Asked> {
    let (tracks, bars) = selection.tracks(rows)?;
    let first_muted =
        (tracks.first()).map(|&uid| model.song().track(uid).mute_score[*bars.start()]);
    let mute = match first_muted {
        Some(true) => keys::BARS_UNMUTE,
        Some(false) | None => keys::BARS_MUTE,
    };
    if ui
        .add_enabled(first_muted.is_some(), Button::new(strings.get(mute)))
        .clicked()
    {
        toggle_mute(model, selection);
    }
    let mut asked = None;
    if ui.button(static_item(strings, model)).clicked() {
        asked = Some(Asked::Static);
    }
    let edited = edit(model.song(), rows, selection);
    if ui
        .add_enabled(edited.is_some(), Button::new(strings.get(keys::BARS_EDIT)))
        .clicked()
    {
        asked = edited;
    }
    ui.separator();
    for action in [Action::Copy, Action::Cut, Action::Paste] {
        let enabled = (action != Action::Paste) || model.can_paste();
        if ui
            .add_enabled(enabled, Button::new(strings.get(action.name())))
            .clicked()
        {
            asked = Some(Asked::Clipboard(action));
        }
    }
    ui.separator();
    if ui.button(strings.get(keys::BARS_SET_TEMPO)).clicked() {
        asked = Some(Asked::Set(BarValue::Tempo));
    }
    if ui.button(strings.get(keys::BARS_SET_LENGTH)).clicked() {
        asked = Some(Asked::Set(BarValue::Length));
    }
    ui.add_enabled_ui(!tracks.is_empty(), |ui| {
        ui.menu_button(strings.get(keys::BARS_COLOUR), |ui| {
            for colour in COLOURS {
                if ui.button(strings.get(colour_key(colour))).clicked() {
                    for &uid in &tracks {
                        for bar in bars.clone() {
                            model.set_colour(uid, bar, colour);
                        }
                    }
                }
            }
        });
    });
    let takes_sequences =
        (tracks.iter()).any(|&uid| model.song().track(uid).module.module_type().sequences);
    for (key, convert) in [
        (keys::BARS_CREATE_SEQUENCE, false),
        (keys::BARS_CONVERT, true),
    ] {
        if ui
            .add_enabled(takes_sequences, Button::new(strings.get(key)))
            .clicked()
        {
            asked = Some(Asked::NewSequence { convert });
        }
    }
    ui.separator();
    if ui.button(strings.get(keys::BARS_EXPORT_RANGE)).clicked() {
        asked = Some(Asked::ExportRange);
    }
    if ui.button(strings.get(keys::BARS_FIT)).clicked() {
        state.row_height = fit.clamp(ROWS.0, ROWS.1);
    }
    asked
}

/// Edit on the selection's first cell: its sequence's or pattern's; `None` where none plays.
fn edit(song: &Song, rows: &[Row], selection: TrackSelection) -> Option<Asked> {
    let (tracks, bars) = selection.ranges(rows)?;
    let (Row::Track(uid), bar) = (rows[*tracks.start()], *bars.start()) else {
        return None;
    };
    let track = song.track(uid);
    if (sequence_at(&track.sequences, bar).is_none()) && (track.pattern_at(bar).is_none()) {
        return None;
    }
    Some(Asked::Edit {
        uid,
        bar: bar as u16,
    })
}

/// Every selected track's bars to the opposite of the first track's first selected bar.
pub(crate) fn toggle_mute(model: &mut Model, selection: TrackSelection) {
    let Some((tracks, bars)) = selection.tracks(&rows(model.song())) else {
        return;
    };
    let Some(&first) = tracks.first() else {
        return;
    };
    let muted = !model.song().track(first).mute_score[*bars.start()];
    for uid in tracks {
        model.set_bar_mute(uid, bars.clone(), muted);
    }
}

/// Set tempo… or Set length… over the bars selected when it opened.
pub(crate) struct BarDialog {
    value: BarValue,
    bars: RangeInclusive<usize>,
    shown: f64,
}

impl BarDialog {
    /// At the first selected bar's tempo or length.
    pub(crate) fn new(song: &Song, value: BarValue, selection: TrackSelection) -> Option<Self> {
        let (_, bars) = selection.ranges(&rows(song))?;
        let timeline = &song.transport.timeline;
        let shown = match value {
            BarValue::Tempo => timeline.tempo_at(*bars.start()),
            BarValue::Length => timeline.bar_length(*bars.start()).into(),
        };
        Some(Self {
            value,
            bars,
            shown: shown.into(),
        })
    }

    /// True once answered; only OK (or Enter) sets the bars, closing keeps them.
    pub(crate) fn show(&mut self, ctx: &Context, strings: &Strings, model: &mut Model) -> bool {
        let buttons = Buttons {
            affirmative: (strings.get(keys::OK), true),
            others: vec![(strings.get(keys::CANCEL), false)],
            cancel: false,
        };
        let (key, range) = match self.value {
            BarValue::Tempo => (
                keys::BARS_TEMPO,
                f64::from(*TEMPO.start())..=f64::from(*TEMPO.end()),
            ),
            BarValue::Length => (keys::BARS_LENGTH, 1.0..=16.0),
        };
        let id = Id::unique("bar dialog");
        let Some(confirmed) = dialogs::modal(ctx, strings, id, false, &buttons, |ui| {
            dialogs::value_field(ui, &strings.get(key), &mut self.shown, range);
        }) else {
            return false;
        };
        if confirmed {
            let mut timeline = model.song().transport.timeline.clone();
            for bar in self.bars.clone() {
                match self.value {
                    BarValue::Tempo => timeline.bar_tempos[bar] = Some(self.shown.round() as u16),
                    BarValue::Length => timeline.bar_lengths[bar] = self.shown.round() as u8,
                }
            }
            model.set_timeline(timeline);
        }
        true
    }
}

/// The scroll a zoom, an overview press or follow asks; the overview and the play position.
fn scroll(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    view: &mut TrackView,
    state: &mut UiState,
    lanes: Rect,
    full: Rect,
) -> (Option<Vec2>, Rect, f32) {
    let (mut scroll_to, buttons) = zoom(ui, strings, view, state, lanes, full);
    let width = cell_width(state);
    let overview = Rect::from_x_y_ranges(
        lanes.left()..=buttons - ui.spacing().item_spacing.x,
        Rect::from_center_size(
            pos2(0.0, f32::midpoint(lanes.bottom(), full.bottom())),
            vec2(0.0, OVERVIEW),
        )
        .y_range(),
    );
    let pressed = ui.interact(
        overview,
        Id::unique("track overview"),
        Sense::click_and_drag(),
    );
    pressed.widget_info(|| WidgetInfo::labeled(Role::ScrollBar, true, strings.get(keys::OVERVIEW)));
    if let (None, Some(x)) = (scroll_to, centred(ui, &pressed, lanes.width(), width)) {
        view.follow = false;
        scroll_to = Some(vec2(x, view.offset.y));
    }
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let dragged = pointer.filter(|_| view.drag.is_some()).map(|pos| pos.x);
    let now = ui.input(|input| input.time);
    let by = edge_scroll(&mut view.edge, dragged, lanes.x_range(), now);
    if view.edge.is_some() {
        ui.ctx().request_repaint();
    }
    if (scroll_to.is_none()) && (by != 0.0) {
        let end = (BARS as f32 * width - lanes.width()).max(0.0);
        scroll_to = Some(vec2((view.offset.x + by).clamp(0.0, end), view.offset.y));
    }
    let transport = model.remote().transport();
    let position = transport.position() as f32;
    if (scroll_to.is_none()) && (view.follow) && (transport.playing()) {
        let paged = followed(view.offset.x, position * width, lanes.width());
        scroll_to = paged.map(|x| vec2(x, view.offset.y));
    }
    (scroll_to, overview, position)
}

/// The wheel's and the buttons' zoom around its anchor; the scroll that keeps the anchor.
fn zoom(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut TrackView,
    state: &mut UiState,
    lanes: Rect,
    full: Rect,
) -> (Option<Vec2>, f32) {
    let mut zoom = view.wheel.take(ui, lanes).map(|zoom| {
        let pointer = ui.ctx().pointer_hover_pos().unwrap_or(lanes.center());
        (zoom, pointer - lanes.min)
    });
    let buttons = Rect::from_min_max(pos2(lanes.left(), lanes.bottom()), full.max);
    let (asked, left) = zoom_buttons(ui, strings, buttons);
    if let Some(asked) = asked {
        zoom = Some((asked, lanes.size() / 2.0));
    }
    let old = vec2(cell_width(state), state.row_height);
    let offset = match zoom {
        Some((Zoom::Time(steps), anchor)) => {
            let zoomed = i32::from(state.track_zoom) + steps;
            state.track_zoom = zoomed.clamp(ZOOM.0.into(), ZOOM.1.into()) as u8;
            let x = zoomed_offset(view.offset.x, anchor.x, old.x, cell_width(state));
            Some(vec2(x, view.offset.y))
        }
        Some((Zoom::Rows(steps), anchor)) => {
            state.row_height = row_height(state.row_height, steps, ROWS);
            let y = zoomed_offset(view.offset.y, anchor.y, old.y, state.row_height);
            Some(vec2(view.offset.x, y))
        }
        None => None,
    };
    (offset, left)
}

/// The selection's outline over its cells, from the lanes' origin.
fn outline(
    ui: &Ui,
    painter: &Painter,
    model: &Model,
    origin: Pos2,
    size: Vec2,
    (tracks, bars): (RangeInclusive<usize>, RangeInclusive<usize>),
) {
    let min = origin + vec2(*bars.start() as f32, *tracks.start() as f32) * size;
    let cells = vec2(bars.count() as f32, tracks.count() as f32) * size;
    let palette = palette(ui);
    let colour = if model.static_target().is_some() {
        palette.error
    } else {
        palette.selection
    };
    let stroke = Stroke::new(2.0, colour);
    painter.rect_stroke(
        Rect::from_min_size(min, cells),
        0.0,
        stroke,
        StrokeKind::Inside,
    );
}

/// A press clears the selection and starts a rectangle there (Shift+press extends the current
/// one), the drag extends it, the release ends it; a right click outside it selects its cell;
/// true on the release and the right click.
fn select(
    ui: &Ui,
    response: &Response,
    rect: Rect,
    size: Vec2,
    rows: &[Row],
    view: &mut TrackView,
    selection: &mut Option<TrackSelection>,
) -> bool {
    let at = |pos: Pos2| {
        let cell = (pos - rect.min) / size;
        let row = (cell.y.max(0.0) as usize).min(rows.len() - 1);
        (rows[row], (cell.x.max(0.0) as usize).min(BARS - 1))
    };
    let (pressed, shift) =
        ui.input(|input| (input.pointer.primary_pressed(), input.modifiers.shift));
    if let (true, true, Some(pos)) = (
        pressed,
        response.is_pointer_button_down_on(),
        response.interact_pointer_pos(),
    ) {
        let cell = at(pos);
        *selection = match *selection {
            Some(current) if shift => Some(TrackSelection {
                head: cell,
                ..current
            }),
            _ => Some(TrackSelection {
                anchor: cell,
                head: cell,
            }),
        };
        view.drag = Some(Drag::Select);
    }
    let selecting = view.drag == Some(Drag::Select);
    if let (true, Some(pos), Some(current)) = (
        selecting,
        response.interact_pointer_pos(),
        selection.as_mut(),
    ) {
        current.head = at(pos);
    }
    let released = selecting && !ui.input(|input| input.pointer.primary_down());
    if released {
        view.drag = None;
    }
    // Before the context menu opens over it.
    let right = response
        .secondary_clicked()
        .then(|| response.interact_pointer_pos());
    if let Some(Some(pos)) = right {
        let cell = at(pos);
        if !selection.is_some_and(|current| current.contains(rows, cell)) {
            *selection = Some(TrackSelection {
                anchor: cell,
                head: cell,
            });
        }
    }
    released || right.is_some()
}

/// A press or drag on the overview centres the view on the group under the pointer: the
/// lanes' offset, `shown` the lanes' width.
fn centred(ui: &Ui, response: &Response, shown: f32, width: f32) -> Option<f32> {
    let primary = ui.input(|input| input.pointer.primary_down());
    let pos = (response.interact_pointer_pos())
        .filter(|_| (response.is_pointer_button_down_on()) && (primary))?;
    let rect = response.rect;
    let groups = BARS / 4;
    let group = ((pos.x - rect.left()) / rect.width() * groups as f32).max(0.0) as usize;
    let centre = (group.min(groups - 1) * 4 + 2) as f32 * width;
    Some((centre - shown / 2.0).max(0.0))
}

/// The view paged by 5/6 of its width until the cursor is within the first 5/6: the new
/// offset, `None` when it stays.
fn followed(offset: f32, cursor: f32, shown: f32) -> Option<f32> {
    let page = shown * 5.0 / 6.0;
    let pages = ((cursor - offset) / page).floor() as i32;
    (pages != 0).then_some(offset + pages as f32 * page)
}

/// A bar's place on the overview, the song's bars over its width.
fn overview_x(rect: Rect, bar: f32) -> f32 {
    rect.left() + rect.width() * bar / BARS as f32
}

/// One tick a group, a longer one every 5, the visible bars as a box and the play position,
/// all on the overview's own scale.
fn draw_overview(ui: &Ui, rect: Rect, first: f32, shown: f32, position: f32) {
    let painter = ui.painter().with_clip_rect(rect);
    let (visuals, palette) = (ui.visuals(), palette(ui));
    painter.rect_filled(rect, 0.0, visuals.extreme_bg_color);
    for group in 0..BARS / 4 {
        let tick = if group % 5 == 0 {
            rect.y_range()
        } else {
            (rect.center().y..=rect.bottom()).into()
        };
        let x = overview_x(rect, (group * 4) as f32);
        painter.vline(x, tick, visuals.widgets.noninteractive.fg_stroke);
    }
    let box_x = overview_x(rect, first)..=overview_x(rect, first + shown);
    painter.rect_stroke(
        Rect::from_x_y_ranges(box_x, rect.y_range()),
        0.0,
        Stroke::new(1.0, palette.selection),
        StrokeKind::Inside,
    );
    let at = overview_x(rect, position);
    painter.vline(at, rect.y_range(), Stroke::new(1.0, palette.accent));
}

fn cell_width(state: &UiState) -> f32 {
    10.0 * f32::from(state.track_zoom)
}

fn draw_cell(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    cell: &Cell,
    bar: usize,
    changed: bool,
    overviews: &Overviews,
) {
    let visuals = ui.visuals();
    let palette = palette(ui);
    let fill = cell
        .colour
        .map_or(visuals.widgets.inactive.bg_fill, |colour| {
            palette.bars[colour as usize].gamma_multiply(0.45)
        });
    let inner = rect.shrink(0.5);
    painter.rect_filled(inner, 0.0, fill);
    if cell.length < 16 {
        let played = inner.left() + rect.width() * f32::from(cell.length) / 16.0;
        let unplayed = Rect::from_min_max(pos2(played, inner.top()), inner.max);
        painter.rect_filled(unplayed, 0.0, Color32::from_black_alpha(90));
    }
    let ink = visuals.text_color();
    if (rect.width() >= PREVIEW.x) && (rect.height() >= PREVIEW.y) {
        match &cell.content {
            Content::Empty => {}
            &Content::Sequence(sequence) => notes(painter, inner, sequence, bar, ink),
            Content::Pattern(keys, notes) => pattern_notes(painter, inner, keys, notes, ink),
            &Content::Take(takes, entries) => take(painter, inner, takes, entries, overviews, ink),
            &Content::Lane(lane) => curve(painter, inner, lane, bar, ink),
        }
    }
    if cell.muted {
        painter.rect_filled(inner, 0.0, Color32::from_black_alpha(170));
    }
    if cell.starts {
        painter.vline(inner.left() + 1.0, inner.y_range(), Stroke::new(2.0, ink));
    }
    if let Some(label) = &cell.label {
        let at = inner.left_top() + vec2(3.0, 1.0);
        painter.text(at, Align2::LEFT_TOP, label, FontId::proportional(11.0), ink);
    }
    if changed {
        let stroke = Stroke::new(1.5, palette.accent);
        painter.rect_stroke(inner, 0.0, stroke, StrokeKind::Inside);
    }
}

/// The sequence's notes in the bar, keys 0–127 bottom to top.
fn notes(painter: &Painter, rect: Rect, sequence: &Sequence, bar: usize, colour: Color32) {
    let per_bar = 4 * u64::from(sequence.resolution());
    let start = (bar - usize::from(sequence.first_bar())) as u64 * per_bar;
    let end = start + per_bar;
    let key_height = (rect.height() / 128.0).max(1.0);
    let x = |tick: u64| {
        let tick = tick.clamp(start, end) - start;
        rect.left() + rect.width() * tick as f32 / per_bar as f32
    };
    // shortcut: each cell scans its sequence from the start (notes may start bars before), so
    // a long imported sequence costs its length a cell; index the notes by bar if
    // `piano_roll_frame` or `ui_frame` shows it.
    for event in sequence.events() {
        let tick = u64::from(event.tick);
        if tick >= end {
            break;
        }
        let SeqKind::Note { key, length, .. } = event.kind else {
            continue;
        };
        if tick + u64::from(length) <= start {
            continue;
        }
        let (left, right) = (x(tick), x(tick + u64::from(length)));
        let y = rect.bottom() - rect.height() * f32::from(key + 1) / 128.0;
        let note = Rect::from_min_size(
            pos2(left, y),
            vec2((right - left).max(MIN_WIDTH), key_height),
        );
        painter.rect_filled(note, 0.0, colour);
    }
}

/// A pattern's notes in a bar of 16 steps, its keys bottom to top.
fn pattern_notes(
    painter: &Painter,
    rect: Rect,
    keys: &RangeInclusive<u8>,
    notes: &[PatternNote],
    colour: Color32,
) {
    let rows = f32::from(keys.end().saturating_sub(*keys.start())) + 1.0;
    let key_height = (rect.height() / rows).max(1.0);
    let x = |step: u16| rect.left() + rect.width() * f32::from(step.min(16)) / 16.0;
    for note in notes {
        let (left, right) = (x(note.step), x(note.step.saturating_add(note.length)));
        let row = f32::from(note.key.saturating_sub(*keys.start())) + 1.0;
        let y = rect.bottom() - rect.height() * row / rows;
        let note = Rect::from_min_size(
            pos2(left, y),
            vec2((right - left).max(MIN_WIDTH), key_height),
        );
        painter.rect_filled(note, 0.0, colour);
    }
}

/// Each sixteenth's part of its take: the take's frames `τ` of its step to the next.
fn take(
    painter: &Painter,
    rect: Rect,
    takes: &BTreeMap<u32, u32>,
    entries: &[Option<MemoriaEntry>; SIXTEENTHS],
    overviews: &Overviews,
    colour: Color32,
) {
    let width = rect.width() / SIXTEENTHS as f32;
    for (sixteenth, entry) in entries.iter().enumerate() {
        let Some(entry) = entry else { continue };
        let (Some(&steps), Some((data, overview))) =
            (takes.get(&entry.take), overviews.held.get(&entry.take))
        else {
            continue;
        };
        // As the module reads it: steps 0 read as 1.
        let per_step = overview.frames() as f64 / f64::from(steps.max(1));
        let left = rect.left() + width * sixteenth as f32;
        let part = Rect::from_x_y_ranges(left..=left + width, rect.y_range());
        let start = f64::from(entry.step) * per_step;
        let per_column = per_step / f64::from(width);
        widgets::overview(
            painter,
            part,
            colour,
            overview,
            Some(data),
            start,
            per_column,
        );
    }
}

/// The lane's entries in the bar, each held until the next.
fn curve(painter: &Painter, rect: Rect, lane: &Lane, bar: usize, colour: Color32) {
    let entries = &lane[bar * SIXTEENTHS..][..SIXTEENTHS];
    let x = |sixteenth: usize| rect.left() + rect.width() * sixteenth as f32 / 16.0;
    let y = |value: u8| rect.bottom() - rect.height() * f32::from(value.min(127)) / 127.0;
    let held: Vec<(usize, u8)> = (entries.iter().enumerate())
        .filter_map(|(sixteenth, value)| value.map(|value| (sixteenth, value)))
        .collect();
    let mut points: Vec<Pos2> = Vec::with_capacity(2 * held.len());
    for (index, &(sixteenth, value)) in held.iter().enumerate() {
        let next = held.get(index + 1).map_or(SIXTEENTHS, |&(next, _)| next);
        points.extend([pos2(x(sixteenth), y(value)), pos2(x(next), y(value))]);
    }
    painter.add(Shape::line(points, Stroke::new(1.0, colour)));
}

/// The headers beside their lanes, scrolled with them; the row whose free area was clicked
/// or whose track was armed.
#[expect(
    clippy::too_many_arguments,
    reason = "the view's layout, read once a frame"
)]
fn headers(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    rows: &[Row],
    column: Rect,
    offset: f32,
    height: f32,
    selected: Option<NodeId>,
) -> Option<Row> {
    let mut picked = None;
    for index in visible(
        (offset..=offset + column.height()).into(),
        height,
        rows.len(),
    ) {
        let row = rows[index];
        let top = column.top() + index as f32 * height - offset;
        let rect = Rect::from_min_size(pos2(column.left(), top), vec2(HEADER, height));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("header", row)));
        ui.set_clip_rect(rect.intersect(column));
        if header(&mut ui, model, strings, row, selected) {
            picked = Some(row);
        }
    }
    picked
}

/// The name, mute and solo on the first line.
const LINE: f32 = ROWS.0;
/// Below the line, from the header's top left: the arm switch over the channel over Follow,
/// pan over volume, the meter.
const ARM: Rect = Rect::from_min_max(pos2(2.0, 17.0), pos2(56.0, 35.0));
const CHANNEL: Rect = Rect::from_min_max(pos2(2.0, 37.0), pos2(56.0, 55.0));
const FOLLOW: Rect = Rect::from_min_max(pos2(2.0, 57.0), pos2(56.0, 75.0));
const PAN: Rect = Rect::from_min_max(pos2(58.0, 17.0), pos2(82.0, 41.0));
const VOLUME: Rect = Rect::from_min_max(pos2(58.0, 43.0), pos2(82.0, 67.0));
const METER: Pos2 = pos2(84.0, 17.0);
const METER_LENGTH: f32 = 50.0;

/// One row's header, each control shown where it fits; true when its free area was clicked
/// or its track armed.
fn header(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    row: Row,
    selected: Option<NodeId>,
) -> bool {
    let rect = ui.max_rect();
    let free = ui.interact(rect, ui.make_persistent_id("free"), Sense::click());
    let uid = match row {
        Row::Track(uid) => Some(uid),
        Row::Beatrice | Row::Master => None,
    };
    if (uid.is_some()) && (uid == selected) {
        let fill = ui.visuals().selection.bg_fill.gamma_multiply(0.35);
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, stroke);
    ui.spacing_mut().button_padding = vec2(2.0, 0.0);
    let strip = match row {
        Row::Track(uid) => Some(StripId::Node(uid)),
        Row::Beatrice => None,
        Row::Master => Some(StripId::Master),
    };
    let name = row_name(model.song(), strings, row);
    let group = strings.get(keys::STRIP_GROUP);
    let named = |key: &str| format!("{name} · {group} · {}", strings.get(key));
    let line = Rect::from_min_size(Pos2::ZERO, vec2(HEADER, LINE));
    place(ui, line, Layout::right_to_left(Align::Center), |ui| {
        if let Some(strip) = strip {
            if let Some(uid) = uid {
                let solo = model.song().track(uid).solo;
                let text = strings.get(keys::STRIP_SOLO_SHORT);
                if mixer::toggle(ui, solo, &text, named(keys::STRIP_SOLO)) {
                    model.set_solo(uid, !solo);
                }
            }
            let muted = strip_settings(model, strip).muted;
            let text = strings.get(keys::STRIP_MUTE_SHORT);
            if mixer::toggle(ui, muted, &text, named(keys::STRIP_MUTE)) {
                model.set_strip(strip, StripControl::Mute(!muted));
            }
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| match uid {
            Some(uid) => {
                widgets::name_field(ui, model, strings, uid);
            }
            None => {
                ui.add(Label::new(&name).truncate());
            }
        });
    });
    let mut picked = free.clicked();
    let Some(strip) = strip else {
        return picked;
    };
    let param = |control| Param {
        strip,
        control,
        group: Some(&group),
    };
    let top_down = Layout::top_down(Align::Min);
    for (at, control) in [(PAN, Control::Pan), (VOLUME, Control::Volume)] {
        place(ui, at, top_down, |ui| {
            widgets::knob(ui, model, strings, param(control), Size::Small);
        });
    }
    let length = (rect.height() - METER.y - 2.0).min(METER_LENGTH);
    let meter = Rect::from_min_size(METER, vec2(HEADER - METER.x, length));
    place(ui, meter, top_down, |ui| {
        let peaks = model.values(strip).expect("a live strip").peaks();
        widgets::meter(ui, &peaks, METER_RANGE, Axis::Vertical, length);
    });
    let Some(uid) = uid else {
        return picked;
    };
    let module_type = model.song().track(uid).module.module_type();
    if module_type.follows {
        let follow = model.song().track(uid).follow;
        let label = format!("{name} · {}", strings.get(keys::TRACK_FOLLOW_LABEL));
        place(ui, FOLLOW, top_down, |ui| {
            ui.spacing_mut().button_padding = vec2(4.0, 1.0);
            if mixer::toggle(ui, follow, &strings.get(keys::TRACK_FOLLOW), label) {
                model.set_follow(uid, !follow);
            }
        });
    }
    if module_type.kind != Kind::Instrument {
        return picked;
    }
    let armed = model.armed(uid);
    let label = format!("{name} · {}", strings.get(keys::TRACK_ARM_LABEL));
    place(ui, ARM, top_down, |ui| {
        ui.spacing_mut().button_padding = vec2(4.0, 1.0);
        if mixer::toggle(ui, armed, &strings.get(keys::TRACK_ARM), label) {
            model.arm(uid, !armed);
            picked |= !armed;
        }
    });
    if (armed) || (selected == Some(uid)) {
        place(ui, CHANNEL, top_down, |ui| {
            channel(ui, model, strings, uid, &name);
        });
    }
    picked
}

/// Adds to a child over `at` (from the header's top left) when the header holds it whole.
fn place(ui: &mut Ui, at: Rect, layout: Layout, add: impl FnOnce(&mut Ui)) {
    let header = ui.max_rect();
    let rect = at.translate(header.min.to_vec2());
    if header.contains_rect(rect) {
        add(&mut ui.new_child(UiBuilder::new().max_rect(rect).layout(layout)));
    }
}

fn strip_settings(model: &Model, strip: StripId) -> StripSettings {
    match strip {
        StripId::Master => model.song().master.strip,
        StripId::Node(uid) => model.song().track(uid).strip,
    }
}

/// The instrument's MIDI channel, All or 1–16.
fn channel(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId, name: &str) {
    let current = model.song().track(uid).channel;
    let text = |channel: Option<u8>| {
        channel.map_or_else(
            || strings.get(keys::TRACK_CHANNEL_ALL),
            |channel| (channel + 1).to_string(),
        )
    };
    let shown = ComboBox::from_id_salt(("channel", uid))
        .width(ui.available_width())
        .selected_text(text(current))
        .show_ui(ui, |ui| {
            (std::iter::once(None).chain((0..16).map(Some)))
                .filter(|&channel| {
                    (ui.selectable_label(channel == current, text(channel))).clicked()
                })
                .last()
        });
    let label = format!("{name} · {}", strings.get(keys::TRACK_CHANNEL));
    (ui.ctx()).accesskit_node_builder(shown.response.id, |node| node.set_label(label.as_str()));
    if let Some(Some(channel)) = shown.inner
        && (channel != current)
    {
        model.set_channel(uid, channel);
    }
}

/// The groups' names, and each bar's once a cell is wide enough. A press or drag moves the
/// cursor to the pointer, unsnapped; a right drag selects whole columns on the lanes' bars,
/// true on its release.
fn ruler(
    ui: &Ui,
    model: &mut Model,
    rect: Rect,
    view: &mut TrackView,
    width: f32,
    rows: &[Row],
    selection: &mut Option<TrackSelection>,
) -> bool {
    let offset = view.offset.x;
    let response = ui.interact(rect, Id::unique("track ruler"), Sense::click_and_drag());
    let at = |pos: Pos2| ((pos.x - rect.left() + offset) / width).max(0.0);
    let bar = |pos: Pos2| (at(pos) as usize).min(BARS - 1);
    let (primary, secondary, right) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.primary_down(),
            pointer.secondary_down(),
            pointer.button_pressed(PointerButton::Secondary),
        )
    });
    let (held, pos) = (
        response.is_pointer_button_down_on(),
        response.interact_pointer_pos(),
    );
    if let (true, true, Some(pos)) = (held, primary, pos) {
        let position = f64::from(at(pos)).min(LAST);
        model.remote().send(Command::Locate(position));
        view.follow = false;
        view.drag = Some(Drag::Locate);
    }
    if (view.drag == Some(Drag::Locate)) && (!primary) {
        view.drag = None;
    }
    if let (true, true, Some(pos)) = (held, right, pos) {
        view.drag = Some(Drag::Columns);
        *selection = Some(TrackSelection {
            anchor: (rows[0], bar(pos)),
            head: (rows[rows.len() - 1], bar(pos)),
        });
    }
    let columns = view.drag == Some(Drag::Columns);
    if let (true, Some(pos), Some(current)) = (columns, pos, selection.as_mut()) {
        current.head.1 = bar(pos);
    }
    let released = columns && !secondary;
    if released {
        view.drag = None;
    }
    draw_ruler(ui, rect, offset, width);
    released
}

/// A drag on an end's triangle moves that end, on the middle the loop, elsewhere draws a new
/// one; a click inside toggles the loop. The release snaps the ends and turns the loop on.
fn loop_bar(ui: &Ui, model: &mut Model, rect: Rect, view: &mut TrackView, width: f32) {
    let offset = view.offset.x;
    let response = ui.interact(rect, Id::unique("track loop bar"), Sense::click_and_drag());
    let at = |x: f32| (x - rect.left() + offset) / width;
    let x = |bar: f32| rect.left() + bar * width - offset;
    let looping = model.song().transport.looping;
    let (start, end) = (f32::from(looping.start), f32::from(looping.end));
    if let (true, Some(pos)) = (response.clicked(), response.interact_pointer_pos())
        && ((start..end).contains(&at(pos.x)))
    {
        model.set_loop(Loop {
            on: !looping.on,
            ..looping
        });
    }
    let origin = ui.input(|input| input.pointer.press_origin());
    if let (true, Some(origin)) = (response.drag_started_by(PointerButton::Primary), origin) {
        let kind = if (x(start)..=x(start) + LOOP_END).contains(&origin.x) {
            LoopDrag::Ends { fixed: end }
        } else if (x(end) - LOOP_END..=x(end)).contains(&origin.x) {
            LoopDrag::Ends { fixed: start }
        } else if (x(start)..=x(end)).contains(&origin.x) {
            LoopDrag::Move {
                start,
                length: end - start,
                grab: at(origin.x),
            }
        } else {
            LoopDrag::Ends {
                fixed: at(origin.x).clamp(0.0, BARS as f32),
            }
        };
        view.drag = Some(Drag::Loop(kind, (start, end)));
    }
    let (pointer, down) =
        ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
    let (mut shown, mut on) = ((start, end), looping.on);
    if let Some(Drag::Loop(kind, ends)) = &mut view.drag {
        on = true;
        if let Some(pos) = pointer {
            *ends = kind.ends(at(pos.x));
        }
        shown = *ends;
        if !down {
            let (start, end) = snapped(*ends);
            model.set_loop(Loop {
                on: true,
                start,
                end,
            });
            view.drag = None;
        }
    }
    draw_loop(ui, rect, (x(shown.0), x(shown.1)), on);
}

/// The loop between its ends' places, an end's triangle at each.
fn draw_loop(ui: &Ui, rect: Rect, (start, end): (f32, f32), on: bool) {
    let painter = ui.painter().with_clip_rect(rect);
    let colour = if on {
        palette(ui).accent
    } else {
        ui.visuals().widgets.inactive.fg_stroke.color
    };
    let span = Rect::from_x_y_ranges(start..=end, rect.y_range());
    painter.rect_filled(span, 0.0, colour.gamma_multiply(0.4));
    let (top, bottom) = (rect.top(), rect.bottom());
    for (at, inward) in [(start, LOOP_END), (end, -LOOP_END)] {
        let triangle = vec![pos2(at, top), pos2(at + inward, top), pos2(at, bottom)];
        painter.add(Shape::convex_polygon(triangle, colour, Stroke::NONE));
    }
}

fn draw_ruler(ui: &Ui, rect: Rect, offset: f32, width: f32) {
    let painter = ui.painter().with_clip_rect(rect);
    let visuals = ui.visuals();
    let font = FontId::proportional(11.0);
    for bar in visible((offset..=offset + rect.width()).into(), width, BARS) {
        let x = rect.left() + bar as f32 * width - offset;
        let group = bar % 4 == 0;
        let tick = if group {
            rect.y_range()
        } else {
            (rect.bottom() - 4.0..=rect.bottom()).into()
        };
        painter.vline(x, tick, visuals.widgets.noninteractive.fg_stroke);
        let name = match (group, width >= BAR_NAMES) {
            (_, true) => bar_name(bar as u16),
            (true, false) => (bar / 4 + 1).to_string(),
            (false, false) => continue,
        };
        let at = pos2(x + 3.0, rect.top());
        painter.text(
            at,
            Align2::LEFT_TOP,
            name,
            font.clone(),
            visuals.text_color(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{harness, harness_with};
    use cleo_model::clipboard::Owner;
    use cleo_module::Samples;
    use egui::{Event, Key, Modifiers, MouseWheelUnit, TouchPhase};
    use egui_kittest::kittest::{NodeT, Queryable};

    fn song() -> Song {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        song
    }

    fn step(key: u8, minor: bool) -> cleo_model::Step {
        cleo_model::Step {
            key,
            minor,
            octave: false,
        }
    }

    #[test]
    fn key_strip_uses_the_runner_up_and_goes() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.state_mut().key_strip = Some(KeyStrip::new(ImportedKey::Set {
            pattern: 0,
            key: step(9, true),
            runner_up: step(0, false),
        }));
        harness.run();
        harness.get_by_label("Key set to A minor");
        harness.get_by_label("Use C major instead").click();
        harness.run();
        harness.get_by_label("Undo Beatrice: use C major");
        let app = harness.state_mut();
        assert!(app.key_strip.is_none(), "the strip goes after Use");
        let pattern = app.model_mut().song().beatrice.patterns[0];
        assert_eq!(pattern, [step(0, false); 8]);
    }

    #[test]
    fn key_strip_says_what_the_import_did_and_goes_on_close_or_an_edit() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.state_mut().key_strip = Some(KeyStrip::new(ImportedKey::NotFound));
        harness.run();
        harness.get_by_label("No key found, Beatrice unchanged");
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.state().key_strip.is_none(), "closed");
        harness.state_mut().key_strip = Some(KeyStrip::new(ImportedKey::NoFreePattern {
            key: step(3, false),
        }));
        harness.run();
        harness.get_by_label("Key Eb major found, no free Beatrice pattern");
        harness.state_mut().model_mut().select_beatrice_pattern(5);
        harness.run();
        assert!(harness.state().key_strip.is_none(), "the next edit");
    }

    #[test]
    fn a_muted_bar_draws_its_label_only() {
        let mut song = song();
        let track = &mut song.tracks[0];
        let lane = Box::new([Some(64); BARS * SIXTEENTHS]);
        track.lanes.push((cleo_engine::Control::Param(0), lane));
        track.pattern_score[2] = Some(5);
        track.mute_score[2] = true;
        let uid = track.uid;
        let muted = cell(&song, Row::Track(uid), 2);
        assert_eq!(muted.label.as_deref(), Some("A22"));
        assert_eq!(muted.content, Content::Empty);
        assert!(matches!(
            cell(&song, Row::Track(uid), 3).content,
            Content::Lane(_)
        ));
    }

    #[test]
    fn a_held_pattern_shows_its_name_once() {
        let mut song = song();
        let score = &mut song.tracks[0].pattern_score;
        (score[0], score[4], score[8]) = (Some(3), Some(3), Some(4));
        let uid = song.tracks[0].uid;
        let labels: Vec<_> = (0..10)
            .map(|bar| cell(&song, Row::Track(uid), bar).label)
            .collect();
        let mut expected = vec![None; 10];
        (expected[0], expected[8]) = (Some(pattern_name(3)), Some(pattern_name(4)));
        assert_eq!(labels, expected);
    }

    #[test]
    fn a_pattern_cell_draws_its_notes() {
        let mut song = song();
        let track = &mut song.tracks[0];
        let mut steps = [None; 16];
        steps[5] = Some(40);
        track
            .module
            .set_pattern(7, cleo_modules::Pattern::Probe(steps));
        track.pattern_score[2] = Some(7);
        let uid = track.uid;
        let note = PatternNote {
            step: 5,
            key: 40,
            length: 1,
            velocity: 100,
            flags: 0,
        };
        for bar in [2, 3] {
            let content = cell(&song, Row::Track(uid), bar).content;
            assert_eq!(content, Content::Pattern(0..=127, vec![note]), "bar {bar}");
        }
        assert_eq!(cell(&song, Row::Track(uid), 1).content, Content::Empty);
    }

    /// A Memoria track playing a take of 4 steps from bar 1's sixteenth 2.
    fn memoria_song() -> (Song, NodeId, u32) {
        let mut song = song();
        let uid = song.add(ModuleState::new("memoria").unwrap(), "Memoria");
        let channels = vec![vec![0.5_f32; 1000].into()];
        let data = SampleData::new(
            48000.0,
            cleo_module::Depth::Float,
            Samples::F32(channels.into()),
        );
        let take = song.create_sample("Take", data);
        let ModuleState::Memoria(state) = &mut song.track_mut(uid).module else {
            unreachable!("added above");
        };
        state.takes.insert(take, 4);
        let entries = state.score.entry(1).or_default();
        for step in 0..4 {
            entries[2 + step as usize] = Some(MemoriaEntry { take, step });
        }
        (song, uid, take)
    }

    #[test]
    fn a_memoria_cell_holds_its_takes_and_changes_with_the_score() {
        let (mut song, uid, take) = memoria_song();
        let Content::Take(takes, entries) = cell(&song, Row::Track(uid), 1).content else {
            panic!("bar 1 plays the take");
        };
        assert_eq!(takes[&take], 4);
        let expected: Vec<_> = (0..4)
            .map(|step| Some(MemoriaEntry { take, step }))
            .collect();
        assert_eq!(entries[2..6], expected[..]);
        assert!(
            entries[..2]
                .iter()
                .chain(&entries[6..])
                .all(Option::is_none)
        );
        assert_eq!(cell(&song, Row::Track(uid), 0).content, Content::Empty);
        let before = signature(&cell(&song, Row::Track(uid), 1), 1);
        let ModuleState::Memoria(state) = &mut song.track_mut(uid).module else {
            unreachable!();
        };
        state.score.get_mut(&1).unwrap()[3] = Some(MemoriaEntry { take, step: 2 });
        let after = signature(&cell(&song, Row::Track(uid), 1), 1);
        assert_ne!(before, after, "a score change is a change of the cell");
    }

    #[test]
    fn overviews_follow_the_takes_data() {
        let (mut song, uid, take) = memoria_song();
        let mut worker = SampleWorker::new();
        let mut overviews = Overviews::default();
        assert!(
            overviews.update(&song, &mut worker),
            "the take's overview asked for"
        );
        let (&job, _) = overviews.asked.first_key_value().unwrap();
        overviews.done(job, Overview::default());
        assert!(
            !overviews.update(&song, &mut worker),
            "held, not asked again"
        );
        let data = SampleData::new(
            48000.0,
            cleo_module::Depth::Float,
            Samples::F32(Box::new([])),
        );
        song.samples.get_mut(&take).unwrap().data = Arc::new(data);
        assert!(
            !overviews.update(&song, &mut worker),
            "empty data grows by its frames"
        );
        overviews.grow(take, &[vec![0.25; 300]]);
        assert_eq!(overviews.held[&take].1.frames(), 300);
        let ModuleState::Memoria(state) = &mut song.track_mut(uid).module else {
            unreachable!();
        };
        state.takes.clear();
        overviews.update(&song, &mut worker);
        assert!(overviews.held.is_empty(), "dropped with its take");
    }

    #[test]
    fn sequence_and_tempo_label_their_bars() {
        let mut song = song();
        let sequence = Sequence::new(4, 2, 96, Vec::new());
        song.tracks[0].sequences.push(sequence);
        song.tracks[0].pattern_score[5] = Some(1);
        song.transport.timeline.bar_tempos[5] = Some(90);
        let uid = song.tracks[0].uid;
        let at_start = cell(&song, Row::Track(uid), 4);
        assert_eq!(
            (at_start.label.as_deref(), at_start.starts),
            (Some("MIDI"), true)
        );
        assert!(matches!(
            cell(&song, Row::Track(uid), 5).content,
            Content::Sequence(_)
        ));
        assert_eq!(cell(&song, Row::Track(uid), 5).label, None);
        assert_eq!(cell(&song, Row::Master, 5).label.as_deref(), Some("90"));
        assert_eq!(rows(&song)[1..], [Row::Beatrice, Row::Master]);
    }

    fn wheel(modifiers: Modifiers, y: f32) -> Event {
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, y),
            phase: TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers,
        }
    }

    /// The lanes' centre with the side panels and the bottom panel hidden.
    fn lanes_harness() -> (
        Option<cleo_engine::Engine>,
        egui_kittest::Harness<'static, crate::App>,
    ) {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown, state.bottom.shown) = (false, false, false);
        let mut harness = harness(&mut engine, state);
        harness.run();
        let centre = harness.ctx.content_rect().center();
        harness.hover_at(centre + vec2(HEADER / 2.0, 0.0));
        (engine, harness)
    }

    /// A wheel turn with `modifiers` held until it is taken.
    fn turn(
        harness: &mut egui_kittest::Harness<'static, crate::App>,
        modifiers: Modifiers,
        y: f32,
    ) {
        harness.event(Event::ModifiersChanged(modifiers));
        harness.event(wheel(modifiers, y));
        harness.run();
        harness.event(Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
    }

    #[test]
    fn row_height_survives_a_relayout_and_steps_back() {
        let (_engine, mut harness) = lanes_harness();
        let rows = Modifiers::ALT | Modifiers::SHIFT;
        turn(&mut harness, rows, 40.0);
        assert_eq!(harness.state().state().row_height, 19.0);
        harness.set_size(vec2(1200.0, 800.0));
        harness.run();
        assert_eq!(
            harness.state().state().row_height,
            19.0,
            "kept by a window resize"
        );
        turn(&mut harness, rows, -40.0);
        assert_eq!(harness.state().state().row_height, 15.0);
    }

    #[test]
    fn alt_wheel_zooms_the_time_axis_and_a_range_that_fits_scrolls_nothing() {
        let (_engine, mut harness) = lanes_harness();
        turn(&mut harness, Modifiers::ALT, 80.0);
        assert_eq!(harness.state().state().track_zoom, 4);
        // Three rows fit the view's height: the wheel scrolls nothing.
        harness.event(wheel(Modifiers::NONE, -200.0));
        harness.run();
        assert_eq!(harness.state().track_view.offset.y, 0.0);
    }

    type AppHarness = egui_kittest::Harness<'static, crate::App>;

    /// The centre of the cell at a row and bar, at the default zoom and row height.
    fn cell_at(harness: &AppHarness, row: usize, bar: usize) -> Pos2 {
        let grid = harness.get_by_role(Role::Grid).rect().min;
        grid + vec2((bar as f32 + 0.5) * 20.0, (row as f32 + 0.5) * 15.0)
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Presses at one cell and releases at another, Shift held when `shift`.
    fn drag(harness: &mut AppHarness, from: (usize, usize), to: (usize, usize), shift: bool) {
        let (from, to) = (
            cell_at(harness, from.0, from.1),
            cell_at(harness, to.0, to.1),
        );
        if shift {
            harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
        }
        harness.event(Event::PointerMoved(from));
        harness.event(button(from, true));
        harness.run();
        harness.event(Event::PointerMoved(to));
        harness.run();
        harness.event(button(to, false));
        harness.event(Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
    }

    fn selected(
        harness: &mut AppHarness,
    ) -> Option<(RangeInclusive<usize>, RangeInclusive<usize>)> {
        let app = harness.state_mut();
        let rows = rows(app.model_mut().song());
        app.track_selection?.ranges(&rows)
    }

    #[test]
    fn shift_press_extends_the_rectangle() {
        let (_engine, mut harness) = lanes_harness();
        drag(&mut harness, (0, 1), (0, 1), false);
        assert_eq!(selected(&mut harness), Some((0..=0, 1..=1)));
        drag(&mut harness, (2, 3), (2, 3), true);
        assert_eq!(selected(&mut harness), Some((0..=2, 1..=3)), "Shift+press");
        drag(&mut harness, (1, 5), (1, 5), false);
        assert_eq!(
            selected(&mut harness),
            Some((1..=1, 5..=5)),
            "a press starts anew"
        );
    }

    #[test]
    fn a_drag_up_and_left_keeps_the_pressed_cell() {
        let (_engine, mut harness) = lanes_harness();
        drag(&mut harness, (2, 3), (0, 1), false);
        assert_eq!(selected(&mut harness), Some((0..=2, 1..=3)));
        assert_eq!(
            harness.state_mut().model_mut().owner(),
            Some(Owner::Bars),
            "the view owns the clipboard"
        );
    }

    #[test]
    fn mod_a_selects_every_bar_from_the_first() {
        let (_engine, mut harness) = lanes_harness();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.run();
        assert_eq!(selected(&mut harness), Some((0..=2, 0..=BARS - 1)));
    }

    #[test]
    fn selection_text_in_accesskit() {
        let (_engine, mut harness) = lanes_harness();
        let grid = |harness: &AppHarness| harness.get_by_role(Role::Grid).value();
        assert_eq!(grid(&harness), None);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.run();
        let all = "Probe, bars 1–400 of 3 tracks";
        assert_eq!(grid(&harness).as_deref(), Some(all));
        drag(&mut harness, (1, 4), (1, 4), false);
        assert_eq!(
            grid(&harness).as_deref(),
            Some("Beatrice, bar 5 of 1 track")
        );
    }

    #[test]
    fn arrows_move_the_selection_and_stop_at_the_edges() {
        let (_engine, mut harness) = lanes_harness();
        drag(&mut harness, (0, 0), (1, 1), false);
        harness.key_press(Key::ArrowRight);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
        harness.key_press(Key::ArrowDown);
        harness.key_press(Key::ArrowDown);
        harness.run();
        assert_eq!(
            selected(&mut harness),
            Some((1..=2, 5..=6)),
            "a cell, a group, the last row"
        );
        harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
        harness.run();
        assert_eq!(
            selected(&mut harness),
            Some((1..=2, 0..=1)),
            "the first bar"
        );
    }

    /// Rows tall enough for every header control, the side and bottom panels hidden.
    fn headers_harness() -> (Option<cleo_engine::Engine>, AppHarness) {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown, state.bottom.shown) = (false, false, false);
        state.row_height = 70.0;
        let mut harness = harness(&mut engine, state);
        harness.run();
        (engine, harness)
    }

    fn click(harness: &mut AppHarness, pos: Pos2) {
        harness.event(Event::PointerMoved(pos));
        harness.event(button(pos, true));
        harness.run();
        harness.event(button(pos, false));
        harness.run();
    }

    fn probe(harness: &mut AppHarness) -> NodeId {
        harness.state_mut().model_mut().song().tracks[0].uid
    }

    #[test]
    fn bar_click_keeps_an_armed_track_armed() {
        let (_engine, mut harness) = headers_harness();
        harness.get_by_label("Probe · Arm MIDI").click();
        harness.run();
        let uid = probe(&mut harness);
        assert!(harness.state_mut().model_mut().armed(uid));
        assert_eq!(harness.state().selected, Some(uid), "arming selects");
        assert_eq!(selected(&mut harness), Some((0..=0, 0..=BARS - 1)));
        assert!(
            harness.query_by_label("Probe · MIDI channel").is_some(),
            "the channel shows"
        );
        let grid = harness.get_by_role(Role::Grid).rect().min;
        click(&mut harness, grid + vec2(5.5 * 20.0, 1.5 * 70.0));
        assert_eq!(selected(&mut harness), Some((1..=1, 5..=5)));
        assert!(harness.state_mut().model_mut().armed(uid), "still armed");
    }

    #[test]
    fn follow_shows_on_a_type_that_follows_and_toggles_the_tracks_follow() {
        let mut engine = None;
        let mut state = UiState::default();
        (state.browser.shown, state.rack.shown, state.bottom.shown) = (false, false, false);
        state.row_height = 80.0;
        let mut harness = harness_with(&mut engine, state, |song| {
            song.add(ModuleState::new("rodomonte").unwrap(), "Bass");
        });
        harness.run();
        assert!(
            harness.query_by_label("Probe · Follow Beatrice").is_none(),
            "Probe cannot follow"
        );
        harness.get_by_label("Bass · Follow Beatrice").click();
        harness.run();
        let model = harness.state_mut().model_mut();
        let uid = model.song().tracks[1].uid;
        assert!(model.song().track(uid).follow);
        harness.get_by_label("Bass · Follow Beatrice").click();
        harness.run();
        assert!(!harness.state_mut().model_mut().song().track(uid).follow);
    }

    #[test]
    fn header_click_selects_the_tracks_bars_and_its_module() {
        let (_engine, mut harness) = headers_harness();
        assert!(
            harness.query_by_label("Probe · MIDI channel").is_none(),
            "no channel while unselected"
        );
        let grid = harness.get_by_role(Role::Grid).rect().min;
        click(&mut harness, grid + vec2(30.0 - HEADER, 62.0));
        let uid = probe(&mut harness);
        assert_eq!(harness.state().selected, Some(uid));
        assert_eq!(selected(&mut harness), Some((0..=0, 0..=BARS - 1)));
        assert_eq!(
            harness.state_mut().model_mut().owner(),
            Some(Owner::Bars),
            "the view owns the clipboard"
        );
        assert!(!harness.state_mut().model_mut().armed(uid));
    }

    fn right_click(harness: &mut AppHarness, pos: Pos2) {
        let secondary = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        harness.event(Event::PointerMoved(pos));
        harness.event(secondary(true));
        harness.run();
        harness.event(secondary(false));
        harness.run();
    }

    /// The context menu's item, opened over the cell at a row and bar.
    fn menu_item(harness: &mut AppHarness, (row, bar): (usize, usize), item: &str) {
        let pos = cell_at(harness, row, bar);
        right_click(harness, pos);
        harness.get_by_label(item).click();
        harness.run();
    }

    fn timeline(harness: &mut AppHarness) -> cleo_engine::Timeline {
        let song = harness.state_mut().model_mut().song();
        song.transport.timeline.clone()
    }

    const TEMPO_FIELD: &str = "Tempo of the bars (BPM)";
    const LENGTH_FIELD: &str = "Length of the bars (sixteenths)";

    fn type_into(harness: &mut AppHarness, field: &str, typed: &str) {
        harness.get_by_label(field).focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.get_by_label(field).type_text(typed);
        harness.run();
    }

    #[test]
    fn bar_length_dialog_opens_at_the_first_selected_bars_length() {
        let (_engine, mut harness) = lanes_harness();
        let mut timeline = timeline(&mut harness);
        (timeline.bar_lengths[3], timeline.bar_lengths[4]) = (12, 8);
        harness.state_mut().model_mut().set_timeline(timeline);
        drag(&mut harness, (0, 3), (0, 4), false);
        menu_item(&mut harness, (0, 4), "Set length…");
        assert_eq!(
            selected(&mut harness),
            Some((0..=0, 3..=4)),
            "kept by the right click"
        );
        let shown = harness.get_by_label(LENGTH_FIELD).value();
        assert_eq!(shown.as_deref(), Some("12"));
    }

    #[test]
    fn closed_tempo_dialog_keeps_the_bars_tempo() {
        let (_engine, mut harness) = lanes_harness();
        drag(&mut harness, (0, 2), (0, 3), false);
        menu_item(&mut harness, (0, 2), "Set tempo…");
        type_into(&mut harness, TEMPO_FIELD, "90");
        harness.key_press(Key::Escape);
        harness.run();
        assert!(harness.query_by_label(TEMPO_FIELD).is_none(), "closed");
        assert_eq!(timeline(&mut harness).bar_tempos[2], None);
        menu_item(&mut harness, (0, 2), "Set tempo…");
        type_into(&mut harness, TEMPO_FIELD, "90");
        harness.key_press(Key::Enter);
        harness.run();
        let tempos = timeline(&mut harness).bar_tempos;
        assert_eq!(
            tempos[1..5],
            [None, Some(90), Some(90), None],
            "Enter sets the bars"
        );
    }

    #[test]
    fn closed_length_dialog_keeps_the_bars_length() {
        let (_engine, mut harness) = lanes_harness();
        drag(&mut harness, (0, 2), (0, 3), false);
        menu_item(&mut harness, (0, 2), "Set length…");
        type_into(&mut harness, LENGTH_FIELD, "8");
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.query_by_label(LENGTH_FIELD).is_none(), "closed");
        assert_eq!(timeline(&mut harness).bar_lengths[2], 16);
        menu_item(&mut harness, (0, 2), "Set length…");
        type_into(&mut harness, LENGTH_FIELD, "8");
        harness.get_by_label("OK").click();
        harness.run();
        let lengths = timeline(&mut harness).bar_lengths;
        assert_eq!(lengths[1..5], [16, 8, 8, 16], "OK sets the bars");
    }

    #[test]
    fn m_mutes_every_selected_bar_when_the_first_is_unmuted() {
        let (_engine, mut harness) = lanes_harness();
        let uid = probe(&mut harness);
        harness
            .state_mut()
            .model_mut()
            .set_bar_mute(uid, 2..=2, true);
        drag(&mut harness, (0, 1), (2, 3), false);
        let mutes = |harness: &mut AppHarness| {
            harness.state_mut().model_mut().song().track(uid).mute_score[..5].to_vec()
        };
        harness.key_press(Key::M);
        harness.run();
        assert_eq!(mutes(&mut harness), [false, true, true, true, false]);
        harness.key_press(Key::M);
        harness.run();
        assert_eq!(mutes(&mut harness), [false; 5], "the first is muted now");
    }

    #[test]
    fn menu_cut_and_paste_move_the_selection_and_delete_is_a_step() {
        let (_engine, mut harness) = lanes_harness();
        let uid = probe(&mut harness);
        let model = harness.state_mut().model_mut();
        model.set_colour(uid, 1, Some(Colour::Green));
        drag(&mut harness, (0, 1), (0, 2), false);
        menu_item(&mut harness, (0, 1), "Cut");
        let colour = |harness: &mut AppHarness, bar| {
            harness.state_mut().model_mut().song().track(uid).colours[bar]
        };
        assert_eq!(colour(&mut harness, 1), None);
        menu_item(&mut harness, (0, 1), "Paste");
        assert_eq!(colour(&mut harness, 1), Some(Colour::Green));
        assert_eq!(selected(&mut harness), Some((0..=0, 3..=4)));
        harness
            .state_mut()
            .model_mut()
            .set_colour(uid, 3, Some(Colour::Red));
        harness.key_press(Key::Delete);
        harness.run();
        assert_eq!(colour(&mut harness, 3), None);
        let undo = harness
            .state_mut()
            .model_mut()
            .undo_name()
            .map(|name| name.key);
        assert_eq!(undo, Some(cleo_model::undo::DELETE_BARS));
    }

    #[test]
    fn create_is_disabled_on_a_track_without_sequences() {
        let (_engine, mut harness) = lanes_harness();
        let model = harness.state_mut().model_mut();
        let effect = model.add(ModuleState::new("probe-effect").unwrap(), "Echo");
        let row = (rows(model.song()).iter())
            .position(|&row| row == Row::Track(effect))
            .unwrap();
        harness.run();
        for item in ["Create MIDI sequence", "Convert to MIDI"] {
            let pos = cell_at(&harness, row, 2);
            right_click(&mut harness, pos);
            let node = harness.get_by_label(item);
            assert!(node.accesskit_node().is_disabled(), "{item} on the effect");
            harness.key_press(Key::Escape);
            harness.run();
        }
        menu_item(&mut harness, (0, 2), "Create MIDI sequence");
        let uid = probe(&mut harness);
        let sequences = &harness.state_mut().model_mut().song().track(uid).sequences;
        assert_eq!(sequences.len(), 1, "on the probe");
    }

    /// The ruler's middle over a bar's centre, at the default zoom.
    fn ruler_at(harness: &AppHarness, bar: usize) -> Pos2 {
        cell_at(harness, 0, bar) - vec2(0.0, 7.5 + RULER / 2.0)
    }

    #[test]
    fn ruler_column_selection_equals_the_lanes() {
        let (_engine, mut harness) = lanes_harness();
        let secondary = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (from, to) = (ruler_at(&harness, 3), ruler_at(&harness, 5));
        harness.event(Event::PointerMoved(from));
        harness.event(secondary(from, true));
        harness.run();
        harness.event(Event::PointerMoved(to));
        harness.run();
        harness.event(secondary(to, false));
        harness.run();
        let columns = selected(&mut harness);
        assert_eq!(columns, Some((0..=2, 3..=5)));
        assert_eq!(harness.state_mut().model_mut().owner(), Some(Owner::Bars));
        drag(&mut harness, (0, 3), (2, 5), false);
        assert_eq!(selected(&mut harness), columns, "the lanes' own bars");
    }

    #[test]
    fn ruler_press_moves_the_cursor_unsnapped_and_ends_follow() {
        let (mut engine, mut harness) = lanes_harness();
        harness.state_mut().track_view.follow = true;
        let at = ruler_at(&harness, 3) + vec2(5.0, 0.0);
        click(&mut harness, at);
        crate::app::tests::process(&mut engine);
        let transport = harness.state_mut().model_mut().remote().transport();
        assert!((transport.position() - 3.75).abs() < 1e-3);
        assert!(!harness.state().track_view.follow);
    }

    #[test]
    fn follow_pages_by_five_sixths() {
        assert_eq!(followed(0.0, 499.0, 600.0), None);
        assert_eq!(followed(0.0, 501.0, 600.0), Some(500.0));
        assert_eq!(
            followed(500.0, 2100.0, 600.0),
            Some(2000.0),
            "a jump pages on"
        );
        assert_eq!(
            followed(2000.0, 100.0, 600.0),
            Some(0.0),
            "a loop pages back"
        );
    }

    #[test]
    fn overview_click_goes_to_the_bar_under_the_pointer() {
        let (_engine, mut harness) = lanes_harness();
        let overview = harness.get_by_label("Overview").rect();
        let group = pos2(
            overview.left() + overview.width() * 50.5 / 100.0,
            overview.center().y,
        );
        click(&mut harness, group);
        let grid = harness.get_by_role(Role::Grid).rect().min.x;
        let right = harness.ctx.content_rect().right();
        let shown = (grid + 202.0 * 20.0 - overview.left()) / (right - overview.left());
        assert!((0.45..0.55).contains(&shown), "group 51 centred: {shown}");
    }

    #[test]
    fn overview_draws_the_position_on_its_own_scale() {
        let rect = Rect::from_min_size(pos2(100.0, 0.0), vec2(400.0, 15.0));
        assert_eq!(
            overview_x(rect, 200.0),
            300.0,
            "the middle bar in the middle"
        );
        assert_eq!(
            overview_x(rect, BARS as f32),
            500.0,
            "the song's end at the right edge"
        );
    }

    #[test]
    fn loop_end_snaps_to_the_nearest_bar() {
        // Released at 0.33 and 0.95 of the third group.
        let group = 8.0;
        assert_eq!(snapped((group + 0.33 * 4.0, group + 0.95 * 4.0)), (9, 12));
    }

    fn the_loop(harness: &mut AppHarness) -> Loop {
        harness.state_mut().model_mut().song().transport.looping
    }

    /// The loop bar's middle at a place on the screen.
    fn loop_bar_at(harness: &AppHarness, x: f32) -> Pos2 {
        pos2(x, ruler_at(harness, 0).y - RULER / 2.0 - LOOP_BAR / 2.0)
    }

    /// The loop bar's screen place of a bar.
    fn bar_x(harness: &AppHarness, bar: f32) -> f32 {
        harness.get_by_role(Role::Grid).rect().min.x + bar * 20.0
    }

    /// Presses on the loop bar at `from`, drags to `to` and holds it there for `frames` of the
    /// harness's clock (a quarter of a second each), then releases.
    fn loop_drag(harness: &mut AppHarness, from: f32, to: f32, frames: usize) {
        let (from, to) = (loop_bar_at(harness, from), loop_bar_at(harness, to));
        harness.event(Event::PointerMoved(from));
        harness.event(button(from, true));
        harness.run();
        harness.event(Event::PointerMoved(from + vec2(10.0, 0.0)));
        harness.run();
        harness.event(Event::PointerMoved(to));
        harness.run_steps(frames);
        harness.event(button(to, false));
        harness.run();
    }

    fn offset(harness: &AppHarness) -> f32 {
        harness.state().track_view.offset.x
    }

    #[test]
    fn every_loop_drag_past_an_edge_scrolls() {
        let (_engine, mut harness) = lanes_harness();
        let content = harness.ctx.content_rect();
        let (left, right) = (content.left() + HEADER, content.right());
        let end = bar_x(&harness, 7.8);
        loop_drag(&mut harness, end, right + 20.0, 4);
        let scrolled = offset(&harness);
        assert!(scrolled > 0.0, "the end's drag");
        let moved = the_loop(&mut harness);
        assert_eq!((moved.on, moved.start), (true, 4));
        assert!(moved.end > 8);
        loop_drag(&mut harness, right - 30.0, left - 20.0, 4);
        assert!(offset(&harness) < scrolled, "the middle's drag");
        let back = the_loop(&mut harness);
        assert!(back.start < moved.start);
        assert_eq!(
            back.end - back.start,
            moved.end - moved.start,
            "the length kept"
        );
        harness.state_mut().model_mut().set_loop(Loop {
            on: false,
            start: 0,
            end: 1,
        });
        let before = offset(&harness);
        let pressed = ((100.0 + before) / 20.0).round() as u16;
        loop_drag(&mut harness, left + 100.0, right + 20.0, 4);
        assert!(offset(&harness) > before, "the new loop's drag");
        let new = the_loop(&mut harness);
        assert_eq!((new.on, new.start), (true, pressed));
    }

    #[test]
    fn loop_never_passes_the_song() {
        assert_eq!(snapped((399.6, 399.7)), (399, 400), "at least one bar");
        assert_eq!(snapped((5.2, 5.3)), (5, 6));
        let moved = LoopDrag::Move {
            start: 396.0,
            length: 4.0,
            grab: 398.0,
        };
        assert_eq!(moved.ends(500.0), (396.0, 400.0));
        assert_eq!(LoopDrag::Ends { fixed: 2.0 }.ends(-5.0), (0.0, 2.0));
        let (_engine, mut harness) = lanes_harness();
        let right = harness.ctx.content_rect().right();
        let end = bar_x(&harness, 7.8);
        loop_drag(&mut harness, end, right + 20.0, 200);
        assert_eq!(the_loop(&mut harness).end, BARS as u16);
        let at = offset(&harness);
        // The central panel's margin on both sides.
        let left = bar_x(&harness, 0.0) + at;
        let margin = left - HEADER - harness.ctx.content_rect().left();
        let lanes = right - margin - left;
        assert!(
            at <= BARS as f32 * 20.0 - lanes,
            "the scroll stops at the song's end"
        );
    }

    #[test]
    fn a_click_inside_the_loop_toggles_it() {
        let (_engine, mut harness) = lanes_harness();
        let inside = loop_bar_at(&harness, bar_x(&harness, 6.0));
        click(&mut harness, inside);
        assert!(the_loop(&mut harness).on);
        let outside = loop_bar_at(&harness, bar_x(&harness, 20.0));
        click(&mut harness, outside);
        assert!(the_loop(&mut harness).on, "a click outside");
        click(&mut harness, inside);
        let looping = the_loop(&mut harness);
        assert_eq!((looping.on, looping.start, looping.end), (false, 4, 8));
    }

    #[test]
    fn header_pan_tooltip_names_the_track() {
        let (_engine, mut harness) = headers_harness();
        let pan = harness.get_by_label("Probe · Strip · Pan").rect().center();
        harness.hover_at(pan);
        harness.run();
        let tooltip = (harness.get_all_by_label_contains("Probe · Strip · Pan"))
            .find(|node| node.accesskit_node().role() == Role::Label);
        let text = tooltip.expect("the tooltip").value().unwrap();
        assert_eq!(text.lines().next(), Some("Probe · Strip · Pan"));
    }
}
