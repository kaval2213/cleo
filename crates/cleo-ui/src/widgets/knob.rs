//! A knob: a 270° track from the lower left to the lower right, the value's arc in the accent
//! colour from the minimum or from the centre of a bipolar range, and a pointer line.

use super::{Axis, Param, Rules, bipolar, fraction};
use crate::strings::Strings;
use crate::theme;
use cleo_model::Model;
use cleo_module::ParamDesc;
use egui::{Pos2, Response, Sense, Shape, Stroke, Ui, Vec2};
use std::f32::consts::PI;

/// The track's start, clockwise from 3 o'clock.
const START: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;

/// A knob's diameter, as the panel asks.
#[derive(Clone, Copy, Debug)]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    fn points(self) -> f32 {
        match self {
            Size::Small => 24.0,
            Size::Medium => 32.0,
            Size::Large => 48.0,
        }
    }
}

pub fn knob(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    size: Size,
) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let (_, rect) = ui.allocate_space(Vec2::splat(size.points()));
    let response = ui.interact(rect, rules.id, Sense::click_and_drag());
    rules.operate(ui, model, &response, Some(Axis::Vertical));
    if ui.is_rect_visible(rect) {
        draw(ui, &response, rules.desc, rules.value);
    }
    rules.finish(ui, model, response)
}

fn draw(ui: &Ui, response: &Response, desc: &ParamDesc, value: f32) {
    let rect = response.rect;
    let visuals = ui.style().interact(response);
    let centre = rect.center();
    let width = (rect.width() / 10.0).max(2.0);
    let radius = rect.width() / 2.0 - width;
    let painter = ui.painter();
    painter.circle_filled(centre, radius - width, visuals.bg_fill);
    let track = Stroke::new(width, ui.visuals().widgets.inactive.bg_fill);
    painter.add(arc(centre, radius, 0.0, 1.0, track));
    let origin: f32 = if bipolar(desc) { 0.5 } else { 0.0 };
    let at = fraction(desc, value);
    let accent = Stroke::new(width, theme::palette(ui).accent);
    painter.add(arc(centre, radius, origin.min(at), origin.max(at), accent));
    let tip = centre + (radius - width) * Vec2::angled(START + SWEEP * at);
    painter.line_segment([centre, tip], Stroke::new(width, visuals.fg_stroke.color));
    if response.has_focus() {
        painter.circle_stroke(centre, rect.width() / 2.0, ui.visuals().selection.stroke);
    }
}

/// From `from` to `to` of the track, 0 to 1.
fn arc(centre: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) -> Shape {
    let segments = ((to - from) * 48.0).ceil().max(1.0) as usize;
    let points = (0..=segments)
        .map(|i| {
            let at = from + (to - from) * i as f32 / segments as f32;
            centre + radius * Vec2::angled(START + SWEEP * at)
        })
        .collect();
    Shape::line(points, stroke)
}
