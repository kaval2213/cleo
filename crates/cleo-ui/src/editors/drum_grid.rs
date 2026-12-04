//! The drum grid of a drum machine's panel: a row a line against the pattern's first 16 steps,
//! each cell its hit's level, each name its line's mute or solo, scrolled by the editors' own
//! scroll bar, its line's own controls right of the steps; under it the selected line's
//! per-step values.

use super::gestures::{Along, Editing, Gesture};
use super::scroll_bar::{self, Scroll};
use crate::theme::{Palette, palette};
use crate::widgets::{self, Axis, Param, value_text};
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_model::undo::{self, StepName};
use cleo_modules::{Line, LineState, ModuleState, PatternHits};
use egui::{
    Align2, Color32, ComboBox, CursorIcon, FontId, Pos2, Rect, Response, Role, Sense, Stroke, Ui,
    UiBuilder, Vec2, Visuals, WidgetInfo, pos2, vec2,
};
use std::ops::Range;

pub const STEPS: u16 = 16;
const STEP: f32 = 14.0;
const ROW: f32 = 14.0;
const NAMES: f32 = 96.0;
const BAR: f32 = 10.0;
/// The strip under the rows whose drag resizes them.
const EDGE: f32 = 4.0;
/// The rows shown until the edge is dragged.
pub const ROWS: f32 = 12.0;
/// Levels 0 to 4.
const LEVELS: u8 = 5;
/// The value lane's height.
const LANE: f32 = 48.0;
/// A line control's column, its slider in the middle.
const COLUMN: f32 = 44.0;
const SLIDER: Vec2 = vec2(40.0, 10.0);

/// Draws line `line`'s own control `value`, an index in its `PatternHits::values`, in the `Ui`.
pub type Controls<'a> = &'a mut dyn FnMut(&mut Ui, usize, usize);

/// What the panel keeps of its drum grid between frames.
pub struct DrumGrid {
    scroll: Scroll,
    /// The line pressed last.
    pub selected: usize,
    /// The value the lane shows, by its index in the selected line's values.
    value: usize,
    editing: Editing,
    /// The line states the gesture edits, as they are now: taken at the press.
    states: Option<Vec<LineState>>,
    /// Each line's own values (`own[line][value]`), which a step without a recorded value
    /// shows: its parameters as `show` read them this frame.
    own: Vec<Vec<u8>>,
}

impl Default for DrumGrid {
    fn default() -> Self {
        Self {
            scroll: Scroll {
                offset: 0.0,
                view: ROWS,
                content: 0.0,
            },
            selected: 0,
            value: 0,
            editing: Editing::default(),
            states: None,
            own: Vec::new(),
        }
    }
}

/// The grid's parts: the name column, the steps, the control columns under their headers' row,
/// the scroll bar, the resizing edge.
struct Layout {
    names: Rect,
    steps: Rect,
    columns: Rect,
    bar: Rect,
    edge: Rect,
}

impl Layout {
    fn new(min: Pos2, rows: f32, columns: usize) -> Self {
        let headers = if columns == 0 { 0.0 } else { ROW };
        let height = rows * ROW;
        let names = Rect::from_min_size(min + vec2(0.0, headers), vec2(NAMES, height));
        let steps = Rect::from_min_size(names.right_top(), vec2(f32::from(STEPS) * STEP, height));
        let columns = Rect::from_min_size(steps.right_top(), vec2(columns as f32 * COLUMN, height));
        let bar = Rect::from_min_size(columns.right_top(), vec2(BAR, height));
        let edge = Rect::from_min_size(names.left_bottom(), vec2(bar.right() - min.x, EDGE));
        Self {
            names,
            steps,
            columns,
            bar,
            edge,
        }
    }
}

