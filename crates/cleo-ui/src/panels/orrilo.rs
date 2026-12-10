//! Orrilo's panel: Pattern, Notes, then the machine's sections left to right after the
//! Controller group, the patch panel last; MASTER TUNE is in the header.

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
            ("control-wheel", Kind::Bend),
            ("momentary", Kind::Momentary),
            ("portamento", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_VCO_1,
        &[
            ("vco-1-waveform", Kind::Switch),
            ("vco-1-pw", Kind::Knob),
            ("vco-1-scale", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCO_2,
        &[
            ("vco-2-waveform", Kind::Switch),
            ("vco-2-pitch", Kind::Knob),
            ("vco-2-scale", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_FREQUENCY_MODULATION,
        &[("fm-mg", Kind::Knob), ("fm-eg-1", Kind::Knob)],
    ),
    (
        keys::GROUP_VCO_MIXER,
        &[("vco-1-level", Kind::Knob), ("vco-2-level", Kind::Knob)],
    ),
    (
        keys::GROUP_HIGH_PASS_FILTER,
        &[
            ("hp-cutoff", Kind::Knob),
            ("hp-peak", Kind::Knob),
            ("hp-mg", Kind::Knob),
            ("hp-eg-2", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_LOW_PASS_FILTER,
        &[
            ("lp-cutoff", Kind::Knob),
            ("lp-peak", Kind::Knob),
            ("lp-mg", Kind::Knob),
            ("lp-eg-2", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_EG_1,
        &[
            ("eg-1-delay", Kind::Knob),
            ("eg-1-attack", Kind::Knob),
            ("eg-1-release", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_EG_2,
        &[
            ("eg-2-hold", Kind::Knob),
            ("eg-2-attack", Kind::Knob),
            ("eg-2-decay", Kind::Knob),
            ("eg-2-sustain", Kind::Knob),
            ("eg-2-release", Kind::Knob),
        ],
    ),
    (
        keys::GROUP_MG,
        &[
            ("mg-waveform", Kind::Knob),
            ("mg-frequency", Kind::Knob),
            ("mg-rate", Kind::Lamp(keys::ORRILO_MG_RATE)),
        ],
    ),
    (
        keys::GROUP_PATCH_PANEL,
        &[
            ("patch-freq", Kind::Patch),
            ("patch-total-ext", Kind::Patch),
            ("patch-hp-cutoff", Kind::Patch),
            ("patch-lp-cutoff", Kind::Patch),
            ("patch-initial-gain", Kind::Patch),
            ("patch-trig-in", Kind::Patch),
            ("trigger", Kind::Lamp(keys::ORRILO_TRIGGER)),
            ("patch-eg-1-trig-in", Kind::Patch),
            ("patch-sh-in", Kind::Patch),
            ("patch-sh-clock", Kind::Patch),
            ("patch-mvca-in", Kind::Patch),
            ("patch-mvca-control", Kind::Patch),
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
    use crate::widgets::{patch_item, value_text};
    use crate::{Strings, keys};
    use cleo_module::{ModuleType, Steps};
    use cleo_modules::MODULE_TYPES;

    fn orrilo() -> &'static ModuleType {
        MODULE_TYPES.iter().find(|t| t.id == "orrilo").unwrap()
    }

    #[test]
    fn value_texts_give_a_unit_or_the_panel_s_scale() {
        let strings = Strings::english();
        let text = |id: &str, value: f32| {
            value_text(&strings, &orrilo().params[index("orrilo", id)], value)
        };
        assert_eq!(text("master-tune", 0.5), "0.0 ct");
        assert!(text("vco-2-pitch", 1.0).ends_with(" ct"));
        assert!(text("portamento", 1.0).ends_with(" ms"));
        assert!(text("eg-2-decay", 1.0).ends_with(" s"));
        assert_eq!(text("lp-cutoff", 0.5), "5.0");
        assert_eq!(text("mg-frequency", 0.5), "5.0");
        assert_eq!(text("vco-1-scale", 0.0), "32'");
    }

    #[test]
    fn each_input_lists_its_normal_first_and_momentary_on_the_trigger_inputs_only() {
        let strings = Strings::english();
        let momentary = strings.get("orrilo-source-momentary");
        let normal = |label: &str| strings.format(keys::PATCH_NORMAL, &[("label", label.into())]);
        for (id, first, triggered) in [
            ("patch-freq", normal("EG 1 TO VCO"), false),
            ("patch-total-ext", normal("MG triangle"), false),
            ("patch-hp-cutoff", normal("EG 2 TO VCF"), false),
            ("patch-lp-cutoff", normal("EG 2 TO VCF"), false),
            ("patch-initial-gain", "none".to_owned(), false),
            ("patch-trig-in", normal("KBD TRIG"), true),
            ("patch-eg-1-trig-in", normal("TRIG IN"), true),
            ("patch-sh-in", "none".to_owned(), false),
            ("patch-sh-clock", "none".to_owned(), true),
            ("patch-mvca-in", "none".to_owned(), false),
            ("patch-mvca-control", normal("EG 1 TO MVCA"), false),
        ] {
            let desc = &orrilo().params[index("orrilo", id)];
            let Steps::Labels(labels) = desc.steps else {
                panic!("{id} has labels");
            };
            let items: Vec<String> = (0..labels.len())
                .map(|step| patch_item(&strings, desc, step))
                .collect();
            assert_eq!(items[0], first, "{id}");
            assert_eq!(items.contains(&momentary), triggered, "{id}: {items:?}");
            assert_eq!(items.len(), if triggered { 14 } else { 13 }, "{id}");
        }
    }

    #[test]
    fn momentary_is_on_only_while_pressed() {
        momentary_is_on_and_recorded_only_while_pressed("orrilo", "momentary", "MOMENTARY");
    }
}
