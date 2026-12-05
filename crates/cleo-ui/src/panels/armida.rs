//! Armida's panel: Pattern, Chords, Filter, Pad.

use super::{Panels, group, knob, param, pattern_group};
use crate::editors::chord_view;
use crate::strings::Strings;
use crate::{keys, widgets};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::Pattern;
use egui::{Slider, Ui};

const CHORD_VIEW_WIDTH: f32 = 600.0;
const PAD: f32 = 96.0;
/// The Bars slider's positions, one a length.
const BARS: [u16; 4] = [1, 2, 4, 8];
const STEPS_A_BAR: u16 = 16;

/// The pad's pages in the switch's order: the page's name, its X's and its Y's parameter.
pub(super) const PAGES: [(&str, [&str; 2]); 6] = [
    (keys::PAD_MIX, ["mix-balance", "mix-noise"]),
    (keys::PAD_TUNE_2, ["osc2-fine", "osc2-coarse"]),
    (keys::PAD_ENVELOPE, ["amp-release", "amp-attack"]),
    (keys::PAD_LFO, ["lfo1-cutoff", "lfo1-pitch"]),
    (keys::PAD_WAVE_1, ["osc1-shape", "osc1-width"]),
    (keys::PAD_WAVE_2, ["osc2-shape", "osc2-width"]),
];

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    pattern_group(ui, model, strings, uid);
    let view = panels.chord_views.entry(uid).or_default();
    let piano_roll = group(ui, &strings.get(keys::GROUP_CHORDS), |ui| {
        ui.vertical(|ui| {
            bars(ui, model, strings, uid);
            chord_view::show(ui, strings, view, model, uid, CHORD_VIEW_WIDTH)
        })
        .inner
    });
    let title = strings.get(keys::GROUP_FILTER);
    group(ui, &title, |ui| {
        for id in ["cutoff", "resonance"] {
            knob(ui, model, strings, param(model, uid, id, &title));
        }
    });
    let title = strings.get(keys::GROUP_PAD);
    let page = panels.pad_pages.entry(uid).or_default();
    group(ui, &title, |ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                for (index, (key, _)) in PAGES.iter().enumerate() {
                    ui.selectable_value(page, index, strings.get(key));
                }
            });
            let [x, y] = PAGES[*page].1.map(|id| param(model, uid, id, &title));
            widgets::xy_pad(ui, model, strings, [x, y], PAD, None);
        });
    });
    piano_roll
}

/// The current pattern's length in bars, through its notes' rule: chords past a shortened end
/// are kept; pattern data, so no learn and no undo.
fn bars(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let track = model.song().track(uid);
    let index = track.pattern;
    let Some(mut pattern @ Pattern::Armida(_)) = track.module.pattern(index) else {
        return;
    };
    let steps = pattern.steps();
    let mut at = (BARS.iter())
        .position(|&bars| bars * STEPS_A_BAR >= steps)
        .unwrap_or(BARS.len() - 1);
    let slider = Slider::new(&mut at, 0..=BARS.len() - 1)
        .custom_formatter(|at, _| {
            let bars = BARS[(at as usize).min(BARS.len() - 1)];
            strings.format(keys::NOTE_LENGTH, &[("bars", bars.into())])
        })
        .text(strings.get(keys::NOTE_BARS));
    if (ui.add(slider).changed()) && (BARS[at] * STEPS_A_BAR != steps) {
        (pattern.notes_mut().expect("Armida's pattern holds notes"))
            .set_steps(BARS[at] * STEPS_A_BAR);
        model.set_pattern(uid, index, pattern);
    }
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::model;
    use crate::state::UiState;
    use cleo_engine::{Engine, NodeId};
    use cleo_model::FilePreferences;
    use cleo_modules::{ArmidaChord, ArmidaPattern, ModuleState, Pattern};
    use egui::{Key, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// An Armida track "Chord synth", its current pattern two bars with a chord in the second.
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let (model, built) = model(|song| {
            let mut module = ModuleState::new("armida").unwrap();
            let chord = ArmidaChord {
                start: 16,
                length: 8,
                ..ArmidaChord::default()
            };
            let pattern = ArmidaPattern {
                bars: 2,
                chords: vec![chord],
            };
            module.set_pattern(0, Pattern::Armida(pattern));
            song.add(module, "Chord synth");
        });
        *engine = Some(built);
        let preferences = FilePreferences {
            tempo: 120,
            autoplay: false,
            save_mode: None,
        };
        let mut state = UiState::default();
        state.bottom.shown = false;
        state.rack.size = 1600.0;
        let mut harness = Harness::builder()
            .with_size(vec2(1800.0, 1400.0))
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, preferences, state));
        harness.run();
        harness
    }

    fn uid(harness: &mut Harness<'static, App>) -> NodeId {
        let song = harness.state_mut().model_mut().song();
        (song.tracks.iter())
            .find(|track| track.name == "Chord synth")
            .unwrap()
            .uid
    }

    fn pattern(harness: &mut Harness<'static, App>) -> ArmidaPattern {
        let uid = uid(harness);
        let track = harness.state_mut().model_mut().song().track(uid);
        let Some(Pattern::Armida(pattern)) = track.module.pattern(0) else {
            panic!("Armida's pattern");
        };
        pattern
    }

    /// The sliders whose label ends with the control's name.
    fn sliders(harness: &Harness<'static, App>, name: &str) -> usize {
        (harness.query_all_by_role(Role::Slider))
            .filter(|node| {
                (node.accesskit_node().label())
                    .is_some_and(|label| label.ends_with(&format!(" · {name}")))
            })
            .count()
    }

    #[test]
    fn bars_step_through_1_2_4_8_keeping_the_chords_past_the_end() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        harness.get_by_role_and_label(Role::Slider, "Bars").focus();
        harness.run();
        let mut bars = vec![];
        for key in [
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowRight,
            Key::ArrowRight,
        ] {
            harness.key_press(key);
            harness.run();
            bars.push(pattern(&mut harness).bars);
        }
        assert_eq!(bars, [1, 2, 4, 8]);
        assert_eq!(
            pattern(&mut harness).chords[0].start,
            16,
            "kept while hidden"
        );
    }

    #[test]
    fn the_pad_shows_the_selected_pages_axes() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        assert_eq!(sliders(&harness, "Noise"), 1);
        assert_eq!(sliders(&harness, "Amplifier envelope attack"), 0);
        harness.get_by_label("Envelope").click();
        harness.run();
        assert_eq!(sliders(&harness, "Noise"), 0);
        assert_eq!(sliders(&harness, "Amplifier envelope attack"), 1);
        assert_eq!(sliders(&harness, "Amplifier envelope release"), 1);
    }

    #[test]
    fn the_header_has_link() {
        let mut engine = None;
        let harness = harness(&mut engine);
        let link = "Chord synth · Recall the preset as the pattern starts";
        assert_eq!(harness.query_all_by_label(link).count(), 1);
    }
}