/// The drum grid over `uid`'s current pattern and its line states, each gesture written
/// through the model as one undo step named by its pressed line; a slider a line's own
/// parameter in its row, where every line has the same values.
pub fn show(ui: &mut Ui, strings: &Strings, grid: &mut DrumGrid, model: &mut Model, uid: NodeId) {
    let Some(mut shown) = grid.editing.begin(model, uid) else {
        return;
    };
    let Some(hits) = shown.pattern.hits_mut() else {
        return;
    };
    let lines = hits.lines();
    let module = &model.song().track(uid).module;
    let mut states = (grid.states.take()).unwrap_or_else(|| module.line_states().to_vec());
    // a column a value needs the same values on every row
    let values = hits.values(0);
    let has_controls = (module.param_line(0).is_some())
        && (0..lines.len()).all(|line| std::ptr::eq(hits.values(line), values));
    grid.own = (0..lines.len())
        .map(|line| {
            (0..hits.values(line).len())
                .map(|value| {
                    let index = line_param(module, line, value);
                    module.module_type().params[index].to_midi(module.params()[index])
                })
                .collect()
        })
        .collect();
    let mut slider = |ui: &mut Ui, line: usize, value: usize| {
        let index = line_param(&model.song().track(uid).module, line, value);
        let group = strings.get(lines[line].name);
        let param = Param::module(uid, index, Some(&group));
        widgets::slider(ui, model, strings, param, Axis::Horizontal, SLIDER);
    };
    let controls = has_controls.then_some(&mut slider as Controls<'_>);
    view(ui, strings, grid, hits, &mut states, shown.step, controls);
    let line = lines.get(grid.selected).map(|line| line.name);
    let name = |key| StepName {
        key,
        pattern: None,
        count: None,
        line,
        chord: None,
    };
    if grid.editing.gesture.is_some() {
        grid.states = Some(states);
    } else if states != model.song().track(uid).module.line_states() {
        model.edit_lines(uid, name(undo::LINE_STATES), states);
    }
    grid.editing
        .end_step(model, uid, shown, name(undo::DRAW_HITS));
}

/// The index of line `line`'s parameter that is its own value `value`, an index in its
/// `PatternHits::values`.
fn line_param(module: &ModuleState, line: usize, value: usize) -> usize {
    (0..module.module_type().params.len())
        .filter(|&index| module.param_line(index) == Some(line))
        .nth(value)
        .expect("a parameter a line's value")
}

/// The drum grid over `hits` and its lines' `states`, edited by the pointer, the `playing`
/// step's column lit; each row an AccessKit group named by its line, holding its state and
/// the line's `controls`, a column each of its values.
pub fn view(
    ui: &mut Ui,
    strings: &Strings,
    grid: &mut DrumGrid,
    hits: &mut dyn PatternHits,
    states: &mut [LineState],
    playing: Option<u16>,
    mut controls: Option<Controls<'_>>,
) {
    let lines = hits.lines();
    let count = (lines.len() as f32).max(1.0);
    let rows = grid.scroll.view.clamp(1.0, count);
    let columns = controls.as_ref().map_or(0, |_| hits.values(0).len());
    let size = Layout::new(Pos2::ZERO, rows, columns).edge.right_bottom();
    let (rect, _) = ui.allocate_exact_size(size.to_vec2(), Sense::hover());
    let layout = Layout::new(rect.min, rows, columns);
    let scroll = Scroll {
        view: rows,
        content: lines.len() as f32,
        ..grid.scroll
    };
    let label = strings.get(keys::DRUM_LINES);
    let (_, scrolled) = scroll_bar::vertical(ui, layout.bar, &label, scroll, None);
    grid.scroll = Scroll {
        offset: scrolled.offset.round(),
        ..scrolled
    }
    .clamped();
    let first = grid.scroll.offset as usize;
    let shown = first..(first + rows as usize).min(lines.len());
    resize(ui, grid, &layout, count);
    let steps = hits.steps().min(STEPS);
    let response = ui.interact(layout.steps, ui.scope_id().with("drum grid"), Sense::drag());
    let names_id = ui.scope_id().with("drum grid names");
    let names = ui.interact(layout.names, names_id, Sense::drag());
    let pointer = Pointer::read(ui);
    edit_names(&pointer, &names, grid, states, |pos| {
        row(&layout, &shown, pos)
    });
    edit(&pointer, &response, grid, hits, |pos| {
        cell(&layout, &shown, steps, pos)
    });
    draw(ui, &layout, shown.clone(), hits, playing);
    draw_names(
        ui,
        strings,
        &layout,
        names,
        &lines[shown.clone()],
        &states[shown.clone()],
    );
    let values = &hits.values(0)[..columns];
    for (value, desc) in values.iter().enumerate() {
        let at = pos2(
            layout.columns.left() + (value as f32 + 0.5) * COLUMN,
            layout.columns.top() - 0.5 * ROW,
        );
        let font = FontId::proportional(11.0);
        let colour = ui.visuals().text_color();
        (ui.painter()).text(
            at,
            Align2::CENTER_CENTER,
            strings.get(desc.name),
            font,
            colour,
        );
    }
    for (row, line) in shown.enumerate() {
        let top = layout.steps.top() + row as f32 * ROW;
        let across = Rect::from_x_y_ranges(
            layout.names.left()..=layout.columns.right(),
            top..=top + ROW,
        );
        let builder = UiBuilder::new()
            .id_salt(("line", line))
            .max_rect(across)
            .accessibility_role(Role::Group)
            .accessibility_label(strings.get(lines[line].name));
        let mut row_ui = ui.new_child(builder);
        let name = Rect::from_x_y_ranges(layout.names.x_range(), across.y_range());
        line_state(&mut row_ui, strings, name, states[line]);
        let Some(controls) = controls.as_mut() else {
            continue;
        };
        for value in 0..columns {
            let middle = pos2(
                layout.columns.left() + (value as f32 + 0.5) * COLUMN,
                top + 0.5 * ROW,
            );
            let cell = Rect::from_center_size(middle, SLIDER);
            controls(
                &mut row_ui.new_child(UiBuilder::new().max_rect(cell)),
                line,
                value,
            );
        }
    }
    let text = hits_text(hits, strings);
    response.widget_info(|| WidgetInfo {
        current_text_value: Some(text.clone()),
        ..WidgetInfo::labeled(Role::Grid, true, strings.get(keys::DRUM_GRID))
    });
    value_lane(ui, strings, grid, hits, &pointer, steps);
    if !pointer.down {
        grid.editing.gesture = None;
    }
}

/// The selected line's lane under the grid, a bar a step, and its chooser of the line's values;
/// nothing where the line has none. A drag moves the pressed step's value 1 a point.
fn value_lane(
    ui: &mut Ui,
    strings: &Strings,
    grid: &mut DrumGrid,
    hits: &mut dyn PatternHits,
    pointer: &Pointer,
    steps: u16,
) {
    let line = grid.selected;
    let own = grid.own[line].clone();
    let shown = |hits: &dyn PatternHits, step: u16, index: usize| {
        (hits.value(step, line, index)).unwrap_or(own[index])
    };
    let values = hits.values(line);
    let Some(last) = values.len().checked_sub(1) else {
        return;
    };
    grid.value = grid.value.min(last);
    let width = NAMES + f32::from(STEPS) * STEP + BAR;
    let (rect, _) = ui.allocate_exact_size(vec2(width, LANE), Sense::hover());
    let names = Rect::from_min_size(rect.min, vec2(NAMES, LANE));
    let bars = Rect::from_min_size(names.right_top(), vec2(f32::from(STEPS) * STEP, LANE));
    let mut chooser = ui.new_child(UiBuilder::new().max_rect(names.shrink(2.0)));
    let chosen = ComboBox::from_id_salt("drum value")
        .width(NAMES - 4.0)
        .selected_text(strings.get(values[grid.value].name))
        .show_ui(&mut chooser, |ui| {
            for (index, desc) in values.iter().enumerate() {
                ui.selectable_value(&mut grid.value, index, strings.get(desc.name));
            }
        });
    let label = strings.get(keys::DRUM_VALUE);
    (ui.ctx()).accesskit_node_builder(chosen.response.id, |node| node.set_label(label));
    let index = grid.value;
    let response = ui.interact(bars, ui.scope_id().with("drum values"), Sense::drag());
    let step_at = |pos: Pos2| {
        let step = ((pos.x - bars.left()) / STEP).clamp(0.0, f32::from(steps - 1));
        step as u16
    };
    if let Some((pos, _)) = pointer.pressed(&response) {
        let step = step_at(pos);
        let from = (shown(hits, step, index), pos.y);
        grid.editing.gesture = Some(Gesture::StepValue { step, index, from });
    }
    if let (Some(Gesture::StepValue { step, index, from }), Some(pos)) =
        (grid.editing.gesture, pointer.pos)
    {
        let moved = (f32::from(from.0) + from.1 - pos.y)
            .round()
            .clamp(0.0, 127.0);
        hits.set_value(step, line, index, moved as u8);
    }
    ui.painter()
        .rect_filled(bars, 0.0, ui.visuals().extreme_bg_color);
    let fill = palette(ui).accent;
    for step in 0..steps {
        let left = bars.left() + f32::from(step) * STEP;
        let height = LANE * f32::from(shown(hits, step, index)) / 127.0;
        let bar = Rect::from_x_y_ranges(
            left + 1.0..=left + STEP - 1.0,
            bars.bottom() - height..=bars.bottom(),
        );
        ui.painter().rect_filled(bar, 0.0, fill);
    }
    let desc = &values[index];
    response.widget_info(|| WidgetInfo::labeled(Role::Group, true, strings.get(desc.name)));
    if let Some(pos) = response.hover_pos() {
        let value = shown(hits, step_at(pos), index);
        response.on_hover_text_at_pointer(value_text(strings, desc, desc.from_midi(value)));
    }
}

/// This frame's pointer, read once for the names' and the steps' gestures.
struct Pointer {
    /// This frame's press, `true` for a right press or a Mod+press.
    pressed: Option<bool>,
    down: bool,
    pos: Option<Pos2>,
}

impl Pointer {
    fn read(ui: &Ui) -> Self {
        ui.input(|input| {
            let pointer = &input.pointer;
            let secondary = pointer.secondary_pressed();
            Self {
                pressed: ((pointer.primary_pressed()) || (secondary))
                    .then_some((secondary) || (input.modifiers.command)),
                down: pointer.any_down(),
                pos: pointer.latest_pos(),
            }
        })
    }

    /// This frame's press on `response`: where, and whether it is a right press or Mod+press.
    fn pressed(&self, response: &Response) -> Option<(Pos2, bool)> {
        let secondary = self
            .pressed
            .filter(|_| response.is_pointer_button_down_on())?;
        Some((response.interact_pointer_pos()?, secondary))
    }
}

/// A press toggles the pressed line's mute, a right press or Mod+press its solo; the drag sets
/// every name from the pressed one to the pointer's to that new state.
fn edit_names(
    pointer: &Pointer,
    response: &Response,
    grid: &mut DrumGrid,
    states: &mut [LineState],
    line_at: impl Fn(Pos2) -> usize,
) {
    if let Some((pos, secondary)) = pointer.pressed(response) {
        let from = line_at(pos);
        let toggled = if secondary {
            LineState::Solo
        } else {
            LineState::Muted
        };
        let state = if states[from] == toggled {
            LineState::Normal
        } else {
            toggled
        };
        grid.selected = from;
        grid.editing.gesture = Some(Gesture::Lines { from, state });
    }
    if let (Some(Gesture::Lines { from, state }), Some(pos)) = (grid.editing.gesture, pointer.pos) {
        let to = line_at(pos);
        states[from.min(to)..=from.max(to)].fill(state);
    }
}

/// A press raises the pressed cell's level, a right press or Mod+press lowers it, both
/// round; the drag carries the new level on along a row or a column.
fn edit(
    pointer: &Pointer,
    response: &Response,
    grid: &mut DrumGrid,
    hits: &mut dyn PatternHits,
    cell_at: impl Fn(Pos2) -> (u16, usize),
) {
    if let Some((pos, secondary)) = pointer.pressed(response) {
        let from = cell_at(pos);
        let old = hits.level(from.0, from.1);
        let level = if secondary {
            (old + LEVELS - 1) % LEVELS
        } else {
            (old + 1) % LEVELS
        };
        hits.set_level(from.0, from.1, level);
        grid.selected = from.1;
        grid.editing.gesture = Some(Gesture::Hits {
            from,
            level,
            along: None,
        });
    }
    if let (Some(Gesture::Hits { from, level, along }), Some(pos)) =
        (grid.editing.gesture.as_mut(), pointer.pos)
    {
        paint(hits, *from, *level, along, cell_at(pos));
    }
}

/// Sets every cell from `from` to `to` along the gesture's axis, which the first cell left
/// fixes: the row where it moved at least as many steps as lines.
fn paint(
    hits: &mut dyn PatternHits,
    from: (u16, usize),
    level: u8,
    along: &mut Option<Along>,
    to: (u16, usize),
) {
    if (along.is_none()) && (to != from) {
        let steps = usize::from(to.0.abs_diff(from.0));
        *along = Some(if steps >= to.1.abs_diff(from.1) {
            Along::Row
        } else {
            Along::Column
        });
    }
    match along {
        Some(Along::Row) => {
            for step in from.0.min(to.0)..=from.0.max(to.0) {
                hits.set_level(step, from.1, level);
            }
        }
        Some(Along::Column) => {
            for line in from.1.min(to.1)..=from.1.max(to.1) {
                hits.set_level(from.0, line, level);
            }
        }
        None => {}
    }
}

/// The bottom edge's drag shows the rows down to the pointer, from one to every line.
fn resize(ui: &Ui, grid: &mut DrumGrid, layout: &Layout, count: f32) {
    let id = ui.scope_id().with("drum grid edge");
    let response = ui
        .interact(layout.edge, id, Sense::drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    if (response.dragged())
        && let Some(pos) = response.interact_pointer_pos()
    {
        grid.scroll.view = ((pos.y - layout.steps.top()) / ROW)
            .round()
            .clamp(1.0, count);
    }
}

/// The shown cell under a point, the point held to the pattern's shown steps and rows.
fn cell(layout: &Layout, shown: &Range<usize>, steps: u16, pos: Pos2) -> (u16, usize) {
    let step = ((pos.x - layout.steps.left()) / STEP).clamp(0.0, f32::from(steps - 1));
    (step as u16, row(layout, shown, pos))
}

/// The shown line at a point's height, held to the shown rows.
fn row(layout: &Layout, shown: &Range<usize>, pos: Pos2) -> usize {
    let last = shown.len().saturating_sub(1) as f32;
    let row = ((pos.y - layout.steps.top()) / ROW).clamp(0.0, last);
    shown.start + row as usize
}

/// The grid and its levels, each a bar of a quarter of the cell a level.
fn draw(
    ui: &Ui,
    layout: &Layout,
    shown: Range<usize>,
    hits: &dyn PatternHits,
    playing: Option<u16>,
) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    let stroke = visuals.widgets.noninteractive.bg_stroke;
    let beat = Stroke::new(stroke.width, visuals.text_color().gamma_multiply(0.5));
    painter.rect_filled(layout.steps, 0.0, visuals.extreme_bg_color);
    if let Some(step) = playing.filter(|&step| step < STEPS) {
        let left = layout.steps.left() + f32::from(step) * STEP;
        let column = Rect::from_x_y_ranges(left..=left + STEP, layout.steps.y_range());
        painter.rect_filled(column, 0.0, visuals.selection.bg_fill.gamma_multiply(0.5));
    }
    let fill = palette(ui).accent;
    for (row, line) in shown.enumerate() {
        let top = layout.steps.top() + row as f32 * ROW;
        painter.hline(layout.steps.x_range(), top, stroke);
        for step in 0..hits.steps().min(STEPS) {
            let level = hits.level(step, line);
            if level == 0 {
                continue;
            }
            let left = layout.steps.left() + f32::from(step) * STEP;
            let cell = Rect::from_min_size(pos2(left, top), vec2(STEP, ROW)).shrink(1.0);
            let height = cell.height() * f32::from(level) / f32::from(LEVELS - 1);
            let bar = Rect::from_x_y_ranges(cell.x_range(), cell.bottom() - height..=cell.bottom());
            painter.rect_filled(bar, 0.0, fill);
        }
    }
    for step in 0..=STEPS {
        let x = layout.steps.left() + f32::from(step) * STEP;
        painter.vline(
            x,
            layout.steps.y_range(),
            if step % 4 == 0 { beat } else { stroke },
        );
    }
}

/// A name's background and text by its line's state.
fn name_colours(visuals: &Visuals, palette: &Palette, state: LineState) -> (Color32, Color32) {
    match state {
        LineState::Normal => (visuals.faint_bg_color, visuals.text_color()),
        LineState::Muted => (visuals.faint_bg_color, visuals.weak_text_color()),
        LineState::Solo => (
            palette.warning.gamma_multiply(0.5),
            visuals.strong_text_color(),
        ),
    }
}

/// The shown lines' names coloured by their states, the hovered one's MIDI key in its tooltip.
fn draw_names(
    ui: &Ui,
    strings: &Strings,
    layout: &Layout,
    response: Response,
    shown: &[Line],
    states: &[LineState],
) {
    let painter = ui.painter().with_clip_rect(layout.names);
    let visuals = ui.visuals();
    painter.rect_filled(layout.names, 0.0, visuals.faint_bg_color);
    let font = FontId::proportional(11.0);
    for (row, (line, &state)) in shown.iter().zip(states).enumerate() {
        let top = layout.names.top() + row as f32 * ROW;
        let (fill, text) = name_colours(visuals, palette(ui), state);
        let rect = Rect::from_min_size(pos2(layout.names.left(), top), vec2(NAMES, ROW));
        painter.rect_filled(rect, 0.0, fill);
        let at = pos2(layout.names.left() + 2.0, top + 0.5 * ROW);
        let name = strings.get(line.name);
        painter.text(at, Align2::LEFT_CENTER, name, font.clone(), text);
    }
    let hovered = (response.hover_pos())
        .and_then(|pos| shown.get(((pos.y - layout.names.top()) / ROW) as usize));
    if let Some(line) = hovered {
        let args = [
            ("line", strings.get(line.name).into()),
            ("key", line.key.into()),
        ];
        response.on_hover_text(strings.format(keys::DRUM_LINE_TOOLTIP, &args));
    }
}

/// The line's state for AccessKit over its name: Mute and Solo, each a check box, set by the
/// name column's gestures.
fn line_state(ui: &mut Ui, strings: &Strings, name: Rect, state: LineState) {
    for (key, on) in [
        (keys::STRIP_MUTE, state == LineState::Muted),
        (keys::STRIP_SOLO, state == LineState::Solo),
    ] {
        let response = ui.interact(name, ui.scope_id().with(key), Sense::hover());
        let label = strings.get(key);
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, &label));
    }
}

