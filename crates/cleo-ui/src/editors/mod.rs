//! The views that edit time, each one custom widget drawn through the painter, only what is
//! visible.

pub(crate) mod assistant;
pub(crate) mod beatrice;
pub(crate) mod chord_steps;
pub(crate) mod chord_view;
pub(crate) mod drops;
pub(crate) mod drum_grid;
mod gestures;
pub mod note_roll;
pub(crate) mod overviews;
pub(crate) mod piano_roll;
pub(crate) mod sample_grid;
mod scroll_bar;
pub(crate) mod step_roll;
pub(crate) mod take_view;
pub(crate) mod track_view;

use crate::dialogs::note_name;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_model::Track;
use cleo_modules::PatternNotes;
use egui::{Layout, Rangef, Rect, Stroke, Ui, UiBuilder, Vec2};
use std::ops::Range;

/// A drawn item's least width: a narrower one takes its room from the gap after it.
pub(crate) const MIN_WIDTH: f32 = 3.0;
/// The wheel's points a zoom step.
const NOTCH: f32 = 40.0;
/// A row height step's factor.
const ROW_STEP: f32 = 1.25;
/// A drag past an editor's edge scrolls this share of its width a second.
const EDGE_SPEED: f32 = 0.4;

/// Alt+wheel over an editor: the zoom steps it asks, the rest kept for the next frame.
#[derive(Default)]
pub(crate) struct ZoomWheel {
    rest: f32,
}

/// Steps of one axis, positive in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Zoom {
    Time(i32),
    Rows(i32),
}

impl ZoomWheel {
    /// Takes the wheel from the scroll while Alt is held over `rect`; Shift zooms the rows.
    pub(crate) fn take(&mut self, ui: &Ui, rect: Rect) -> Option<Zoom> {
        let hovered = ui.rect_contains_pointer(rect);
        let taken = ui.input_mut(|input| {
            ((hovered) && (input.modifiers.alt)).then(|| {
                let delta = input.smooth_scroll_delta;
                input.smooth_scroll_delta = Vec2::ZERO;
                (delta.x + delta.y, input.modifiers.shift)
            })
        });
        let Some((delta, rows)) = taken else {
            self.rest = 0.0;
            return None;
        };
        self.rest += delta;
        let steps = (self.rest / NOTCH).trunc();
        self.rest -= steps * NOTCH;
        match (steps as i32, rows) {
            (0, _) => None,
            (steps, true) => Some(Zoom::Rows(steps)),
            (steps, false) => Some(Zoom::Time(steps)),
        }
    }
}

/// The play position's line across an editor's ruler and its lanes.
pub(crate) fn draw_cursor(ui: &Ui, across: Rect, at: f32) {
    if across.x_range().contains(at) {
        let stroke = Stroke::new(1.0, palette(ui).accent);
        ui.painter().vline(at, across.y_range(), stroke);
    }
}

/// A row height `steps` × or ÷ 1.25 on, each step rounded to a point and clamped.
pub(crate) fn row_height(height: f32, steps: i32, range: (f32, f32)) -> f32 {
    let factor = if steps > 0 { ROW_STEP } else { 1.0 / ROW_STEP };
    (0..steps.unsigned_abs()).fold(height, |height, _| {
        (height * factor).round().clamp(range.0, range.1)
    })
}

/// The content offset that keeps the content under `anchor` (from the view's start) there
/// when the content's scale goes from `old` to `new`.
pub(crate) fn zoomed_offset(offset: f32, anchor: f32, old: f32, new: f32) -> f32 {
    ((offset + anchor) * new / old - anchor).max(0.0)
}

/// The zoom buttons right to left: the rows' out and in, the time's out and in; also their
/// left edge.
pub(crate) fn zoom_buttons(ui: &mut Ui, strings: &Strings, rect: Rect) -> (Option<Zoom>, f32) {
    let mut zoom = None;
    let left = ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(egui::Align::Center)),
        |ui| {
            for (text, key, asked) in [
                ("−", keys::ROWS_OUT, Zoom::Rows(-1)),
                ("+", keys::ROWS_IN, Zoom::Rows(1)),
                ("−", keys::TIME_OUT, Zoom::Time(-1)),
                ("+", keys::TIME_IN, Zoom::Time(1)),
            ] {
                if ui
                    .small_button(text)
                    .on_hover_text(strings.get(key))
                    .clicked()
                {
                    zoom = Some(asked);
                }
            }
            ui.min_rect().left()
        },
    );
    (zoom, left.inner)
}

