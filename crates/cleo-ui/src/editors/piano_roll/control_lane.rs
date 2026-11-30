//! The piano roll's control lane: a strip's lane, a value 0–127 at each sixteenth of the song,
//! drawn, moved and erased; not undoable.

use super::{Tool, draw_lane_name};
use crate::Strings;
use crate::theme::palette;
use crate::widgets::{desc_of, value_text};
use cleo_engine::{BARS, Band, Control, Lane, Sequence, StripId};
use cleo_model::{Model, Song};
use cleo_module::ParamDesc;
use egui::{Id, Pos2, Rect, Sense, Shape, Stroke, Ui, WidgetInfo, accesskit::Role, pos2};

pub(super) const HEIGHT: f32 = 136.0;
/// A press this near a point moves it.
const NEAR: f32 = 4.0;
const DOT: f32 = 2.0;
const MAX: f32 = 127.0;
const SIXTEENTHS: usize = 16;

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

pub(super) fn name(song: &Song, strings: &Strings, strip: StripId, control: Control) -> String {
    strings.get(desc_of(song, strip, control).name)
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

/// The lane's sixteenths the view shows: its content's bars, `width` points each.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    first: usize,
    count: usize,
    width: f32,
}

impl Span {
    pub(super) fn new(sequence: &Sequence, bar: f32) -> Self {
        let first = SIXTEENTHS * usize::from(sequence.first_bar());
        let count = SIXTEENTHS * usize::from(sequence.bars());
        Self {
            first,
            count: count.min(BARS * SIXTEENTHS - first),
            width: bar / SIXTEENTHS as f32,
        }
    }

    /// The sixteenth at a content x, clamped to the span.
    fn at(self, x: f32) -> usize {
        self.first + ((x / self.width).max(0.0) as usize).min(self.count - 1)
    }

    /// A sixteenth's point's content x, at its start.
    fn x(self, sixteenth: usize) -> f32 {
        (sixteenth - self.first) as f32 * self.width
    }
}

/// The value at a lane height `y` of `height`, the top 127.
fn value(y: f32, height: f32) -> u8 {
    ((1.0 - y / height) * MAX).round().clamp(0.0, MAX) as u8
}

fn y(value: u8, height: f32) -> f32 {
    height * (1.0 - f32::from(value) / MAX)
}

/// The entries from `from` to `to`, both included, on the line between their values.
fn line(lane: &mut Lane, from: (usize, u8), to: (usize, u8)) {
    let ((first, low), (last, high)) = if from.0 <= to.0 {
        (from, to)
    } else {
        (to, from)
    };
    let length = (last - first).max(1) as f32;
    for (step, entry) in lane[first..=last].iter_mut().enumerate() {
        let share = step as f32 / length;
        let value = f32::from(low) + share * (f32::from(high) - f32::from(low));
        *entry = Some(value.round() as u8);
    }
}

/// The entry whose point is nearest a lane point, within `NEAR` points.
fn near(lane: &Lane, span: Span, height: f32, at: Pos2) -> Option<usize> {
    let sixteenths = span.at(at.x - NEAR)..=span.at(at.x + NEAR);
    (sixteenths.filter_map(|sixteenth| Some((sixteenth, lane[sixteenth]?))))
        .map(|(sixteenth, value)| {
            let point = pos2(span.x(sixteenth), y(value, height));
            (sixteenth, point.distance(at))
        })
        .filter(|(_, distance)| *distance <= NEAR)
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(sixteenth, _)| sixteenth)
}

/// A gesture on the lane from its press to its release, on a copy written at the release.
pub(super) struct Drawing {
    strip: StripId,
    control: Control,
    before: Box<Lane>,
    /// The lane as the gesture leaves it so far.
    lane: Box<Lane>,
    gesture: Gesture,
}

enum Gesture {
    /// The last point drawn, the next drawn on the line from it.
    Draw { from: (usize, u8) },
    /// The lane without the pressed point, and the point where the drag puts it.
    Move { base: Box<Lane>, at: (usize, u8) },
    /// The last sixteenth cleared.
    Erase { from: usize },
}

