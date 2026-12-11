//! The controls of the module panels, the mixer and the track headers. Each shows the value
//! the engine publishes, edits it through the model, and reads the pointer, the wheel and the
//! keys by the same rules, whatever it draws.

mod curve;
mod keyboard;
mod knob;
mod learn;
mod led;
mod meter;
mod name_field;
mod overview;
mod pattern_chooser;
mod preset_chooser;
mod scope;
mod selector;
mod slider;
mod stepper;
mod strip;
mod switch;
mod xy_pad;

pub use curve::curve;
pub use keyboard::{Keys, LATCH_MAX, Played, keyboard};
pub use knob::{Size, knob};
pub use learn::learnt;
pub use led::{Lit, led};
pub use meter::{METER_RANGE, meter};
pub use name_field::name_field;
pub use overview::overview;
pub use pattern_chooser::{Chooser, Layout, pattern_chooser, pattern_name};
pub use preset_chooser::preset_chooser;
pub use scope::{Channels, Scope, ScopeSettings, ScopeState, Trigger, View};
#[cfg(test)]
pub(crate) use selector::{listed, patch_item};
pub use selector::{patch, selector};
pub use slider::{WIDTH as SLIDER_WIDTH, bend, slider};
pub use stepper::{field, stepper};
pub(crate) use strip::{desc_of, song_value};
pub use switch::{momentary, switch, switch_lit};
pub use xy_pad::xy_pad;

use crate::shortcuts::Repeat;
use crate::strings::Strings;
use crate::{dialogs, keys, theme};
use cleo_engine::{Control, NodeId, StripId};
use cleo_model::Model;
use cleo_module::{ModuleType, ParamDesc, Steps, Unit};
use egui::accesskit::Action;
use egui::text::CCursorRange;
use egui::{
    Context, Event, EventFilter, Id, Key, Modifiers, PointerButton, Popup, Rect, Response, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, WidgetInfo, vec2,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A drag along the control's axis covers the full range in this many points, the original's
/// value a pixel.
const DRAG_RANGE: f32 = 128.0;
/// The wheel's points a step: egui's line on native.
const NOTCH: f32 = 40.0;
/// Shift's share of a drag, a notch and a continuous control's key step.
const FINE: f32 = 0.1;
/// Seconds after a rack scroll in which the wheel steps no control.
const SCROLL_LATCH: f64 = 0.5;
/// Seconds a sent value shows at most before the engine publishes it: more than a block and
/// a frame at any buffer size, so a lane that takes the value over shows soon after.
const ECHO: f64 = 0.2;
/// The repaint while a sent value waits for the engine, and a lamp's.
pub(crate) const FRAME: Duration = Duration::from_millis(33);
/// A dB value at or below it reads as silence: the meters' repaint threshold.
const SILENT_DB: f32 = -90.0;
/// The positions a typed value is matched against on a continuous control whose module maps it
/// by a curve.
const TYPED_POSITIONS: usize = 1001;
/// Enter value's field is at least this wide, over a narrower control.
const TYPED_WIDTH: f32 = 72.0;
const RACK_SCROLLED: &str = "rack scrolled";
/// A learned control's corner dot.
const DOT: f32 = 2.5;

/// What a control edits, a module parameter or a strip's control, and the group it stands in.
#[derive(Clone, Copy, Debug)]
pub struct Param<'a> {
    pub strip: StripId,
    /// Any but a strip's mute, solo and equaliser switch, which are not values.
    pub control: Control,
    /// The panel's line or section ("Snare"), the tooltip's middle part.
    pub group: Option<&'a str>,
}

impl<'a> Param<'a> {
    /// The module parameter at `index`.
    pub fn module(uid: NodeId, index: usize, group: Option<&'a str>) -> Self {
        Self {
            strip: StripId::Node(uid),
            control: Control::Param(index as u16),
            group,
        }
    }
}

/// The way a drag moves a value, up or right raising it; a slider's and a meter's direction.
#[derive(Clone, Copy, Debug)]
pub enum Axis {
    Vertical,
    Horizontal,
}

/// A control's state between frames, by its id.
#[derive(Clone, Default)]
struct Gesture {
    held: Option<Held>,
    /// The value sent and when, shown until the engine publishes it.
    sent: Option<(f32, f64)>,
    /// The wheel's points short of a step.
    wheel: f32,
    arrow: Option<(Key, Repeat)>,
    /// Enter value's text while its field is open.
    typed: Option<String>,
    /// The context menu's Enter value, opened in the next frame: a field opened in the frame
    /// of the menu's click takes that click as one elsewhere and gives up its focus.
    enter: bool,
}

/// The primary button holds the control.
#[derive(Clone, Copy)]
struct Held {
    pressed: f32,
    /// Points along the axis since the press, held within the range.
    moved: f32,
    /// Shown while held, whatever the engine publishes.
    value: f32,
}

/// One control's frame: `new` before the widget makes its response under `id`, the widget's
/// own edits and `operate`'s rules over it, then `finish`.
pub(crate) struct Rules<'m> {
    strings: &'m Strings,
    strip: StripId,
    control: Control,
    pub desc: &'static ParamDesc,
    pub id: Id,
    label: String,
    now: f64,
    gesture: Gesture,
    /// The held, the sent or the published value.
    pub value: f32,
    /// Enter on the focused control, or the context menu's Enter value.
    enter: bool,
    /// A press or a click opens the learn popup rather than acting.
    pub learning: bool,
    /// The arrows along this axis only; all four when `None`.
    pub arrows: Option<Axis>,
}

