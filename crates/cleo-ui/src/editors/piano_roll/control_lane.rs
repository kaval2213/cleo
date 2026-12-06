//! The piano roll's control lane: a strip's lane, a value 0–127 at each sixteenth of the song,
//! or a MIDI sequence's channel messages of one kind, a value at each grid cell; drawn, moved,
//! erased, selected for the clipboard; not undoable.

use super::{Cells, Grid, Scale, Tool, draw_lane_name, sequence, track, with_sequence};
use crate::theme::palette;
use crate::widgets::{desc_of, value_text};
use crate::{Strings, keys};
use cleo_engine::{BARS, Band, Control, Lane, NodeId, SeqEvent, SeqKind, Sequence, StripId};
use cleo_model::{Model, Song, Track};
use cleo_module::{Midi, ParamDesc, Steps, Unit};
use egui::{Id, Pos2, Rect, Sense, Shape, Stroke, Ui, WidgetInfo, accesskit::Role, pos2};
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

pub(super) const HEIGHT: f32 = 136.0;
/// A press this near a point moves it.
const NEAR: f32 = 4.0;
const DOT: f32 = 2.0;
/// A lane entry's, a controller's and channel pressure's highest value.
const MAX: u16 = 127;
const BEND_MAX: u16 = 16383;
const BEND_CENTRE: f32 = 8192.0;
const SIXTEENTHS: usize = 16;
/// The chooser's highest controller: 120–127 are channel mode messages.
pub(super) const CONTROLLERS: u8 = 119;

/// Pitch bend's value text, its range the module's.
const BEND: ParamDesc = ParamDesc {
    id: "bend",
    name: keys::PIANO_BEND,
    min: -1.0,
    max: 1.0,
    default: 0.0,
    steps: Steps::Continuous,
    unit: Some(Unit::Semitones),
    smoothing_ms: None,
    shown: None,
    automated: true,
};

/// The strip's controls whose lane plays: a send's while its slot has an effect, the
/// equaliser's while it is on, then the module's automated parameters.
pub(super) fn controls(song: &Song, strip: StripId) -> Vec<Control> {
    let (settings, sends, params) = match strip {
        StripId::Master => (song.master.strip, [false; 3], &[][..]),
        StripId::Node(uid) => {
            let track = song.track(uid);
            let sends = track.sends.map(|send| send.is_some());
            (track.strip, sends, track.module.module_type().params)
        }
    };
    let strip_controls = [
        Control::Volume,
        Control::Pan,
        Control::Send(0),
        Control::Send(1),
        Control::Send(2),
        Control::Band(Band::Bass),
        Control::Band(Band::Medium),
        Control::Band(Band::Treble),
        Control::MediumFrequency,
    ];
    let module = (params.iter().enumerate())
        .filter(|(_, desc)| desc.automated)
        .map(|(index, _)| Control::Param(index as u16));
    (strip_controls.into_iter())
        .filter(|control| match control {
            Control::Send(slot) => sends[*slot],
            Control::Band(_) | Control::MediumFrequency => settings.equaliser,
            Control::Volume | Control::Pan | Control::Param(_) => true,
        })
        .chain(module)
        .collect()
}

/// The control's name, a drum line's own control after its line's ("Conga 1 · Pitch").
pub(super) fn name(song: &Song, strings: &Strings, strip: StripId, control: Control) -> String {
    let name = strings.get(desc_of(song, strip, control).name);
    let (StripId::Node(uid), Control::Param(index)) = (strip, control) else {
        return name;
    };
    let module = &song.track(uid).module;
    match module.param_line(usize::from(index)) {
        Some(line) => format!("{} · {name}", strings.get(module.lines()[line].name)),
        None => name,
    }
}

/// The strip's lanes with entries.
pub(super) fn lanes(song: &Song, strip: StripId) -> &[(Control, Box<Lane>)] {
    match strip {
        StripId::Master => &song.master.lanes,
        StripId::Node(uid) => &song.track(uid).lanes,
    }
}

fn held(song: &Song, strip: StripId, control: Control) -> Option<&Lane> {
    let mut lanes = lanes(song, strip).iter();
    lanes
        .find(|(held, _)| *held == control)
        .map(|(_, lane)| &**lane)
}