impl Drawing {
    /// A press at a sixteenth and value: Draw's line from the last point when `from` (a shifted
    /// press), else moves the point pressed `near`, else draws a point; Erase clears the entry.
    fn press(
        (strip, control): (StripId, Control),
        before: Box<Lane>,
        tool: Tool,
        at: (usize, u8),
        (from, near): (Option<(usize, u8)>, Option<usize>),
    ) -> Option<Self> {
        let mut lane = before.clone();
        let gesture = match (tool, from, near) {
            (Tool::Draw, Some(from), _) => {
                line(&mut lane, from, at);
                Gesture::Draw { from: at }
            }
            (Tool::Draw, None, Some(pressed)) => {
                let mut base = before.clone();
                base[pressed] = None;
                Gesture::Move { base, at }
            }
            (Tool::Draw, None, None) => {
                lane[at.0] = Some(at.1);
                Gesture::Draw { from: at }
            }
            (Tool::Erase, ..) => {
                lane[at.0] = None;
                Gesture::Erase { from: at.0 }
            }
            (Tool::Select, ..) => return None,
        };
        let mut drawing = Self {
            strip,
            control,
            before,
            lane,
            gesture,
        };
        drawing.drag(at);
        Some(drawing)
    }

    /// The pointer at a sixteenth and value: Draw and Erase act on every sixteenth passed.
    fn drag(&mut self, to: (usize, u8)) {
        match &mut self.gesture {
            Gesture::Draw { from } => {
                line(&mut self.lane, *from, to);
                *from = to;
            }
            Gesture::Move { base, at } => {
                self.lane.clone_from(base);
                self.lane[to.0] = Some(to.1);
                *at = to;
            }
            Gesture::Erase { from } => {
                let passed = (*from).min(to.0)..=(*from).max(to.0);
                self.lane[passed].fill(None);
                *from = to.0;
            }
        }
    }

    /// The point a Shift+press next draws its line from.
    fn last_point(&self) -> Option<(usize, u8)> {
        match self.gesture {
            Gesture::Draw { from } | Gesture::Move { at: from, .. } => Some(from),
            Gesture::Erase { .. } => None,
        }
    }

    /// The entries the gesture changed into the song.
    pub(super) fn finish(self, model: &mut Model) {
        let differs = |(before, after): (&Option<u8>, &Option<u8>)| before != after;
        let pairs = || self.before.iter().zip(self.lane.iter());
        let (Some(first), Some(last)) = (pairs().position(differs), pairs().rposition(differs))
        else {
            return;
        };
        let entries = self.lane[first..=last].to_vec();
        model.set_lane(self.strip, self.control, first, entries);
    }
}

/// The control lane's state: the lane picked, the gesture, the last point drawn.
#[derive(Default)]
pub(super) struct State {
    /// The lane the chooser picked under a sequence or a pattern; `None` hides it.
    pub(super) chosen: Option<Control>,
    drawing: Option<Drawing>,
    /// The lane and its point the last gesture left, Shift+press's line's start.
    last: Option<(StripId, Control, (usize, u8))>,
}

