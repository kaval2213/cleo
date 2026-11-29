//! A level meter: a bar a channel from the range's bottom to the peak, coloured by the
//! palette's three meter ranges.

use super::Axis;
use crate::theme::{self, Palette};
use egui::{Color32, Rect, Response, Sense, Ui, vec2};
use std::ops::RangeInclusive;

/// dBFS, unless the indicator has a range of its own.
pub const METER_RANGE: RangeInclusive<f32> = -60.0..=6.0;
/// Where the low range ends and the high range starts, dBFS.
const HIGH: f32 = -18.0;
const BAR: f32 = 6.0;
const GAP: f32 = 2.0;

/// `peaks` linear, a channel each, as the caller read them this frame.
pub fn meter(
    ui: &mut Ui,
    peaks: &[f32],
    range: RangeInclusive<f32>,
    axis: Axis,
    length: f32,
) -> Response {
    let across = peaks.len() as f32 * (BAR + GAP) - GAP;
    let size = match axis {
        Axis::Vertical => vec2(across, length),
        Axis::Horizontal => vec2(length, across),
    };
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let palette = theme::palette(ui);
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    for (channel, &peak) in peaks.iter().enumerate() {
        let offset = channel as f32 * (BAR + GAP);
        for (from, to, colour) in spans(palette, &range, 20.0 * peak.log10()) {
            let bar = match axis {
                Axis::Vertical => Rect::from_x_y_ranges(
                    rect.left() + offset..=rect.left() + offset + BAR,
                    rect.bottom() - to * length..=rect.bottom() - from * length,
                ),
                Axis::Horizontal => Rect::from_x_y_ranges(
                    rect.left() + from * length..=rect.left() + to * length,
                    rect.top() + offset..=rect.top() + offset + BAR,
                ),
            };
            painter.rect_filled(bar, 0.0, colour);
        }
    }
    response
}

/// The bar's parts up to `db`, from and to as shares of `range`, each in its range's colour.
fn spans(palette: &Palette, range: &RangeInclusive<f32>, db: f32) -> Vec<(f32, f32, Color32)> {
    let (bottom, top) = (*range.start(), *range.end());
    let share = |db: f32| ((db - bottom) / (top - bottom)).clamp(0.0, 1.0);
    let level = share(db);
    [
        (f32::NEG_INFINITY, HIGH, palette.meter_low),
        (HIGH, 0.0, palette.meter_high),
        (0.0, f32::INFINITY, palette.meter_over),
    ]
    .into_iter()
    .map(|(from, to, colour)| (share(from), share(to).min(level), colour))
    .filter(|(from, to, _)| to > from)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::LIGHT;

    #[test]
    fn meter_colours_follow_the_three_ranges() {
        let share = |db: f32| (db + 60.0) / 66.0;
        let low = (0.0, share(-18.0), LIGHT.meter_low);
        assert!(
            spans(&LIGHT, &METER_RANGE, f32::NEG_INFINITY).is_empty(),
            "silence"
        );
        assert_eq!(
            spans(&LIGHT, &METER_RANGE, -30.0),
            [(0.0, share(-30.0), LIGHT.meter_low)]
        );
        assert_eq!(
            spans(&LIGHT, &METER_RANGE, -6.0),
            [low, (share(-18.0), share(-6.0), LIGHT.meter_high)]
        );
        assert_eq!(
            spans(&LIGHT, &METER_RANGE, 20.0),
            [
                low,
                (share(-18.0), share(0.0), LIGHT.meter_high),
                (share(0.0), 1.0, LIGHT.meter_over),
            ],
            "clipped at the top",
        );
        let distortion = -30.0..=6.0;
        assert_eq!(
            spans(&LIGHT, &distortion, -24.0)[0].1,
            1.0 / 6.0,
            "its own range"
        );
    }
}
