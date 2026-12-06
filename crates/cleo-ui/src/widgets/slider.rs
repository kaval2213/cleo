//! A slider: a groove along its axis, the value's fill in the accent colour from the minimum or
//! from the centre of a bipolar range, and a thumb.

use super::{Axis, Param, Rules, bipolar, fraction};
use crate::strings::Strings;
use crate::theme;
use cleo_model::Model;
use cleo_module::ParamDesc;
use egui::{Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// Across the axis, unless the panel asks for less.
pub const WIDTH: f32 = 20.0;
/// The thumb's length along the axis.
const THUMB: f32 = 10.0;
const GROOVE: f32 = 4.0;

/// `size` points, moving along `axis`, as the panel asks.
pub fn slider(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    axis: Axis,
    size: Vec2,
) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let (_, rect) = ui.allocate_space(size);
    let response = ui.interact(rect, rules.id, Sense::click_and_drag());
    rules.operate(ui, model, &response, Some(axis));
    if ui.is_rect_visible(rect) {
        draw(ui, &response, rules.desc, rules.value, axis);
    }
    rules.finish(ui, model, response)
}

/// A pitch bend lever: a vertical slider `size` points that returns to its default as the press
/// lets go, before the touch ends.
// shortcut: it returns at once rather than gliding back; glide when a wheel's jump is heard.
pub fn bend(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    size: Vec2,
) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let (_, rect) = ui.allocate_space(size);
    let response = ui.interact(rect, rules.id, Sense::click_and_drag());
    if rules.releasing(ui, &response) {
        rules.edit(model, rules.desc.default);
    }
    rules.operate(ui, model, &response, Some(Axis::Vertical));
    if ui.is_rect_visible(rect) {
        draw(ui, &response, rules.desc, rules.value, Axis::Vertical);
    }
    rules.finish(ui, model, response)
}

fn draw(ui: &Ui, response: &Response, desc: &ParamDesc, value: f32, axis: Axis) {
    let rect = response.rect;
    // The thumb's centre at `at` of the travel, 0 at the minimum's end.
    let travel = |at: f32| -> Pos2 {
        match axis {
            Axis::Vertical => pos2(
                rect.center().x,
                rect.bottom() - THUMB / 2.0 - at * (rect.height() - THUMB),
            ),
            Axis::Horizontal => pos2(
                rect.left() + THUMB / 2.0 + at * (rect.width() - THUMB),
                rect.center().y,
            ),
        }
    };
    let painter = ui.painter();
    let groove = Stroke::new(GROOVE, ui.visuals().widgets.inactive.bg_fill);
    painter.line_segment([travel(0.0), travel(1.0)], groove);
    let origin = if bipolar(desc) { 0.5 } else { 0.0 };
    let at = fraction(desc, value);
    let accent = Stroke::new(GROOVE, theme::palette(ui).accent);
    painter.line_segment([travel(origin), travel(at)], accent);
    let visuals = ui.style().interact(response);
    let thumb = match axis {
        Axis::Vertical => vec2(rect.width(), THUMB),
        Axis::Horizontal => vec2(THUMB, rect.height()),
    };
    let thumb = Rect::from_center_size(travel(at), thumb);
    painter.rect(
        thumb,
        2.0,
        visuals.bg_fill,
        visuals.fg_stroke,
        StrokeKind::Inside,
    );
    if response.has_focus() {
        let focus = ui.visuals().selection.stroke;
        painter.rect_stroke(rect.expand(2.0), 2.0, focus, StrokeKind::Outside);
    }
}