/// The lane `shown` at `rect`, its name in the key column's `named`, scrolled with the notes
/// by `offset`: whether pressed, and the release's gesture to finish.
pub(super) fn show(
    ui: &Ui,
    (song, strings): (&Song, &Strings),
    (state, tool): (&mut State, Tool),
    (rect, named): (Rect, Rect),
    shown: (StripId, Control),
    (span, offset): (Span, f32),
) -> (bool, Option<Drawing>) {
    if rect.height() <= 0.0 {
        return (false, None);
    }
    let (strip, control) = shown;
    let desc = desc_of(song, strip, control);
    let name = strings.get(desc.name);
    let response = ui.interact(rect, Id::unique("piano control lane"), Sense::drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Group, true, &name));
    let height = rect.height();
    let local = |pos: Pos2| pos2(pos.x - rect.left() + offset, pos.y - rect.top());
    let point = |pos: Pos2| {
        let at = local(pos);
        (span.at(at.x), value(at.y, height))
    };
    let (pressed, shifted, down, pointer) = ui.input(|input| {
        let pointer = &input.pointer;
        let (pressed, down) = (pointer.primary_pressed(), pointer.primary_down());
        (pressed, input.modifiers.shift, down, pointer.latest_pos())
    });
    let pressed = (pressed) && (response.is_pointer_button_down_on());
    if let (true, Some(pos)) = (pressed, response.interact_pointer_pos()) {
        let before = Box::new(*held(song, strip, control).unwrap_or(&[None; BARS * SIXTEENTHS]));
        let from = (state.last)
            .filter(|&(held, lane, _)| (shifted) && ((held, lane) == shown))
            .map(|(_, _, from)| from);
        let near = near(&before, span, height, local(pos));
        state.drawing = Drawing::press(shown, before, tool, point(pos), (from, near));
    }
    if let (Some(drawing), Some(pos)) = (state.drawing.as_mut(), pointer) {
        drawing.drag(point(pos));
    }
    let drawn = (state.drawing.as_ref())
        .filter(|drawing| (drawing.strip, drawing.control) == shown)
        .map(|drawing| &*drawing.lane);
    draw(
        ui,
        rect,
        (span, offset),
        drawn.or(held(song, strip, control)),
    );
    draw_lane_name(ui, named, &name);
    if let Some(pos) = response.hover_pos() {
        response.on_hover_text_at_pointer(entry_text(strings, desc, point(pos).1));
    }
    if down {
        return (pressed, None);
    }
    let finished = state.drawing.take();
    if let Some(at) = finished.as_ref().and_then(Drawing::last_point) {
        state.last = Some((strip, control, at));
    }
    (pressed, finished)
}

/// The lane's held value as steps, a dot at each entry in the span shown.
fn draw(ui: &Ui, rect: Rect, (span, offset): (Span, f32), lane: Option<&Lane>) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    let Some(lane) = lane else {
        return;
    };
    let ink = palette(ui).accent;
    let height = rect.height();
    let at = |x: f32, value: u8| pos2(x, rect.top() + y(value, height));
    let shown = span.at(offset)..=span.at(offset + rect.width());
    let mut value = lane[..*shown.start()].iter().rev().find_map(|entry| *entry);
    let mut points: Vec<Pos2> = value
        .map(|value| at(rect.left(), value))
        .into_iter()
        .collect();
    let mut dots = Vec::new();
    for sixteenth in shown {
        let Some(entry) = lane[sixteenth] else {
            continue;
        };
        let x = rect.left() - offset + span.x(sixteenth);
        points.extend(value.map(|value| at(x, value)));
        points.push(at(x, entry));
        dots.push(at(x, entry));
        value = Some(entry);
    }
    points.extend(value.map(|value| at(rect.right(), value)));
    painter.add(Shape::line(points, Stroke::new(1.0, ink)));
    for dot in dots {
        painter.circle_filled(dot, DOT, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_module::{Steps, Unit};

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
            automated: true,
        };
        assert_eq!(entry_text(&strings, &desc, 127), "2.00 s");
        assert_eq!(entry_text(&strings, &desc, 0), "0.00 ms");
    }

    #[test]
    fn a_line_sets_every_sixteenth_between_its_ends() {
        let mut lane = [None; BARS * SIXTEENTHS];
        line(&mut lane, (20, 0), (16, 127));
        assert_eq!(
            lane[15..22],
            [None, Some(127), Some(95), Some(64), Some(32), Some(0), None]
        );
    }

    #[test]
    fn a_press_near_a_point_moves_it() {
        // 64 points a bar: 4 points a sixteenth.
        let span = Span::new(&Sequence::new(2, 4, 4, Vec::new()), 64.0);
        let mut before = Box::new([None; BARS * SIXTEENTHS]);
        before[40] = Some(64);
        let height = HEIGHT;
        let pressed = pos2(span.x(40) + 3.0, y(64, height) - 2.0);
        assert_eq!(near(&before, span, height, pressed), Some(40));
        assert_eq!(
            near(&before, span, height, pressed + egui::vec2(3.0, 0.0)),
            None
        );
        let shown = (StripId::Master, Control::Volume);
        let mut drawing = Drawing::press(shown, before, Tool::Draw, (40, 64), (None, Some(40)))
            .expect("Draw edits");
        drawing.drag((44, 100));
        assert_eq!((drawing.lane[40], drawing.lane[44]), (None, Some(100)));
        assert_eq!(drawing.last_point(), Some((44, 100)));
    }
}