impl<'m> Rules<'m> {
    pub(crate) fn new(ui: &mut Ui, model: &Model, strings: &'m Strings, param: Param<'m>) -> Self {
        let Param { strip, control, .. } = param;
        let id = ui.make_persistent_id(salt(param));
        let desc = strip::desc_of(model.song(), strip, control);
        let label = param_label(model, strings, param);
        let now = ui.input(|input| input.time);
        let mut gesture: Gesture = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let published = strip::published(model, strip, control);
        if let Some((sent, at)) = gesture.sent
            && ((sent.total_cmp(&published).is_eq()) || (now - at > ECHO))
        {
            gesture.sent = None;
        }
        let value = match (gesture.held, gesture.sent) {
            (Some(held), _) => held.value,
            (None, Some((sent, _))) => sent,
            (None, None) => published,
        };
        let enter = (ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter)))
            || std::mem::take(&mut gesture.enter);
        let learning = desc.automated && learn::takes_clicks(ui);
        Self {
            strings,
            strip,
            control,
            desc,
            id,
            label,
            now,
            gesture,
            value,
            enter,
            learning,
            arrows: None,
        }
    }

    /// The rules every control shares, over `response`, which senses clicks and drags; a
    /// drag moves the value only along `axis`.
    pub(crate) fn operate(
        &mut self,
        ui: &mut Ui,
        model: &mut Model,
        response: &Response,
        axis: Option<Axis>,
    ) {
        self.pointer(ui, model, response, axis);
        self.wheel(ui, model, response);
        self.keys(ui, model, response);
        context_menu(model, &mut [self], response);
        self.typed(ui, model, response);
    }

    /// Keeps the state, describes the control to AccessKit, shows its tooltip and the learn
    /// popup; after the widget's own drawing, which the learn marks go over.
    pub(crate) fn finish(self, ui: &Ui, model: &mut Model, response: Response) -> Response {
        self.keep(ui, &response);
        marks(ui, model, &[&self], response)
    }

    /// Keeps the state and describes the control to AccessKit on `node`, its widget.
    pub(crate) fn keep(&self, ui: &Ui, node: &Response) {
        if self.gesture.sent.is_some() {
            ui.ctx().request_repaint_after(FRAME);
        }
        ui.data_mut(|data| data.insert_temp(self.id, self.gesture.clone()));
        let (desc, value) = (self.desc, self.value);
        let text = value_text(self.strings, desc, value);
        node.widget_info(|| {
            let mut info = WidgetInfo::slider(true, f64::from(value), &self.label);
            info.current_text_value = Some(text.clone());
            info
        });
        ui.ctx().accesskit_node_builder(node.id, |node| {
            node.set_min_numeric_value(f64::from(desc.min));
            node.set_max_numeric_value(f64::from(desc.max));
            node.add_action(Action::Increment);
            node.add_action(Action::Decrement);
        });
    }

    /// Sends `new` unless it is the shown value, and shows it until the engine publishes it.
    pub(crate) fn edit(&mut self, model: &mut Model, new: f32) {
        if new.total_cmp(&self.value).is_eq() {
            return;
        }
        strip::edit(model, self.strip, self.control, new);
        self.value = strip::song_value(model, self.strip, self.control);
        self.gesture.sent = Some((self.value, self.now));
        if let Some(held) = &mut self.gesture.held {
            held.value = self.value;
        }
    }

    /// `steps` of a stepped control's own steps, or of a continuous one's 1/128 of its range.
    pub(crate) fn step(&mut self, model: &mut Model, steps: f32) {
        self.edit(model, stepped(self.desc, self.value, steps));
    }

    /// The press touches the control; the drag moves it from the pressed value.
    pub(crate) fn pointer(
        &mut self,
        ui: &Ui,
        model: &mut Model,
        response: &Response,
        axis: Option<Axis>,
    ) {
        if self.learning && self.gesture.held.is_none() {
            return;
        }
        let (strip, control) = (self.strip, self.control);
        match (pressed(ui, response), self.gesture.held) {
            (true, None) => {
                model.touch(strip, control, true);
                self.gesture.held = Some(Held {
                    pressed: self.value,
                    moved: 0.0,
                    value: self.value,
                });
            }
            (false, Some(_)) => {
                model.touch(strip, control, false);
                self.gesture.held = None;
            }
            _ => {}
        }
        if let (Some(mut held), Some(axis)) = (self.gesture.held, axis) {
            let along = ui.input(|input| {
                let delta = input.pointer.delta();
                let along = match axis {
                    Axis::Vertical => -delta.y,
                    Axis::Horizontal => delta.x,
                };
                if input.modifiers.shift {
                    along * FINE
                } else {
                    along
                }
            });
            if along != 0.0 {
                let from = DRAG_RANGE * fraction(self.desc, held.pressed);
                held.moved = (held.moved + along).clamp(-from, DRAG_RANGE - from);
                self.gesture.held = Some(held);
                self.edit(model, dragged(self.desc, held.pressed, held.moved));
            }
        }
        if response.double_clicked() {
            self.edit(model, self.desc.default);
        }
    }

    /// Whether the press holds the control.
    pub(crate) fn held(&self) -> bool {
        self.gesture.held.is_some()
    }

    /// Whether the primary button lets go of the control in this frame: true before `operate`,
    /// which ends the touch.
    pub(crate) fn releasing(&self, ui: &Ui, response: &Response) -> bool {
        self.held() && !pressed(ui, response)
    }

    /// Takes the scroll delta from the rack, unless it just scrolled.
    fn wheel(&mut self, ui: &mut Ui, model: &mut Model, response: &Response) {
        if !response.hovered() || latched(ui.ctx(), self.now) {
            self.gesture.wheel = 0.0;
            return;
        }
        let (delta, fine) = ui.input_mut(|input| {
            let delta = input.smooth_scroll_delta;
            input.smooth_scroll_delta = Vec2::ZERO;
            (delta.x + delta.y, input.modifiers.shift)
        });
        let wheel = &mut self.gesture.wheel;
        *wheel += if fine { delta * FINE } else { delta };
        let steps = match count(self.desc) {
            None => *wheel / NOTCH,
            Some(_) => (*wheel / NOTCH).trunc(),
        };
        *wheel -= steps * NOTCH;
        if steps != 0.0 {
            self.step(model, steps);
        }
    }

    /// The arrows with their repeat, Home, End and a screen reader's steps.
    pub(crate) fn keys(&mut self, ui: &mut Ui, model: &mut Model, response: &Response) {
        let id = response.id;
        // On the control's own node, which a screen reader steps without focusing it.
        let accesskit = ui.input(|input| {
            input.num_accesskit_action_requests(self.id, Action::Increment) as f32
                - input.num_accesskit_action_requests(self.id, Action::Decrement) as f32
        });
        if accesskit != 0.0 {
            self.step(model, accesskit);
        }
        if response.has_focus() {
            let arrows = EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..EventFilter::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
            let keys: Vec<_> = ui.input(|input| {
                (input.events.iter())
                    .filter_map(|event| match event {
                        &Event::Key {
                            key,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } => Some((key, modifiers.shift)),
                        _ => None,
                    })
                    .collect()
            });
            for (key, fine) in keys {
                match key {
                    Key::Home => self.edit(model, self.desc.min),
                    Key::End => self.edit(model, self.desc.max),
                    _ => {
                        if let Some(steps) = key_steps(self.desc, self.arrows, key, fine) {
                            self.step(model, steps);
                            self.gesture.arrow = Some((key, Repeat::new(Instant::now())));
                        }
                    }
                }
            }
        }
        if let Some((key, mut repeat)) = self.gesture.arrow {
            let (down, fine) = ui.input(|input| (input.key_down(key), input.modifiers.shift));
            self.gesture.arrow = None;
            if response.has_focus() && down {
                let clock = Instant::now();
                let (due, next) = repeat.due(clock);
                let steps = key_steps(self.desc, self.arrows, key, fine).expect("an arrow");
                for _ in 0..due {
                    self.step(model, steps);
                }
                self.gesture.arrow = Some((key, repeat));
                (ui.ctx()).request_repaint_after(next.saturating_duration_since(clock));
            }
        }
    }

    /// Enter value's field over the control: Enter or a click elsewhere confirms, Escape
    /// cancels, a non-number restores the value.
    pub(crate) fn typed(&mut self, ui: &mut Ui, model: &mut Model, response: &Response) {
        let typed_id = self.id.with("typed");
        if self.enter {
            self.gesture.typed = Some(value_text(self.strings, self.desc, self.value));
            ui.memory_mut(|memory| memory.request_focus(typed_id));
        }
        let Some(mut typed) = self.gesture.typed.take() else {
            return;
        };
        let size = vec2(
            response.rect.width().max(TYPED_WIDTH),
            ui.spacing().interact_size.y,
        );
        let rect = Rect::from_center_size(response.rect.center(), size);
        let field = ui.put(rect, TextEdit::singleline(&mut typed).id(typed_id));
        let label = &self.label;
        (ui.ctx()).accesskit_node_builder(field.id, |node| node.set_label(label.as_str()));
        if field.gained_focus() {
            let mut state = TextEdit::load_state(ui.ctx(), typed_id).unwrap_or_default();
            (state.cursor).set_char_range(Some(CCursorRange::select_all_str(&typed)));
            state.store(ui.ctx(), typed_id);
        }
        if !field.lost_focus() {
            self.gesture.typed = Some(typed);
            return;
        }
        if !ui.input(|input| input.key_pressed(Key::Escape))
            && let Some(new) = parse_value(self.desc, self.strings, &typed)
        {
            self.edit(model, new);
        }
        ui.memory_mut(|memory| memory.request_focus(response.id));
    }
}

/// The primary button is down on the control.
fn pressed(ui: &Ui, response: &Response) -> bool {
    response.is_pointer_button_down_on()
        && ui.input(|input| input.pointer.button_down(PointerButton::Primary))
}