/// An entry's value in its control's unit.
fn entry_text(strings: &Strings, desc: &ParamDesc, entry: u8) -> String {
    value_text(strings, desc, desc.from_midi(entry))
}

/// The channel the lane edits a track's sequence messages on: its MIDI channel, All as 1.
fn channel(track: &Track) -> u8 {
    track.channel.unwrap_or(0)
}

/// The controllers a sequence holds on its track's channel.
pub(super) fn controllers(song: &Song, uid: NodeId, first_bar: u16) -> BTreeSet<u8> {
    let Some(track) = track(song, uid) else {
        return BTreeSet::new();
    };
    let channel = channel(track);
    let events = sequence(track, first_bar).map_or(&[][..], Sequence::events);
    (events.iter())
        .filter_map(|event| match event.kind {
            SeqKind::Midi(Midi::Control {
                channel: held,
                controller,
                ..
            }) if held == channel => Some(controller),
            _ => None,
        })
        .collect()
}

/// A kind of channel message of a sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Message {
    Controller(u8),
    Bend,
    Pressure,
}

impl Message {
    fn max(self) -> u16 {
        match self {
            Self::Bend => BEND_MAX,
            Self::Controller(_) | Self::Pressure => MAX,
        }
    }

    /// Its value when `midi` is of this kind on `channel`.
    fn value(self, midi: Midi, channel: u8) -> Option<u16> {
        if midi.channel() != channel {
            return None;
        }
        match (self, midi) {
            (
                Self::Controller(number),
                Midi::Control {
                    controller, value, ..
                },
            ) if controller == number => Some(value.into()),
            (Self::Bend, Midi::PitchBend { value, .. }) => Some(value),
            (Self::Pressure, Midi::ChannelPressure { pressure, .. }) => Some(pressure.into()),
            _ => None,
        }
    }

    fn of(self, event: &SeqEvent, channel: u8) -> Option<u16> {
        match event.kind {
            SeqKind::Midi(midi) => self.value(midi, channel),
            SeqKind::Note { .. } => None,
        }
    }

    fn midi(self, channel: u8, value: u16) -> Midi {
        match self {
            Self::Controller(controller) => Midi::Control {
                channel,
                controller,
                value: value as u8,
            },
            Self::Bend => Midi::PitchBend { channel, value },
            Self::Pressure => Midi::ChannelPressure {
                channel,
                pressure: value as u8,
            },
        }
    }

    pub(super) fn name(self, strings: &Strings) -> String {
        match self {
            Self::Controller(number) => {
                strings.format(keys::PIANO_CONTROLLER, &[("number", number.into())])
            }
            Self::Bend => strings.get(keys::PIANO_BEND),
            Self::Pressure => strings.get(keys::PIANO_PRESSURE),
        }
    }

    /// The value's text, pitch bend in semitones over the module's `bend_semitones` each way.
    fn text(self, strings: &Strings, value: u16, bend_semitones: f32) -> String {
        match self {
            Self::Bend => {
                let share = (f32::from(value) - BEND_CENTRE) / BEND_CENTRE;
                let desc = ParamDesc {
                    min: -bend_semitones,
                    max: bend_semitones,
                    ..BEND
                };
                value_text(strings, &desc, share * bend_semitones)
            }
            Self::Controller(_) | Self::Pressure => value.to_string(),
        }
    }
}

/// The chooser's pick, kept while other targets show: a strip's control or a kind of message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Chosen {
    Strip(Control),
    Message(Message),
}

/// What the lane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    /// A strip's lane, a point a sixteenth of the song.
    Lane(StripId, Control),
    /// A sequence's messages on its track's channel, a point a grid cell.
    Messages {
        uid: NodeId,
        first_bar: u16,
        message: Message,
    },
}

impl Shown {
    pub(super) fn chosen(self) -> Chosen {
        match self {
            Self::Lane(_, control) => Chosen::Strip(control),
            Self::Messages { message, .. } => Chosen::Message(message),
        }
    }

