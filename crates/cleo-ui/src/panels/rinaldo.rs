//! Rinaldo's panel: Pattern, Notes, then the machine's sections left to right after the
//! Controller group of its performance controls.

use super::circuit::{Kind, controls};
use super::{Panels, ROLL_HEIGHT, group, pattern_group};
use crate::editors::note_roll;
use crate::keys;
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::{Ui, vec2};

const ROLL_WIDTH: f32 = 600.0;

const SECTIONS: &[(&str, &[(&str, Kind)])] = &[
    (
        keys::GROUP_CONTROLLER,
        &[
            ("bender", Kind::Bend),
            ("bender-vco", Kind::Slider),
            ("bender-vco-1", Kind::Switch),
            ("bender-vco-2", Kind::Switch),
            ("bender-vcf", Kind::Slider),
            ("bender-vcf-on", Kind::Switch),
            ("rise-time", Kind::Knob),
            ("lfo-mod-vco", Kind::Slider),
            ("lfo-mod-vco-on", Kind::Switch),
            ("lfo-mod-vcf", Kind::Slider),
            ("lfo-mod-vcf-on", Kind::Switch),
            ("touch-pad", Kind::Momentary),
            ("portamento", Kind::Slider),
            ("portamento-on", Kind::Switch),
            ("assign-mode", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_LFO,
        &[
            ("lfo-rate", Kind::Slider),
            ("lfo-delay", Kind::Slider),
            ("lfo-wave", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCO_MODULATOR,
        &[
            ("vco-lfo-mod", Kind::Slider),
            ("vco-mod-env", Kind::Slider),
            ("vco-mod", Kind::Switch),
            ("pwm", Kind::Slider),
            ("pwm-mode", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCO_1,
        &[
            ("cross-mod", Kind::Slider),
            ("vco-1-range", Kind::Switch),
            ("vco-1-wave", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCO_2,
        &[
            ("sync", Kind::Switch),
            ("vco-2-range", Kind::Knob),
            ("vco-2-fine", Kind::Knob),
            ("vco-2-low-freq", Kind::Switch),
            ("vco-2-wave", Kind::Switch),
        ],
    ),
    (keys::GROUP_SOURCE_MIXER, &[("source-mix", Kind::Knob)]),
    (keys::GROUP_HPF, &[("hpf-cutoff", Kind::Slider)]),
    (
        keys::GROUP_VCF,
        &[
            ("vcf-cutoff", Kind::Slider),
            ("vcf-res", Kind::Slider),
            ("vcf-slope", Kind::Switch),
            ("vcf-env-mod", Kind::Slider),
            ("vcf-env", Kind::Switch),
            ("vcf-lfo-mod", Kind::Slider),
            ("vcf-key-follow", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_VCA,
        &[("vca-lfo-mod", Kind::Switch), ("vca-level", Kind::Slider)],
    ),
    (
        keys::GROUP_ENV_1,
        &[
            ("env-1-attack", Kind::Slider),
            ("env-1-decay", Kind::Slider),
            ("env-1-sustain", Kind::Slider),
            ("env-1-release", Kind::Slider),
            ("env-1-key-follow", Kind::Switch),
            ("env-1-polarity", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_ENV_2,
        &[
            ("env-2-attack", Kind::Slider),
            ("env-2-decay", Kind::Slider),
            ("env-2-sustain", Kind::Slider),
            ("env-2-release", Kind::Slider),
            ("env-2-key-follow", Kind::Switch),
        ],
    ),
];

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    pattern_group(ui, model, strings, uid);
    let roll = panels.note_rolls.entry(uid).or_default();
    let piano_roll = group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
        let size = vec2(ROLL_WIDTH, ROLL_HEIGHT);
        note_roll::show(ui, strings, roll, model, uid, size)
    });
    for &(key, ids) in SECTIONS {
        controls(ui, model, strings, uid, &strings.get(key), ids);
    }
    piano_roll
}

#[cfg(test)]
mod tests {
    use super::super::circuit::tests::{index, momentary_is_on_and_recorded_only_while_pressed};
    use crate::widgets::value_text;
    use crate::{Strings, keys};
    use cleo_modules::MODULE_TYPES;

    #[test]
    fn value_texts_give_a_unit_or_the_panel_s_scale() {
        let strings = Strings::english();
        let rinaldo = MODULE_TYPES.iter().find(|t| t.id == "rinaldo").unwrap();
        let text = |id: &str, value: f32| {
            value_text(&strings, &rinaldo.params[index("rinaldo", id)], value)
        };
        assert_eq!(text("master-tune", 0.0), "−50.0 ct");
        assert_eq!(text("master-tune", 1.0), "+50.0 ct");
        assert_eq!(text("vco-2-range", 7.0), "+7 st");
        assert_eq!(text("vco-2-fine", 1.0), "+50.0 ct");
        assert_eq!(text("vcf-cutoff", 0.5), "5.0");
        assert_eq!(text("assign-mode", 3.0), "POLY 2");
        assert_eq!(text("sync", 1.0), strings.get(keys::SWITCH_ON));
    }

    #[test]
    fn the_touch_pad_is_on_and_recorded_only_while_pressed() {
        momentary_is_on_and_recorded_only_while_pressed("rinaldo", "touch-pad", "TOUCH PAD");
    }
}
