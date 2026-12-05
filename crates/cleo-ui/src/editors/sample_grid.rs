//! Ruscello's grid: the current pattern's 64 steps and four rows of cells, all shown, each cell
//! a block from its step over its length, as high as its volume, its sample's name inside; the
//! playing step a bar under the rows.

use super::gestures::Editing;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::NodeId;
use cleo_model::{Model, Sample};
use cleo_modules::{Pattern, RUSCELLO_ROWS, RUSCELLO_STEPS, RuscelloCell, RuscelloPattern};
use egui::{Align2, FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use std::collections::BTreeMap;

const STEP: f32 = 6.0;
const ROW: f32 = 24.0;
/// The playing-step bar's height.
const PLAYING: f32 = 2.0;
/// The narrowest cell without a length.
const NARROWEST: f32 = 8.0;
/// A cell at volume 0 is this high, one point more a volume step.
const LOWEST: f32 = 8.0;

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

/// The grid over `uid`'s current pattern; a press selects the cell under it, the last drawn
/// there.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    grid: &mut SampleGrid,
    model: &mut Model,
    uid: NodeId,
) {
    let Some(shown) = grid.editing.begin(model, uid) else {
        return;
    };
    let Pattern::Ruscello(pattern) = &shown.pattern else {
        return;
    };
    let (rect, response) = ui.allocate_exact_size(size(), Sense::click_and_drag());
    let label = strings.get(keys::RUSCELLO_CELLS);
    response.widget_info(|| WidgetInfo::labeled(Role::Grid, true, &label));
    let rows = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height() - PLAYING));
    let song = model.song();
    let drawn = cells(
        rows,
        pattern,
        &song.samples,
        song.transport.timeline.tempo,
        strings,
    );
    let pressed = ui.input(|input| input.pointer.primary_pressed());
    if let (true, true, Some(pos)) = (
        pressed,
        response.is_pointer_button_down_on(),
        response.interact_pointer_pos(),
    ) {
        grid.selected = (drawn.iter().rev())
            .find(|cell| cell.rect.contains(pos))
            .map(|cell| (cell.step, cell.row));
    }
    if ui.is_rect_visible(rect) {
        draw(ui, rows, &drawn, grid.selected, shown.step);
    }
    grid.editing.end(model, uid, shown);
}

fn draw(
    ui: &Ui,
    rows: Rect,
    drawn: &[Drawn],
    selected: Option<(usize, usize)>,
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
    if let Some(step) = playing {
        let x = rows.left() + f32::from(step) * STEP;
        let bar = Rect::from_min_size(pos2(x, rows.bottom()), vec2(STEP, PLAYING));
        painter.rect_filled(bar, 0.0, palette(ui).accent);
    }
}