/// A drag's pointer past the view's left or right edge scrolls it by `EDGE_SPEED` of its
/// width a second: the points since the last frame past it, whose time `since` keeps.
pub(crate) fn edge_scroll(
    since: &mut Option<f64>,
    pointer: Option<f32>,
    view: Rangef,
    now: f64,
) -> f32 {
    let side = match pointer {
        Some(x) if x < view.min => -1.0,
        Some(x) if x > view.max => 1.0,
        _ => {
            *since = None;
            return 0.0;
        }
    };
    let elapsed = since.replace(now).map_or(0.0, |then| now - then);
    side * EDGE_SPEED * view.span() * elapsed as f32
}

/// The shown pattern's step at a song position: the pattern playing the position's bar at
/// that bar's sixteenth, `None` while another one plays there.
// shortcut: the step comes from the score, not the module: a pattern running in its own time,
// or the one the engine goes on playing in a bar no score entry precedes, needs
// `IndicatorDesc`'s playing step, its module's stage.
pub(crate) fn playing_step(track: &Track, index: u8, position: f64) -> Option<i64> {
    let (playing, pattern_bar) = track.pattern_at(position as usize)?;
    let sixteenth = (position.fract() * 16.0) as i64;
    (playing == index).then_some(i64::from(pattern_bar) * 16 + sixteenth)
}

pub(crate) fn black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

/// The items of `size` each that a range of points shows, of `count`.
pub(crate) fn visible(range: egui::Rangef, size: f32, count: usize) -> Range<usize> {
    let first = (range.min / size).floor().max(0.0) as usize;
    let end = (range.max / size).ceil().max(0.0) as usize;
    first.min(count)..end.min(count)
}

/// A lane's name in the key column beside it.
pub(crate) fn draw_lane_name(ui: &Ui, rect: Rect, name: &str) {
    let painter = ui.painter().with_clip_rect(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, 0.0, visuals.faint_bg_color);
    let at = egui::pos2(rect.left() + 2.0, rect.top() + 2.0);
    let font = egui::FontId::proportional(11.0);
    painter.text(at, egui::Align2::LEFT_TOP, name, font, visuals.text_color());
}

/// "3 notes, C3 to G3, bar 1": the notes starting in `steps`, the bar the first step's.
pub(crate) fn notes_text(
    notes: &dyn PatternNotes,
    strings: &Strings,
    steps: Range<u16>,
) -> Option<String> {
    let shown: Vec<_> = (notes.notes().into_iter())
        .filter(|note| steps.contains(&note.step))
        .collect();
    let low = shown.iter().map(|note| note.key).min()?;
    let high = shown.iter().map(|note| note.key).max()?;
    Some(strings.format(
        keys::PIANO_SELECTION,
        &[
            ("count", shown.len().into()),
            ("low", note_name(low).into()),
            ("high", note_name(high).into()),
            ("bar", (steps.start / 16 + 1).into()),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_height_steps_round_and_clamp() {
        let range = (15.0, 150.0);
        assert_eq!(row_height(15.0, 1, range), 19.0);
        assert_eq!(row_height(19.0, -1, range), 15.0);
        assert_eq!(row_height(15.0, -3, range), 15.0);
        assert_eq!(row_height(140.0, 1, range), 150.0);
        assert_eq!(row_height(150.0, -1, range), 120.0);
    }

    #[test]
    fn zoom_keeps_the_anchor_in_place() {
        // A cell of 20 points at 100 content points under the pointer 40 points in.
        let offset = zoomed_offset(60.0, 40.0, 20.0, 30.0);
        assert_eq!(offset, 110.0);
        assert_eq!(zoomed_offset(0.0, 40.0, 30.0, 20.0), 0.0);
    }
}