    pub(super) fn name(self, song: &Song, strings: &Strings) -> String {
        match self {
            Self::Lane(strip, control) => name(song, strings, strip, control),
            Self::Messages { message, .. } => message.name(strings),
        }
    }

    pub(super) fn max(self) -> u16 {
        match self {
            Self::Lane(..) => MAX,
            Self::Messages { message, .. } => message.max(),
        }
    }

    /// A value in its control's unit.
    fn text(self, song: &Song, strings: &Strings, value: u16) -> String {
        match self {
            Self::Lane(strip, control) => {
                entry_text(strings, desc_of(song, strip, control), value as u8)
            }
            Self::Messages { uid, message, .. } => {
                message.text(strings, value, song.track(uid).module.bend_semitones())
            }
        }
    }

    /// The song's values at its points: a lane's every sixteenth, a sequence's every cell of
    /// `span`, a cell holding its last message.
    fn points(self, song: &Song, span: Span) -> Vec<Option<u16>> {
        match self {
            Self::Lane(strip, control) => match held(song, strip, control) {
                Some(lane) => lane.iter().map(|entry| entry.map(u16::from)).collect(),
                None => vec![None; BARS * SIXTEENTHS],
            },
            Self::Messages {
                uid,
                first_bar,
                message,
            } => {
                let mut points = vec![None; span.count];
                let Some(track) = track(song, uid) else {
                    return points;
                };
                let channel = channel(track);
                let events = sequence(track, first_bar).map_or(&[][..], Sequence::events);
                for event in events {
                    if let Some(value) = message.of(event, channel) {
                        points[span.point(event.tick)] = Some(value);
                    }
                }
                points
            }
        }
    }
}

/// The points the view shows: a lane's sixteenths over its content's bars, or a sequence's
/// grid cells; `width` points each.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    first: usize,
    count: usize,
    width: f32,
    /// A point's ticks in the shown sequence.
    ticks: f64,
}

impl Span {
    pub(super) fn new(shown: Shown, sequence: &Sequence, scale: Scale, grid: Grid) -> Self {
        match shown {
            Shown::Lane(..) => Self::sixteenths(sequence, scale.zoom.bar),
            Shown::Messages { .. } => {
                let cells = Cells::new(grid, scale);
                let ticks = f64::from(sequence.bars()) * f64::from(scale.per_bar);
                Self {
                    first: 0,
                    count: (ticks / cells.ticks).round() as usize,
                    width: cells.width,
                    ticks: cells.ticks,
                }
            }
        }
    }

    /// Whether both have the same points, whatever their width.
    fn same_points(self, other: Self) -> bool {
        (self.first, self.count, self.ticks.to_bits())
            == (other.first, other.count, other.ticks.to_bits())
    }

    /// The span's points within `points`.
    fn range(self) -> std::ops::Range<usize> {
        self.first..self.first + self.count
    }

    fn sixteenths(sequence: &Sequence, bar: f32) -> Self {
        let first = SIXTEENTHS * usize::from(sequence.first_bar());
        let count = SIXTEENTHS * usize::from(sequence.bars());
        Self {
            first,
            count: count.min(BARS * SIXTEENTHS - first),
            width: bar / SIXTEENTHS as f32,
            ticks: f64::from(sequence.resolution()) / 4.0,
        }
    }

    /// The point at a content x, clamped to the span.
    fn at(self, x: f32) -> usize {
        self.first + ((x / self.width).max(0.0) as usize).min(self.count - 1)
    }

    /// A point's content x, at its start.
    fn x(self, point: usize) -> f32 {
        (point - self.first) as f32 * self.width
    }

    /// A point's first tick from the span's start, rounded as the note area's cells.
    fn tick(self, point: usize) -> u32 {
        ((point - self.first) as f64 * self.ticks).round() as u32
    }

    /// The last point starting at or before `tick`, clamped to the span.
    fn point(self, tick: u32) -> usize {
        let after = ((f64::from(tick) + 0.5) / self.ticks).ceil() as usize;
        self.first + after.saturating_sub(1).min(self.count - 1)
    }
}

/// The value at a lane height `y` of `height`, the top `max`.
fn value(y: f32, (height, max): (f32, u16)) -> u16 {
    let max = f32::from(max);
    ((1.0 - y / height) * max).round().clamp(0.0, max) as u16
}

