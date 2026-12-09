//! Gradasso's panel: Pattern, Notes, then the machine's sections left to right after the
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
            ("pitch-wheel", Kind::Bend),
            ("mod-wheel", Kind::Slider),
            ("glide-on", Kind::Switch),
            ("decay", Kind::Switch),
            ("glide", Kind::Knob),
            ("mod-mix", Kind::Knob),
            ("osc-mod", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_OSC_1,
        &[
            ("osc1-range", Kind::Switch),
            ("osc1-waveform", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_OSC_2,
        &[
            ("osc2-range", Kind::Switch),
            ("osc2-frequency", Kind::Knob),
            ("osc2-waveform", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_OSC_3,
        &[
            ("osc3-range", Kind::Switch),
            ("osc3-frequency", Kind::Knob),
            ("osc3-waveform", Kind::Switch),
            ("osc3-keyboard", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_MIXER,
        &[
            ("mix-osc1", Kind::Knob),
            ("mix-osc1-on", Kind::Switch),
            ("mix-osc2", Kind::Knob),
            ("mix-osc2-on", Kind::Switch),
            ("mix-osc3", Kind::Knob),
            ("mix-osc3-on", Kind::Switch),
            ("mix-noise", Kind::Knob),
            ("mix-noise-on", Kind::Switch),
            ("noise", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_FILTER,
        &[
            ("cutoff", Kind::Knob),
            ("emphasis", Kind::Knob),
            ("contour-amount", Kind::Knob),
            ("filter-mod", Kind::Switch),
            ("keyboard-1", Kind::Switch),
            ("keyboard-2", Kind::Switch),
            ("filter-attack", Kind::Knob),
            ("filter-decay", Kind::Knob),
            ("filter-sustain", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_LOUDNESS_CONTOUR,
        &[
            ("loudness-attack", Kind::Knob),
            ("loudness-decay", Kind::Knob),
            ("loudness-sustain", Kind::Knob),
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
    use super::super::circuit::tests::index;
    use crate::widgets::value_text;
    use crate::{Strings, keys};
    use cleo_modules::MODULE_TYPES;

    #[test]
    fn value_texts_give_a_unit_or_the_panel_s_scale() {
        let strings = Strings::english();
        let gradasso = MODULE_TYPES.iter().find(|t| t.id == "gradasso").unwrap();
        let text = |id: &str, value: f32| {
            value_text(&strings, &gradasso.params[index("gradasso", id)], value)
        };
        assert_eq!(text("tune", 0.0), "−270.2 ct");
        assert_eq!(text("tune", 1.0), "+279.3 ct");
        assert_eq!(text("cutoff", 0.5), "5.0");
        assert_eq!(text("glide", 1.0), "5.00 s");
        assert_eq!(text("osc1-range", 0.0), "LO");
        assert_eq!(text("decay", 1.0), strings.get(keys::SWITCH_ON));
    }
}
