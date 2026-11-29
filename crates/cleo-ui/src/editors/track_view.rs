//! The central panel: the song's tracks against its bars.

use super::{MIN_WIDTH, Zoom, ZoomWheel, row_height, zoomed_offset};
use crate::dialogs::bar_name;
use crate::state::UiState;
use crate::theme::palette;
use crate::widgets::pattern_name;
use crate::{Strings, keys};
use cleo_engine::{BARS, Lane, NodeId, PatternScore, SeqKind, Sequence, StripId};
use cleo_model::{Colour, Song};
use egui::{
    Align2, Color32, FontId, Layout, Painter, Pos2, Rect, Response, ScrollArea, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, accesskit::Role, pos2, vec2,
};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;

/// The track headers' width.
pub(crate) const HEADER: f32 = 100.0;
const LOOP_BAR: f32 = 8.0;
const RULER: f32 = 18.0;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Row {
    Track(NodeId),
    Beatrice,
    Master,
}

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
    /// The track's first lane with entries.
    Lane(&'s Lane),
}

/// The bar's cell by the precedence of a sequence, the pattern, the first lane.
pub(crate) fn cell(song: &Song, row: Row, bar: usize) -> Cell<'_> {
    let length = song.transport.timeline.bar_lengths[bar];
    match row {
        Row::Track(uid) => {
            let track = song.track(uid);
            let sequence = (track.sequences.iter()).find(|sequence| {
                let first = usize::from(sequence.first_bar());
                (first..first + usize::from(sequence.bars())).contains(&bar)
            });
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
            let content = match (muted, sequence, first_lane(&track.lanes)) {
                (true, _, _) | (false, None, None) => Content::Empty,
                (false, Some(sequence), _) => Content::Sequence(sequence),
                (false, None, Some(lane)) => Content::Lane(lane),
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
        Content::Lane(lane) => lane[bar * SIXTEENTHS..][..SIXTEENTHS].hash(&mut hasher),
    }
    hasher.finish()
}

/// The view's own state: the scroll, the zoom wheel, the cells seen.
#[derive(Default)]
pub(crate) struct TrackView {
    pub(crate) offset: Vec2,
    wheel: ZoomWheel,
    /// Each drawn cell's signature and when it last changed.
    seen: HashMap<(Row, usize), (u64, f64)>,
    /// A press in the lanes is extending the selection.
    selecting: bool,
}

impl TrackView {
    /// A new song's cells are not changes.
    pub(crate) fn forget_cells(&mut self) {
        self.seen.clear();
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

/// True when a selection gesture ended, which focuses the view.
pub(crate) fn show(
    ui: &mut Ui,
    song: &Song,
    strings: &Strings,
    view: &mut TrackView,
    state: &mut UiState,
    selection: &mut Option<TrackSelection>,
) -> bool {
    let full = ui.available_rect_before_wrap();
    let bottom = ui.spacing().interact_size.y;
    let top = full.top() + LOOP_BAR + RULER;
    let lanes = Rect::from_min_max(
        pos2(full.left() + HEADER, top),
        pos2(full.right(), full.bottom() - bottom),
    );
    let mut zoom = view.wheel.take(ui, lanes).map(|zoom| {
        let pointer = ui.ctx().pointer_hover_pos().unwrap_or(lanes.center());
        (zoom, pointer - lanes.min)
    });
    let buttons = Rect::from_min_max(pos2(lanes.left(), lanes.bottom()), full.max);
    if let Some(asked) = zoom_buttons(ui, strings, buttons) {
        zoom = Some((asked, lanes.size() / 2.0));
    }
    let old = vec2(cell_width(state), state.row_height);
    let mut scroll_to = None;
    match zoom {
        Some((Zoom::Time(steps), anchor)) => {
            let zoomed = i32::from(state.track_zoom) + steps;
            state.track_zoom = zoomed.clamp(ZOOM.0.into(), ZOOM.1.into()) as u8;
            let x = zoomed_offset(view.offset.x, anchor.x, old.x, cell_width(state));
            scroll_to = Some(vec2(x, view.offset.y));
        }
        Some((Zoom::Rows(steps), anchor)) => {
            state.row_height = row_height(state.row_height, steps, ROWS);
            let y = zoomed_offset(view.offset.y, anchor.y, old.y, state.row_height);
            scroll_to = Some(vec2(view.offset.x, y));
        }
        None => {}
    }
    let rows = rows(song);
    let size = vec2(cell_width(state), state.row_height);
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
                    draw_cell(
                        ui,
                        &painter.with_clip_rect(shown.intersect(painter.clip_rect())),
                        shown,
                        &cell,
                        bar,
                        changed.is_some(),
                    );
                }
            }
            if let Some(ranges) = selection.and_then(|selection| selection.ranges(&rows)) {
                outline(ui, painter, rect.min, size, ranges);
            }
            released
        })
    });
    view.offset = output.inner.state.clamped_offset();
    headers(ui, song, strings, &rows, full, lanes, view.offset.y, size.y);
    ruler(ui, full, lanes, view.offset.x, size.x);
    output.inner.inner
}