/// "5 hits in 2 lines": the hits of the shown steps.
fn hits_text(hits: &dyn PatternHits, strings: &Strings) -> String {
    let steps = hits.steps().min(STEPS);
    let counts: Vec<usize> = (0..hits.lines().len())
        .map(|line| {
            (0..steps)
                .filter(|&step| hits.level(step, line) > 0)
                .count()
        })
        .collect();
    let args = [
        ("count", counts.iter().sum::<usize>().into()),
        (
            "lines",
            counts.iter().filter(|&&count| count > 0).count().into(),
        ),
    ];
    strings.format(keys::DRUM_HITS, &args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_module::{ParamDesc, Steps, Unit};
    use cleo_modules::Pattern;
    use egui::{Event, Modifiers, PointerButton};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    macro_rules! lines {
        ($($name:literal = $key:literal),* $(,)?) => {
            &[$(Line { id: $name, name: $name, key: $key }),*]
        };
    }

    const LINES: &[Line] = lines![
        "Kick" = 36,
        "Snare" = 38,
        "Hat" = 42,
        "Open hat" = 46,
        "Tom 1" = 41,
        "Tom 2" = 43,
        "Tom 3" = 45,
        "Crash" = 49,
        "Ride" = 51,
        "Clap" = 39,
        "Rim" = 37,
        "Cowbell" = 56,
        "Conga 1" = 63,
        "Conga 2" = 64,
        "Shaker" = 82,
        "Clave" = 75,
    ];

    const PITCH: ParamDesc = ParamDesc {
        id: "pitch",
        name: "Pitch",
        min: -12.0,
        max: 12.0,
        default: 0.0,
        steps: Steps::Count(25),
        unit: Some(Unit::Semitones),
        smoothing_ms: None,
        shown: None,
        automated: true,
    };

    /// A level and a recorded pitch a line and step; the first line has no pitch.
    struct Hits(Vec<[u8; STEPS as usize]>, Vec<[Option<u8>; STEPS as usize]>);

    impl Default for Hits {
        fn default() -> Self {
            Self(
                vec![[0; STEPS as usize]; LINES.len()],
                vec![[None; STEPS as usize]; LINES.len()],
            )
        }
    }

    /// Every line's own pitch, −12 semitones.
    const OWN: [u8; 1] = [0];

    impl PatternHits for Hits {
        fn lines(&self) -> &'static [Line] {
            LINES
        }

        fn steps(&self) -> u16 {
            STEPS
        }

        fn level(&self, step: u16, line: usize) -> u8 {
            self.0[line][usize::from(step)]
        }

        fn set_level(&mut self, step: u16, line: usize, level: u8) {
            self.0[line][usize::from(step)] = level;
        }

        fn values(&self, line: usize) -> &'static [ParamDesc] {
            if line == 0 { &[] } else { &[PITCH] }
        }

        fn value(&self, step: u16, line: usize, _index: usize) -> Option<u8> {
            self.1[line][usize::from(step)]
        }

        fn set_value(&mut self, step: u16, line: usize, _index: usize, value: u8) {
            self.1[line][usize::from(step)] = Some(value);
        }
    }

    struct Bench {
        grid: DrumGrid,
        strings: Strings,
        hits: Hits,
        states: Vec<LineState>,
    }

    fn harness(hits: Hits) -> Harness<'static, Bench> {
        let bench = Bench {
            grid: DrumGrid::default(),
            strings: Strings::english(),
            hits,
            states: vec![LineState::Normal; LINES.len()],
        };
        let mut harness = Harness::builder()
            .with_max_steps(120)
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, bench: &mut Bench| {
                    let Bench {
                        grid,
                        strings,
                        hits,
                        states,
                    } = bench;
                    grid.own = vec![OWN.to_vec(); LINES.len()];
                    view(ui, strings, grid, hits, states, None, None);
                },
                bench,
            );
        harness.run();
        harness
    }

    fn button<S>(harness: &mut Harness<'_, S>, pos: Pos2, button: PointerButton, pressed: bool) {
        harness.event(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    /// A press at the first point, the pointer at each next one a frame, the release at the
    /// last.
    fn drag<S>(harness: &mut Harness<'_, S>, points: &[Pos2], pressed: PointerButton) {
        harness.hover_at(points[0]);
        button(harness, points[0], pressed, true);
        harness.run();
        for &pos in &points[1..] {
            harness.hover_at(pos);
            harness.run();
        }
        let last = points[points.len() - 1];
        button(harness, last, pressed, false);
        harness.run();
    }

    fn grid<S>(harness: &Harness<'_, S>) -> Rect {
        harness
            .get_by_role_and_label(Role::Grid, "Drum grid")
            .rect()
    }

    /// The middle of the cell `(step, line)`, scrolled to the first line.
    fn at<S>(harness: &Harness<'_, S>, (step, line): (u16, usize)) -> Pos2 {
        let grid = grid(harness);
        pos2(
            grid.left() + (f32::from(step) + 0.5) * STEP,
            grid.top() + (line as f32 + 0.5) * ROW,
        )
    }

    /// The middle of the line's name, scrolled to the first line.
    fn name<S>(harness: &Harness<'_, S>, line: usize) -> Pos2 {
        pos2(grid(harness).left() - NAMES / 2.0, at(harness, (0, line)).y)
    }

    /// The middle of the step's bar in the value lane.
    fn lane_at<S>(harness: &Harness<'_, S>, step: u16) -> Pos2 {
        let lane = harness.get_by_role_and_label(Role::Group, "Pitch").rect();
        pos2(
            lane.left() + (f32::from(step) + 0.5) * STEP,
            lane.center().y,
        )
    }

    #[test]
    fn the_lanes_tooltip_shows_pitch_in_semitones() {
        let mut hits = Hits::default();
        hits.1[1][3] = Some(127);
        let mut harness = harness(hits);
        assert!(
            harness
                .query_by_role_and_label(Role::Group, "Pitch")
                .is_none(),
            "the first line has no values"
        );
        let snare = name(&harness, 1);
        drag(&mut harness, &[snare], PointerButton::Primary);
        let pos = lane_at(&harness, 3);
        harness.hover_at(pos);
        // The tooltip's delay asks no repaint, so `run` would stop before it shows.
        harness.run_steps(60);
        let tooltip = |harness: &Harness<'_, Bench>, text| {
            (harness.get_all_by_role(Role::Label)).any(|node| node.value().as_deref() == Some(text))
        };
        assert!(tooltip(&harness, "+12 st"), "the hovered step's pitch");
        harness.hover_at(lane_at(&harness, 4));
        harness.run_steps(60);
        assert!(
            tooltip(&harness, "−12 st"),
            "an unrecorded step's, its line's own"
        );
    }

    #[test]
    fn a_lane_drag_moves_the_pressed_steps_value_one_a_point() {
        let mut hits = Hits::default();
        hits.1[1][3] = Some(64);
        let mut harness = harness(hits);
        let snare = name(&harness, 1);
        drag(&mut harness, &[snare], PointerButton::Primary);
        let from = lane_at(&harness, 3);
        drag(
            &mut harness,
            &[from, from - vec2(0.0, 10.0), from + vec2(STEP, -20.0)],
            PointerButton::Primary,
        );
        assert_eq!(harness.state().hits.1[1][3..5], [Some(84), None]);
        drag(
            &mut harness,
            &[from, from - vec2(0.0, 200.0)],
            PointerButton::Primary,
        );
        assert_eq!(harness.state().hits.1[1][3], Some(127), "held to 127");
    }

    #[test]
    fn a_solos_right_click_colours_its_row() {
        let mut harness = harness(Hits::default());
        let pos = name(&harness, 1);
        drag(&mut harness, &[pos], PointerButton::Secondary);
        let mod_click = name(&harness, 3);
        harness.hover_at(mod_click);
        harness.event(Event::ModifiersChanged(Modifiers::COMMAND));
        harness.run();
        drag(&mut harness, &[mod_click], PointerButton::Primary);
        let states = &harness.state().states;
        assert_eq!(
            states[..4],
            [
                LineState::Normal,
                LineState::Solo,
                LineState::Normal,
                LineState::Solo
            ]
        );
        let solo = |line: &str| {
            let group = harness.get_by_role_and_label(Role::Group, line);
            let solo = group.get_by_role_and_label(Role::CheckBox, "Solo");
            solo.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
        };
        assert!(solo("Snare"), "the row's group holds its state");
        assert!(!solo("Kick"));
        let visuals = Visuals::dark();
        let colours = |state| name_colours(&visuals, &crate::theme::DARK, state);
        assert_ne!(colours(LineState::Solo), colours(LineState::Normal));
        assert_ne!(colours(LineState::Muted), colours(LineState::Normal));
        assert_ne!(colours(LineState::Muted), colours(LineState::Solo));
    }

    #[test]
    fn a_click_raises_the_level_and_a_right_or_mod_click_lowers_it() {
        let mut hits = Hits::default();
        hits.0[0][0] = 4;
        hits.0[0][2] = 2;
        let mut harness = harness(hits);
        for (cell, pressed) in [
            ((0, 0), PointerButton::Primary),
            ((1, 0), PointerButton::Secondary),
            ((3, 0), PointerButton::Primary),
        ] {
            let pos = at(&harness, cell);
            drag(&mut harness, &[pos], pressed);
        }
        let mod_click = at(&harness, (2, 0));
        harness.hover_at(mod_click);
        harness.event(Event::ModifiersChanged(Modifiers::COMMAND));
        harness.run();
        drag(&mut harness, &[mod_click], PointerButton::Primary);
        harness.event(Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
        assert_eq!(harness.state().hits.0[0][..4], [0, 4, 1, 1]);
    }

    #[test]
    fn a_drag_paints_the_pressed_cells_new_level_along_a_row_or_a_column() {
        let mut hits = Hits::default();
        hits.0[1][2] = 2;
        let mut harness = harness(hits);
        let row: Vec<_> = [(2, 1), (3, 2), (6, 1)]
            .into_iter()
            .map(|cell| at(&harness, cell))
            .collect();
        drag(&mut harness, &row, PointerButton::Primary);
        assert_eq!(harness.state().hits.0[1][1..8], [0, 3, 3, 3, 3, 3, 0]);
        assert_eq!(harness.state().hits.0[2][3], 0, "the row only");

        let column: Vec<_> = [(9, 0), (9, 3)]
            .into_iter()
            .map(|cell| at(&harness, cell))
            .collect();
        drag(&mut harness, &column, PointerButton::Secondary);
        let levels: Vec<u8> = (0..5).map(|line| harness.state().hits.0[line][9]).collect();
        assert_eq!(levels, [4, 4, 4, 4, 0]);
    }

    #[test]
    fn the_bottom_edge_shows_from_one_row_to_every_line() {
        let mut harness = harness(Hits::default());
        let shown = grid(&harness);
        assert_eq!(shown.height(), ROWS * ROW);
        let edge = pos2(shown.center().x, shown.bottom() + EDGE / 2.0);
        drag(
            &mut harness,
            &[edge, edge + vec2(0.0, 20.0 * ROW)],
            PointerButton::Primary,
        );
        assert_eq!(grid(&harness).height(), LINES.len() as f32 * ROW);
        let edge = pos2(shown.center().x, grid(&harness).bottom() + EDGE / 2.0);
        drag(
            &mut harness,
            &[edge, pos2(edge.x, shown.top() - 50.0)],
            PointerButton::Primary,
        );
        assert_eq!(grid(&harness).height(), ROW);
    }

    fn drums(song: &mut cleo_model::Song) {
        song.add(
            cleo_modules::ModuleState::new("probe-drums").unwrap(),
            "Drums",
        );
    }

    struct ShowBench {
        grid: DrumGrid,
        strings: Strings,
        model: cleo_model::Model,
    }

    #[test]
    fn a_gesture_is_one_undo_step_named_by_its_line() {
        let (model, _engine) = crate::app::tests::model(drums);
        let uid = model.song().tracks[1].uid;
        let bench = ShowBench {
            grid: DrumGrid::default(),
            strings: Strings::english(),
            model,
        };
        let mut harness = Harness::builder().with_step_dt(1.0 / 60.0).build_ui_state(
            move |ui, bench: &mut ShowBench| {
                let ShowBench {
                    grid,
                    strings,
                    model,
                } = bench;
                show(ui, strings, grid, model, uid);
            },
            bench,
        );
        harness.run();
        let steps = |harness: &Harness<'_, ShowBench>| {
            let pattern = harness.state().model.song().tracks[1].module.pattern(0);
            let hits = pattern
                .as_ref()
                .and_then(Pattern::hits)
                .expect("a drum pattern");
            (0..STEPS)
                .map(|step| hits.level(step, 1))
                .collect::<Vec<u8>>()
        };
        let before = steps(&harness);
        let points: Vec<_> = [(1, 1), (4, 1)]
            .into_iter()
            .map(|cell| at(&harness, cell))
            .collect();
        drag(&mut harness, &points, PointerButton::Primary);
        let painted = steps(&harness);
        assert_eq!(painted[1..5], [1; 4]);
        let state = harness.state_mut();
        let name = state.model.undo_name().expect("a step");
        assert_eq!(name.line, Some("Click"));
        let args = [("line", "Click".into())];
        assert_eq!(state.strings.format(name.key, &args), "Draw hits on Click");
        state.model.undo();
        assert_eq!(steps(&harness), before, "undone whole");
        assert_eq!(harness.state().model.redo_name(), Some(name));
        assert!(harness.state().model.undo_name().is_none(), "one step");
    }

    #[test]
    fn a_mute_drag_over_three_names_applies_the_firsts_new_state_as_one_step() {
        let (mut model, _engine) = crate::app::tests::model(drums);
        let uid = model.song().tracks[1].uid;
        let mut before = [LineState::Normal; 7];
        before[1] = LineState::Solo;
        let name = StepName {
            key: undo::LINE_STATES,
            pattern: None,
            count: None,
            line: None,
            chord: None,
        };
        model.edit_lines(uid, name, before.to_vec());
        let bench = ShowBench {
            grid: DrumGrid::default(),
            strings: Strings::english(),
            model,
        };
        let mut harness = Harness::builder()
            .with_max_steps(120)
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                move |ui, bench: &mut ShowBench| {
                    let ShowBench {
                        grid,
                        strings,
                        model,
                    } = bench;
                    show(ui, strings, grid, model, uid);
                },
                bench,
            );
        harness.run();
        let states = |harness: &Harness<'_, ShowBench>| {
            harness.state().model.song().tracks[1]
                .module
                .line_states()
                .to_vec()
        };
        let points: Vec<_> = (0..3).map(|line| self::name(&harness, line)).collect();
        drag(&mut harness, &points, PointerButton::Primary);
        let mut muted = before;
        muted[..3].fill(LineState::Muted);
        assert_eq!(states(&harness), muted);
        let state = harness.state_mut();
        let name = state.model.undo_name().expect("a step");
        let args = [("line", "Sine".into())];
        assert_eq!(state.strings.format(name.key, &args), "Mute or solo Sine");
        assert_eq!(name.line, Some("Sine"));
        state.model.undo();
        assert_eq!(states(&harness), before, "undone whole");
        assert_eq!(harness.state().model.redo_name(), Some(name), "one step");
    }
}
