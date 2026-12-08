//! The tool bar under the menu bar: undo and redo, the transport, the position, the tempo,
//! static recording, the recording colour, Beatrice's key, the CPU load and the xruns.

use crate::dialogs::{self, bar_name};
use crate::editors::beatrice::BeatriceWindow;
use crate::keys;
use crate::shortcuts::Action;
use crate::strings::Strings;
use crate::{theme, widgets};
use cleo_engine::{BARS, Command, TEMPO, Timeline};
use cleo_model::undo::StepName;
use cleo_model::{Colour, Model, Step};
use cleo_theory::{PitchClass, chordname};
use egui::{
    Button, Color32, Label, Painter, Panel, Pos2, Rect, Response, RichText, Role, Shape, Stroke,
    Ui, Vec2, WidgetInfo, vec2,
};
use std::time::Duration;

/// The last sixteenth of the last bar: a typed position past the song's end goes here.
pub(crate) const LAST: f64 = (BARS - 1) as f64 + 15.0 / 16.0;
/// A tool bar button's side.
const SIZE: f32 = 24.0;
/// How long Beatrice's key and the xrun counter stay lit after a change, in seconds.
const LIT: f64 = 1.0;
/// Static recording's button flashes on and off this many times a second.
const FLASHES: f64 = 2.0;
/// The CPU load's warning share (the budget) and error share.
const WARNING: f32 = 0.7;
const ERROR: f32 = 1.0;
/// Each colour in the order the colour button steps through them.
pub(crate) const COLOURS: [Option<Colour>; 6] = [
    None,
    Some(Colour::Blue),
    Some(Colour::Red),
    Some(Colour::Green),
    Some(Colour::Yellow),
    Some(Colour::Purple),
];

/// Edit's and the tool bar's "Undo <step>", or "Undo" when there is nothing to undo.
pub fn undo_label(strings: &Strings, model: &Model) -> String {
    step_label(
        strings,
        keys::ACTION_UNDO,
        keys::UNDO_STEP,
        model.undo_name(),
    )
}

pub fn redo_label(strings: &Strings, model: &Model) -> String {
    step_label(
        strings,
        keys::ACTION_REDO,
        keys::REDO_STEP,
        model.redo_name(),
    )
}

/// The Studio menu's and the context menu's item: "Begin static recording", or "End static
/// recording" while it records.
pub fn static_item(strings: &Strings, model: &Model) -> String {
    let key = if model.static_target().is_some() {
        keys::BARS_STATIC_END
    } else {
        keys::BARS_STATIC
    };
    strings.get(key)
}

fn step_label(strings: &Strings, bare: &str, named: &str, step: Option<&StepName>) -> String {
    step.map_or_else(
        || strings.get(bare),
        |step| {
            let pattern = step.pattern.map_or_else(String::new, widgets::pattern_name);
            let count = step.count.unwrap_or_default();
            let line = step.line.map_or_else(String::new, |line| strings.get(line));
            let key = step
                .chord
                .map_or_else(String::new, |key| key_title(strings, key));
            let preset = step.preset.as_deref().unwrap_or_default();
            let (from, to) = step.operators.unwrap_or_default();
            let args = [
                ("pattern", pattern.into()),
                ("count", count.into()),
                ("line", line.into()),
                ("key", key.into()),
                ("preset", preset.into()),
                ("from", from.into()),
                ("to", to.into()),
            ];
            let step = strings.format(step.key, &args);
            strings.format(named, &[("step", step.into())])
        },
    )
}

/// What the tool bar keeps between frames.
#[derive(Default)]
pub(crate) struct ToolBar {
    /// The colour bars take while recording; not saved.
    pub(crate) colour: Option<Colour>,
    /// The device's xruns since its streams opened, as the shell last set them.
    pub(crate) xruns: u64,
    /// `xruns` at the last frame, and when it last grew (egui's time).
    xruns_seen: u64,
    xruns_grew: Option<f64>,
    /// The counter shows the xruns since this total.
    xrun_baseline: u64,
    /// Beatrice's key (pitch class, minor) at the last frame, and when it last changed.
    key: Option<(u8, bool)>,
    key_changed: Option<f64>,
    pub(crate) beatrice: BeatriceWindow,
}

