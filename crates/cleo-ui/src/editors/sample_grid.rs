//! Ruscello's grid: the current pattern's 64 steps and four rows of cells, all shown, each cell
//! a block from its step over its length, as high as its volume, its sample's name inside; the
//! playing step a bar under the rows; its cells dragged, moved, copied and removed; samples
//! dropped on it.

use super::drops::{self, Drops, Place};
use super::gestures::{Editing, Gesture};
use crate::theme::palette;
use crate::widgets::StepsDrag;
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::undo::{self, StepName};
use cleo_model::{Model, Sample};
use cleo_modules::{Pattern, RUSCELLO_ROWS, RUSCELLO_STEPS, RuscelloCell, RuscelloPattern};
use egui::{
    Align2, DragAndDrop, FontId, Key, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};
use std::collections::BTreeMap;

const STEP: f32 = 6.0;
const ROW: f32 = 24.0;
/// The playing-step bar's height.
const PLAYING: f32 = 2.0;
/// The narrowest cell without a length.
const NARROWEST: f32 = 8.0;
/// A cell at volume 0 is this high, one point more a volume step.
const LOWEST: f32 = 8.0;
/// A cell's right and top edges' grab zones.
const EDGE: f32 = 3.0;
/// The quietest volume a drag sets.
const QUIETEST: i32 = 4;

/// What the panel keeps of its grid between frames.
#[derive(Debug, Default)]
pub(crate) struct SampleGrid {
    editing: Editing,
    /// The cell pressed last, by step and row.
    pub(crate) selected: Option<(usize, usize)>,
}

/// How a cell's sample stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    Ready,
    /// An import still decoding: no frames yet.
    Loading,
    /// Broken, or gone from the song.
    Missing,
}

/// A cell as the grid draws it.
#[derive(Debug, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) step: usize,
    pub(crate) row: usize,
    pub(crate) rect: Rect,
    pub(crate) name: String,
    /// "+3", "−5"; none at 0.
    pub(crate) transpose: Option<String>,
    pub(crate) stands: Stands,
}

/// The grid's size: the rows and the playing-step bar.
fn size() -> egui::Vec2 {
    vec2(
        RUSCELLO_STEPS as f32 * STEP,
        RUSCELLO_ROWS as f32 * ROW + PLAYING,
    )
}

/// `pattern`'s cells laid out over `rows`, in drawing order: by step, then row, so a later
/// cell lies over an earlier one. A cell without a length spans its sample's duration at the
/// song `tempo`; every cell is cut at the grid's end.
pub(crate) fn cells(
    rows: Rect,
    pattern: &RuscelloPattern,
    samples: &BTreeMap<u32, Sample>,
    tempo: u16,
    strings: &Strings,
) -> Vec<Drawn> {
    let mut drawn = Vec::new();
    for step in 0..RUSCELLO_STEPS {
        for row in 0..RUSCELLO_ROWS {
            let Some(cell) = pattern.cell(step, row) else {
                continue;
            };
            let sample = samples.get(&cell.sample);
            let width = if cell.length > 0 {
                f32::from(cell.length) * STEP
            } else {
                let seconds =
                    sample.map_or(0.0, |sample| sample.data.frames() as f64 / sample.data.fs());
                let sixteenths = seconds * f64::from(tempo) / 15.0;
                (sixteenths as f32 * STEP).max(NARROWEST)
            };
            let left = rows.left() + step as f32 * STEP;
            let bottom = rows.top() + (row + 1) as f32 * ROW;
            let height = LOWEST + f32::from(cell.volume.min(RuscelloCell::VOLUME));
            let rect = Rect::from_x_y_ranges(
                left..=(left + width).min(rows.right()),
                bottom - height..=bottom,
            );
            let stands = match sample {
                Some(sample) if sample.broken.is_none() && sample.data.frames() > 0 => {
                    Stands::Ready
                }
                Some(sample) if sample.broken.is_none() => Stands::Loading,
                _ => Stands::Missing,
            };
            let name = match (stands, sample) {
                (Stands::Loading, _) => strings.get(keys::SAMPLE_LOADING),
                (_, Some(sample)) => sample.name.clone(),
                (_, None) => strings.get(keys::SAMPLE_GONE),
            };
            let transpose = (cell.transpose != 0).then(|| match cell.transpose {
                up if up > 0 => format!("+{up}"),
                down => format!("−{}", down.unsigned_abs()),
            });
            drawn.push(Drawn {
                step,
                row,
                rect,
                name,
                transpose,
                stands,
            });
        }
    }
    drawn
}

