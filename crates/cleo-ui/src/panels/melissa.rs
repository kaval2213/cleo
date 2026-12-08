//! Melissa's panel: Pattern, Notes, then the machine's sections left to right after the
//! Controller group of its left-hand controls.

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
            ("pitch-wheel", Kind::Bend),
            ("mod-wheel", Kind::Slider),
            ("glide", Kind::Knob),
            ("unison", Kind::Switch),
            ("release", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_POLY_MOD,
        &[
            ("pmod-filter-env", Kind::Knob),
            ("pmod-osc-b", Kind::Knob),
            ("pmod-freq-a", Kind::Switch),
            ("pmod-pw-a", Kind::Switch),
            ("pmod-filter", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_LFO,
        &[
            ("lfo-frequency", Kind::Knob),
            ("lfo-saw", Kind::Switch),
            ("lfo-triangle", Kind::Switch),
            ("lfo-square", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_WHEEL_MOD,
        &[
            ("wmod-source-mix", Kind::Knob),
            ("wmod-freq-a", Kind::Switch),
            ("wmod-freq-b", Kind::Switch),
            ("wmod-pw-a", Kind::Switch),
            ("wmod-pw-b", Kind::Switch),
            ("wmod-filter", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_OSCILLATOR_A,
        &[
            ("osc-a-frequency", Kind::Knob),
            ("osc-a-saw", Kind::Switch),
            ("osc-a-pulse", Kind::Switch),
            ("osc-a-sync", Kind::Switch),
            ("osc-a-pulse-width", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_OSCILLATOR_B,
        &[
            ("osc-b-frequency", Kind::Knob),
            ("osc-b-fine", Kind::Knob),
            ("osc-b-saw", Kind::Switch),
            ("osc-b-tri", Kind::Switch),
            ("osc-b-pulse", Kind::Switch),
            ("osc-b-pulse-width", Kind::Knob),
            ("osc-b-lo-freq", Kind::Switch),
            ("osc-b-keyboard", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_MIXER,
        &[
            ("mix-osc-a", Kind::Knob),
            ("mix-osc-b", Kind::Knob),
            ("mix-noise", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_FILTER,
        &[
            ("filter-cutoff", Kind::Knob),
            ("filter-resonance", Kind::Knob),
            ("filter-env-amount", Kind::Knob),
            ("filter-keyboard", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_FILTER_ENVELOPE,
        &[
            ("filter-attack", Kind::Knob),
            ("filter-decay", Kind::Knob),
            ("filter-sustain", Kind::Knob),
            ("filter-release", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_AMPLIFIER,
        &[
            ("amp-attack", Kind::Knob),
            ("amp-decay", Kind::Knob),
            ("amp-sustain", Kind::Knob),
            ("amp-release", Kind::Knob),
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
    use super::super::circuit::tests::index;
    use crate::widgets::value_text;
    use crate::{Strings, keys};
    use cleo_modules::MODULE_TYPES;

    #[test]
    fn value_texts_give_a_unit_or_the_panel_s_scale() {
        let strings = Strings::english();
        let melissa = MODULE_TYPES.iter().find(|t| t.id == "melissa").unwrap();
        let text = |id: &str, value: f32| {
            value_text(&strings, &melissa.params[index("melissa", id)], value)
        };
        assert_eq!(text("osc-a-frequency", -24.0), "−24 st");
        assert_eq!(text("osc-a-frequency", 7.0), "+7 st");
        assert_eq!(text("osc-b-frequency", 0.5), "5.0");
        assert_eq!(text("osc-b-fine", 1.0), "+100.0 ct");
        assert_eq!(text("lfo-frequency", 0.5), "1.27 Hz");
        assert_eq!(text("master-tune", 0.0), "−271.5 ct");
        assert_eq!(text("amp-attack", 0.0), "0.443 ms");
        assert_eq!(text("filter-cutoff", 0.5), "5.0");
        assert_eq!(text("pitch-wheel", -1.0), "−10.0");
        assert_eq!(text("unison", 1.0), strings.get(keys::SWITCH_ON));
    }
}