/// Draws the tool bar from the model's and the engine's state each frame, so no transport
/// button holds a state of its own; returns the actions its buttons ask.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    model: &mut Model,
    tool_bar: &mut ToolBar,
) -> Vec<Action> {
    Panel::top("tool bar")
        .show(ui, |ui| {
            ui.horizontal(|ui| buttons(ui, strings, model, tool_bar))
                .inner
        })
        .inner
}

fn buttons(
    ui: &mut Ui,
    strings: &Strings,
    model: &mut Model,
    tool_bar: &mut ToolBar,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let mut add = |action, response: Response| {
        if response.clicked() {
            actions.push(action);
        }
    };
    let undo = model.undo_name().is_some();
    let redo = model.redo_name().is_some();
    add(
        Action::Undo,
        button(ui, Icon::Undo, &undo_label(strings, model), None, undo),
    );
    add(
        Action::Redo,
        button(ui, Icon::Redo, &redo_label(strings, model), None, redo),
    );
    ui.separator();
    let transport = model.remote().transport();
    let (playing, recording) = (transport.playing(), transport.recording());
    let position = transport.position();
    let looping = model.song().transport.looping.on;
    let label = |key| strings.get(key);
    add(
        Action::ToStart,
        button(ui, Icon::ToStart, &label(keys::ACTION_TO_START), None, true),
    );
    add(
        Action::Back,
        button(ui, Icon::Back, &label(keys::ACTION_BACK), None, true),
    );
    let play = if playing { Icon::Stop } else { Icon::Play };
    add(
        Action::PlayStop,
        button(
            ui,
            play,
            &label(keys::ACTION_PLAY_STOP),
            Some(playing),
            true,
        ),
    );
    add(
        Action::Forward,
        button(ui, Icon::Forward, &label(keys::ACTION_FORWARD), None, true),
    );
    let record = label(keys::ACTION_RECORD);
    let in_static = model.static_target().is_some();
    add(
        Action::Record,
        button(ui, Icon::Record, &record, Some(recording), !in_static),
    );
    add(
        Action::Loop,
        button(
            ui,
            Icon::Loop,
            &label(keys::ACTION_LOOP),
            Some(looping),
            true,
        ),
    );
    ui.separator();
    let timeline = &model.song().transport.timeline;
    let typed = dialogs::typed_field(
        ui,
        &label(keys::POSITION),
        position_name(position),
        64.0,
        |text| parse_position(text, timeline),
    );
    if let Some(position) = typed {
        model.remote().send(Command::Locate(position));
    }
    let mut tempo = f64::from(model.song().transport.timeline.tempo);
    let range = f64::from(*TEMPO.start())..=f64::from(*TEMPO.end());
    if dialogs::value_field(ui, &label(keys::TEMPO), &mut tempo, range) {
        let timeline = Timeline {
            tempo: tempo.round() as u16,
            ..model.song().transport.timeline.clone()
        };
        model.set_timeline(timeline);
    }
    ui.separator();
    add(
        Action::Static,
        static_button(ui, &static_item(strings, model), in_static),
    );
    colour_button(ui, strings, &mut tool_bar.colour);
    ui.separator();
    let step = key_at(model, position);
    if key_button(ui, strings, tool_bar, step).clicked() {
        tool_bar.beatrice.open = true;
    }
    ui.separator();
    cpu_load(ui, strings, model);
    xrun_counter(ui, strings, tool_bar);
    actions
}

/// Beatrice's step at the play position: a step is half a bar of sixteenths.
fn key_at(model: &Model, position: f64) -> Step {
    let position = position.clamp(0.0, LAST);
    let bar = position.floor();
    let half = usize::from((position - bar) >= 0.5);
    model.song().beatrice.step_at(bar as usize, half)
}

/// Whether the key's signature spells black keys as flats.
pub(crate) fn flats(step: Step) -> bool {
    if step.minor {
        [3, 10].contains(&step.key)
    } else {
        [1, 3, 8, 10].contains(&step.key)
    }
}

/// A step's chord name, "C" or "Am", spelled as the key's signature.
pub(crate) fn key_name(step: Step) -> String {
    let third = if step.minor { 3 } else { 4 };
    let set = [0, third, 7].map(|interval| 1u16 << ((step.key + interval) % 12));
    chordname::name(set.iter().sum(), None, flats(step))
        .map_or_else(String::new, |name| name.to_string())
}