/// The grid over `uid`'s current pattern: a press selects the cell under it, the last drawn
/// there, and its right edge drags the length, its top edge the volume, its body carries it to
/// a move or with Mod a copy; Delete and the right click's menu act on the selected cell; files,
/// browser entries and Memoria's steps dropped become cells from the step and row under the
/// pointer down. Each change is one undo step. The sample whose properties the menu asks for.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    grid: &mut SampleGrid,
    drops: &mut Drops,
    model: &mut Model,
    uid: NodeId,
) -> Option<u32> {
    let mut shown = grid.editing.begin(model, uid)?;
    let Pattern::Ruscello(pattern) = &mut shown.pattern else {
        return None;
    };
    let (rect, response) = ui.allocate_exact_size(size(), Sense::click_and_drag());
    let label = strings.get(keys::RUSCELLO_CELLS);
    response.widget_info(|| WidgetInfo::labeled(Role::Grid, true, &label));
    let rows = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height() - PLAYING));
    let song = model.song();
    let (samples, tempo) = (&song.samples, song.transport.timeline.tempo);
    let hit = cells(rows, pattern, samples, tempo, strings);
    let (pressed, down, dragging, command, escape, delete, pointer) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.primary_pressed() || pointer.secondary_pressed(),
            pointer.primary_down(),
            pointer.is_decidedly_dragging(),
            input.modifiers.command,
            input.key_pressed(Key::Escape),
            input.key_pressed(Key::Delete),
            pointer.latest_pos(),
        )
    });
    let mut key = None;
    if let (true, true, Some(pos)) = (
        pressed,
        response.is_pointer_button_down_on(),
        response.interact_pointer_pos(),
    ) {
        response.request_focus();
        let cell = hit.iter().rev().find(|cell| cell.rect.contains(pos));
        grid.selected = cell.map(|cell| (cell.step, cell.row));
        if let (Some(cell), true) = (cell, down) {
            grid.editing.gesture = Some(press(pattern, cell, pos));
        }
    }
    if let (Some(gesture), true, Some(pos)) = (&mut grid.editing.gesture, dragging, pointer) {
        drag(gesture, pattern, rows, pos);
    }
    if (escape) && (matches!(grid.editing.gesture, Some(Gesture::CellMove { .. }))) {
        grid.editing.gesture = None;
    }
    if let (false, Some(gesture)) = (down, grid.editing.gesture) {
        grid.editing.gesture = None;
        key = release(gesture, pattern, command, &mut grid.selected);
    }
    let selected =
        (grid.selected).and_then(|(step, row)| Some((step, row, pattern.cell(step, row)?)));
    let mut asked = None;
    if let Some((step, row, cell)) = selected {
        let mut natural = false;
        let mut remove = (delete) && (response.has_focus());
        response.context_menu(|ui| {
            if ui.button(strings.get(keys::RUSCELLO_PROPERTIES)).clicked() {
                asked = Some(cell.sample);
            }
            natural = ui
                .button(strings.get(keys::RUSCELLO_NATURAL_LENGTH))
                .clicked();
            remove |= ui.button(strings.get(keys::RUSCELLO_REMOVE)).clicked();
        });
        if (natural) && (cell.length != 0) {
            pattern.set_cell(step, row, Some(RuscelloCell { length: 0, ..cell }));
            key = Some(undo::CELL_LENGTH);
        }
        if remove {
            pattern.set_cell(step, row, None);
            grid.selected = None;
            key = Some(undo::REMOVE_CELL);
        }
    }
    if ui.is_rect_visible(rect) {
        let drawn = cells(rows, pattern, samples, tempo, strings);
        let ghost = match grid.editing.gesture {
            Some(Gesture::CellMove {
                at, to: Some(to), ..
            }) => (drawn.iter().find(|cell| (cell.step, cell.row) == at)).map(|cell| {
                let by = vec2(
                    (to.0 as f32 - at.0 as f32) * STEP,
                    (to.1 as f32 - at.1 as f32) * ROW,
                );
                cell.rect.translate(by).intersect(rows)
            }),
            _ => None,
        };
        draw(ui, rows, &drawn, grid.selected, ghost, shown.step);
    }
    let name = StepName {
        // Only a frame with a key changes the pattern; a held gesture's frames name nothing.
        key: key.unwrap_or(undo::MOVE_CELL),
        pattern: None,
        count: None,
        line: None,
        chord: None,
    };
    let index = shown.index;
    grid.editing.end_step(model, uid, shown, name);
    take_drop(ui, rows, drops, model, uid, index);
    asked
}

