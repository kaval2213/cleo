//! Astolfo's panel in two rows: Pattern and Notes on top; Wave, Osc 1, Osc 2, Mix, Filter, the
//! envelopes, LFO 1 and LFO 2 below, the bottom row folding by a button at its left.

use super::{KNOB_COLUMN, Panels, ROLL_HEIGHT, group, indicator, knob, param, pattern_group};
use crate::editors::note_roll;
use crate::keys;
use crate::strings::Strings;
use crate::widgets::{self, Axis, Param};
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::{Align, Label, Layout, Ui, vec2};

const ROLL_WIDTH: f32 = 600.0;
const PAD: f32 = 96.0;
const SLIDER_LENGTH: f32 = 48.0;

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
                group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
                    let size = vec2(ROLL_WIDTH, ROLL_HEIGHT);
                    note_roll::show(ui, strings, roll, model, uid, size)
                })
            })
            .inner;
        ui.horizontal_top(|ui| {
            let folded = panels.folded.contains(&uid);
            let text = strings.get(if folded {
                keys::PANEL_UNFOLD
            } else {
                keys::PANEL_FOLD
            });
            if ui.button(text).clicked() {
                if folded {
                    panels.folded.remove(&uid);
                } else {
                    panels.folded.insert(uid);
                }
            }
            if !folded {
                bottom_row(ui, model, strings, uid);
            }
        });
        piano_roll
    })
    .inner
}

fn bottom_row(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let title = strings.get(keys::GROUP_WAVE);
    group(ui, &title, |ui| {
        let ids = ["pad-x", "pad-y"];
        let [x, y] = ids.map(|id| param(model, uid, id, &title));
        let engine = ids.map(|id| indicator(model, uid, id));
        widgets::xy_pad(ui, model, strings, [x, y], PAD, Some(engine));
    });
    let title = strings.get(keys::GROUP_OSC_1);
    group(ui, &title, |ui| {
        ui.vertical(|ui| {
            named(
                ui,
                model,
                strings,
                param(model, uid, "osc1-family", &title),
                widgets::selector,
            );
            named(
                ui,
                model,
                strings,
                param(model, uid, "osc1-sync", &title),
                widgets::switch,
            );
        });
        for id in ["osc1-coarse", "osc1-fine"] {
            knob(ui, model, strings, param(model, uid, id, &title));
        }
    });
    let title = strings.get(keys::GROUP_OSC_2);
    group(ui, &title, |ui| {
        named(
            ui,
            model,
            strings,
            param(model, uid, "osc2-family", &title),
            widgets::selector,
        );
        knob(ui, model, strings, param(model, uid, "osc2-fm", &title));
    });
    let title = strings.get(keys::GROUP_MIX);
    group(ui, &title, |ui| {
        knob(ui, model, strings, param(model, uid, "balance", &title));
    });
    let title = strings.get(keys::GROUP_FILTER);
    group(ui, &title, |ui| {
        for id in ["cutoff", "resonance", "envelope-amount"] {
            knob(ui, model, strings, param(model, uid, id, &title));
        }
        ui.vertical(|ui| {
            named(
                ui,
                model,
                strings,
                param(model, uid, "keyboard", &title),
                widgets::switch,
            );
            named(
                ui,
                model,
                strings,
                param(model, uid, "mode", &title),
                widgets::switch,
            );
        });
    });
    ui.vertical(|ui| {
        for (key, prefix) in [
            (keys::GROUP_AMPLIFIER_ENVELOPE, "amp"),
            (keys::GROUP_FILTER_ENVELOPE, "filter"),
        ] {
            let title = strings.get(key);
            group(ui, &title, |ui| {
                for stage in ["attack", "decay", "sustain", "release"] {
                    let param = param(model, uid, &format!("{prefix}-{stage}"), &title);
                    slider(ui, model, strings, param);
                }
            });
        }
    });
    for (key, lfo) in [(keys::GROUP_LFO_1, "lfo1"), (keys::GROUP_LFO_2, "lfo2")] {
        let title = strings.get(key);
        group(ui, &title, |ui| {
            for control in ["rate", "amount"] {
                knob(
                    ui,
                    model,
                    strings,
                    param(model, uid, &format!("{lfo}-{control}"), &title),
                );
            }
            ui.vertical(|ui| {
                let wave = param(model, uid, &format!("{lfo}-wave"), &title);
                named(ui, model, strings, wave, widgets::switch);
                let destination = param(model, uid, &format!("{lfo}-destination"), &title);
                named(ui, model, strings, destination, widgets::selector);
            });
        });
    }
}