/// A step's key, "A minor", spelled as its signature.
pub(crate) fn key_title(strings: &Strings, step: Step) -> String {
    let tonic = chordname::spell(PitchClass::of_midi_key(step.key), flats(step));
    let mode = if step.minor {
        keys::KEY_MINOR
    } else {
        keys::KEY_MAJOR
    };
    strings.format(mode, &[("tonic", tonic.into())])
}

/// Beatrice's key, lit for a second after it changes.
fn key_button(ui: &mut Ui, strings: &Strings, tool_bar: &mut ToolBar, step: Step) -> Response {
    let now = ui.input(|input| input.time);
    let key = Some((step.key, step.minor));
    if tool_bar.key.is_some() && (tool_bar.key != key) {
        tool_bar.key_changed = Some(now);
    }
    tool_bar.key = key;
    let lit = lit(ui, tool_bar.key_changed, now);
    let name = key_name(step);
    let label = strings.format(keys::KEY, &[("key", name.as_str().into())]);
    let response = ui
        .add(Button::new(name).min_size(Vec2::splat(SIZE)).selected(lit))
        .on_hover_text(&label);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, lit, &label));
    response
}

/// Whether a change at `since` is less than `LIT` ago; asks the repaint that turns it off.
fn lit(ui: &Ui, since: Option<f64>, now: f64) -> bool {
    let left = since.map_or(0.0, |since| since + LIT - now);
    if left > 0.0 {
        ui.request_repaint_after(Duration::from_secs_f64(left));
    }
    left > 0.0
}

/// Selected while static mode is on, its icon flashing in the error colour.
fn static_button(ui: &mut Ui, label: &str, on: bool) -> Response {
    let response = button(ui, Icon::Static, label, Some(on), true);
    if on {
        let phase = ui.input(|input| input.time) * FLASHES;
        ui.request_repaint_after(Duration::from_secs_f64((1.0 - phase.fract()) / FLASHES));
        if (phase as u64).is_multiple_of(2) {
            let error = theme::palette(ui).error;
            draw(ui.painter(), response.rect, Icon::Static, error);
        }
    }
    response
}

/// The busiest audio thread's share of the block, every thread's in the tooltip.
fn cpu_load(ui: &mut Ui, strings: &Strings, model: &mut Model) {
    let percent = |share: f32| (100.0 * share).round() as u32;
    let threads: Vec<f32> = model.remote().cpu_load().threads().collect();
    let busiest = threads.iter().copied().fold(0.0, f32::max);
    let palette = theme::palette(ui);
    let colour = if busiest >= ERROR {
        Some(palette.error)
    } else if busiest >= WARNING {
        Some(palette.warning)
    } else {
        None
    };
    let text = strings.format(keys::CPU, &[("percent", percent(busiest).into())]);
    let mut rich = RichText::new(&text);
    if let Some(colour) = colour {
        rich = rich.color(colour);
    }
    let lines: Vec<String> = (threads.iter().enumerate())
        .map(|(thread, &share)| match thread {
            0 => strings.format(keys::CPU_CALLBACK, &[("percent", percent(share).into())]),
            worker => strings.format(
                keys::CPU_WORKER,
                &[
                    ("worker", worker.into()),
                    ("percent", percent(share).into()),
                ],
            ),
        })
        .collect();
    ui.add(Label::new(rich)).on_hover_text(lines.join("\n"));
}

/// The xruns since the last click, lit while they grew in the last second.
fn xrun_counter(ui: &mut Ui, strings: &Strings, tool_bar: &mut ToolBar) {
    let now = ui.input(|input| input.time);
    if tool_bar.xruns > tool_bar.xruns_seen {
        tool_bar.xruns_grew = Some(now);
    } else if tool_bar.xruns < tool_bar.xruns_seen {
        // New streams count from zero.
        tool_bar.xrun_baseline = 0;
    }
    tool_bar.xruns_seen = tool_bar.xruns;
    let lit = lit(ui, tool_bar.xruns_grew, now);
    let count = tool_bar.xruns.saturating_sub(tool_bar.xrun_baseline);
    let label = strings.format(keys::XRUNS, &[("count", count.into())]);
    let response = ui
        .add(Button::new(&label).selected(lit))
        .on_hover_text(strings.get(keys::XRUNS_RESET));
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, lit, &label));
    if response.clicked() {
        tool_bar.xrun_baseline = tool_bar.xruns;
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Undo,
    Redo,
    ToStart,
    Back,
    Play,
    Stop,
    Forward,
    Record,
    Loop,
    Static,
}

