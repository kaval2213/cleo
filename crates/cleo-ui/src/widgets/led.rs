//! An LED: a filled circle in the palette's LED colours, on, off or blinking.

use crate::theme;
use egui::{Response, Sense, Ui, Vec2};

/// A blink's half period, in seconds.
const BLINK: f64 = 0.2;
const DIAMETER: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lit {
    Off,
    On,
    Blinking,
}

pub fn led(ui: &mut Ui, lit: Lit) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(DIAMETER), Sense::hover());
    let on = match lit {
        Lit::Off => false,
        Lit::On => true,
        Lit::Blinking => blink(ui),
    };
    let palette = theme::palette(ui);
    let colour = if on { palette.led_on } else { palette.led_off };
    (ui.painter()).circle_filled(rect.center(), DIAMETER / 2.0, colour);
    response
}

/// Whether a blinking mark is on now; repaints when it turns.
pub(super) fn blink(ui: &Ui) -> bool {
    let time = ui.input(|input| input.time);
    (ui.ctx()).request_repaint_after_secs((BLINK - time % BLINK) as f32);
    blink_on(time)
}

/// On for the first half period, off for the next.
fn blink_on(time: f64) -> bool {
    (time / BLINK).floor() as i64 % 2 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blink_is_on_then_off_200_ms_each() {
        for (time, on) in [
            (0.0, true),
            (0.19, true),
            (0.21, false),
            (0.39, false),
            (0.41, true),
        ] {
            assert_eq!(blink_on(time), on, "{time}");
        }
    }
}