/// Files, a browser entry or Memoria's steps dropped on `rows`: new cells in `uid`'s pattern
/// `index` from the step and row under the pointer down, the files once they are read.
fn take_drop(ui: &Ui, rows: Rect, drops: &mut Drops, model: &mut Model, uid: NodeId, index: u8) {
    let place = |pos: Pos2| {
        let step = ((pos.x - rows.left()) / STEP) as usize;
        let row = ((pos.y - rows.top()) / ROW) as usize;
        (step.min(RUSCELLO_STEPS - 1), row.min(RUSCELLO_ROWS - 1))
    };
    if let Some((files, pos, true)) = drops::dragged_files(ui, rows) {
        let (step, row) = place(pos);
        let pattern = index;
        drops.drop(uid, Place::Cells { pattern, step, row }, files);
    }
    let (released, pointer) =
        ui.input(|input| (input.pointer.any_released(), input.pointer.latest_pos()));
    if let (true, Some(pos)) = (released, pointer.filter(|&pos| rows.contains(pos)))
        && let Some(steps) = DragAndDrop::take_payload::<StepsDrag>(ui.ctx())
        && let StepsDrag(from, range) = (*steps).clone()
        && let Some(id) = model.steps_sample(from, range)
    {
        let (step, row) = place(pos);
        model.add_cells(uid, index, step, row, &[id]);
    }
}

/// A press at `pos` on `cell`: within `EDGE` of its right edge its length, of its top edge its
/// volume, else the cell carried.
fn press(pattern: &RuscelloPattern, cell: &Drawn, pos: Pos2) -> Gesture {
    let at = (cell.step, cell.row);
    let pressed = pattern.cell(cell.step, cell.row);
    if pos.x >= cell.rect.right() - EDGE {
        let length = pressed.map_or(0, |cell| cell.length);
        Gesture::CellLength {
            at,
            from: (length, pos.x),
        }
    } else if pos.y <= cell.rect.top() + EDGE {
        let volume = pressed.map_or(0, |cell| cell.volume);
        Gesture::CellVolume {
            at,
            from: (volume, pos.y),
        }
    } else {
        Gesture::CellMove {
            at,
            grab: pos.x - cell.rect.left(),
            to: None,
        }
    }
}

/// The gesture with the pointer at `pos`: the length to the step boundary nearest it, 1 to the
/// grid's end; the volume a step a point, 4 to 15; each the press's while the pointer is as
/// near the press; the place a carried cell would drop on, none outside the rows.
fn drag(gesture: &mut Gesture, pattern: &mut RuscelloPattern, rows: Rect, pos: Pos2) {
    let step_at = |x: f32| ((x - rows.left()) / STEP).round();
    let mut edit = |(step, row): (usize, usize), change: &dyn Fn(&mut RuscelloCell)| {
        if let Some(mut cell) = pattern.cell(step, row) {
            change(&mut cell);
            pattern.set_cell(step, row, Some(cell));
        }
    };
    match gesture {
        Gesture::CellLength {
            at,
            from: (length, x),
        } => {
            let longest = (RUSCELLO_STEPS - at.0) as f32;
            let (step, pressed) = (step_at(pos.x), step_at(*x));
            let length = if (step as i32) == (pressed as i32) {
                *length
            } else {
                (step - at.0 as f32).clamp(1.0, longest) as u8
            };
            edit(*at, &|cell| cell.length = length);
        }
        Gesture::CellVolume {
            at,
            from: (volume, y),
        } => {
            let moved = (*y - pos.y).round() as i32;
            let volume = if moved == 0 {
                *volume
            } else {
                (i32::from(*volume) + moved).clamp(QUIETEST, i32::from(RuscelloCell::VOLUME)) as u8
            };
            edit(*at, &|cell| cell.volume = volume);
        }
        Gesture::CellMove { grab, to, .. } => {
            *to = rows.contains(pos).then(|| {
                let step = step_at(pos.x - *grab).clamp(0.0, (RUSCELLO_STEPS - 1) as f32);
                let row = ((pos.y - rows.top()) / ROW) as usize;
                (step as usize, row.min(RUSCELLO_ROWS - 1))
            });
        }
        _ => {}
    }
}

