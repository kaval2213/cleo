//! An XY pad: a square field over two parameters, X across and Y up, the cursor at their values
//! with a crosshair through it. A plain left drag puts the cursor under the pointer.

use super::{Axis, Param, Rules, at_step, context_menu, count, fraction, marks};
use crate::strings::Strings;
use crate::theme;
use cleo_model::Model;
use cleo_module::ParamDesc;
use egui::{Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};

/// The cursor's radius: the field is the pad less it, so the cursor reaches both edges inside.
pub(super) const CURSOR: f32 = 5.0;
const ENGINE_DOT: f32 = 2.0;

/// `side` points square. `engine` is the position the module has reached, as X's and Y's
/// values, where it smooths the position: a dot there and a line to it from the cursor.
pub fn xy_pad(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    [x, y]: [Param<'_>; 2],
    side: f32,
    engine: Option<[f32; 2]>,
) -> Response {
    let (_, rect) = ui.allocate_space(Vec2::splat(side));
    let mut x = Rules::new(ui, model, strings, x);
    let mut y = Rules::new(ui, model, strings, y);
    // Y's own node for AccessKit, under X's widget, which takes the pointer for both.
    let y_node = ui.interact(rect, y.id, Sense::hover());
    let response = ui.interact(rect, x.id, Sense::click_and_drag());
    let field = rect.shrink(CURSOR);
    // One widget: while either opens the learn popup, a press on the pad moves neither.
    let learning = x.learning || y.learning;
    let plain = ui.input(|input| input.modifiers.is_none());
    let pointer = response.interact_pointer_pos();
    for (rules, axis) in [(&mut x, Axis::Horizontal), (&mut y, Axis::Vertical)] {
        rules.learning = learning;
        rules.arrows = Some(axis);
        rules.pointer(ui, model, &response, None);
        if (rules.gesture.held.is_some())
            && plain
            && let Some(pointer) = pointer
        {
            rules.edit(model, under(rules.desc, field, pointer, axis));
        }
        rules.keys(ui, model, &response);
    }
    context_menu(model, &mut [&mut x, &mut y], &response);
    x.typed(ui, model, &response);
    y.typed(ui, model, &response);
    let at = |[x_value, y_value]: [f32; 2]| position(field, [x.desc, y.desc], [x_value, y_value]);
    let (cursor, engine) = (at([x.value, y.value]), engine.map(at));
    if ui.is_rect_visible(rect) {
        draw(ui, &response, field, cursor, engine);
    }
    // nothing else wakes the UI while the dot moves towards the cursor
    if engine.is_some_and(|engine| engine.distance(cursor) > 0.5) {
        ui.ctx().request_repaint_after(super::FRAME);
    }
    y.keep(ui, &y_node);
    x.keep(ui, &response);
    marks(ui, model, &[&x, &y], response)
}

/// The value of `desc` under `pointer` along `axis`: the field's edge for a pointer past it.
pub(super) fn under(desc: &ParamDesc, field: Rect, pointer: Pos2, axis: Axis) -> f32 {
    let along = match axis {
        Axis::Horizontal => (pointer.x - field.left()) / field.width(),
        Axis::Vertical => (field.bottom() - pointer.y) / field.height(),
    };
    let along = along.clamp(0.0, 1.0);
    match count(desc) {
        None => desc.min + along * (desc.max - desc.min),
        Some(count) => at_step(desc, (along * (count - 1) as f32).round(), count),
    }
}

/// Where X's and Y's values sit in the field.
pub(super) fn position(field: Rect, [x, y]: [&ParamDesc; 2], [x_value, y_value]: [f32; 2]) -> Pos2 {
    pos2(
        field.left() + fraction(x, x_value) * field.width(),
        field.bottom() - fraction(y, y_value) * field.height(),
    )
}

fn draw(ui: &Ui, response: &Response, field: Rect, cursor: Pos2, engine: Option<Pos2>) {
    let rect = response.rect;
    let visuals = ui.style().interact(response);
    let painter = ui.painter();
    painter.rect(
        rect,
        2.0,
        ui.visuals().extreme_bg_color,
        visuals.bg_stroke,
        StrokeKind::Inside,
    );
    let cross = Stroke::new(1.0, ui.visuals().widgets.inactive.bg_fill);
    painter.hline(field.x_range(), cursor.y, cross);
    painter.vline(cursor.x, field.y_range(), cross);
    let accent = theme::palette(ui).accent;
    if let Some(engine) = engine {
        painter.line_segment([cursor, engine], Stroke::new(1.0, accent));
        painter.circle_filled(engine, ENGINE_DOT, accent);
    }
    painter.circle_stroke(cursor, CURSOR - 1.0, Stroke::new(2.0, accent));
    if response.has_focus() {
        let focus = ui.visuals().selection.stroke;
        painter.rect_stroke(rect.expand(2.0), 2.0, focus, StrokeKind::Outside);
    }
}