/// A button showing `icon`, named `label` for its tooltip and screen readers; a toggle when
/// `selected` is given. Only a left click counts (egui's `clicked`).
fn button(ui: &mut Ui, icon: Icon, label: &str, selected: Option<bool>, enabled: bool) -> Response {
    let selected_now = selected.unwrap_or(false);
    let button = Button::new("")
        .min_size(Vec2::splat(SIZE))
        .selected(selected_now);
    let response = (ui.add_enabled(enabled, button))
        .on_hover_text(label)
        .on_disabled_hover_text(label);
    response.widget_info(|| match selected {
        Some(selected) => WidgetInfo::selected(Role::Button, enabled, selected, label),
        None => WidgetInfo::labeled(Role::Button, enabled, label),
    });
    let visuals = ui.style().interact_selectable(&response, selected_now);
    let colour = if enabled {
        visuals.fg_stroke.color
    } else {
        ui.visuals().weak_text_color()
    };
    draw(ui.painter(), response.rect, icon, colour);
    response
}

/// The icons are drawn, not glyphs: egui's own fonts have none of them.
fn draw(painter: &Painter, rect: Rect, icon: Icon, colour: Color32) {
    let centre = rect.center();
    let r = 0.3 * SIZE;
    // A point of the icon's square from −1 to 1, y down.
    let at = |x: f32, y: f32| centre + vec2(x, y) * r;
    let triangle = |tip: f32, base: f32| {
        Shape::convex_polygon(
            vec![at(base, -0.8), at(tip, 0.0), at(base, 0.8)],
            colour,
            Stroke::NONE,
        )
    };
    let stroke = Stroke::new(1.5, colour);
    let shapes = match icon {
        Icon::Undo => turn_arrow(&at, -1.0, stroke),
        Icon::Redo => turn_arrow(&at, 1.0, stroke),
        Icon::ToStart => vec![
            Shape::line_segment([at(-0.8, -0.8), at(-0.8, 0.8)], stroke),
            triangle(-0.6, 0.8),
        ],
        Icon::Back => vec![triangle(-1.0, 0.0), triangle(0.0, 1.0)],
        Icon::Play => vec![triangle(0.9, -0.7)],
        Icon::Stop => vec![Shape::rect_filled(
            Rect::from_two_pos(at(-0.7, -0.7), at(0.7, 0.7)),
            0.0,
            colour,
        )],
        Icon::Forward => vec![triangle(0.0, -1.0), triangle(1.0, 0.0)],
        Icon::Record => vec![Shape::circle_filled(centre, 0.7 * r, colour)],
        Icon::Static => vec![
            Shape::circle_stroke(centre, 0.7 * r, stroke),
            Shape::circle_filled(centre, 0.3 * r, colour),
        ],
        Icon::Loop => {
            let arc = arc(&at, 0.8, 0.35, 1.85);
            let end = *arc.last().unwrap_or(&centre);
            vec![
                Shape::line(arc, stroke),
                Shape::convex_polygon(
                    vec![
                        end + vec2(-0.4, -0.4) * r,
                        end + vec2(0.4, -0.4) * r,
                        end + vec2(0.0, 0.3) * r,
                    ],
                    colour,
                    Stroke::NONE,
                ),
            ]
        }
    };
    painter.extend(shapes);
}

/// Points of a circle of `radius` (in the icon's square) from `from` to `to` turns, clockwise
/// from the right.
fn arc(at: &impl Fn(f32, f32) -> Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    (0..=24)
        .map(|i| {
            let turn = from + (to - from) * i as f32 / 24.0;
            let angle = std::f32::consts::TAU * turn;
            at(radius * angle.cos(), radius * angle.sin())
        })
        .collect()
}

/// Undo's (`side` −1) or Redo's (1) arrow: a half turn over the top ending in a head.
fn turn_arrow(at: &impl Fn(f32, f32) -> Pos2, side: f32, stroke: Stroke) -> Vec<Shape> {
    let points = arc(&|x, y| at(side * x, y + 0.3), 0.7, 0.5, 1.0);
    let head = vec![
        at(side * 0.35, 0.3),
        at(side * 1.05, 0.3),
        at(side * 0.7, 0.8),
    ];
    vec![
        Shape::line(points, stroke),
        Shape::convex_polygon(head, stroke.color, Stroke::NONE),
    ]
}