fn y(value: u16, (height, max): (f32, u16)) -> f32 {
    height * (1.0 - f32::from(value) / f32::from(max))
}

/// The points from `from` to `to`, both included, on the line between their values.
fn line(points: &mut [Option<u16>], from: (usize, u16), to: (usize, u16)) {
    let ((first, low), (last, high)) = if from.0 <= to.0 {
        (from, to)
    } else {
        (to, from)
    };
    let length = (last - first).max(1) as f32;
    for (step, point) in points[first..=last].iter_mut().enumerate() {
        let share = step as f32 / length;
        let value = f32::from(low) + share * (f32::from(high) - f32::from(low));
        *point = Some(value.round() as u16);
    }
}

/// The point nearest a lane position, within `NEAR` points.
fn near(points: &[Option<u16>], span: Span, scale: (f32, u16), at: Pos2) -> Option<usize> {
    let near = span.at(at.x - NEAR)..=span.at(at.x + NEAR);
    (near.filter_map(|point| Some((point, points[point]?))))
        .map(|(point, value)| {
            let drawn = pos2(span.x(point), y(value, scale));
            (point, drawn.distance(at))
        })
        .filter(|(_, distance)| *distance <= NEAR)
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(point, _)| point)
}

/// The events with the message's in the `changed` points' ticks replaced by those points'
/// values; a tick several points round to takes the last.
fn rewritten(
    events: &[SeqEvent],
    (message, channel): (Message, u8),
    span: Span,
    (changed, points): (RangeInclusive<usize>, &[Option<u16>]),
) -> Vec<SeqEvent> {
    let ticks = span.tick(*changed.start())..span.tick(changed.end() + 1);
    let replaced =
        |event: &SeqEvent| (ticks.contains(&event.tick)) && (message.of(event, channel).is_some());
    let kept = events.iter().filter(|event| !replaced(event)).copied();
    let written =
        (changed.filter(|&point| span.tick(point) < span.tick(point + 1))).filter_map(|point| {
            let value = points[point]?;
            let kind = SeqKind::Midi(message.midi(channel, value));
            let tick = span.tick(point);
            Some(SeqEvent { tick, kind })
        });
    kept.chain(written).collect()
}

/// A gesture on the lane from its press to its release, on a copy written at the release.
pub(super) struct Drawing {
    shown: Shown,
    span: Span,
    before: Vec<Option<u16>>,
    /// The points as the gesture leaves them so far.
    points: Vec<Option<u16>>,
    gesture: Gesture,
}

enum Gesture {
    /// The last point drawn, the next drawn on the line from it.
    Draw { from: (usize, u16) },
    /// The points without the pressed one, and where the drag puts it.
    Move {
        base: Vec<Option<u16>>,
        at: (usize, u16),
    },
    /// The last point cleared.
    Erase { from: usize },
}

impl Drawing {
    /// A press at a point and value: Draw's line from the last point when `from` (a shifted
    /// press), else moves the point pressed `near`, else draws a point; Erase clears the point.
    fn press(
        (shown, span): (Shown, Span),
        before: Vec<Option<u16>>,
        tool: Tool,
        at: (usize, u16),
        (from, near): (Option<(usize, u16)>, Option<usize>),
    ) -> Option<Self> {
        let mut points = before.clone();
        let gesture = match (tool, from, near) {
            (Tool::Draw, Some(from), _) => {
                line(&mut points, from, at);
                Gesture::Draw { from: at }
            }
            (Tool::Draw, None, Some(pressed)) => {
                let mut base = before.clone();
                base[pressed] = None;
                Gesture::Move { base, at }
            }
            (Tool::Draw, None, None) => {
                points[at.0] = Some(at.1);
                Gesture::Draw { from: at }
            }
            (Tool::Erase, ..) => {
                points[at.0] = None;
                Gesture::Erase { from: at.0 }
            }
            (Tool::Select, ..) => return None,
        };
        let mut drawing = Self {
            shown,
            span,
            before,
            points,
            gesture,
        };
        drawing.drag(at);
        Some(drawing)
    }

