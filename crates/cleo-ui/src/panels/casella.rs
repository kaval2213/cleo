//! Casella's panel: two rows as the machine's, the voltage processors below; each patch input
//! beside the slider that scales it, in the group of the block it drives; TUNING is in the header.

use super::circuit::{Kind, controls};
use super::{Panels, ROLL_HEIGHT, group, octave_switch, pattern_group};
use crate::editors::step_roll::{self, ROWS, StepRoll};
use crate::keys;
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::casella_switch_terminals;
use egui::Ui;

type Section = (&'static str, &'static [(&'static str, Kind)]);

const TOP: &[Section] = &[
    (
        keys::GROUP_CONTROLLER,
        &[
            ("bend", Kind::Bend),
            ("portamento", Kind::Knob),
            ("portamento-on", Kind::Switch),
            ("tone-interval", Kind::Knob),
            ("tone-interval-mode", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCO_1,
        &[
            ("patch-vco-1-kbd", Kind::Patch),
            ("patch-vco-1-fm-1", Kind::Patch),
            ("vco-1-fm-1", Kind::Slider),
            ("patch-vco-1-fm-2", Kind::Patch),
            ("vco-1-fm-2", Kind::Slider),
            ("patch-vco-1-fm-3", Kind::Patch),
            ("vco-1-fm-3", Kind::Slider),
            ("vco-1-initial-freq", Kind::Slider),
            ("vco-1-fine-tune", Kind::Slider),
            ("vco-1-range", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCO_2,
        &[
            ("patch-vco-2-kbd", Kind::Patch),
            ("patch-vco-2-fm-1", Kind::Patch),
            ("vco-2-fm-1", Kind::Slider),
            ("patch-vco-2-fm-2", Kind::Patch),
            ("vco-2-fm-2", Kind::Slider),
            ("patch-vco-2-fm-3", Kind::Patch),
            ("vco-2-fm-3", Kind::Slider),
            ("vco-2-initial-freq", Kind::Slider),
            ("vco-2-fine-tune", Kind::Slider),
            ("vco-2-range", Kind::Switch),
            ("patch-vco-2-pwm", Kind::Patch),
            ("vco-2-pwm", Kind::Slider),
            ("vco-2-pulse-width", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_VCO_3,
        &[
            ("patch-vco-3-kbd", Kind::Patch),
            ("patch-vco-3-fm-1", Kind::Patch),
            ("vco-3-fm-1", Kind::Slider),
            ("patch-vco-3-fm-2", Kind::Patch),
            ("vco-3-fm-2", Kind::Slider),
            ("patch-vco-3-fm-3", Kind::Patch),
            ("vco-3-fm-3", Kind::Slider),
            ("vco-3-initial-freq", Kind::Slider),
            ("vco-3-fine-tune", Kind::Slider),
            ("vco-3-range", Kind::Switch),
            ("vco-3-pulse-width", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_NOISE,
        &[("noise-color", Kind::Slider), ("noise-level", Kind::Slider)],
    ),
    (
        keys::GROUP_RING_MODULATOR,
        &[
            ("patch-ring-x", Kind::Patch),
            ("ring-x", Kind::Slider),
            ("patch-ring-y", Kind::Patch),
            ("ring-y", Kind::Slider),
            ("ring-coupling", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_VCF,
        &[
            ("patch-vcf-ring", Kind::Patch),
            ("vcf-ring", Kind::Slider),
            ("patch-vcf-square-1", Kind::Patch),
            ("vcf-square-1", Kind::Slider),
            ("patch-vcf-pulse-2", Kind::Patch),
            ("vcf-pulse-2", Kind::Slider),
            ("patch-vcf-saw-3", Kind::Patch),
            ("vcf-saw-3", Kind::Slider),
            ("patch-vcf-noise", Kind::Patch),
            ("vcf-noise", Kind::Slider),
            ("patch-vcf-kbd", Kind::Patch),
            ("patch-vcf-adsr", Kind::Patch),
            ("vcf-adsr", Kind::Slider),
            ("patch-vcf-sine-2", Kind::Patch),
            ("vcf-sine-2", Kind::Slider),
            ("vcf-initial-freq", Kind::Slider),
            ("vcf-fine-tune", Kind::Slider),
            ("vcf-resonance", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_ENVELOPES,
        &[
            ("adsr-attack", Kind::Slider),
            ("adsr-decay", Kind::Slider),
            ("adsr-sustain", Kind::Slider),
            ("adsr-release", Kind::Slider),
            ("ar-attack", Kind::Slider),
            ("ar-release", Kind::Slider),
            ("gate-selector", Kind::Switch),
            ("patch-eg-gate", Kind::Patch),
            ("manual-start", Kind::Momentary),
        ],
    ),
    (
        keys::GROUP_VCA,
        &[
            ("patch-vca-vcf", Kind::Patch),
            ("vca-vcf", Kind::Slider),
            ("patch-vca-ring", Kind::Patch),
            ("vca-ring", Kind::Slider),
            ("patch-vca-ar", Kind::Patch),
            ("vca-ar", Kind::Slider),
            ("patch-vca-adsr", Kind::Patch),
            ("vca-adsr", Kind::Slider),
            ("vca-initial-gain", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_MIXER,
        &[
            ("patch-mixer-vcf", Kind::Patch),
            ("mixer-vcf", Kind::Slider),
            ("patch-mixer-vca", Kind::Patch),
            ("mixer-vca", Kind::Slider),
        ],
    ),
];

const BOTTOM: &[Section] = &[
    (
        keys::GROUP_SAMPLE_HOLD,
        &[
            ("patch-sh-in", Kind::Patch),
            ("sh-level", Kind::Slider),
            ("patch-sh-clock", Kind::Patch),
        ],
    ),
    (keys::GROUP_INTERNAL_CLOCK, &[("clock-rate", Kind::Slider)]),
    (
        keys::GROUP_ELECTRONIC_SWITCH,
        &[
            ("patch-switch-a", Kind::Patch),
            ("patch-switch-b", Kind::Patch),
            ("patch-switch-c", Kind::Patch),
        ],
    ),
    (
        keys::GROUP_INVERTER_1,
        &[
            ("patch-inverter-1-1", Kind::Patch),
            ("patch-inverter-1-2", Kind::Patch),
            ("inverter-1-input-2", Kind::Slider),
            ("patch-inverter-1-3", Kind::Patch),
            ("patch-inverter-1-4", Kind::Patch),
            ("inverter-1-input-4", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_INVERTER_2,
        &[
            ("patch-inverter-2-1", Kind::Patch),
            ("inverter-2-input-1", Kind::Slider),
            ("patch-inverter-2-2", Kind::Patch),
        ],
    ),
    (
        keys::GROUP_LAG,
        &[("patch-lag-in", Kind::Patch), ("lag-time", Kind::Slider)],
    ),
];

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    ui.vertical(|ui| {
        let piano_roll = ui
            .horizontal_top(|ui| {
                pattern_group(ui, model, strings, uid);
                let roll =
                    (panels.step_rolls.entry(uid)).or_insert_with(|| StepRoll::new(ROWS..=ROWS));
                let piano_roll = group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
                    let asked = step_roll::show(ui, strings, roll, model, uid, ROLL_HEIGHT);
                    octave_switch(ui, model, strings, uid);
                    asked
                });
                for &(key, ids) in TOP {
                    controls(ui, model, strings, uid, &strings.get(key), ids);
                }
                piano_roll
            })
            .inner;
        ui.horizontal_top(|ui| {
            for &(key, ids) in BOTTOM {
                controls(ui, model, strings, uid, &strings.get(key), ids);
            }
        });
        piano_roll
    })
    .inner
}

/// The steps a patch input's list leaves out (the switch terminals that are inputs) and, for a
/// terminal some inputs take, the text naming them, each by its group and name.
pub(super) fn patch_rules(
    model: &Model,
    strings: &Strings,
    uid: NodeId,
    index: usize,
) -> (Vec<usize>, Option<String>) {
    let module = &model.song().track(uid).module;
    let descs = module.module_type().params;
    let terminals = casella_switch_terminals(module.params());
    let hidden = (terminals.iter().filter(|t| t.is_input))
        .map(|t| t.step)
        .collect();
    let taken_by = (terminals
        .iter()
        .find(|t| (t.selector == index) && t.is_taken()))
    .map(|t| {
        let inputs: Vec<String> = (0..descs.len())
            .filter(|&param| t.taken_by(param))
            .map(|param| {
                let id = descs[param].id;
                let (group, _) = (TOP.iter().chain(BOTTOM))
                    .find(|(_, ids)| ids.iter().any(|&(at, _)| at == id))
                    .unwrap_or_else(|| panic!("{id} is on the panel"));
                format!("{} {}", strings.get(group), strings.get(descs[param].name))
            })
            .collect();
        strings.format(
            keys::PATCH_TAKEN_BY,
            &[("inputs", inputs.join(", ").into())],
        )
    });
    (hidden, taken_by)
}

#[cfg(test)]
mod tests {
    use super::super::circuit::tests::{TRACK, harness, index};
    use crate::widgets::{listed, patch_item};
    use crate::{Strings, keys};
    use cleo_modules::MODULE_TYPES;
    use egui::Role;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// The patch input's listed items with these parameters set.
    fn items(set: &[(&str, f32)], id: &str) -> Vec<String> {
        let casella = MODULE_TYPES.iter().find(|t| t.id == "casella").unwrap();
        let mut params: Vec<f32> = casella.params.iter().map(|desc| desc.default).collect();
        for &(at, value) in set {
            params[index("casella", at)] = value;
        }
        let hidden: Vec<usize> = (cleo_modules::casella_switch_terminals(&params).iter())
            .filter(|t| t.is_input)
            .map(|t| t.step)
            .collect();
        let strings = Strings::english();
        let desc = &casella.params[index("casella", id)];
        let cleo_module::Steps::Labels(labels) = desc.steps else {
            panic!("{id} has labels");
        };
        (0..labels.len())
            .filter(|&step| listed(desc, &hidden, step))
            .map(|step| patch_item(&strings, desc, step))
            .collect()
    }

    /// The selectors' value that takes SWITCH A as a source.
    const SWITCH_A: f32 = 24.0;

    #[test]
    fn each_input_lists_its_normal_or_none_once_then_the_sources() {
        let strings = Strings::english();
        let sources: Vec<String> = items(&[], "patch-lag-in")[1..].to_vec();
        assert_eq!(sources.len(), 27);
        assert_eq!(sources[0], "VCO 1 SAW");
        assert_eq!(sources[22], "SWITCH A");
        let fm = items(&[], "patch-vco-1-fm-1");
        let normal = strings.format(keys::PATCH_NORMAL, &[("label", "S/H".into())]);
        assert_eq!(fm[..2], [normal, "none".to_owned()]);
        assert_eq!(fm[2..], sources);
        let lag = items(&[], "patch-lag-in");
        assert_eq!(lag[0], "none");
        assert_eq!(lag.iter().filter(|item| *item == "none").count(), 1);
        assert_eq!(items(&[], "patch-switch-a"), lag);
    }

    #[test]
    fn a_switch_terminal_holding_a_source_leaves_the_lists() {
        let into_a = [("patch-switch-a", 2.0)];
        let fm = items(&into_a, "patch-vco-1-fm-1");
        assert!(!fm.contains(&"SWITCH A".to_owned()), "{fm:?}");
        assert!(fm.contains(&"SWITCH B".to_owned()));
        assert_eq!(fm.len(), 28);
    }

    #[test]
    fn a_switch_terminal_an_input_takes_is_disabled_naming_it() {
        let mut engine = None;
        let mut harness = harness(&mut engine, "casella");
        let uid = (harness.state_mut().model_mut().song().tracks.iter())
            .find(|track| track.name == TRACK)
            .unwrap()
            .uid;
        let label = format!("{TRACK} · Electronic switch · SWITCH A");
        assert!(
            !harness
                .get_by_role_and_label(Role::Slider, &label)
                .accesskit_node()
                .is_disabled()
        );
        let fm = index("casella", "patch-vco-1-fm-1");
        harness.state_mut().model_mut().set_param(uid, fm, SWITCH_A);
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(Role::Slider, &label)
                .accesskit_node()
                .is_disabled()
        );
        let model = harness.state_mut().model_mut();
        let strings = Strings::english();
        let switch_a = index("casella", "patch-switch-a");
        let (_, taken_by) = super::patch_rules(model, &strings, uid, switch_a);
        assert_eq!(taken_by.as_deref(), Some("Taken by VCO-1 FM 1 input"));
    }

    #[test]
    fn tuning_s_switch_then_its_knob_are_in_the_header() {
        let mut engine = None;
        let harness = harness(&mut engine, "casella");
        let [switch, knob] = ["TUNING ON", "TUNING"].map(|name| {
            let label = format!("{TRACK} · {name}");
            harness.get_by_role_and_label(Role::Slider, &label).rect()
        });
        assert!(switch.right() < knob.left(), "{switch:?} then {knob:?}");
    }
}
