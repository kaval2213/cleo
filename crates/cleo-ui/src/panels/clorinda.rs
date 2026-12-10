//! Clorinda's panel: Pattern, Notes, then the Modulation Panel as the Controller group and the
//! machine's sections left to right; MASTER TUNE and the pan trims are in the header.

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
            ("pitch-bend", Kind::Bend),
            ("modulation-lever", Kind::Slider),
            ("panel-rate", Kind::Knob),
            ("panel-wave", Kind::Switch),
            ("panel-depth", Kind::Knob),
            ("panel-osc-1", Kind::Switch),
            ("panel-osc-2", Kind::Switch),
            ("narrow", Kind::Switch),
            ("osc-2-only", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_CONTROL,
        &[
            ("volume", Kind::Knob),
            ("portamento", Kind::Knob),
            ("portamento-mode", Kind::Switch),
            ("portamento-offset", Kind::Switch),
            ("unison", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_MODULATION,
        &[
            ("lfo-rate", Kind::Knob),
            ("lfo-wave", Kind::Switch),
            ("frequency-depth", Kind::Knob),
            ("frequency-osc-1", Kind::Switch),
            ("frequency-osc-2", Kind::Switch),
            ("frequency-filter", Kind::Switch),
            ("pulse-width-depth", Kind::Knob),
            ("pulse-width-osc-1", Kind::Switch),
            ("pulse-width-osc-2", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_OSCILLATORS,
        &[
            ("osc-1-frequency", Kind::Knob),
            ("osc-1-wave", Kind::Switch),
            ("pulse-width", Kind::Knob),
            ("sync", Kind::Switch),
            ("f-env", Kind::Switch),
            ("osc-2-frequency", Kind::Knob),
            ("osc-2-detune", Kind::CentreLed),
            ("osc-2-wave", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_FILTER,
        &[
            ("cutoff", Kind::Knob),
            ("resonance", Kind::Knob),
            ("modulation", Kind::Knob),
            ("filter-osc-1", Kind::Switch),
            ("filter-osc-2-half", Kind::Switch),
            ("filter-osc-2-full", Kind::Switch),
            ("noise", Kind::Switch),
            ("four-pole", Kind::Switch),
            ("track", Kind::Switch),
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
        keys::GROUP_LOUDNESS_ENVELOPE,
        &[
            ("loudness-attack", Kind::Knob),
            ("loudness-decay", Kind::Knob),
            ("loudness-sustain", Kind::Knob),
            ("loudness-release", Kind::Knob),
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
    use super::super::circuit::off_centre;
    use super::super::circuit::tests::index;
    use crate::widgets::value_text;
    use crate::{Strings, keys};
    use cleo_modules::MODULE_TYPES;

    fn clorinda() -> &'static cleo_module::ModuleType {
        MODULE_TYPES.iter().find(|t| t.id == "clorinda").unwrap()
    }

    #[test]
    fn value_texts_give_a_unit_or_the_panel_s_scale() {
        let strings = Strings::english();
        let text = |id: &str, value: f32| {
            value_text(&strings, &clorinda().params[index("clorinda", id)], value)
        };
        assert_eq!(text("osc-1-frequency", -24.0), "0 oct");
        assert_eq!(text("osc-1-frequency", 24.0), "+4 oct");
        assert_eq!(text("osc-2-frequency", -24.0), "−24 st");
        assert_eq!(text("osc-2-frequency", 36.0), "+36 st");
        assert_eq!(text("osc-2-detune", 0.0), "−30.0 ct");
        assert_eq!(text("osc-2-detune", 0.5), "0.0 ct");
        assert_eq!(text("master-tune", 0.5), "0.0 ct");
        assert!(text("lfo-rate", 0.5).ends_with(" Hz"));
        assert!(text("panel-rate", 1.0).ends_with(" Hz"));
        assert!(text("filter-attack", 0.0).ends_with(" ms"));
        assert!(text("portamento", 1.0).ends_with(" s"));
        assert_eq!(text("cutoff", 0.5), "5.0");
        assert_eq!(text("pan-1", -1.0), "L 100 %");
        assert_eq!(text("pan-8", 0.5), "R 50 %");
        assert_eq!(text("unison", 1.0), strings.get(keys::SWITCH_ON));
    }

    #[test]
    fn the_detune_led_is_out_only_in_the_dead_zone() {
        let detune = &clorinda().params[index("clorinda", "osc-2-detune")];
        for (value, lit) in [(0.5, false), (0.52, false), (0.47, true), (0.53, true)] {
            assert_eq!(off_centre(detune, value), lit, "{value}");
        }
    }
}
