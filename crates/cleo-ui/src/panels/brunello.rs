//! Brunello's panel: Pattern, Notes, then the machine's sections left to right after the
//! Controller group of its left-hand controls.

use super::circuit::{Kind, controls};
use super::{Panels, ROLL_HEIGHT, group, octave_switch, pattern_group};
use crate::editors::step_roll::{self, ROWS, StepRoll};
use crate::keys;
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::Ui;

const SECTIONS: &[(&str, &[(&str, Kind)])] = &[
    (
        keys::GROUP_CONTROLLER,
        &[
            ("bender", Kind::Bend),
            ("mod-lever", Kind::Momentary),
            ("bend-vco", Kind::Knob),
            ("bend-vcf", Kind::Knob),
            ("lfo-mod", Kind::Knob),
            ("portamento", Kind::Knob),
            ("portamento-mode", Kind::Switch),
            ("transpose", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_MODULATOR,
        &[("lfo-rate", Kind::Slider), ("lfo-waveform", Kind::Switch)],
    ),
    (
        keys::GROUP_VCO,
        &[
            ("vco-mod", Kind::Slider),
            ("range", Kind::Switch),
            ("pulse-width", Kind::Slider),
            ("pwm-mode", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_SOURCE_MIXER,
        &[
            ("pulse", Kind::Slider),
            ("saw", Kind::Slider),
            ("sub", Kind::Slider),
            ("noise", Kind::Slider),
            ("sub-mode", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCF,
        &[
            ("vcf-freq", Kind::Slider),
            ("vcf-res", Kind::Slider),
            ("vcf-env", Kind::Slider),
            ("vcf-mod", Kind::Slider),
            ("vcf-kybd", Kind::Slider),
        ],
    ),
    (keys::GROUP_VCA, &[("vca-mode", Kind::Switch)]),
    (
        keys::GROUP_ENV,
        &[
            ("attack", Kind::Slider),
            ("decay", Kind::Slider),
            ("sustain", Kind::Slider),
            ("release", Kind::Slider),
            ("trigger", Kind::Switch),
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
    let roll = (panels.step_rolls.entry(uid)).or_insert_with(|| StepRoll::new(ROWS..=ROWS));
    let piano_roll = group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
        let asked = step_roll::show(ui, strings, roll, model, uid, ROLL_HEIGHT);
        octave_switch(ui, model, strings, uid);
        asked
    });
    for &(key, ids) in SECTIONS {
        controls(ui, model, strings, uid, &strings.get(key), ids);
    }
    piano_roll
}

#[cfg(test)]
mod tests {
    use super::super::circuit::tests::{index, momentary_is_on_and_recorded_only_while_pressed};
    use crate::Strings;
    use crate::widgets::value_text;
    use cleo_modules::MODULE_TYPES;

    #[test]
    fn the_mod_lever_is_on_and_recorded_only_while_pressed() {
        momentary_is_on_and_recorded_only_while_pressed("brunello", "mod-lever", "MOD");
    }

    #[test]
    fn value_texts_give_a_unit_or_the_panel_s_scale() {
        let strings = Strings::english();
        let brunello = MODULE_TYPES.iter().find(|t| t.id == "brunello").unwrap();
        let text = |id: &str, value: f32| {
            value_text(&strings, &brunello.params[index("brunello", id)], value)
        };
        assert_eq!(text("bend-vco", 1.0), "+1200.0 ct");
        assert_eq!(text("vco-mod", 1.0), "+2000.0 ct");
        assert_eq!(text("lfo-mod", 1.0), "+2890.5 ct");
        assert_eq!(text("vcf-freq", 0.5), "5.0");
        assert_eq!(text("portamento", 1.0), "660 ms");
    }
}
