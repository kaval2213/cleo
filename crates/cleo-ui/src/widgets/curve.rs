//! A response curve over log frequency and dB, one point a pixel column; the scope's spectrum
//! shares its axes.

use crate::theme;
use egui::{Pos2, Response, Sense, Shape, Stroke, Ui, Vec2};
use std::ops::RangeInclusive;

/// `level(hz)` in dB drawn over `hz` on a log axis and `db`, clipped to them.
pub fn curve(
    ui: &mut Ui,
    size: Vec2,
    hz: RangeInclusive<f32>,
    db: RangeInclusive<f32>,
    level: impl Fn(f32) -> f32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    let columns = rect.width().round().max(1.0) as usize;
    let points: Vec<Pos2> = (0..columns)
        .map(|column| {
            let share = (column as f32 + 0.5) / columns as f32;
            let y = level_share(&db, level(frequency_at(&hz, share)));
            Pos2::new(
                rect.left() + share * rect.width(),
                rect.bottom() - y * rect.height(),
            )
        })
        .collect();
    let stroke = Stroke::new(1.5, theme::palette(ui).accent);
    painter.add(Shape::line(points, stroke));
    response
}

/// The frequency at `share` of a log axis over `hz`.
pub(super) fn frequency_at(hz: &RangeInclusive<f32>, share: f32) -> f32 {
    hz.start() * (hz.end() / hz.start()).powf(share)
}

/// Where `level` falls on `db`, 0 the bottom and 1 the top, clamped.
pub(super) fn level_share(db: &RangeInclusive<f32>, level: f32) -> f32 {
    ((level - db.start()) / (db.end() - db.start())).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_are_log_frequency_and_linear_db() {
        let hz = 20.0..=20000.0;
        assert!((frequency_at(&hz, 0.0) - 20.0).abs() < 1e-3);
        assert!(
            (frequency_at(&hz, 1.0 / 3.0) - 200.0).abs() < 1e-2,
            "a decade a third"
        );
        assert!((frequency_at(&hz, 1.0) - 20000.0).abs() < 1.0);
        let db = -90.0..=0.0;
        assert_eq!(level_share(&db, -45.0), 0.5);
        assert_eq!(level_share(&db, 6.0), 1.0, "clipped");
        assert_eq!(
            level_share(&db, f32::NEG_INFINITY),
            0.0,
            "silence at the bottom"
        );
    }
}