/// The gesture's release: a carried cell moved, or with `copy` copied, to its place, there
/// cut at the grid's end and selected; the undo step's key, none where nothing changes.
fn release(
    gesture: Gesture,
    pattern: &mut RuscelloPattern,
    copy: bool,
    selected: &mut Option<(usize, usize)>,
) -> Option<&'static str> {
    match gesture {
        Gesture::CellLength { .. } => Some(undo::CELL_LENGTH),
        Gesture::CellVolume { .. } => Some(undo::CELL_VOLUME),
        Gesture::CellMove {
            at, to: Some(to), ..
        } if (to != at) => {
            let mut cell = pattern.cell(at.0, at.1)?;
            cell.length = cell.length.min((RUSCELLO_STEPS - to.0) as u8);
            if !copy {
                pattern.set_cell(at.0, at.1, None);
            }
            pattern.set_cell(to.0, to.1, Some(cell));
            *selected = Some(to);
            Some(if copy {
                undo::COPY_CELL
            } else {
                undo::MOVE_CELL
            })
        }
        _ => None,
    }
}

fn draw(
    ui: &Ui,
    rows: Rect,
    drawn: &[Drawn],
    selected: Option<(usize, usize)>,
    ghost: Option<Rect>,
    playing: Option<u16>,
) {
    let painter = ui.painter();
    let visuals = ui.visuals();
    painter.rect_filled(rows, 0.0, visuals.extreme_bg_color);
    for step in (0..=RUSCELLO_STEPS).step_by(4) {
        let colour = if step % 16 == 0 {
            visuals.widgets.noninteractive.fg_stroke.color
        } else {
            visuals.widgets.noninteractive.bg_stroke.color
        };
        let x = rows.left() + step as f32 * STEP;
        painter.vline(x, rows.y_range(), Stroke::new(1.0, colour));
    }
    let ink = visuals.text_color();
    let error = palette(ui).error;
    let font = FontId::proportional(10.0);
    for cell in drawn {
        let colour = if cell.stands == Stands::Missing {
            error
        } else {
            ink
        };
        painter.rect(
            cell.rect,
            1.0,
            visuals.widgets.inactive.bg_fill,
            Stroke::new(1.0, colour),
            StrokeKind::Inside,
        );
        let inside = painter.with_clip_rect(cell.rect.shrink(1.0));
        let at = pos2(cell.rect.left() + 2.0, cell.rect.bottom() - 1.0);
        inside.text(at, Align2::LEFT_BOTTOM, &cell.name, font.clone(), colour);
        if let Some(transpose) = &cell.transpose {
            let at = cell.rect.right_top() + vec2(-2.0, 1.0);
            inside.text(at, Align2::RIGHT_TOP, transpose, font.clone(), colour);
        }
    }
    let outlined = (drawn.iter()).find(|cell| Some((cell.step, cell.row)) == selected);
    if let Some(cell) = outlined {
        let stroke = Stroke::new(2.0, palette(ui).selection);
        painter.rect_stroke(cell.rect, 1.0, stroke, StrokeKind::Outside);
    }
    if let Some(ghost) = ghost {
        let stroke = Stroke::new(1.0, palette(ui).accent);
        painter.rect_stroke(ghost, 1.0, stroke, StrokeKind::Inside);
    }
    if let Some(step) = playing {
        let x = rows.left() + f32::from(step) * STEP;
        let bar = Rect::from_min_size(pos2(x, rows.bottom()), vec2(STEP, PLAYING));
        painter.rect_filled(bar, 0.0, palette(ui).accent);
    }
}