/// The colour bars take while recording, one step a click.
fn colour_button(ui: &mut Ui, strings: &Strings, colour: &mut Option<Colour>) {
    let name = strings.get(colour_key(*colour));
    let label = strings.format(keys::COLOUR, &[("colour", name.into())]);
    let response = (ui.add(Button::new("").min_size(Vec2::splat(SIZE)))).on_hover_text(&label);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let swatch = Rect::from_center_size(response.rect.center(), Vec2::splat(0.6 * SIZE));
    let painter = ui.painter();
    match colour {
        None => {
            let stroke = Stroke::new(1.0, ui.visuals().text_color());
            painter.rect_stroke(swatch, 0.0, stroke, egui::StrokeKind::Inside);
        }
        Some(colour) => {
            painter.rect_filled(swatch, 0.0, theme::palette(ui).bars[*colour as usize]);
        }
    }
    if response.clicked() {
        let at = COLOURS.iter().position(|c| c == colour).unwrap_or(0);
        *colour = COLOURS[(at + 1) % COLOURS.len()];
    }
}

pub(crate) fn colour_key(colour: Option<Colour>) -> &'static str {
    match colour {
        None => keys::COLOUR_NONE,
        Some(Colour::Blue) => keys::COLOUR_BLUE,
        Some(Colour::Red) => keys::COLOUR_RED,
        Some(Colour::Green) => keys::COLOUR_GREEN,
        Some(Colour::Yellow) => keys::COLOUR_YELLOW,
        Some(Colour::Purple) => keys::COLOUR_PURPLE,
    }
}

/// `group:bar.sixteenth` from `1:1.1`.
fn position_name(position: f64) -> String {
    let bar = position.floor();
    let sixteenth = ((position - bar) * 16.0).floor() as u8 + 1;
    format!("{}.{sixteenth}", bar_name(bar as u16))
}

/// `group:bar` or `group:bar.sixteenth` (group from 1, bar 1–4, sixteenth 1–16), or a time
/// `m:ss` when the seconds are two digits; each part clamped, past the end the last sixteenth.
pub(crate) fn parse_position(text: &str, timeline: &Timeline) -> Option<f64> {
    let number = |part: &str| part.trim().parse::<u32>().ok();
    let (left, right) = text.trim().split_once(':')?;
    let left = number(left)?;
    let (middle, sixteenth) = match right.split_once('.') {
        Some((bar, sixteenth)) => (bar, Some(number(sixteenth)?)),
        None => (right, None),
    };
    let middle_value = number(middle)?;
    let position = if (sixteenth.is_none()) && (middle.trim().len() == 2) {
        let seconds = f64::from(left) * 60.0 + f64::from(middle_value.min(59));
        timeline.position_at(seconds)
    } else {
        let bar = left.max(1).saturating_sub(1).saturating_mul(4) + middle_value.clamp(1, 4) - 1;
        let sixteenth = sixteenth.unwrap_or(1).clamp(1, 16) - 1;
        f64::from(bar) + f64::from(sixteenth) / 16.0
    };
    Some(position.min(LAST))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_read_as_bars_or_as_a_time() {
        let timeline = Timeline {
            tempo: 120,
            ..Timeline::default()
        };
        let parse = |text| parse_position(text, &timeline);
        assert_eq!(parse("1:1"), Some(0.0));
        assert_eq!(parse(" 2:3.5 "), Some(6.0 + 4.0 / 16.0));
        // At 120 BPM a bar is 2 s.
        assert_eq!(parse("0:04"), Some(2.0));
        assert_eq!(parse("1:00"), Some(30.0));
        assert_eq!(
            parse("1:9.20"),
            Some(3.0 + 15.0 / 16.0),
            "each part clamped"
        );
        assert_eq!(parse("abc"), None);
        assert_eq!(parse("1:x"), None);
        assert_eq!(position_name(6.25), "2:3.5");
    }

    #[test]
    fn keys_are_spelled_as_their_signature() {
        let name = |key, minor| {
            key_name(Step {
                key,
                minor,
                octave: false,
            })
        };
        assert_eq!(name(10, false), "Bb");
        assert_eq!(name(6, false), "F#");
        assert_eq!(name(3, true), "Ebm");
        assert_eq!(name(1, true), "C#m");
    }
}
