//! The port's own colours over egui's light and dark visuals.

use egui::Color32;

/// Every colour but `led_off` is a mark: at least 4.5:1 against the theme's backgrounds.
#[derive(Debug)]
pub struct Palette {
    /// A value's arc and fill, the learn outline.
    pub accent: Color32,
    pub led_on: Color32,
    pub led_off: Color32,
    /// A meter below −18 dBFS.
    pub meter_low: Color32,
    /// Up to 0 dBFS.
    pub meter_high: Color32,
    pub meter_over: Color32,
    pub warning: Color32,
    pub error: Color32,
    /// An editor's selected items.
    pub selection: Color32,
    /// A bar's colour, in `Colour`'s order.
    pub bars: [Color32; 5],
}

pub const DARK: Palette = Palette {
    accent: Color32::from_rgb(0x5c, 0xa8, 0xff),
    led_on: Color32::from_rgb(0xff, 0x7a, 0x45),
    led_off: Color32::from_rgb(0x55, 0x2a, 0x1a),
    meter_low: Color32::from_rgb(0x4c, 0xc2, 0x5c),
    meter_high: Color32::from_rgb(0xe6, 0xc2, 0x29),
    meter_over: Color32::from_rgb(0xff, 0x5a, 0x4f),
    warning: Color32::from_rgb(0xe6, 0xa8, 0x17),
    error: Color32::from_rgb(0xff, 0x5a, 0x4f),
    selection: Color32::from_rgb(0x7a, 0xb8, 0xff),
    bars: [
        Color32::from_rgb(0x5c, 0x9c, 0xff),
        Color32::from_rgb(0xff, 0x6b, 0x6b),
        Color32::from_rgb(0x4c, 0xc2, 0x5c),
        Color32::from_rgb(0xe6, 0xc2, 0x29),
        Color32::from_rgb(0xc5, 0x8c, 0xff),
    ],
};

pub const LIGHT: Palette = Palette {
    accent: Color32::from_rgb(0x00, 0x5f, 0xc4),
    led_on: Color32::from_rgb(0xc4, 0x3c, 0x00),
    led_off: Color32::from_rgb(0xe8, 0xc8, 0xbc),
    meter_low: Color32::from_rgb(0x1b, 0x7a, 0x2a),
    meter_high: Color32::from_rgb(0x8a, 0x6a, 0x00),
    meter_over: Color32::from_rgb(0xc6, 0x28, 0x28),
    warning: Color32::from_rgb(0x9a, 0x5b, 0x00),
    error: Color32::from_rgb(0xc6, 0x28, 0x28),
    selection: Color32::from_rgb(0x00, 0x4f, 0xa8),
    bars: [
        Color32::from_rgb(0x1a, 0x5f, 0xd0),
        Color32::from_rgb(0xc6, 0x28, 0x28),
        Color32::from_rgb(0x1b, 0x7a, 0x2a),
        Color32::from_rgb(0x8a, 0x6a, 0x00),
        Color32::from_rgb(0x7b, 0x3f, 0xc4),
    ],
};

/// The palette of the theme `ui` is drawn in.
pub fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Visuals;

    /// WCAG 2.1's contrast ratio of two opaque colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        fn luminance(colour: Color32) -> f32 {
            let linear = |c: u8| {
                let c = f32::from(c) / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(colour.r()) + 0.7152 * linear(colour.g()) + 0.0722 * linear(colour.b())
        }
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn palette_contrast_is_aa_in_both_themes() {
        for (palette, visuals) in [(&DARK, Visuals::dark()), (&LIGHT, Visuals::light())] {
            let marks = [
                ("text", visuals.text_color()),
                ("accent", palette.accent),
                ("LED on", palette.led_on),
                ("meter low", palette.meter_low),
                ("meter high", palette.meter_high),
                ("meter over", palette.meter_over),
                ("warning", palette.warning),
                ("error", palette.error),
                ("selection", palette.selection),
                ("blue", palette.bars[0]),
                ("red", palette.bars[1]),
                ("green", palette.bars[2]),
                ("yellow", palette.bars[3]),
                ("purple", palette.bars[4]),
            ];
            let backgrounds = [
                visuals.panel_fill,
                visuals.window_fill,
                visuals.extreme_bg_color,
            ];
            for (name, mark) in marks {
                for background in backgrounds {
                    let ratio = contrast(mark, background);
                    assert!(
                        ratio >= 4.5,
                        "{name} on {background:?} (dark {}): {ratio:.2}",
                        visuals.dark_mode,
                    );
                }
            }
        }
    }
}