    /// The pointer at a point and value: Draw and Erase act on every point passed.
    fn drag(&mut self, to: (usize, u16)) {
        match &mut self.gesture {
            Gesture::Draw { from } => {
                line(&mut self.points, *from, to);
                *from = to;
            }
            Gesture::Move { base, at } => {
                self.points.clone_from(base);
                self.points[to.0] = Some(to.1);
                *at = to;
            }
            Gesture::Erase { from } => {
                let passed = (*from).min(to.0)..=(*from).max(to.0);
                self.points[passed].fill(None);
                *from = to.0;
            }
        }
    }

    /// The point a Shift+press next draws its line from.
    fn last_point(&self) -> Option<(usize, u16)> {
        match self.gesture {
            Gesture::Draw { from } | Gesture::Move { at: from, .. } => Some(from),
            Gesture::Erase { .. } => None,
        }
    }

    /// The points the gesture changed into the song.
    pub(super) fn finish(self, model: &mut Model) {
        write(model, (self.shown, self.span), &self.before, &self.points);
    }
}

/// The points that differ from `before` into the song.
fn write(
    model: &mut Model,
    (shown, span): (Shown, Span),
    before: &[Option<u16>],
    points: &[Option<u16>],
) {
    let differs = |(before, after): (&Option<u16>, &Option<u16>)| before != after;
    let pairs = || before.iter().zip(points.iter());
    let (Some(first), Some(last)) = (pairs().position(differs), pairs().rposition(differs)) else {
        return;
    };
    match shown {
        Shown::Lane(strip, control) => {
            let entries = points[first..=last].iter();
            let entries = entries
                .map(|entry| entry.map(|value| value as u8))
                .collect();
            model.set_lane(strip, control, first, entries);
        }
        Shown::Messages {
            uid,
            first_bar,
            message,
        } => {
            let Some(track) = track(model.song(), uid) else {
                return;
            };
            let Some(held) = sequence(track, first_bar) else {
                return;
            };
            let changed = (first..=last, points);
            let events = rewritten(held.events(), (message, channel(track)), span, changed);
            let written = Sequence::new(first_bar, held.bars(), held.resolution(), events);
            let sequences = with_sequence(track, written);
            model.set_sequences(uid, sequences);
        }
    }
}

/// Points of a lane selected with Select, for the clipboard.
#[derive(Clone, Debug)]
struct Selection {
    shown: Shown,
    span: Span,
    points: RangeInclusive<usize>,
}

impl Selection {
    /// Copy: the selected points, empty ones included.
    fn copy(&self, model: &mut Model) {
        let points = self.shown.points(model.song(), self.span);
        let values = points[self.points.clone()].to_vec();
        model.copy_points(values, self.shown.max());
    }

    /// Delete: the selected points emptied, so the lane holds its last value.
    fn clear(&self, model: &mut Model) {
        let before = self.shown.points(model.song(), self.span);
        let mut points = before.clone();
        points[self.points.clone()].fill(None);
        write(model, (self.shown, self.span), &before, &points);
    }

    /// Paste: the copied points from the selection's start, cut at the span's end.
    fn paste(&self, model: &mut Model) {
        let Some(values) = model.copied_points(self.shown.max()) else {
            return;
        };
        let before = self.shown.points(model.song(), self.span);
        let mut points = before.clone();
        let start = *self.points.start();
        let end = self.span.range().end.min(start + values.len());
        points[start..end].copy_from_slice(&values[..end - start]);
        write(model, (self.shown, self.span), &before, &points);
    }
}

/// The control lane's state: the lane picked, the gesture, the last point drawn.
#[derive(Default)]
pub(crate) struct State {
    /// The lane the chooser picked under a sequence or a pattern; `None` hides it.
    pub(super) chosen: Option<Chosen>,
    drawing: Option<Drawing>,
    /// What the last gesture drew on and the point it left, Shift+press's line's start.
    last: Option<(Shown, (usize, u16))>,
    selection: Option<Selection>,
    /// The point Select's press took, while held.
    selecting: Option<usize>,
}