/// The selection's outline over its cells, from the lanes' origin.
fn outline(
    ui: &Ui,
    painter: &Painter,
    origin: Pos2,
    size: Vec2,
    (tracks, bars): (RangeInclusive<usize>, RangeInclusive<usize>),
) {
    let min = origin + vec2(*bars.start() as f32, *tracks.start() as f32) * size;
    let cells = vec2(bars.count() as f32, tracks.count() as f32) * size;
    let stroke = Stroke::new(2.0, palette(ui).selection);
    painter.rect_stroke(
        Rect::from_min_size(min, cells),
        0.0,
        stroke,
        StrokeKind::Inside,
    );
}

/// A press clears the selection and starts a rectangle there (Shift+press extends the current
/// one), the drag extends it, the release ends it; true on the release.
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
        view.selecting = true;
    }
    if let (true, Some(pos), Some(current)) = (
        view.selecting,
        response.interact_pointer_pos(),
        selection.as_mut(),
    ) {
        current.head = at(pos);
    }
    let released = view.selecting && !ui.input(|input| input.pointer.primary_down());
    if released {
        view.selecting = false;
    }
    released
}

/// The zoom buttons right to left: the rows' out and in, the time's out and in.
fn zoom_buttons(ui: &mut Ui, strings: &Strings, rect: Rect) -> Option<Zoom> {
    let mut zoom = None;
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(egui::Align::Center)),
        |ui| {
            for (text, key, asked) in [
                ("−", keys::ROWS_OUT, Zoom::Rows(-1)),
                ("+", keys::ROWS_IN, Zoom::Rows(1)),
                ("−", keys::TIME_OUT, Zoom::Time(-1)),
                ("+", keys::TIME_IN, Zoom::Time(1)),
            ] {
                if ui
                    .small_button(text)
                    .on_hover_text(strings.get(key))
                    .clicked()
                {
                    zoom = Some(asked);
                }
            }
        },
    );
    zoom
}

fn cell_width(state: &UiState) -> f32 {
    10.0 * f32::from(state.track_zoom)
}

/// The items of `size` each that a range of points shows, of `count`.
fn visible(range: egui::Rangef, size: f32, count: usize) -> std::ops::Range<usize> {
    let first = (range.min / size).floor().max(0.0) as usize;
    let end = (range.max / size).ceil().max(0.0) as usize;
    first.min(count)..end.min(count)
}

fn draw_cell(ui: &Ui, painter: &Painter, rect: Rect, cell: &Cell, bar: usize, changed: bool) {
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
        match cell.content {
            Content::Empty => {}
            Content::Sequence(sequence) => notes(painter, inner, sequence, bar, ink),
            Content::Lane(lane) => curve(painter, inner, lane, bar, ink),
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

/// Each row's name beside its lane, scrolled with the lanes.
#[expect(
    clippy::too_many_arguments,
    reason = "the view's layout, read once a frame"
)]
fn headers(
    ui: &Ui,
    song: &Song,
    strings: &Strings,
    rows: &[Row],
    full: Rect,
    lanes: Rect,
    offset: f32,
    height: f32,
) {
    let column = Rect::from_x_y_ranges(full.left()..=lanes.left(), lanes.y_range());
    let painter = ui.painter().with_clip_rect(column);
    let font = FontId::proportional(12.0);
    for index in visible(
        (offset..=offset + lanes.height()).into(),
        height,
        rows.len(),
    ) {
        let name = row_name(song, strings, rows[index]);
        let top = lanes.top() + index as f32 * height - offset;
        let at = pos2(column.left() + 4.0, top + height.min(18.0) / 2.0);
        painter.text(
            at,
            Align2::LEFT_CENTER,
            name,
            font.clone(),
            ui.visuals().text_color(),
        );
    }
}

/// The groups' names, and each bar's once a cell is wide enough.
fn ruler(ui: &Ui, full: Rect, lanes: Rect, offset: f32, width: f32) {
    let rect = Rect::from_x_y_ranges(lanes.x_range(), full.top() + LOOP_BAR..=lanes.top());
    let painter = ui.painter().with_clip_rect(rect);
    let visuals = ui.visuals();
    let font = FontId::proportional(11.0);
    for bar in visible((offset..=offset + lanes.width()).into(), width, BARS) {
        let x = lanes.left() + bar as f32 * width - offset;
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
    use crate::app::tests::harness;
    use cleo_modules::ModuleState;
    use egui::{Event, Key, Modifiers, MouseWheelUnit, TouchPhase};
    use egui_kittest::kittest::Queryable;

    fn song() -> Song {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        song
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
            None,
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
}