/// Default, Enter value…, Learn MIDI…, and Forget MIDI when learned, over every control of
/// one widget: a pad's Enter value is one item a parameter, named by it.
fn context_menu(model: &mut Model, rules: &mut [&mut Rules<'_>], response: &Response) {
    let strings = rules[0].strings;
    let (strip, many) = (rules[0].strip, rules.len() > 1);
    let learnable: Vec<Control> = (rules.iter())
        .filter(|rules| rules.desc.automated)
        .map(|rules| rules.control)
        .collect();
    let learned = (rules.iter()).any(|rules| learn::learned(model, strip, rules.control).is_some());
    let mut chosen = None;
    // Its own id: the default is a combo box's list's, which its click would close.
    let menu = Popup::context_menu(response).id(response.id.with("context menu"));
    menu.show(|ui| {
        let mut item = |item: Item, text: String| {
            if ui.button(text).clicked() {
                chosen = Some(item);
            }
        };
        item(Item::Default, strings.get(keys::CONTROL_DEFAULT));
        for (index, rules) in rules.iter().enumerate() {
            let text = if many {
                let name = ("name", strings.get(rules.desc.name).into());
                strings.format(keys::CONTROL_ENTER_NAMED, &[name])
            } else {
                strings.get(keys::CONTROL_ENTER_VALUE)
            };
            item(Item::Enter(index), text);
        }
        if !learnable.is_empty() {
            item(Item::Learn, strings.get(keys::CONTROL_LEARN));
        }
        if learned {
            item(Item::Forget, strings.get(keys::CONTROL_FORGET));
        }
    });
    match chosen {
        Some(Item::Default) => {
            for rules in rules.iter_mut() {
                rules.edit(model, rules.desc.default);
            }
        }
        Some(Item::Enter(index)) => {
            rules[index].gesture.enter = true;
            response.ctx.request_repaint();
        }
        Some(Item::Learn) => {
            learn::open_on(&response.ctx, model, response.id, strip, &learnable);
        }
        Some(Item::Forget) => {
            for rules in rules.iter() {
                model.set_learned(strip, rules.control, None);
            }
        }
        None => {}
    }
}

#[derive(Clone, Copy)]
enum Item {
    Default,
    /// Enter value of the widget's control at this index.
    Enter(usize),
    Learn,
    Forget,
}

/// The learn popup, its outline and dot, and the tooltip, over `response`, which stands for
/// every control in `rules`; after the widget's own drawing.
fn marks(ui: &Ui, model: &mut Model, rules: &[&Rules<'_>], response: Response) -> Response {
    let strings = rules[0].strings;
    let strip = rules[0].strip;
    let learnable: Vec<Control> = (rules.iter())
        .filter(|rules| rules.desc.automated)
        .map(|rules| rules.control)
        .collect();
    let names: Vec<String> = (rules.iter())
        .filter(|rules| rules.desc.automated)
        .map(|rules| strings.get(rules.desc.name))
        .collect();
    learn::popup(
        ui.ctx(),
        model,
        strings,
        &response,
        strip,
        &learnable,
        &names,
    );
    if rules.iter().any(|rules| rules.learning) && response.clicked() {
        learn::open_on(ui.ctx(), model, response.id, strip, &learnable);
    }
    learn_outline(ui, &response);
    let accent = theme::palette(ui).accent;
    let texts: Vec<String> = (rules.iter())
        .map(|rules| value_text(strings, rules.desc, rules.value))
        .collect();
    if rules.iter().any(|rules| rules.gesture.held.is_some()) {
        response.show_tooltip_text(texts.join(", "));
        return response;
    }
    let mut lines = Vec::new();
    let mut dot = false;
    for (rules, mut text) in rules.iter().zip(texts) {
        if let Some(learned) = learn::learned(model, strip, rules.control) {
            dot = true;
            text = format!("{text}, {}", learned_text(strings, learned));
        }
        lines.push(format!("{}\n{text}", rules.label));
    }
    if dot {
        let corner = response.rect.right_top() + vec2(-DOT, DOT);
        ui.painter().circle_filled(corner, DOT, accent);
    }
    response.on_hover_text(lines.join("\n"))
}

fn learn_outline(ui: &Ui, response: &Response) {
    if learn::is_open_on(ui.ctx(), response.id) {
        let outline = Stroke::new(2.0, theme::palette(ui).accent);
        (ui.painter()).rect_stroke(response.rect.expand(2.0), 2.0, outline, StrokeKind::Outside);
    }
}

/// A press or a click this pass opens the learn popup rather than acting; for a widget of a
/// panel's own, read before it acts.
pub(crate) fn learning(ui: &Ui) -> bool {
    learn::takes_clicks(ui)
}

/// The learn popup of a panel's own widget for the learnable `param`: a click while
/// `learning` opens it on `response`, outlined while open.
pub(crate) fn learn_popup(
    ui: &Ui,
    model: &mut Model,
    strings: &Strings,
    response: &Response,
    param: Param<'_>,
    learning: bool,
) {
    let controls = [param.control];
    let desc = strip::desc_of(model.song(), param.strip, param.control);
    let names = [strings.get(desc.name)];
    learn::popup(
        ui.ctx(),
        model,
        strings,
        response,
        param.strip,
        &controls,
        &names,
    );
    if learning && response.clicked() {
        learn::open_on(ui.ctx(), model, response.id, param.strip, &controls);
    }
    learn_outline(ui, response);
}

/// `<module> · <group> · <control>` of `param`.
pub(crate) fn param_label(model: &Model, strings: &Strings, param: Param<'_>) -> String {
    let desc = strip::desc_of(model.song(), param.strip, param.control);
    let track = match param.strip {
        StripId::Master => strings.get(keys::MASTER),
        StripId::Node(uid) => model.song().track(uid).name.clone(),
    };
    label(strings, &track, param.group, desc)
}

/// "CC 74 on any channel", for a tooltip.
fn learned_text(strings: &Strings, learned: &cleo_model::LearnedControl) -> String {
    let controller = ("controller", i64::from(learned.controller).into());
    match learned.channel {
        None => strings.format(keys::LEARNED_ANY_CHANNEL, &[controller]),
        Some(channel) => strings.format(
            keys::LEARNED_CHANNEL,
            &[controller, ("channel", i64::from(channel + 1).into())],
        ),
    }
}

/// A control's id: by what it edits, so it holds while the panel's layout changes.
pub(crate) fn salt(param: Param<'_>) -> (&'static str, StripId, Control) {
    ("control", param.strip, param.control)
}

/// The rack scrolled: for `SCROLL_LATCH` the wheel steps no control under the pointer.
pub fn rack_scrolled(ctx: &Context) {
    let now = ctx.input(|input| input.time);
    ctx.data_mut(|data| data.insert_temp(Id::unique(RACK_SCROLLED), now));
}

/// The `egui::DragAndDrop` payload of a module type dragged onto the rack.
#[derive(Clone, Copy, Debug)]
pub struct ModuleDrag(pub &'static ModuleType);

/// The `egui::DragAndDrop` payload of a sample file dragged from the browser.
#[derive(Clone, Debug)]
pub struct SampleFileDrag(pub PathBuf);

/// The `egui::DragAndDrop` payload of Memoria's selected steps dragged out of its take view:
/// the track and its song sixteenths.
#[derive(Clone, Debug)]
pub struct StepsDrag(pub NodeId, pub std::ops::Range<u32>);

fn latched(ctx: &Context, now: f64) -> bool {
    let scrolled = ctx.data(|data| data.get_temp::<f64>(Id::unique(RACK_SCROLLED)));
    scrolled.is_some_and(|at| now - at < SCROLL_LATCH)
}

/// `<module> · <group> · <control>`: the tooltip's first line and the screen reader's name.
fn label(strings: &Strings, track: &str, group: Option<&str>, desc: &ParamDesc) -> String {
    let control = strings.get(desc.name);
    match group {
        Some(group) => format!("{track} · {group} · {control}"),
        None => format!("{track} · {control}"),
    }
}

/// The values a stepped parameter takes; `None` for a continuous one.
pub(crate) fn count(desc: &ParamDesc) -> Option<usize> {
    match desc.steps {
        Steps::Continuous => None,
        Steps::Count(count) => Some(usize::from(count)),
        Steps::Labels(labels) => Some(labels.len()),
    }
}

/// From the minimum, 0 to 1.
pub(crate) fn fraction(desc: &ParamDesc, value: f32) -> f32 {
    ((value - desc.min) / (desc.max - desc.min)).clamp(0.0, 1.0)
}

/// A range symmetric about 0: its arc or fill starts at the centre.
pub(crate) fn bipolar(desc: &ParamDesc) -> bool {
    desc.min.total_cmp(&-desc.max).is_eq()
}

pub(crate) fn step_of(desc: &ParamDesc, value: f32, count: usize) -> usize {
    let last = count.saturating_sub(1).max(1);
    (fraction(desc, value) * last as f32).round() as usize
}

pub(crate) fn at_step(desc: &ParamDesc, step: f32, count: usize) -> f32 {
    let last = count.saturating_sub(1).max(1) as f32;
    desc.min + (desc.max - desc.min) * step.clamp(0.0, last) / last
}

/// A drag `moved` points along the axis from a press at `pressed`: a continuous control
/// `DRAG_RANGE` points its range, a stepped one a step every `DRAG_RANGE / n` points.
fn dragged(desc: &ParamDesc, pressed: f32, moved: f32) -> f32 {
    match count(desc) {
        None => stepped(desc, pressed, moved),
        Some(count) => stepped(desc, pressed, (moved * count as f32 / DRAG_RANGE).trunc()),
    }
}

/// `steps` of a stepped control's own steps, or of a continuous one's 1/128 of its range.
pub(crate) fn stepped(desc: &ParamDesc, value: f32, steps: f32) -> f32 {
    match count(desc) {
        None => (value + steps * (desc.max - desc.min) / DRAG_RANGE).clamp(desc.min, desc.max),
        Some(count) => at_step(desc, step_of(desc, value, count) as f32 + steps, count),
    }
}

/// An arrow's steps, `None` for one off `arrows`; Shift's tenth only for a continuous control,
/// whose step it can split.
fn key_steps(desc: &ParamDesc, arrows: Option<Axis>, key: Key, fine: bool) -> Option<f32> {
    let step = match (key, arrows) {
        (Key::ArrowUp, None | Some(Axis::Vertical))
        | (Key::ArrowRight, None | Some(Axis::Horizontal)) => 1.0,
        (Key::ArrowDown, None | Some(Axis::Vertical))
        | (Key::ArrowLeft, None | Some(Axis::Horizontal)) => -1.0,
        _ => return None,
    };
    let fine = fine && count(desc).is_none();
    Some(if fine { step * FINE } else { step })
}

/// The value as tooltips, Enter value and screen readers show it.
pub(crate) fn value_text(strings: &Strings, desc: &ParamDesc, value: f32) -> String {
    if let Steps::Labels(labels) = desc.steps {
        return strings.get(labels[step_of(desc, value, labels.len())]);
    }
    let value = desc.shown.map_or(value, |shown| shown(value));
    match desc.unit {
        Some(Unit::Hz) => scaled(value, "Hz", "kHz"),
        Some(Unit::Ms) => scaled(value, "ms", "s"),
        Some(Unit::Db) if value <= SILENT_DB => "−∞ dB".to_owned(),
        Some(Unit::Db) => format!("{} dB", signed(value, 1)),
        Some(Unit::Semitones) => format!("{} st", signed(value, decimals(desc, 1))),
        Some(Unit::Cents) => format!("{} ct", signed(value, decimals(desc, 1))),
        Some(Unit::Percent) => format!("{value:.0}%"),
        Some(Unit::Q) => format!("Q {}", significant(value)),
        Some(Unit::Pan) => match format!("{:.0}", value.abs()).as_str() {
            "0" => "C".to_owned(),
            share if value < 0.0 => format!("L {share} %"),
            share => format!("R {share} %"),
        },
        Some(Unit::Bars) => strings.format(keys::VALUE_BARS, &[("count", value.round().into())]),
        Some(Unit::Position) if bipolar(desc) => signed(10.0 * value, 1),
        Some(Unit::Position) => format!("{:.1}", 10.0 * value),
        Some(Unit::Key) => key_name(value.round() as i32),
        None if matches!(desc.steps, Steps::Count(128)) => desc.to_midi(value).to_string(),
        None if matches!(desc.steps, Steps::Count(2)) => strings.get(if value >= 0.5 {
            keys::SWITCH_ON
        } else {
            keys::SWITCH_OFF
        }),
        None => format!("{value:.*}", decimals(desc, 2)),
    }
}

/// None for a stepped control whose steps are whole numbers, else `continuous`.
fn decimals(desc: &ParamDesc, continuous: usize) -> usize {
    let whole = count(desc).is_some_and(|count| {
        let step = (desc.max - desc.min) / count.saturating_sub(1).max(1) as f32;
        step.fract() == 0.0
    });
    if whole { 0 } else { continuous }
}

/// Three significant digits, in `thousand` from 1000 `unit` on.
fn scaled(value: f32, unit: &str, thousand: &str) -> String {
    if value.abs() >= 999.5 {
        format!("{} {thousand}", significant(value / 1000.0))
    } else {
        format!("{} {unit}", significant(value))
    }
}

/// Three significant digits, whole numbers past them.
fn significant(value: f32) -> String {
    let digits = |value: f64| {
        if value == 0.0 {
            1
        } else {
            value.abs().log10().floor() as i32 + 1
        }
    };
    let value = f64::from(value);
    // Rounded first, so 0.9996 counts as 1.00.
    let scale = 10f64.powi(3 - digits(value));
    let value = (value * scale).round() / scale;
    format!("{value:.*}", (3 - digits(value)).max(0) as usize)
}

/// With its sign, the minus sign a typographic one; zero without.
fn signed(value: f32, decimals: usize) -> String {
    let text = format!("{:.*}", decimals, value.abs());
    if text.chars().all(|c| matches!(c, '0' | '.')) {
        text
    } else if value < 0.0 {
        format!("−{text}")
    } else {
        format!("+{text}")
    }
}

/// A typed number: a comma or a point as the decimal sign, `k` for thousands, the unit's
/// symbol or none (Q's before the number, a pan's L, R or C, bars' Off), any case; `None` for
/// anything else.
pub(crate) fn parse_number(text: &str, unit: Option<Unit>) -> Option<f64> {
    let text = text
        .trim()
        .to_lowercase()
        .replace(',', ".")
        .replace('−', "-");
    let symbols: &[(&str, f64)] = match unit {
        None => &[],
        Some(Unit::Hz) => &[("hz", 1.0)],
        Some(Unit::Ms) => &[("ms", 1.0), ("s", 1000.0)],
        Some(Unit::Db) => &[("db", 1.0)],
        Some(Unit::Semitones) => &[("st", 1.0)],
        Some(Unit::Cents) => &[("ct", 1.0)],
        Some(Unit::Percent) => &[("%", 1.0)],
        Some(Unit::Q) => {
            return number_of(text.strip_prefix('q').unwrap_or(&text).trim_start(), &[]);
        }
        Some(Unit::Pan) => {
            let (text, sign) = match text.chars().next() {
                Some('l') => (&text[1..], -1.0),
                Some('r') => (&text[1..], 1.0),
                Some('c') if text[1..].trim().is_empty() => return Some(0.0),
                _ => (text.as_str(), 1.0),
            };
            return number_of(text.trim(), &[("%", 1.0)]).map(|share| sign * share);
        }
        Some(Unit::Bars) if text == "off" => return Some(0.0),
        Some(Unit::Bars) => &[("bars", 1.0), ("bar", 1.0)],
        Some(Unit::Position) => return number_of(&text, &[]).map(|position| position / 10.0),
        Some(Unit::Key) => return parse_key(&text).or_else(|| number_of(&text, &[])),
    };
    number_of(&text, symbols)
}

/// A key in Yamaha's octaves, key 60 C3 and 21 A−1.
fn key_name(key: i32) -> String {
    let pitch = dialogs::pitch_name(key.rem_euclid(12) as u8);
    let octave = key.div_euclid(12) - 2;
    if octave < 0 {
        format!("{pitch}−{}", -octave)
    } else {
        format!("{pitch}{octave}")
    }
}

/// A lower-case key name in Yamaha's octaves (`c3`, `c#3`, `a-1`), its key.
fn parse_key(text: &str) -> Option<f64> {
    const PITCHES: [&str; 12] = [
        "c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b",
    ];
    let (pitch, octave) = (PITCHES.iter().zip(0..12).rev())
        .find_map(|(name, pitch)| Some((pitch, text.strip_prefix(name)?)))?;
    let octave: i32 = octave.trim().parse().ok()?;
    Some(f64::from(12 * (octave + 2) + pitch))
}

/// A lower-case number with any of `symbols` after it, each its scale, and `k` for thousands.
fn number_of(text: &str, symbols: &[(&str, f64)]) -> Option<f64> {
    let (number, scale) = (symbols.iter())
        .find_map(|&(symbol, scale)| Some((text.strip_suffix(symbol)?.trim_end(), scale)))
        .unwrap_or((text, 1.0));
    let (number, scale) = match number.strip_suffix('k') {
        Some(number) => (number.trim_end(), scale * 1000.0),
        None => (number, scale),
    };
    let number = number
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite())?;
    Some(number * scale)
}

/// Enter value's text: a value label by its name, or a number as `value_text` shows it,
/// clamped and on the control's steps.
fn parse_value(desc: &ParamDesc, strings: &Strings, text: &str) -> Option<f32> {
    if let Steps::Labels(labels) = desc.steps {
        let typed = text.trim().to_lowercase();
        if let Some(step) =
            (labels.iter()).position(|&key| strings.get(key).to_lowercase() == typed)
        {
            return Some(at_step(desc, step as f32, labels.len()));
        }
    }
    let number = parse_number(text, desc.unit)? as f32;
    if let Some(shown) = desc.shown {
        let count = count(desc).unwrap_or(TYPED_POSITIONS);
        let off = |value: f32| (shown(value) - number).abs();
        return (0..count)
            .map(|step| at_step(desc, step as f32, count))
            .min_by(|a, b| off(*a).total_cmp(&off(*b)));
    }
    Some(match (desc.unit, count(desc)) {
        (None, Some(128)) => desc.from_midi(number.round().clamp(0.0, 127.0) as u8),
        (_, Some(count)) => at_step(desc, step_of(desc, number, count) as f32, count),
        (_, None) => number.clamp(desc.min, desc.max),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys;
    use cleo_engine::{Command, Engine, EngineSetup};
    use cleo_model::Song;
    use cleo_modules::ModuleState;
    use egui::{MouseWheelUnit, Pos2, Role, ScrollArea, pos2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::collections::BTreeSet;

    const KNOB: &str = "Probe · Body · Level";

    fn desc(min: f32, max: f32, steps: Steps, unit: Option<Unit>) -> ParamDesc {
        ParamDesc {
            id: "p",
            name: "p",
            min,
            max,
            default: min,
            steps,
            unit,
            smoothing_ms: None,
            shown: None,
            automated: true,
        }
    }

    struct Bench {
        model: Model,
        engine: Engine,
        strings: Strings,
        /// The scroll area's offset around the knob.
        scrolled: f32,
    }

    impl Bench {
        fn param(&self, index: usize, group: &'static str) -> Param<'static> {
            Param::module(self.uid(), index, Some(group))
        }

        fn uid(&self) -> NodeId {
            self.model.song().tracks[0].uid
        }

        /// The song's value, 0–127.
        fn value(&self) -> u8 {
            let desc = &self.model.song().tracks[0].module.module_type().params[0];
            desc.to_midi(self.model.song().tracks[0].module.params()[0])
        }

        /// Sends what the knob queued and runs a block, so the engine publishes it.
        fn process(&mut self) {
            self.model.remote().flush();
            let mut outputs = [[0.0; 256]; 2];
            let mut outputs: Vec<&mut [f32]> = outputs.iter_mut().map(|o| &mut o[..]).collect();
            (self.engine).process(&[], &mut outputs, 256, Instant::now());
        }
    }

    /// A Probe track's Level knob at the default, 64 of 0–127, in a tall scroll area.
    fn harness() -> Harness<'static, Bench> {
        harness_showing(|ui, bench| {
            let param = bench.param(0, "Body");
            knob(ui, &mut bench.model, &bench.strings, param, Size::Large);
        })
    }

    fn harness_showing(show: fn(&mut Ui, &mut Bench)) -> Harness<'static, Bench> {
        harness_showing_with(|_| {}, show)
    }

    /// The Probe track changed before the model opens it.
    fn harness_showing_with(
        track_with: impl FnOnce(&mut cleo_model::Track),
        show: fn(&mut Ui, &mut Bench),
    ) -> Harness<'static, Bench> {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        track_with(&mut song.tracks[0]);
        let setup = EngineSetup {
            fs: 48000.0,
            max_block: 256,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        };
        let (model, engine) = Model::new(song, setup);
        let mut bench = Bench {
            model,
            engine,
            strings: Strings::english(),
            scrolled: 0.0,
        };
        bench.process();
        Harness::builder()
            .with_step_dt(1.0 / 60.0)
            .with_max_steps(120)
            .build_ui_state(
                move |ui, bench: &mut Bench| {
                    let shown = ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        show(ui, bench);
                        ui.add_space(2000.0);
                    });
                    bench.scrolled = shown.state.clamped_offset().y;
                },
                bench,
            )
    }

    fn centre(harness: &Harness<'_, Bench>) -> Pos2 {
        centre_of(harness, KNOB)
    }

    fn centre_of(harness: &Harness<'_, Bench>, label: &str) -> Pos2 {
        harness.get_by_label(label).rect().center()
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn drag(harness: &mut Harness<'_, Bench>, up: f32, modifiers: Modifiers) {
        drag_from(harness, centre(harness), vec2(0.0, -up), modifiers);
    }

    fn drag_from(harness: &mut Harness<'_, Bench>, centre: Pos2, by: Vec2, modifiers: Modifiers) {
        harness.hover_at(centre);
        harness.event(button(centre, true));
        harness.event(Event::ModifiersChanged(modifiers));
        harness.event(Event::PointerMoved(centre + by));
        harness.event(button(centre + by, false));
        harness.event(Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
    }

    fn shown(harness: &Harness<'_, Bench>) -> (Option<f64>, Option<String>) {
        let node = harness.get_by_label(KNOB);
        (node.accesskit_node().numeric_value(), node.value())
    }

    #[test]
    fn drag_scale_is_the_range_over_128_points() {
        let classic = desc(0.0, 127.0, Steps::Count(128), None);
        assert_eq!(dragged(&classic, 64.0, 10.0), 74.0, "a step a point");
        assert_eq!(dragged(&classic, 64.0, 1.0), 65.0);
        let four = desc(0.0, 3.0, Steps::Count(4), None);
        assert_eq!(dragged(&four, 1.0, 31.9), 1.0, "under 32 points");
        assert_eq!(dragged(&four, 1.0, 32.0), 2.0, "a step every 32 points");
        assert_eq!(dragged(&four, 1.0, -200.0), 0.0, "clamped");
        let continuous = desc(0.0, 1.0, Steps::Continuous, None);
        assert!((dragged(&continuous, 0.5, 12.8) - 0.6).abs() < 1e-6);
    }

    #[test]
    fn a_static_knob_drag_writes_a_step_a_value_into_the_selected_bars() {
        let mut harness = harness();
        harness.run();
        let uid = harness.state().uid();
        harness
            .state_mut()
            .model
            .set_static(Some(cleo_model::Static {
                rows: vec![cleo_model::clipboard::Row::Track(uid)],
                bars: 2..=3,
                colour: None,
            }));
        let centre = centre(&harness);
        harness.hover_at(centre);
        harness.event(button(centre, true));
        harness.run();
        for up in 1..=3 {
            harness.event(Event::PointerMoved(centre - vec2(0.0, up as f32)));
            harness.run();
        }
        harness.event(button(centre - vec2(0.0, 3.0), false));
        harness.run();
        let model = &harness.state().model;
        let (_, lane) = &model.song().track(uid).lanes[0];
        assert!(lane[32..64].iter().all(|&entry| entry == Some(67)));
        assert_eq!((lane[31], lane[64]), (None, None));
        let model = &mut harness.state_mut().model;
        for value in [66, 65] {
            model.undo();
            let (_, lane) = &model.song().track(uid).lanes[0];
            assert_eq!(lane[32], Some(value), "one step a value");
        }
        model.undo();
        assert!(
            model.song().track(uid).lanes.is_empty(),
            "the first value made it"
        );
        assert!(model.undo_name().is_none());
    }

    #[test]
    fn drag_moves_from_the_press_and_shift_a_tenth() {
        let mut harness = harness();
        harness.run();
        let centre = centre(&harness);
        harness.get_by_label(KNOB).click();
        harness.run();
        assert_eq!(harness.state().value(), 64, "a click alone");
        drag(&mut harness, 10.0, Modifiers::NONE);
        assert_eq!(harness.state().value(), 74, "a step a point");
        drag(&mut harness, -10.0, Modifiers::SHIFT);
        assert_eq!(harness.state().value(), 73, "Shift's tenth");
        // The press was below the knob's centre: the value moves relative to it.
        harness.hover_at(centre + vec2(0.0, 20.0));
        harness.run();
        assert_eq!(harness.state().value(), 73, "no jump to the pointer");
    }

    #[test]
    fn held_control_ignores_the_engines_value() {
        let mut harness = harness();
        harness.run();
        let centre = centre(&harness);
        harness.hover_at(centre);
        harness.event(button(centre, true));
        harness.run();
        let bench = harness.state_mut();
        let uid = bench.uid();
        bench.model.set_param(uid, 0, 1.0);
        bench.process();
        harness.run();
        assert_eq!(
            shown(&harness).1.as_deref(),
            Some("64"),
            "held: the pointer's"
        );
        harness.event(button(centre, false));
        harness.run();
        assert_eq!(
            shown(&harness).1.as_deref(),
            Some("127"),
            "released: the engine's"
        );
    }

    #[test]
    fn double_click_sets_the_default() {
        let mut harness = harness();
        harness.run();
        drag(&mut harness, 30.0, Modifiers::NONE);
        assert_eq!(harness.state().value(), 94);
        let node = harness.get_by_label(KNOB);
        node.click();
        node.click();
        harness.run();
        assert_eq!(harness.state().value(), 64);
    }

    #[test]
    fn wheel_notch_steps_once_unless_the_rack_just_scrolled() {
        let mut harness = harness();
        harness.run();
        harness.hover_at(centre(&harness));
        let notch = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, -1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        };
        harness.event(notch.clone());
        harness.run();
        assert_eq!(harness.state().value(), 63, "one step down");
        assert_eq!(harness.state().scrolled, 0.0, "the scroll area keeps still");

        rack_scrolled(&harness.ctx);
        harness.event(notch.clone());
        harness.run();
        assert_eq!(harness.state().value(), 63, "within 0.5 s of a rack scroll");
        assert!(harness.state().scrolled > 0.0, "the rack scrolls on");
    }

    #[test]
    fn keys_step_and_reach_the_ends() {
        let mut harness = harness();
        harness.run();
        harness.get_by_label(KNOB).focus();
        harness.run();
        for (key, value) in [
            (Key::ArrowUp, 65),
            (Key::ArrowRight, 66),
            (Key::ArrowDown, 65),
            (Key::ArrowLeft, 64),
            (Key::End, 127),
            (Key::Home, 0),
        ] {
            harness.key_press(key);
            harness.run();
            assert_eq!(harness.state().value(), value, "{key:?}");
        }
        assert!(
            harness.get_by_label(KNOB).is_focused(),
            "the arrows keep the focus"
        );
        let continuous = desc(0.0, 1.0, Steps::Continuous, None);
        assert_eq!(key_steps(&continuous, None, Key::ArrowUp, true), Some(0.1));
        let classic = desc(0.0, 127.0, Steps::Count(128), None);
        assert_eq!(key_steps(&classic, None, Key::ArrowUp, true), Some(1.0));
        let across = Some(Axis::Horizontal);
        assert_eq!(key_steps(&classic, across, Key::ArrowUp, false), None);
        assert_eq!(
            key_steps(&classic, across, Key::ArrowLeft, false),
            Some(-1.0)
        );
    }

    fn enter_value(harness: &mut Harness<'_, Bench>, text: &str, confirm: Key) {
        enter_value_in(harness, KNOB, text, confirm);
    }

    fn enter_value_in(harness: &mut Harness<'_, Bench>, label: &str, text: &str, confirm: Key) {
        harness.get_by_label(label).focus();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        let field = harness.get_by_role_and_label(Role::TextInput, label);
        assert!(field.is_focused(), "the field takes the focus");
        field.type_text(text);
        harness.run();
        harness.key_press(confirm);
        harness.run();
    }

    #[test]
    fn enter_value_restores_a_non_number_and_clamps() {
        let mut harness = harness();
        harness.run();
        for (typed, confirm, value) in [
            ("100", Key::Enter, 100),
            ("abc", Key::Enter, 100),
            ("500", Key::Enter, 127),
            ("3", Key::Escape, 127),
        ] {
            enter_value(&mut harness, typed, confirm);
            assert_eq!(harness.state().value(), value, "{typed:?} and {confirm:?}");
            assert!(harness.get_by_label(KNOB).is_focused(), "back on the knob");
        }
    }

    #[test]
    fn typed_values_are_read_leniently() {
        let strings = Strings::english();
        let hz = desc(20.0, 20000.0, Steps::Continuous, Some(Unit::Hz));
        for typed in ["1.2k", "1200 Hz", "1,2 kHz", "1.2KHZ", " 1200 "] {
            assert_eq!(parse_value(&hz, &strings, typed), Some(1200.0), "{typed:?}");
        }
        assert_eq!(parse_value(&hz, &strings, "5"), Some(20.0), "clamped");
        assert_eq!(parse_value(&hz, &strings, "abc"), None);
        assert_eq!(parse_value(&hz, &strings, "inf"), None);
        let ms = desc(0.0, 5000.0, Steps::Continuous, Some(Unit::Ms));
        assert_eq!(parse_value(&ms, &strings, "1.5 s"), Some(1500.0));
        assert_eq!(parse_value(&ms, &strings, "120ms"), Some(120.0));
        let db = desc(-60.0, 12.0, Steps::Continuous, Some(Unit::Db));
        assert_eq!(parse_value(&db, &strings, "−6,4 dB"), Some(-6.4));
        let q = desc(0.5, 20.0, Steps::Continuous, Some(Unit::Q));
        for typed in ["Q 15.2", "q15,2", "15.2"] {
            assert_eq!(parse_value(&q, &strings, typed), Some(15.2), "{typed:?}");
        }
        let pan = desc(-100.0, 100.0, Steps::Continuous, Some(Unit::Pan));
        for (typed, value) in [("L 30 %", -30.0), ("r30", 30.0), ("-30", -30.0), ("C", 0.0)] {
            assert_eq!(parse_value(&pan, &strings, typed), Some(value), "{typed:?}");
        }
        let position = desc(0.0, 1.0, Steps::Continuous, Some(Unit::Position));
        assert_eq!(parse_value(&position, &strings, "5,0"), Some(0.5));
        let key = desc(0.0, 127.0, Steps::Count(128), Some(Unit::Key));
        for (typed, value) in [
            ("C3", 60.0),
            ("c#3", 61.0),
            ("A−1", 21.0),
            ("a-2", 9.0),
            ("64", 64.0),
        ] {
            assert_eq!(parse_value(&key, &strings, typed), Some(value), "{typed:?}");
        }
        let bars = desc(0.0, 16.0, Steps::Count(17), Some(Unit::Bars));
        for (typed, value) in [("Off", 0.0), ("4 bars", 4.0), ("1 bar", 1.0), ("8", 8.0)] {
            assert_eq!(
                parse_value(&bars, &strings, typed),
                Some(value),
                "{typed:?}"
            );
        }
        let labels = desc(
            0.0,
            1.0,
            Steps::Labels(&[keys::MIXER, keys::PIANO_ROLL]),
            None,
        );
        assert_eq!(parse_value(&labels, &strings, "piano ROLL"), Some(1.0));
        assert_eq!(parse_value(&labels, &strings, "0"), Some(0.0));
        let classic = desc(0.0, 1.0, Steps::Count(128), None);
        assert_eq!(
            parse_value(&classic, &strings, "127"),
            Some(1.0),
            "as shown, 0–127"
        );
    }

    #[test]
    fn a_curved_position_shows_and_takes_its_curves_value() {
        let strings = Strings::english();
        let curved = ParamDesc {
            shown: Some(|position| 2f32.powf(position / 12.7)),
            ..desc(0.0, 127.0, Steps::Count(128), Some(Unit::Hz))
        };
        assert_eq!(value_text(&strings, &curved, 127.0), "1.02 kHz");
        assert_eq!(parse_value(&curved, &strings, "1k"), Some(127.0));
        assert_eq!(
            parse_value(&curved, &strings, "32.9 Hz"),
            Some(64.0),
            "the nearest"
        );
        assert_eq!(
            parse_value(&curved, &strings, "0.1"),
            Some(0.0),
            "the lowest"
        );
        let continuous = ParamDesc {
            shown: Some(|position| 50.0 * position),
            ..desc(0.0, 1.0, Steps::Continuous, Some(Unit::Percent))
        };
        assert_eq!(value_text(&strings, &continuous, 0.5), "25%");
        assert_eq!(
            parse_value(&continuous, &strings, "25%"),
            Some(0.5),
            "continuous, through the curve"
        );
    }

    #[test]
    fn position_shows_the_panel_s_scale() {
        let strings = Strings::english();
        let position = |min| desc(min, 1.0, Steps::Continuous, Some(Unit::Position));
        assert_eq!(value_text(&strings, &position(0.0), 0.5), "5.0");
        assert_eq!(value_text(&strings, &position(-1.0), -0.25), "−2.5");
    }

    #[test]
    fn value_text_follows_the_unit() {
        let strings = Strings::english();
        let text = |unit, steps, min, max, value| {
            value_text(&strings, &desc(min, max, steps, Some(unit)), value)
        };
        let cases = [
            (
                text(Unit::Hz, Steps::Continuous, 20.0, 20000.0, 440.0),
                "440 Hz",
            ),
            (
                text(Unit::Hz, Steps::Continuous, 20.0, 20000.0, 12.5),
                "12.5 Hz",
            ),
            (
                text(Unit::Hz, Steps::Continuous, 20.0, 20000.0, 999.6),
                "1.00 kHz",
            ),
            (
                text(Unit::Hz, Steps::Continuous, 20.0, 20000.0, 1200.0),
                "1.20 kHz",
            ),
            (
                text(Unit::Hz, Steps::Continuous, 20.0, 20000.0, 12000.0),
                "12.0 kHz",
            ),
            (
                text(Unit::Ms, Steps::Continuous, 0.0, 5000.0, 120.0),
                "120 ms",
            ),
            (
                text(Unit::Ms, Steps::Continuous, 0.0, 5000.0, 1500.0),
                "1.50 s",
            ),
            (
                text(Unit::Db, Steps::Continuous, -60.0, 12.0, -6.4),
                "−6.4 dB",
            ),
            (
                text(Unit::Db, Steps::Continuous, -60.0, 12.0, 3.0),
                "+3.0 dB",
            ),
            (
                text(Unit::Db, Steps::Continuous, -60.0, 12.0, 0.0),
                "0.0 dB",
            ),
            (
                text(Unit::Db, Steps::Continuous, -120.0, 12.0, -120.0),
                "−∞ dB",
            ),
            (
                text(Unit::Semitones, Steps::Count(49), -24.0, 24.0, -12.0),
                "−12 st",
            ),
            (
                text(Unit::Semitones, Steps::Continuous, -2.0, 2.0, 0.5),
                "+0.5 st",
            ),
            (
                text(Unit::Cents, Steps::Count(201), -100.0, 100.0, 5.0),
                "+5 ct",
            ),
            (
                text(Unit::Percent, Steps::Continuous, 0.0, 100.0, 50.0),
                "50%",
            ),
            (text(Unit::Q, Steps::Continuous, 0.5, 20.0, 15.24), "Q 15.2"),
            (text(Unit::Q, Steps::Continuous, 0.5, 20.0, 1.0), "Q 1.00"),
            (
                text(Unit::Pan, Steps::Continuous, -100.0, 100.0, -30.2),
                "L 30 %",
            ),
            (text(Unit::Pan, Steps::Continuous, -100.0, 100.0, 0.4), "C"),
            (
                text(Unit::Pan, Steps::Continuous, -100.0, 100.0, 100.0),
                "R 100 %",
            ),
            (text(Unit::Bars, Steps::Count(17), 0.0, 16.0, 0.0), "Off"),
            (text(Unit::Bars, Steps::Count(17), 0.0, 16.0, 1.0), "1 bar"),
            (text(Unit::Bars, Steps::Count(17), 0.0, 16.0, 4.0), "4 bars"),
        ];
        for (shown, expected) in cases {
            assert_eq!(shown, expected);
        }
        let classic = desc(0.0, 1.0, Steps::Count(128), None);
        assert_eq!(value_text(&strings, &classic, 0.5), "64");
        let labels = desc(
            0.0,
            1.0,
            Steps::Labels(&[keys::MIXER, keys::PIANO_ROLL]),
            None,
        );
        assert_eq!(value_text(&strings, &labels, 1.0), "Piano roll");
        let plain = desc(0.0, 1.0, Steps::Continuous, None);
        assert_eq!(value_text(&strings, &plain, 0.25), "0.25");
    }

    #[test]
    fn knob_reads_as_a_slider_with_its_value_text() {
        let mut harness = harness();
        harness.run();
        let node = harness.get_by_label(KNOB);
        assert_eq!(node.accesskit_node().role(), Role::Slider);
        assert_eq!(shown(&harness), (Some(0.5), Some("64".to_owned())));
        // The minus and infinity signs are in egui's fonts.
        let font = egui::FontId::default();
        assert!(
            harness
                .ctx
                .fonts_mut(|fonts| fonts.has_glyphs(&font, "−∞·"))
        );
    }

    /// Every widget over the Probe track's two parameters, each in its own id scope.
    fn every_widget(ui: &mut Ui, bench: &mut Bench) {
        let Bench { model, strings, .. } = bench;
        let uid = model.song().tracks[0].uid;
        let param = |index, group| Param::module(uid, index, Some(group));
        ui.push_id("knob", |ui| {
            knob(ui, model, strings, param(0, "Knob"), Size::Medium)
        });
        ui.push_id("slider", |ui| {
            slider(
                ui,
                model,
                strings,
                param(0, "Slider"),
                Axis::Horizontal,
                vec2(100.0, SLIDER_WIDTH),
            )
        });
        ui.push_id("stepper", |ui| {
            stepper(ui, model, strings, param(0, "Stepper"))
        });
        ui.push_id("switch", |ui| {
            switch(ui, model, strings, param(1, "Switch"))
        });
        ui.push_id("selector", |ui| {
            selector(ui, model, strings, param(1, "Selector"))
        });
    }

    #[test]
    fn every_widget_edit_marks_the_song_modified() {
        type Gesture = fn(&mut Harness<'_, Bench>);
        let gestures: [(&str, Gesture); 6] = [
            ("a knob drag", |harness| {
                let knob = centre_of(harness, "Probe · Knob · Level");
                drag_from(harness, knob, vec2(0.0, -10.0), Modifiers::NONE);
            }),
            ("a slider drag", |harness| {
                let slider = centre_of(harness, "Probe · Slider · Level");
                drag_from(harness, slider, vec2(10.0, 0.0), Modifiers::NONE);
            }),
            ("a stepper's +", |harness| {
                let rect = harness.get_by_label("Probe · Stepper · Level").rect();
                let plus = pos2(rect.right() - 2.0, rect.center().y);
                harness.hover_at(plus);
                harness.event(button(plus, true));
                harness.event(button(plus, false));
            }),
            ("a switch click", |harness| {
                harness.get_by_label("Probe · Switch · Shape").click();
            }),
            ("a selector pick", |harness| {
                harness.get_by_label("Probe · Selector · Shape").click();
                harness.run();
                harness.get_by_label("Saw").click();
            }),
            ("a typed value", |harness| {
                enter_value_in(harness, "Probe · Knob · Level", "100", Key::Enter);
            }),
        ];
        for (name, gesture) in gestures {
            let mut harness = harness_showing(every_widget);
            harness.run();
            assert!(
                !harness.state().model.modified(),
                "{name}: unmodified first"
            );
            gesture(&mut harness);
            harness.run();
            assert!(harness.state().model.modified(), "{name}");
        }
    }

    #[test]
    fn learn_popup_fills_its_row_from_a_learned_controller() {
        let mut harness = harness();
        let bench = harness.state_mut();
        let (port, mut input) = bench.model.remote().add_midi_input().unwrap();
        bench.model.send_learned(&[(port, "Keys".to_owned())]);
        harness.run();
        harness
            .get_by_label(KNOB)
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        assert_eq!(harness.state().value(), 64, "Mod+click moves nothing");
        harness.get_by_label("Learn").click();
        harness.run();
        input.push(Instant::now(), &[0xb2, 74, 10]);
        let ctx = harness.ctx.clone();
        let bench = harness.state_mut();
        bench.process();
        bench.process();
        learnt(
            &ctx,
            bench
                .model
                .drain_recorded()
                .expect("the learned controller"),
        );
        harness.run();
        let learned = cleo_model::LearnedControl {
            port: Some("Keys".to_owned()),
            channel: Some(2),
            controller: 74,
            control: Control::Param(0),
        };
        assert_eq!(harness.state().model.song().tracks[0].learned, [learned]);
        assert!(harness.state().model.modified());
        assert_eq!(
            harness.get_by_label("On").accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        assert_eq!(
            harness.get_by_role(Role::SpinButton).value().as_deref(),
            Some("74")
        );
        harness.get_by_label("Channel").click();
        harness.run();
        harness.get_by_label("5").click();
        harness.run();
        let learned = &harness.state().model.song().tracks[0].learned;
        assert_eq!(learned[0].channel, Some(4), "a pick in the popup's list");
    }

    #[test]
    fn strip_volume_drags_and_learns_as_a_parameter() {
        const VOLUME: &str = "Probe · Strip · Volume";
        let mut harness = harness_showing(|ui, bench| {
            let param = Param {
                strip: StripId::Node(bench.uid()),
                control: Control::Volume,
                group: Some("Strip"),
            };
            knob(ui, &mut bench.model, &bench.strings, param, Size::Large);
        });
        harness.run();
        let centre = centre_of(&harness, VOLUME);
        drag_from(&mut harness, centre, vec2(0.0, -10.0), Modifiers::NONE);
        assert_eq!(harness.state().model.song().tracks[0].strip.volume, 110);
        assert!(harness.state().model.modified());
        harness
            .get_by_label(VOLUME)
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        harness.get_by_label("On").click();
        harness.run();
        let learned = &harness.state().model.song().tracks[0].learned;
        assert_eq!(learned[0].control, Control::Volume);
    }

    #[test]
    fn master_volume_defaults_to_112() {
        const VOLUME: &str = "Master · Volume";
        let mut harness = harness_showing(|ui, bench| {
            let param = Param {
                strip: StripId::Master,
                control: Control::Volume,
                group: None,
            };
            knob(ui, &mut bench.model, &bench.strings, param, Size::Large);
        });
        harness.run();
        let centre = centre_of(&harness, VOLUME);
        drag_from(&mut harness, centre, vec2(0.0, 10.0), Modifiers::NONE);
        assert_eq!(harness.state().model.song().master.strip.volume, 102);
        let node = harness.get_by_label(VOLUME);
        node.click();
        node.click();
        harness.run();
        assert_eq!(harness.state().model.song().master.strip.volume, 112);
    }

    #[test]
    fn a_click_while_open_moves_the_popup_and_escape_closes_it() {
        let mut harness = harness_showing(every_widget);
        harness.run();
        harness
            .get_by_label("Probe · Knob · Level")
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        assert!(harness.query_by_label("Learn").is_some());
        let before = harness.state().value();
        harness.get_by_label("Probe · Stepper · Level").click();
        harness.run();
        assert_eq!(
            harness.state().value(),
            before,
            "the click opens, not steps"
        );
        harness.get_by_label("Learn").click();
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert!(harness.query_by_label("Learn").is_none(), "Escape closes");
        harness.get_by_label("Probe · Stepper · Level").click();
        harness.run();
        assert!(
            harness.query_by_label("Learn").is_none(),
            "closed, a click acts"
        );
    }

    /// The accent dot at a control's corner.
    fn dots(harness: &Harness<'_, Bench>) -> usize {
        (harness.output().shapes.iter())
            .filter(|clipped| matches!(&clipped.shape, egui::Shape::Circle(circle) if circle.radius == DOT))
            .count()
    }

    #[test]
    fn forget_midi_removes_the_row_and_the_dot() {
        let mut harness = harness();
        let bench = harness.state_mut();
        let uid = bench.uid();
        let learned = cleo_model::LearnedControl {
            port: None,
            channel: None,
            controller: 74,
            control: Control::Param(0),
        };
        bench
            .model
            .set_learned(StripId::Node(uid), Control::Param(0), Some(learned));
        harness.run();
        assert_eq!(dots(&harness), 1, "learned");
        harness.get_by_label(KNOB).click_secondary();
        harness.run();
        harness.get_by_label("Forget MIDI").click();
        harness.run();
        assert_eq!(harness.state().model.song().tracks[0].learned, []);
        assert_eq!(dots(&harness), 0);
        harness.get_by_label(KNOB).click_secondary();
        harness.run();
        assert!(
            harness.query_by_label("Forget MIDI").is_none(),
            "not learned"
        );
        assert!(harness.query_by_label("Learn MIDI…").is_some());
    }

    #[test]
    fn switch_and_selector_set_their_position() {
        let mut harness = harness_showing(every_widget);
        harness.run();
        let shape = |harness: &Harness<'_, Bench>| {
            harness.state().model.song().tracks[0].module.params()[1]
        };
        harness.get_by_label("Probe · Switch · Shape").click();
        harness.run();
        assert_eq!(shape(&harness), 1.0, "the middle segment");
        harness.get_by_label("Probe · Selector · Shape").click();
        harness.run();
        harness.get_by_label("Saw").click();
        harness.run();
        assert_eq!(shape(&harness), 2.0);
    }

    const PAD: &str = "Probe · Pad · Level";

    /// A 100-point pad: X the Level, 0–127, Y the Shape's three positions.
    fn pad_harness() -> Harness<'static, Bench> {
        harness_showing(|ui, bench| {
            let (x, y) = (bench.param(0, "Pad"), bench.param(1, "Pad"));
            xy_pad(ui, &mut bench.model, &bench.strings, [x, y], 100.0, None);
        })
    }

    /// Level 0–127 and Shape's position.
    fn pad(harness: &Harness<'_, Bench>) -> (u8, f32) {
        let track = &harness.state().model.song().tracks[0];
        let params = track.module.params();
        let level = track.module.module_type().params[0].to_midi(params[0]);
        (level, params[1])
    }

    fn press(harness: &mut Harness<'_, Bench>, pos: Pos2, button: PointerButton, mods: Modifiers) {
        harness.event(Event::ModifiersChanged(mods));
        harness.hover_at(pos);
        harness.event(Event::PointerButton {
            pos,
            button,
            pressed: true,
            modifiers: mods,
        });
        harness.run();
    }

    fn release(harness: &mut Harness<'_, Bench>, pos: Pos2, button: PointerButton) {
        harness.event(Event::PointerButton {
            pos,
            button,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        harness.event(Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
    }

    fn move_to(harness: &mut Harness<'_, Bench>, pos: Pos2) {
        harness.event(Event::PointerMoved(pos));
        harness.run();
    }

    #[test]
    fn context_menus_enter_value_focuses_its_field() {
        let mut harness = harness();
        harness.run();
        harness.get_by_label(KNOB).click_secondary();
        harness.run();
        harness.get_by_label("Enter value…").click();
        harness.run();
        let field = harness.get_by_role_and_label(Role::TextInput, KNOB);
        assert!(field.is_focused());
    }

    #[test]
    fn pad_cursor_follows_the_pointer_to_the_edges() {
        let mut harness = pad_harness();
        harness.run();
        let rect = harness.get_by_label(PAD).rect();
        let inside = rect.shrink(xy_pad::CURSOR);
        press(
            &mut harness,
            inside.left_bottom(),
            PointerButton::Primary,
            Modifiers::NONE,
        );
        assert_eq!(pad(&harness), (0, 0.0), "the lower left, inside the pad");
        move_to(&mut harness, inside.right_top());
        assert_eq!(pad(&harness), (127, 2.0), "the upper right, inside the pad");
        move_to(&mut harness, inside.center());
        assert_eq!(pad(&harness), (64, 1.0), "under the pointer");
        move_to(&mut harness, rect.left_top() - vec2(50.0, 50.0));
        assert_eq!(pad(&harness), (0, 2.0), "outside: the edges");
        move_to(&mut harness, rect.right_bottom() + vec2(50.0, 50.0));
        assert_eq!(pad(&harness), (127, 0.0), "outside: the other edges");
        release(&mut harness, rect.center(), PointerButton::Primary);
        let descs = ModuleState::new("probe").unwrap().module_type().params;
        for x in [inside.left(), inside.center().x, inside.right()] {
            for y in [inside.top(), inside.center().y, inside.bottom()] {
                let pointer = pos2(x, y);
                let values = [
                    xy_pad::under(&descs[0], inside, pointer, Axis::Horizontal),
                    xy_pad::under(&descs[1], inside, pointer, Axis::Vertical),
                ];
                let cursor = xy_pad::position(inside, [&descs[0], &descs[1]], values);
                assert!(
                    (cursor - pointer).length() < 0.5,
                    "the cursor at {pointer:?}"
                );
            }
        }
    }

    #[test]
    fn only_a_plain_left_drag_moves_the_pad() {
        let mut harness = pad_harness();
        harness.run();
        let rect = harness.get_by_label(PAD).rect();
        let start = pad(&harness);
        let corner = rect.left_top();
        for (button, mods) in [
            (PointerButton::Secondary, Modifiers::NONE),
            (PointerButton::Primary, Modifiers::COMMAND),
        ] {
            press(&mut harness, rect.center(), button, mods);
            move_to(&mut harness, corner);
            release(&mut harness, corner, button);
            assert_eq!(pad(&harness), start, "{button:?} with {mods:?}");
            harness.key_press(Key::Escape);
            harness.run();
        }
        harness
            .get_by_label(PAD)
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        assert!(harness.query_by_label("Learn").is_some(), "the popup open");
        press(
            &mut harness,
            rect.center(),
            PointerButton::Primary,
            Modifiers::NONE,
        );
        move_to(&mut harness, corner);
        release(&mut harness, corner, PointerButton::Primary);
        assert_eq!(pad(&harness), start, "while the learn popup is open");
        harness.key_press(Key::Escape);
        harness.run();

        press(
            &mut harness,
            rect.center(),
            PointerButton::Primary,
            Modifiers::NONE,
        );
        move_to(&mut harness, corner);
        assert_eq!(pad(&harness), (0, 2.0), "a plain left drag");
        let bench = harness.state_mut();
        let uid = bench.uid();
        bench.model.set_param(uid, 0, 1.0);
        bench.process();
        harness.run();
        let shown = harness.get_by_label(PAD).value();
        assert_eq!(shown.as_deref(), Some("0"), "held: the pointer's");
        release(&mut harness, corner, PointerButton::Primary);
    }

    #[test]
    fn pad_learns_its_learnable_value_and_types_each() {
        let mut harness = pad_harness();
        harness.run();
        harness
            .get_by_label(PAD)
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        // Shape is not learnable: Level's row only, unnamed as a single row is.
        assert_eq!(harness.query_all_by_label("Learn").count(), 1);
        assert!(harness.query_by_label("Level").is_none());
        harness.key_press(Key::Escape);
        harness.run();
        harness.get_by_label(PAD).click_secondary();
        harness.run();
        harness.get_by_label("Enter Shape…").click();
        harness.run();
        let field = harness.get_by_role_and_label(Role::TextInput, "Probe · Pad · Shape");
        assert!(field.is_focused(), "the field takes the focus");
        field.type_text("saw");
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(pad(&harness).1, 2.0, "Y's typed value");
        assert_eq!(
            harness
                .get_by_label("Probe · Pad · Shape")
                .value()
                .as_deref(),
            Some("Saw"),
            "Y's own node"
        );
    }

    fn chooser_harness(layout: Layout) -> Harness<'static, Bench> {
        let show = match layout {
            Layout::Banks => |ui: &mut Ui, bench: &mut Bench| {
                let uid = bench.uid();
                pattern_chooser(
                    ui,
                    &mut bench.model,
                    &bench.strings,
                    Chooser::Module(uid),
                    Layout::Banks,
                );
            },
            Layout::Row => |ui: &mut Ui, bench: &mut Bench| {
                let uid = bench.uid();
                pattern_chooser(
                    ui,
                    &mut bench.model,
                    &bench.strings,
                    Chooser::Module(uid),
                    Layout::Row,
                );
            },
        };
        let mut harness = harness_showing(show);
        harness.run();
        harness
    }

    fn lit(harness: &Harness<'_, Bench>, label: &str) -> bool {
        let toggled = harness.get_by_label(label).accesskit_node().toggled();
        toggled == Some(egui::accesskit::Toggled::True)
    }

    /// Clicks `label` while playing and lets the engine queue it.
    fn queue(harness: &mut Harness<'_, Bench>, label: &str) {
        harness.state_mut().model.remote().send(Command::Play);
        harness.state_mut().process();
        harness.get_by_label(label).click();
        harness.run();
        harness.state_mut().process();
        harness.run();
        let uid = harness.state().uid();
        let model = &mut harness.state_mut().model;
        let module = model.values(StripId::Node(uid)).unwrap().queued();
        let queued = module.or(model.remote().beatrice().queued());
        assert!(queued.is_some(), "{label} queued");
    }

    /// `seen` over half a second of frames, two blink periods and more.
    fn frames(harness: &mut Harness<'_, Bench>, mut seen: impl FnMut(&Harness<'_, Bench>)) {
        for _ in 0..30 {
            harness.step();
            seen(harness);
        }
    }

    #[test]
    fn queued_pattern_blinks_with_its_own_name() {
        let mut harness = chooser_harness(Layout::Banks);
        queue(&mut harness, "Second digit 2");
        let mut names = BTreeSet::new();
        frames(&mut harness, |harness| {
            let queued_lit = lit(harness, "Second digit 2");
            let name = if queued_lit { "A12" } else { "A11" };
            assert!(
                harness.query_by_label(name).is_some(),
                "{name} with its digit"
            );
            names.insert(name);
        });
        assert_eq!(names, BTreeSet::from(["A11", "A12"]), "it blinks");
    }

    #[test]
    fn playing_pattern_stays_lit_while_one_is_queued() {
        for (layout, queued, playing) in [
            (
                Layout::Banks,
                "Letter C",
                &["Letter A", "First digit 1", "Second digit 1"][..],
            ),
            (Layout::Row, "Pattern 3", &["Pattern 1"][..]),
        ] {
            let mut harness = chooser_harness(layout);
            queue(&mut harness, queued);
            let mut queued_lit = BTreeSet::new();
            frames(&mut harness, |harness| {
                for label in playing {
                    assert!(lit(harness, label), "{layout:?}: {label}");
                }
                queued_lit.insert(lit(harness, queued));
            });
            assert_eq!(queued_lit, BTreeSet::from([false, true]), "{layout:?}");
        }
    }

    #[test]
    fn beatrices_queued_pattern_lights_while_playing() {
        let mut harness = harness_showing(|ui: &mut Ui, bench: &mut Bench| {
            let (model, strings) = (&mut bench.model, &bench.strings);
            pattern_chooser(ui, model, strings, Chooser::Beatrice, Layout::Banks);
        });
        harness.run();
        queue(&mut harness, "Letter C");
        let mut queued_lit = BTreeSet::new();
        frames(&mut harness, |harness| {
            assert!(lit(harness, "Letter A"), "her playing pattern");
            queued_lit.insert(lit(harness, "Letter C"));
        });
        assert_eq!(queued_lit, BTreeSet::from([false, true]));
        assert_eq!(harness.state().model.song().beatrice.pattern, 32);
    }

    #[test]
    fn clear_then_undo_restores_the_pattern() {
        let mut harness = chooser_harness(Layout::Banks);
        let uid = harness.state().uid();
        let pattern = |harness: &Harness<'_, Bench>| {
            harness.state().model.song().track(uid).module.pattern(0)
        };
        harness.state_mut().model.reset_pattern(uid, 0);
        let factory = pattern(&harness);
        harness.get_by_label("Clear").click();
        harness.run();
        assert_ne!(pattern(&harness), factory, "cleared");
        let bench = harness.state();
        let label = crate::tool_bar::undo_label(&bench.strings, &bench.model);
        assert_eq!(label, "Undo Clear pattern A11");
        harness.state_mut().model.undo();
        assert_eq!(pattern(&harness), factory);
    }

    #[test]
    fn preset_menu_selects_a_factory_preset_and_saves_a_named_one() {
        let mut harness = harness_showing(|ui, bench| {
            let uid = bench.uid();
            preset_chooser(ui, &mut bench.model, &bench.strings, uid);
        });
        harness.run();
        harness.get_by_label("No preset").click();
        harness.run();
        harness.get_by_label("Levels").hover();
        harness.run();
        harness.get_by_label("Loud saw").click();
        harness.run();
        let uid = harness.state().uid();
        let track = harness.state().model.song().track(uid);
        assert_eq!(track.module.params(), [1.0, 2.0]);
        assert!(
            harness.query_by_label("Loud saw").is_some(),
            "the button names it"
        );

        harness.get_by_label("Loud saw").click();
        harness.run();
        harness.get_by_label("Save as user preset…").click();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert!(
            harness.query_by_label("Preset name").is_some(),
            "a blank name is no answer"
        );
        harness.get_by_label("Preset name").type_text(" Mine ");
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        let track = harness.state().model.song().track(uid);
        assert_eq!(track.presets[0].name, "Mine");
        assert_eq!(track.preset, Some(cleo_model::PresetId::User(0)));
        assert!(harness.query_by_label("Mine").is_some());
    }

    #[test]
    fn preset_menu_shows_a_group_of_user_presets_as_a_submenu() {
        let preset = |name: &str, group: Option<&str>| cleo_model::Preset {
            name: name.to_owned(),
            values: std::collections::BTreeMap::new(),
            group: group.map(str::to_owned),
        };
        let presets = vec![
            preset("Mine", None),
            preset("Bell", Some("bank")),
            preset("Pad", Some("bank")),
        ];
        let mut harness = harness_showing_with(
            |track| track.presets = presets,
            |ui, bench| {
                let uid = bench.uid();
                preset_chooser(ui, &mut bench.model, &bench.strings, uid);
            },
        );
        let uid = harness.state().uid();
        harness.run();
        harness.get_by_label("No preset").click();
        harness.run();
        assert!(harness.query_by_label("Mine").is_some());
        assert!(
            harness.query_by_label("Pad").is_none(),
            "inside the submenu"
        );
        harness.get_by_label("bank").hover();
        harness.run();
        harness.get_by_label("Pad").click();
        harness.run();
        let track = harness.state().model.song().track(uid);
        assert_eq!(track.preset, Some(cleo_model::PresetId::User(2)));
    }

    #[test]
    fn blank_name_restores_the_previous_one() {
        let mut harness = harness_showing(|ui, bench| {
            let uid = bench.uid();
            name_field(ui, &mut bench.model, &bench.strings, uid);
            ui.label("Elsewhere");
        });
        harness.run();
        let name = |harness: &Harness<'_, Bench>| {
            let bench = harness.state();
            bench.model.song().track(bench.uid()).name.clone()
        };
        let edit = |harness: &mut Harness<'_, Bench>, text: &str| {
            // apart from the last gesture's clicks, which would make these a triple click
            harness.run_steps(30);
            let shown = name(harness);
            let label = harness.get_by_label(&shown);
            label.click();
            label.click();
            harness.run();
            let field = harness.get_by_role_and_label(Role::TextInput, "Module name");
            assert!(field.is_focused());
            field.type_text(text);
            harness.run();
        };

        edit(&mut harness, "  ");
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(name(&harness), "Probe", "a blank name is no rename");
        assert!(!harness.state().model.modified());

        edit(&mut harness, "Lead");
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(name(&harness), "Probe", "Escape cancels");
        assert!(harness.query_by_role(Role::TextInput).is_none());

        edit(&mut harness, " Lead ");
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(name(&harness), "Lead", "Enter confirms, trimmed");

        edit(&mut harness, "Bass");
        harness.get_by_label("Elsewhere").click();
        harness.run();
        assert_eq!(name(&harness), "Bass", "a click elsewhere confirms");
        assert!(harness.state().model.modified());
        assert_eq!(harness.state().model.undo_name(), None, "not an undo step");

        harness.get_by_label("Bass").focus();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert!(
            harness.query_by_role(Role::TextInput).is_some(),
            "Enter on the focused name edits it"
        );
    }
}