impl State {
    /// Forgets a selection of points no longer shown.
    pub(super) fn keep_selection(&mut self, shown: Option<(Shown, Span)>) {
        let kept = |selection: &Selection| {
            shown.is_some_and(|(shown, span)| {
                (selection.shown == shown) && (selection.span.same_points(span))
            })
        };
        if !self.selection.as_ref().is_some_and(kept) {
            self.selection = None;
            self.selecting = None;
        }
    }

    /// Copy: whether points were selected.
    pub(crate) fn copy(&self, model: &mut Model) -> bool {
        self.selection
            .as_ref()
            .inspect(|selection| selection.copy(model))
            .is_some()
    }

    /// Cut: copies the selected points and empties them; whether points were selected.
    pub(crate) fn cut(&self, model: &mut Model) -> bool {
        let copied = self.copy(model);
        self.delete(model);
        copied
    }

    pub(crate) fn delete(&self, model: &mut Model) {
        if let Some(selection) = &self.selection {
            selection.clear(model);
        }
    }

    /// Paste: at the selection's start; nothing without a selection.
    pub(crate) fn paste(&self, model: &mut Model) {
        if let Some(selection) = &self.selection {
            selection.paste(model);
        }
    }

    /// "Volume values": the selected lane's name, for the system clipboard.
    pub(crate) fn text(&self, song: &Song, strings: &Strings) -> Option<String> {
        let name = self.selection.as_ref()?.shown.name(song, strings);
        Some(strings.format(keys::CLIPBOARD_LANE, &[("lane", name.into())]))
    }

    /// Select's press and drag: the points from the pressed one to the pointer's.
    fn select(&mut self, (shown, span): (Shown, Span), pressed: bool, at: Option<usize>) {
        if let (true, Some(at)) = (pressed, at) {
            self.selecting = Some(at);
        }
        if let (Some(from), Some(to)) = (self.selecting, at) {
            let points = from.min(to)..=from.max(to);
            self.selection = Some(Selection {
                shown,
                span,
                points,
            });
        }
    }
}

/// The lane `shown` at `rect` over `span`, its name in the key column's `named`, scrolled with
/// the notes by `offset`: whether pressed, and the release's gesture to finish.
pub(super) fn show(
    ui: &Ui,
    (song, strings): (&Song, &Strings),
    (state, tool): (&mut State, Tool),
    (rect, named): (Rect, Rect),
    (shown, span): (Shown, Span),
    offset: f32,
) -> (bool, Option<Drawing>) {
    if rect.height() <= 0.0 {
        return (false, None);
    }
    let name = shown.name(song, strings);
    let response = ui.interact(rect, Id::unique("piano control lane"), Sense::drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Group, true, &name));
    let scale = (rect.height(), shown.max());
    let local = |pos: Pos2| pos2(pos.x - rect.left() + offset, pos.y - rect.top());
    let point = |pos: Pos2| {
        let at = local(pos);
        (span.at(at.x), value(at.y, scale))
    };
    let (pressed, shifted, down, pointer) = ui.input(|input| {
        let pointer = &input.pointer;
        let (pressed, down) = (pointer.primary_pressed(), pointer.primary_down());
        (pressed, input.modifiers.shift, down, pointer.latest_pos())
    });
    let pressed = (pressed) && (response.is_pointer_button_down_on());
    let points = shown.points(song, span);
    if tool == Tool::Select {
        let at = pointer.filter(|_| down).map(|pos| point(pos).0);
        state.select((shown, span), pressed, at);
    }
    if let (true, Some(pos)) = (pressed, response.interact_pointer_pos()) {
        let from = (state.last)
            .filter(|&(held, _)| (shifted) && (held == shown))
            .map(|(_, from)| from);
        let near = near(&points, span, scale, local(pos));
        let before = points.clone();
        state.drawing = Drawing::press((shown, span), before, tool, point(pos), (from, near));
    }
    if let (Some(drawing), Some(pos)) = (state.drawing.as_mut(), pointer) {
        drawing.drag(point(pos));
    }
    let drawn = (state.drawing.as_ref())
        .filter(|drawing| drawing.shown == shown)
        .map(|drawing| &drawing.points[..]);
    let selected = state
        .selection
        .as_ref()
        .map(|selection| selection.points.clone());
    draw(
        ui,
        rect,
        (span, offset, scale.1),
        (drawn.unwrap_or(&points), selected),
    );
    draw_lane_name(ui, named, &name);
    if let Some(pos) = response.hover_pos() {
        response.on_hover_text_at_pointer(shown.text(song, strings, point(pos).1));
    }
    if down {
        return (pressed, None);
    }
    state.selecting = None;
    let finished = state.drawing.take();
    if let Some(at) = finished.as_ref().and_then(Drawing::last_point) {
        state.last = Some((shown, at));
    }
    (pressed, finished)
}

