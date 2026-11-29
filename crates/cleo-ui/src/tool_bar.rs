//! The tool bar under the menu bar: undo and redo, the transport, the position, the tempo and
//! the recording colour.

use crate::dialogs::{self, bar_name};
use crate::keys;
use crate::shortcuts::Action;
use crate::strings::Strings;
use crate::theme;
use cleo_engine::{BARS, Command, TEMPO, Timeline};
use cleo_model::{Colour, Model};
use egui::{
    Button, Color32, Painter, Panel, Pos2, Rect, Response, Role, Shape, Stroke, Ui, Vec2,
    WidgetInfo, vec2,
};

/// The last sixteenth of the last bar: a typed position past the song's end goes here.
const LAST: f64 = (BARS - 1) as f64 + 15.0 / 16.0;
/// A tool bar button's side.
const SIZE: f32 = 24.0;
/// Each colour in the order the colour button steps through them.
const COLOURS: [Option<Colour>; 6] = [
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

fn step_label(strings: &Strings, bare: &str, named: &str, step: Option<&str>) -> String {
    step.map_or_else(
        || strings.get(bare),
        |step| strings.format(named, &[("step", strings.get(step).into())]),
    )
}

/// Draws the tool bar from the model's and the engine's state each frame, so no button holds
/// a state of its own; returns the actions its buttons ask.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    model: &mut Model,
    colour: &mut Option<Colour>,
) -> Vec<Action> {
    Panel::top("tool bar")
        .show(ui, |ui| {
            ui.horizontal(|ui| buttons(ui, strings, model, colour))
                .inner
        })
        .inner
}

fn buttons(
    ui: &mut Ui,
    strings: &Strings,
    model: &mut Model,
    colour: &mut Option<Colour>,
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
    add(
        Action::Record,
        button(ui, Icon::Record, &record, Some(recording), true),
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
    colour_button(ui, strings, colour);
    actions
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
    let key = match colour {
        None => keys::COLOUR_NONE,
        Some(Colour::Blue) => keys::COLOUR_BLUE,
        Some(Colour::Red) => keys::COLOUR_RED,
        Some(Colour::Green) => keys::COLOUR_GREEN,
        Some(Colour::Yellow) => keys::COLOUR_YELLOW,
        Some(Colour::Purple) => keys::COLOUR_PURPLE,
    };
    let label = strings.format(keys::COLOUR, &[("colour", strings.get(key).into())]);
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

/// `group:bar.sixteenth` from `1:1.1`.
fn position_name(position: f64) -> String {
    let bar = position.floor();
    let sixteenth = ((position - bar) * 16.0).floor() as u8 + 1;
    format!("{}.{sixteenth}", bar_name(bar as u16))
}

/// `group:bar` or `group:bar.sixteenth` (group from 1, bar 1–4, sixteenth 1–16), or a time
/// `m:ss` when the seconds are two digits; each part clamped, past the end the last sixteenth.
fn parse_position(text: &str, timeline: &Timeline) -> Option<f64> {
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
}
