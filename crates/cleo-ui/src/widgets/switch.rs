//! A switch: an on and off button with its LED, or up to five labelled positions as a row of
//! segments. A click selects; a drag does nothing. A momentary switch is on only while pressed.

use super::led::{Lit, blink};
use super::{Param, Rules, at_step, count, step_of, value_text};
use crate::strings::Strings;
use crate::theme;
use cleo_model::Model;
use cleo_module::Steps;
use egui::{Align2, Galley, Rect, Response, Sense, StrokeKind, TextStyle, Ui, pos2, vec2};
use std::sync::Arc;

const POSITIONS: usize = 5;
const LED: f32 = 8.0;

/// Two unlabelled steps are off and on; labelled steps are segments.
pub fn switch(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) -> Response {
    switch_lit(ui, model, strings, param, None)
}

/// An off and on switch whose LED shows `lit` instead of its value.
pub fn switch_lit(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    lit: Option<Lit>,
) -> Response {
    show(ui, model, strings, param, lit, false)
}

/// An off and on switch on only while pressed: the press touches the control, then sets it on;
/// the release sets it off, then ends the touch, so a recording holds both.
pub fn momentary(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) -> Response {
    show(ui, model, strings, param, None, true)
}

fn show(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    lit: Option<Lit>,
    momentary: bool,
) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let desc = rules.desc;
    let positions = count(desc).expect("a switch's parameter has steps");
    assert!(
        positions <= POSITIONS,
        "a switch has at most {POSITIONS} positions: {}",
        desc.id,
    );
    let on_off = (positions == 2) && !matches!(desc.steps, Steps::Labels(_));
    assert!(
        (on_off) || (!momentary),
        "a momentary switch is on and off: {}",
        desc.id
    );
    let texts: Vec<String> = if on_off {
        vec![strings.get(desc.name)]
    } else {
        (0..positions)
            .map(|step| value_text(strings, desc, at_step(desc, step as f32, positions)))
            .collect()
    };
    let font = TextStyle::Button.resolve(ui.style());
    let padding = ui.spacing().button_padding.x;
    let galleys: Vec<_> = (texts.into_iter())
        .map(|text| (ui.painter()).layout_no_wrap(text, font.clone(), ui.visuals().text_color()))
        .collect();
    let widest = (galleys.iter())
        .map(|galley| galley.size().x)
        .fold(0.0, f32::max);
    let led = if on_off { LED + padding } else { 0.0 };
    let segment = widest + 2.0 * padding + led;
    let height = ui.spacing().interact_size.y;
    let (_, rect) = ui.allocate_space(vec2(segment * galleys.len() as f32, height));
    let response = ui.interact(rect, rules.id, Sense::click_and_drag());
    if momentary {
        if rules.releasing(ui, &response) {
            rules.edit(model, desc.min);
        }
    } else if response.clicked() && !rules.learning {
        let next = match response.interact_pointer_pos() {
            Some(pos) if !on_off => (((pos.x - rect.left()) / segment) as usize).min(positions - 1),
            // A key's click, or the on and off button: the next position.
            _ => (step_of(desc, rules.value, positions) + 1) % positions,
        };
        rules.edit(model, at_step(desc, next as f32, positions));
    }
    rules.operate(ui, model, &response, None);
    if (momentary) && (rules.held()) {
        rules.edit(model, desc.max);
    }
    if ui.is_rect_visible(rect) {
        let selected = step_of(desc, rules.value, positions);
        let lit = on_off.then(|| lit.unwrap_or(if selected == 1 { Lit::On } else { Lit::Off }));
        draw(ui, &response, galleys, selected, lit, segment);
    }
    rules.finish(ui, model, response)
}

fn draw(
    ui: &Ui,
    response: &Response,
    galleys: Vec<Arc<Galley>>,
    selected: usize,
    lit: Option<Lit>,
    segment: f32,
) {
    let on_off = lit.is_some();
    let rect = response.rect;
    let height = rect.height();
    let padding = ui.spacing().button_padding.x;
    let led = if on_off { LED + padding } else { 0.0 };
    let painter = ui.painter();
    let visuals = ui.style().interact(response);
    for (index, galley) in galleys.into_iter().enumerate() {
        let left = rect.left() + segment * index as f32;
        let cell = Rect::from_min_size(pos2(left, rect.top()), vec2(segment, height));
        let segment_lit = !on_off && (index == selected);
        let (fill, text) = if segment_lit {
            (
                ui.visuals().selection.bg_fill,
                ui.visuals().selection.stroke.color,
            )
        } else {
            (visuals.bg_fill, visuals.fg_stroke.color)
        };
        painter.rect(cell, 2.0, fill, visuals.bg_stroke, StrokeKind::Inside);
        if let Some(lit) = lit {
            let palette = theme::palette(ui);
            let on = match lit {
                Lit::Off => false,
                Lit::On => true,
                Lit::Blinking => blink(ui),
            };
            let colour = if on { palette.led_on } else { palette.led_off };
            let centre = pos2(cell.left() + padding + LED / 2.0, cell.center().y);
            painter.circle_filled(centre, LED / 2.0, colour);
        }
        let anchor = pos2(cell.center().x + led / 2.0, cell.center().y);
        let at = Align2::CENTER_CENTER.anchor_size(anchor, galley.size()).min;
        painter.galley(at, galley, text);
    }
    if response.has_focus() {
        let focus = ui.visuals().selection.stroke;
        painter.rect_stroke(rect, 2.0, focus, StrokeKind::Outside);
    }
}
