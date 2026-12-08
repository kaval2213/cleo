//! A stepper: the value text in a monospaced box between a − and a + button. A button press
//! steps once; held, it repeats as a held arrow does. A field: the box alone, a vertical drag,
//! the wheel, the arrows and Enter value setting it.

use super::{Axis, Param, Rules, value_text};
use crate::shortcuts::Repeat;
use crate::strings::Strings;
use cleo_model::Model;
use cleo_module::{ParamDesc, Steps};
use egui::{Align2, FontId, Rect, Response, Sense, StrokeKind, TextStyle, Ui, Vec2, pos2, vec2};
use std::time::Instant;

/// A button held: its direction and its repeat.
#[derive(Clone, Copy)]
struct Press {
    sign: f32,
    repeat: Repeat,
}

pub fn stepper(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let desc = rules.desc;
    let font = TextStyle::Monospace.resolve(ui.style());
    let colour = ui.visuals().text_color();
    let digits = "0".repeat(widest(strings, desc));
    let text_width = (ui.painter())
        .layout_no_wrap(digits, font.clone(), colour)
        .size()
        .x;
    let side = ui.spacing().interact_size.y;
    let box_width = text_width + 2.0 * ui.spacing().button_padding.x;
    let (_, rect) = ui.allocate_space(vec2(box_width + 2.0 * side, side));
    let response = ui.interact(rect, rules.id, Sense::click_and_drag());
    let minus = Rect::from_min_size(rect.min, Vec2::splat(side));
    let plus = Rect::from_min_size(pos2(rect.right() - side, rect.top()), Vec2::splat(side));

    let press_id = rules.id.with("press");
    let mut press: Option<Press> = ui.data(|data| data.get_temp(press_id));
    let pressed = (response.is_pointer_button_down_on())
        && (ui.input(|input| input.pointer.primary_pressed()))
        && (!rules.learning);
    let sign = (response.interact_pointer_pos())
        .filter(|_| pressed)
        .and_then(|pos| {
            if minus.contains(pos) {
                Some(-1.0)
            } else if plus.contains(pos) {
                Some(1.0)
            } else {
                None
            }
        });
    // Through the release's frame, so the press's own click is no double click.
    let own = press.is_some() || sign.is_some();
    let now = Instant::now();
    let (steps, next) = held(&mut press, sign, response.is_pointer_button_down_on(), now);
    if steps != 0.0 {
        rules.step(model, steps);
    }
    if let Some(next) = next {
        ui.ctx()
            .request_repaint_after(next.saturating_duration_since(now));
    }
    ui.data_mut(|data| data.insert_temp(press_id, press));
    rules.operate(ui, model, &response, (!own).then_some(Axis::Vertical));
    if ui.is_rect_visible(rect) {
        let value_text = value_text(strings, desc, rules.value);
        draw(ui, &response, [minus, plus], &value_text, font);
    }
    rules.finish(ui, model, response)
}

pub fn field(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let desc = rules.desc;
    let font = TextStyle::Monospace.resolve(ui.style());
    let colour = ui.visuals().text_color();
    let digits = "0".repeat(widest(strings, desc));
    let text_width = (ui.painter())
        .layout_no_wrap(digits, font.clone(), colour)
        .size()
        .x;
    let size = vec2(
        text_width + 2.0 * ui.spacing().button_padding.x,
        ui.spacing().interact_size.y,
    );
    let (_, rect) = ui.allocate_space(size);
    let response = ui.interact(rect, rules.id, Sense::click_and_drag());
    rules.operate(ui, model, &response, Some(Axis::Vertical));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        let text = value_text(strings, desc, rules.value);
        painter.text(rect.center(), Align2::CENTER_CENTER, text, font, colour);
        focus_ring(ui, &response);
    }
    rules.finish(ui, model, response)
}

fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        let focus = ui.visuals().selection.stroke;
        (ui.painter()).rect_stroke(response.rect, 2.0, focus, StrokeKind::Outside);
    }
}

fn draw(ui: &Ui, response: &Response, [minus, plus]: [Rect; 2], text: &str, font: FontId) {
    let colour = ui.visuals().text_color();
    let painter = ui.painter();
    let hover = response.hover_pos();
    for (button, symbol) in [(minus, "−"), (plus, "+")] {
        let visuals = if hover.is_some_and(|pos| button.contains(pos)) {
            ui.visuals().widgets.hovered
        } else {
            ui.visuals().widgets.inactive
        };
        painter.rect_filled(button, 2.0, visuals.bg_fill);
        let font = TextStyle::Button.resolve(ui.style());
        painter.text(
            button.center(),
            Align2::CENTER_CENTER,
            symbol,
            font,
            visuals.fg_stroke.color,
        );
    }
    let field = Rect::from_min_max(minus.right_top(), plus.left_bottom());
    painter.rect_filled(field, 0.0, ui.visuals().extreme_bg_color);
    painter.text(field.center(), Align2::CENTER_CENTER, text, font, colour);
    focus_ring(ui, response);
}

/// The longest value text, in characters.
fn widest(strings: &Strings, desc: &ParamDesc) -> usize {
    let texts: Vec<String> = match desc.steps {
        Steps::Labels(labels) => labels.iter().map(|&key| strings.get(key)).collect(),
        _ => [desc.min, desc.max]
            .map(|value| value_text(strings, desc, value))
            .into(),
    };
    (texts.iter())
        .map(|text| text.chars().count())
        .max()
        .unwrap_or(0)
}

/// This frame's steps: a button's press steps once (`pressed` its sign); held, the repeats due
/// by `now`. Also when the next one is due.
fn held(
    press: &mut Option<Press>,
    pressed: Option<f32>,
    down: bool,
    now: Instant,
) -> (f32, Option<Instant>) {
    if let Some(sign) = pressed {
        *press = Some(Press {
            sign,
            repeat: Repeat::new(now),
        });
        return (sign, Some(now + Repeat::DELAY));
    }
    match press {
        Some(held) if down => {
            let (due, next) = held.repeat.due(now);
            (held.sign * due as f32, Some(next))
        }
        _ => {
            *press = None;
            (0.0, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn held_button_repeats_after_the_delay() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        let mut press = None;
        assert_eq!(held(&mut press, Some(1.0), true, start).0, 1.0, "the press");
        assert_eq!(held(&mut press, None, true, start + ms(499)).0, 0.0);
        assert_eq!(held(&mut press, None, true, start + ms(500)).0, 1.0);
        assert_eq!(
            held(&mut press, None, true, start + ms(1000)).0,
            10.0,
            "every 50 ms"
        );
        assert_eq!(held(&mut press, None, false, start + ms(2000)).0, 0.0);
        assert!(press.is_none(), "released");
        held(&mut press, Some(-1.0), true, start);
        assert_eq!(held(&mut press, None, true, start + ms(550)).0, -2.0);
    }
}