/// The selected points' band, then the held value as steps, a dot at each point with a value
/// in the span shown.
fn draw(
    ui: &Ui,
    rect: Rect,
    (span, offset, max): (Span, f32, u16),
    (points, selected): (&[Option<u16>], Option<RangeInclusive<usize>>),
) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    if let Some(selected) = selected {
        let x = |point: usize| rect.left() - offset + span.x(point);
        let band =
            Rect::from_x_y_ranges(x(*selected.start())..=x(selected.end() + 1), rect.y_range());
        painter.rect_filled(
            band,
            0.0,
            ui.visuals().selection.bg_fill.gamma_multiply(0.5),
        );
    }
    let ink = palette(ui).accent;
    let scale = (rect.height(), max);
    let at = |x: f32, value: u16| pos2(x, rect.top() + y(value, scale));
    let shown = span.at(offset)..=span.at(offset + rect.width());
    let mut value = points[..*shown.start()]
        .iter()
        .rev()
        .find_map(|point| *point);
    let mut line: Vec<Pos2> = value
        .map(|value| at(rect.left(), value))
        .into_iter()
        .collect();
    let mut dots = Vec::new();
    for point in shown {
        let Some(held) = points[point] else {
            continue;
        };
        let x = rect.left() - offset + span.x(point);
        line.extend(value.map(|value| at(x, value)));
        line.push(at(x, held));
        dots.push(at(x, held));
        value = Some(held);
    }
    if value.is_none() {
        return;
    }
    line.extend(value.map(|value| at(rect.right(), value)));
    painter.add(Shape::line(line, Stroke::new(1.0, ink)));
    for dot in dots {
        painter.circle_filled(dot, DOT, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PianoZoom;

    #[test]
    fn a_lanes_value_text_is_in_its_unit() {
        let strings = Strings::english();
        let desc = ParamDesc {
            id: "time",
            name: "time",
            min: 0.0,
            max: 2000.0,
            default: 0.0,
            steps: Steps::Continuous,
            unit: Some(Unit::Ms),
            smoothing_ms: None,
            shown: None,
            automated: true,
        };
        assert_eq!(entry_text(&strings, &desc, 127), "2.00 s");
        assert_eq!(entry_text(&strings, &desc, 0), "0.00 ms");
    }

    #[test]
    fn a_drum_lines_controls_are_named_by_its_line() {
        let mut song = Song::new(120);
        let module = cleo_modules::ModuleState::new("probe-drums").unwrap();
        song.add(module, "Drums");
        let strip = StripId::Node(song.tracks.last().unwrap().uid);
        let strings = Strings::english();
        let named = |index| name(&song, &strings, strip, Control::Param(index));
        assert_eq!(named(2), "Click · Pitch");
        assert_eq!(named(3), "Click · Decay");
        assert_eq!(name(&song, &strings, strip, Control::Volume), "Volume");
    }

    #[test]
    fn pitch_bends_text_is_in_semitones_over_the_modules_range() {
        let strings = Strings::english();
        let text = |value| Message::Bend.text(&strings, value, 2.0);
        assert_eq!(text(0), "−2.0 st");
        assert_eq!(text(12288), "+1.0 st");
        assert_eq!(text(16383), "+2.0 st");
        assert_eq!(Message::Controller(7).text(&strings, 100, 2.0), "100");

        let mut song = Song::new(120);
        song.add(cleo_modules::ModuleState::new("erminia").unwrap(), "Poly");
        let uid = song.tracks.last().unwrap().uid;
        let shown = Shown::Messages {
            uid,
            first_bar: 0,
            message: Message::Bend,
        };
        assert_eq!(
            shown.text(&song, &strings, 0),
            "−7.0 st",
            "BEND SENS DCO full"
        );
        let bend_dco = (song.track(uid).module.module_type().params.iter())
            .position(|desc| desc.id == "bend-dco")
            .unwrap();
        song.track_mut(uid).module.set_param(bend_dco, 0.5);
        assert_eq!(
            shown.text(&song, &strings, 0),
            "−1.0 st",
            "99.5 cents at half"
        );
    }

    #[test]
    fn a_line_sets_every_point_between_its_ends() {
        let mut lane = vec![None; BARS * SIXTEENTHS];
        line(&mut lane, (20, 0), (16, 127));
        assert_eq!(
            lane[15..22],
            [None, Some(127), Some(95), Some(64), Some(32), Some(0), None]
        );
    }

    #[test]
    fn a_press_near_a_point_moves_it() {
        // 64 points a bar: 4 points a sixteenth.
        let span = Span::sixteenths(&Sequence::new(2, 4, 4, Vec::new()), 64.0);
        let mut before = vec![None; BARS * SIXTEENTHS];
        before[40] = Some(64);
        let scale = (HEIGHT, MAX);
        let pressed = pos2(span.x(40) + 3.0, y(64, scale) - 2.0);
        assert_eq!(near(&before, span, scale, pressed), Some(40));
        assert_eq!(
            near(&before, span, scale, pressed + egui::vec2(3.0, 0.0)),
            None
        );
        let shown = (Shown::Lane(StripId::Master, Control::Volume), span);
        let mut drawing = Drawing::press(shown, before, Tool::Draw, (40, 64), (None, Some(40)))
            .expect("Draw edits");
        drawing.drag((44, 100));
        assert_eq!((drawing.points[40], drawing.points[44]), (None, Some(100)));
        assert_eq!(drawing.last_point(), Some((44, 100)));
    }

    fn control(tick: u32, channel: u8, controller: u8, value: u8) -> SeqEvent {
        let midi = Midi::Control {
            channel,
            controller,
            value,
        };
        SeqEvent {
            tick,
            kind: SeqKind::Midi(midi),
        }
    }

    /// A sequence of one bar at 480 ticks a quarter on the 1/16 grid: 120 ticks a cell.
    fn cells() -> Span {
        let sequence = Sequence::new(0, 1, 480, Vec::new());
        let zoom = PianoZoom {
            bar: 128.0,
            row: 4.0,
        };
        let scale = Scale::new(zoom, 480, (0, 127));
        let shown = Shown::Messages {
            uid: NodeId(1),
            first_bar: 0,
            message: Message::Controller(7),
        };
        Span::new(shown, &sequence, scale, Grid::Sixteenth)
    }

    #[test]
    fn a_cell_holds_its_last_message_and_a_rewrite_keeps_the_others() {
        let span = cells();
        assert_eq!(span.count, 16);
        assert_eq!((span.point(0), span.point(119), span.point(120)), (0, 0, 1));
        let events = [
            control(130, 0, 7, 10),
            control(200, 0, 7, 20),
            control(250, 0, 1, 30),
            control(250, 1, 7, 40),
            control(500, 0, 7, 50),
        ];
        let message = (Message::Controller(7), 0);
        let mut points = vec![None; span.count];
        for event in &events {
            if let Some(value) = message.0.of(event, 0) {
                points[span.point(event.tick)] = Some(value);
            }
        }
        assert_eq!(points[1..5], [Some(20), None, None, Some(50)]);
        points[1] = Some(90);
        points[2] = Some(91);
        let mut written = rewritten(&events, message, span, (1..=2, &points));
        written.sort_by_key(|event| event.tick);
        let expected = [
            control(120, 0, 7, 90),
            control(240, 0, 7, 91),
            control(250, 0, 1, 30),
            control(250, 1, 7, 40),
            control(500, 0, 7, 50),
        ];
        assert_eq!(
            written, expected,
            "cells 1 and 2 rewritten, the others kept"
        );
    }
}