/// A switch or a selector under its name.
fn named(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    control: fn(&mut Ui, &mut Model, &Strings, Param<'_>) -> egui::Response,
) {
    let desc = widgets::desc_of(model.song(), param.strip, param.control);
    ui.label(strings.get(desc.name));
    control(ui, model, strings, param);
}

/// A vertical slider with its name under it, in a knob's column.
fn slider(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) {
    let layout = Layout::top_down(Align::Center);
    ui.allocate_ui_with_layout(vec2(KNOB_COLUMN, 0.0), layout, |ui| {
        let size = vec2(widgets::SLIDER_WIDTH, SLIDER_LENGTH);
        widgets::slider(ui, model, strings, param, Axis::Vertical, size);
        let desc = widgets::desc_of(model.song(), param.strip, param.control);
        ui.add(Label::new(strings.get(desc.name)).wrap());
    });
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::model;
    use crate::state::UiState;
    use cleo_engine::{Control, Engine, NodeId, StripId};
    use cleo_model::{FilePreferences, LearnedControl, PresetId};
    use cleo_modules::{ModuleState, Note, NotePattern, Pattern};
    use egui::{Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// An Astolfo track "Pad", its current pattern two bars with a note over both.
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let (model, built) = model(|song| {
            let mut module = ModuleState::new("astolfo").unwrap();
            let note = Note {
                step: 0,
                key: 60,
                length: 32,
                velocity: 64,
                cutoff: 64,
                balance: 64,
            };
            let pattern = NotePattern {
                bars: 2,
                notes: vec![note],
            };
            module.set_pattern(0, Pattern::Astolfo(pattern));
            song.add(module, "Pad");
        });
        *engine = Some(built);
        let preferences = FilePreferences {
            tempo: 120,
            autoplay: false,
            save_mode: None,
        };
        let mut state = UiState::default();
        state.bottom.shown = false;
        state.rack.size = 2400.0;
        let mut harness = Harness::builder()
            .with_size(vec2(2600.0, 1400.0))
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, preferences, state));
        harness.run();
        harness
    }

    fn pad(harness: &mut Harness<'static, App>) -> NodeId {
        let song = harness.state_mut().model_mut().song();
        (song.tracks.iter())
            .find(|track| track.name == "Pad")
            .unwrap()
            .uid
    }

    fn click(harness: &mut Harness<'static, App>, label: &str) {
        harness.get_by_role_and_label(Role::Button, label).click();
        harness.run();
    }

    #[test]
    fn the_fold_keeps_every_value_and_the_learns() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let uid = pad(&mut harness);
        let model = harness.state_mut().model_mut();
        let index = (model.song().track(uid).module.module_type().params.iter())
            .position(|desc| desc.id == "cutoff")
            .unwrap();
        model.set_param(uid, index, 100.0);
        let learned = LearnedControl {
            port: None,
            channel: None,
            controller: 74,
            control: Control::Param(index as u16),
        };
        model.set_learned(StripId::Node(uid), learned.control, Some(learned));
        let before = model.song().track(uid).clone();
        harness.run();
        assert_eq!(sliders(&harness, "Cutoff"), 1);
        click(&mut harness, "Fold");
        assert_eq!(sliders(&harness, "Cutoff"), 0, "folded");
        click(&mut harness, "Unfold");
        assert_eq!(sliders(&harness, "Cutoff"), 1, "unfolded");
        let after = harness.state_mut().model_mut().song().track(uid);
        assert_eq!(after.module.params(), before.module.params());
        assert_eq!(after.learned, before.learned);
    }

    #[test]
    fn link_ties_the_selected_preset_to_the_current_pattern() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let uid = pad(&mut harness);
        let link = "Pad · Recall the preset as the pattern starts";
        click(&mut harness, link);
        let slot = |harness: &mut Harness<'static, App>| {
            harness
                .state_mut()
                .model_mut()
                .song()
                .track(uid)
                .pattern_presets[0]
        };
        assert_eq!(slot(&mut harness), None, "no preset to link");
        harness
            .state_mut()
            .model_mut()
            .save_user_preset(uid, "Mine");
        harness.run();
        click(&mut harness, link);
        assert_eq!(slot(&mut harness), Some(PresetId::User(0)));
        click(&mut harness, link);
        assert_eq!(slot(&mut harness), None);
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
    fn length_2_to_1_to_2_keeps_a_two_bar_note() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let uid = pad(&mut harness);
        for label in ["2 bars", "4 bars", "8 bars", "1 bar"] {
            click(&mut harness, label);
        }
        let track = harness.state_mut().model_mut().song().track(uid);
        let Some(Pattern::Astolfo(pattern)) = track.module.pattern(0) else {
            panic!("Astolfo's pattern");
        };
        assert_eq!(pattern.bars, 2);
        assert_eq!(pattern.notes[0].length, 32);
    }
}
