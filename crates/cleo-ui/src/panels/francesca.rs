//! Francesca's panel in three rows: Pattern, Notes, the ribbon and the global sections on top;
//! channel I's VCO, VCF, VCA and Touch in the middle and channel II's below, the two folding as
//! Astolfo's bottom row; PITCH is in the header.

use super::circuit::{Kind, controls};
use super::{Panels, ROLL_HEIGHT, foldable, group, pattern_group};
use crate::editors::note_roll;
use crate::keys;
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::{Ui, vec2};

const ROLL_WIDTH: f32 = 600.0;

type Section = (&'static str, &'static [(&'static str, Kind)]);

const TOP: &[Section] = &[
    (keys::GROUP_CONTROLLER, &[("ribbon", Kind::Bend)]),
    (
        keys::GROUP_SUSTAIN,
        &[
            ("sustain", Kind::Slider),
            ("sustain-mode", Kind::Switch),
            ("sustain-assigner", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_PG,
        &[
            ("pg", Kind::Slider),
            ("pg-mode", Kind::Switch),
            ("pg-assigner", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_SUB_OSCILLATOR,
        &[
            ("sub-function", Kind::Switch),
            ("sub-speed", Kind::Slider),
            ("sub-vco", Kind::Slider),
            ("sub-vcf", Kind::Slider),
            ("sub-vca", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_TOUCH_RESPONSE,
        &[
            ("touch-pitch-bend", Kind::Slider),
            ("touch-speed", Kind::Slider),
            ("touch-vco", Kind::Slider),
            ("touch-vcf", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_RING_MODULATOR,
        &[
            ("rm-modulation", Kind::Slider),
            ("rm-speed", Kind::Slider),
            ("rm-depth", Kind::Slider),
            ("rm-attack", Kind::Slider),
            ("rm-decay", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_BRILLIANCE_RESONANCE,
        &[("brilliance", Kind::Slider), ("resonance", Kind::Slider)],
    ),
    (
        keys::GROUP_KEYBOARD_CONTROL,
        &[
            ("brilliance-low", Kind::Slider),
            ("brilliance-high", Kind::Slider),
            ("level-low", Kind::Slider),
            ("level-high", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_ORCHESTRA_EFFECT,
        &[
            ("oe-mode", Kind::Switch),
            ("oe-speed", Kind::Knob),
            ("oe-depth", Kind::Knob),
        ],
    ),
    (keys::GROUP_FOOT_PEDAL, &[("foot-selector", Kind::Switch)]),
    (
        keys::GROUP_CHANNELS,
        &[("detune", Kind::Knob), ("mix", Kind::Knob)],
    ),
];

/// A channel row's groups, each id less its channel's `-1` or `-2`.
const CHANNEL: &[Section] = &[
    (
        keys::GROUP_VCO,
        &[
            ("feet", Kind::Switch),
            ("pwm-speed", Kind::Slider),
            ("pw", Kind::Slider),
            ("pwm", Kind::Slider),
            ("square", Kind::Switch),
            ("saw", Kind::Switch),
            ("noise", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_VCF,
        &[
            ("hpf", Kind::Slider),
            ("hpf-res", Kind::Slider),
            ("lpf", Kind::Slider),
            ("lpf-res", Kind::Slider),
            ("il", Kind::Slider),
            ("al", Kind::Slider),
            ("vcf-attack", Kind::Slider),
            ("vcf-decay", Kind::Slider),
            ("vcf-release", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_VCA,
        &[
            ("sine", Kind::Slider),
            ("vcf-level", Kind::Slider),
            ("vca-attack", Kind::Slider),
            ("vca-decay", Kind::Slider),
            ("vca-sustain", Kind::Slider),
            ("vca-release", Kind::Slider),
            ("level", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_TOUCH,
        &[
            ("initial-brilliance", Kind::Slider),
            ("initial-level", Kind::Slider),
            ("after-brilliance", Kind::Slider),
            ("after-level", Kind::Slider),
        ],
    ),
];

/// The channels' numerals in the group titles and their ids' suffixes.
const CHANNELS: [(&str, &str); 2] = [("I", "1"), ("II", "2")];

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
                let roll = panels.note_rolls.entry(uid).or_default();
                let piano_roll = group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
                    let size = vec2(ROLL_WIDTH, ROLL_HEIGHT);
                    note_roll::show(ui, strings, roll, model, uid, size)
                });
                for &(key, ids) in TOP {
                    controls(ui, model, strings, uid, &strings.get(key), ids);
                }
                piano_roll
            })
            .inner;
        foldable(ui, strings, panels, uid, |ui| {
            ui.vertical(|ui| {
                for (numeral, suffix) in CHANNELS {
                    ui.horizontal_top(|ui| {
                        for &(key, ids) in CHANNEL {
                            let title = strings.format(
                                keys::GROUP_OF_CHANNEL,
                                &[
                                    ("group", strings.get(key).into()),
                                    ("channel", numeral.into()),
                                ],
                            );
                            let ids: Vec<(String, Kind)> = (ids.iter())
                                .map(|&(id, kind)| (format!("{id}-{suffix}"), kind))
                                .collect();
                            let ids: Vec<(&str, Kind)> =
                                ids.iter().map(|(id, kind)| (id.as_str(), *kind)).collect();
                            controls(ui, model, strings, uid, &title, &ids);
                        }
                    });
                }
            });
        });
        piano_roll
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::super::circuit::tests::{TRACK, harness, index};
    use egui::Role;
    use egui_kittest::kittest::Queryable;

    fn sliders(harness: &egui_kittest::Harness<'static, crate::App>, label: &str) -> usize {
        harness
            .query_all_by_role_and_label(Role::Slider, label)
            .count()
    }

    #[test]
    fn the_fold_hides_both_channel_rows_and_keeps_every_value() {
        let mut engine = None;
        let mut harness = harness(&mut engine, "francesca");
        let uid = (harness.state_mut().model_mut().song().tracks.iter())
            .find(|track| track.name == TRACK)
            .unwrap()
            .uid;
        let model = harness.state_mut().model_mut();
        model.set_param(uid, index("francesca", "hpf-res-2"), 0.7);
        let before = model.song().track(uid).module.params().to_vec();
        harness.run();
        let [one, two] = ["VCF I", "VCF II"].map(|group| format!("{TRACK} · {group} · HPF RES"));
        assert_eq!((sliders(&harness, &one), sliders(&harness, &two)), (1, 1));
        harness.get_by_role_and_label(Role::Button, "Fold").click();
        harness.run();
        assert_eq!((sliders(&harness, &one), sliders(&harness, &two)), (0, 0));
        harness
            .get_by_role_and_label(Role::Button, "Unfold")
            .click();
        harness.run();
        assert_eq!((sliders(&harness, &one), sliders(&harness, &two)), (1, 1));
        let model = harness.state_mut().model_mut();
        assert_eq!(model.song().track(uid).module.params(), before);
    }
}
