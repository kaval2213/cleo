//! The circuit synthesizers' panel rules: a pot is a knob, a slider on the machine a vertical
//! slider, a switch of up to five positions a row of segments and of more a selector, an on and
//! off button a switch with its LED, a momentary button on only while pressed, the bender a
//! lever back at its centre on release, a patch-panel input a selector marking its normal, a lamp
//! an LED lit by the module's indicator; the tunings the machine does not store are small knobs
//! in the module's header.

use super::{casella, column, group, indicator, knob, named, param, slider};
use crate::strings::Strings;
use crate::widgets::{self, Lit, Param, Size, count};
use cleo_engine::{Control, NodeId};
use cleo_model::Model;
use cleo_module::{ParamDesc, Steps};
use egui::{Ui, vec2};

/// A slider's length on the panel.
const SLIDER_LENGTH: f32 = 64.0;
/// The most positions a switch of segments shows; more make a selector.
const SEGMENTS: usize = 5;

/// How a control of the machine's panel is drawn.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Knob,
    Slider,
    /// A switch of segments, a selector or an on and off button, by its steps.
    Switch,
    Momentary,
    Bend,
    /// A knob with an LED beside it, out where the knob's shown value is 0: its dead zone.
    CentreLed,
    /// A patch-panel input's selector: position 0 its normal, any other a patched source.
    Patch,
    /// An LED named by this key, lit while the module's indicator of the entry's id is above 0.5.
    Lamp(&'static str),
}

/// A group titled `title` holding the module's parameters (a lamp's indicator) of these ids,
/// each drawn by its kind.
pub(super) fn controls(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    title: &str,
    controls: &[(&str, Kind)],
) {
    group(ui, title, |ui| {
        for &(id, kind) in controls {
            if let Kind::Lamp(name) = kind {
                lamp(ui, strings, indicator(model, uid, id), name);
            } else {
                control(ui, model, strings, uid, param(model, uid, id, title), kind);
            }
        }
    });
}

fn control(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    param: Param<'_>,
    kind: Kind,
) {
    match kind {
        Kind::Knob => knob(ui, model, strings, param),
        Kind::Slider => slider(ui, model, strings, param, SLIDER_LENGTH),
        Kind::Switch => {
            let desc = widgets::desc_of(model.song(), param.strip, param.control);
            let positions = count(desc).expect("a switch's parameter has steps");
            ui.vertical(|ui| match desc.steps {
                Steps::Labels(_) if positions > SEGMENTS => {
                    named(ui, model, strings, param, widgets::selector)
                }
                Steps::Labels(_) => named(ui, model, strings, param, widgets::switch),
                _ => widgets::switch(ui, model, strings, param),
            });
        }
        Kind::Momentary => {
            widgets::momentary(ui, model, strings, param);
        }
        Kind::Bend => column(ui, model, strings, param, |ui, model| {
            let size = vec2(widgets::SLIDER_WIDTH, SLIDER_LENGTH);
            widgets::bend(ui, model, strings, param, size);
        }),
        Kind::CentreLed => {
            knob(ui, model, strings, param);
            let desc = widgets::desc_of(model.song(), param.strip, param.control);
            let value = widgets::song_value(model, param.strip, param.control);
            widgets::led(
                ui,
                if off_centre(desc, value) {
                    Lit::On
                } else {
                    Lit::Off
                },
            );
        }
        Kind::Patch => {
            let Control::Param(index) = param.control else {
                unreachable!("a patch input is a module parameter")
            };
            let (hidden, taken_by) = if model.song().track(uid).module.module_type().id == "casella"
            {
                casella::patch_rules(model, strings, uid, usize::from(index))
            } else {
                (Vec::new(), None)
            };
            ui.vertical(|ui| {
                ui.add_enabled_ui(taken_by.is_none(), |ui| {
                    let patch = |ui: &mut Ui, model: &mut Model, strings: &Strings, param| {
                        widgets::patch(ui, model, strings, param, &hidden)
                    };
                    let shown = named(ui, model, strings, param, patch);
                    if let Some(text) = taken_by {
                        shown.on_disabled_hover_text(text);
                    }
                });
            });
        }
        Kind::Lamp(_) => unreachable!("a lamp has no parameter"),
    }
}

/// An LED over its name, lit while `value` is above 0.5; repainted each frame, since the engine
/// lights it with no input.
fn lamp(ui: &mut Ui, strings: &Strings, value: f32, name: &str) {
    ui.ctx().request_repaint_after(widgets::FRAME);
    ui.vertical_centered(|ui| {
        widgets::led(ui, if value > 0.5 { Lit::On } else { Lit::Off });
        ui.label(strings.get(name));
    });
}

/// Whether a `Kind::CentreLed` knob at `value` is out of its dead zone.
pub(super) fn off_centre(desc: &ParamDesc, value: f32) -> bool {
    let shown = desc.shown.expect("a centred knob shows its value");
    shown(value) != 0.0
}

/// The module's controls a preset leaves out, each a 24-point knob (a switch of segments for two
/// steps) after its name, in their order in the header's right-to-left row.
pub(crate) fn module_controls(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let module = &model.song().track(uid).module;
    let params = module.module_type().params;
    for &id in module.module_controls().iter().rev() {
        let index = (params.iter().position(|desc| desc.id == id))
            .unwrap_or_else(|| panic!("a module control {id}"));
        let param = Param::module(uid, index, None);
        if count(&params[index]) == Some(2) {
            widgets::switch(ui, model, strings, param);
        } else {
            widgets::knob(ui, model, strings, param, Size::Small);
        }
        ui.label(strings.get(params[index].name));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use crate::App;
    use crate::app::tests::{model, process};
    use crate::state::UiState;
    use cleo_engine::{Command, Control, Engine, NodeId};
    use cleo_model::FilePreferences;
    use cleo_modules::{MODULE_TYPES, ModuleState};
    use egui::{Event, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// The track holding the module under test.
    pub(in crate::panels) const TRACK: &str = "Synth";
    /// Blocks of 256 frames past a sixteenth at 120 BPM and 48 kHz.
    const SIXTEENTH_BLOCKS: usize = 24;

    /// The app with one track of `module`, its engine in `engine`.
    pub(in crate::panels) fn harness(
        engine: &mut Option<Engine>,
        module: &str,
    ) -> Harness<'static, App> {
        let (model, built) = model(|song| {
            song.add(ModuleState::new(module).unwrap(), TRACK);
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

    fn track(harness: &mut Harness<'static, App>) -> NodeId {
        let song = harness.state_mut().model_mut().song();
        (song.tracks.iter())
            .find(|track| track.name == TRACK)
            .unwrap()
            .uid
    }

    pub(in crate::panels) fn index(module: &str, id: &str) -> usize {
        let module_type = MODULE_TYPES.iter().find(|t| t.id == module).unwrap();
        (module_type.params.iter())
            .position(|desc| desc.id == id)
            .unwrap()
    }

    pub(in crate::panels) fn param(
        harness: &mut Harness<'static, App>,
        module: &str,
        id: &str,
    ) -> f32 {
        let uid = track(harness);
        harness
            .state_mut()
            .model_mut()
            .song()
            .track(uid)
            .module
            .params()[index(module, id)]
    }

    pub(in crate::panels) fn button(harness: &mut Harness<'static, App>, pos: Pos2, pressed: bool) {
        harness.hover_at(pos);
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.run();
    }

    /// The engine past a sixteenth, its recorded entries in the song.
    fn sixteenth(harness: &mut Harness<'static, App>, engine: &mut Option<Engine>) {
        for _ in 0..SIXTEENTH_BLOCKS {
            process(engine);
        }
        harness.run();
    }

    /// The entries recorded on the lane of `module`'s `id`.
    fn recorded(harness: &mut Harness<'static, App>, module: &str, id: &str) -> Vec<u8> {
        let uid = track(harness);
        let control = Control::Param(index(module, id) as u16);
        let lanes = &harness.state_mut().model_mut().song().track(uid).lanes;
        (lanes.iter())
            .find(|(held, _)| *held == control)
            .map_or_else(Vec::new, |(_, lane)| {
                lane.iter().flatten().copied().collect()
            })
    }

    /// The momentary `id` of `module`, labelled `label` in the Controller group: on and recorded
    /// while pressed, off and no more entries after release.
    pub(in crate::panels) fn momentary_is_on_and_recorded_only_while_pressed(
        module: &str,
        id: &str,
        label: &str,
    ) {
        let mut engine = None;
        let mut harness = harness(&mut engine, module);
        let remote = harness.state_mut().model_mut().remote();
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        let label = format!("{TRACK} · Controller · {label}");
        let at = (harness.get_by_role_and_label(Role::Slider, &label))
            .rect()
            .center();
        button(&mut harness, at, true);
        assert_eq!(param(&mut harness, module, id), 1.0, "on while pressed");
        sixteenth(&mut harness, &mut engine);
        sixteenth(&mut harness, &mut engine);
        let held = recorded(&mut harness, module, id);
        assert!(
            (!held.is_empty()) && (held.iter().all(|&entry| entry == 127)),
            "touched, then on: {held:?}"
        );
        button(&mut harness, at, false);
        assert_eq!(param(&mut harness, module, id), 0.0, "off on release");
        sixteenth(&mut harness, &mut engine);
        let released = recorded(&mut harness, module, id);
        sixteenth(&mut harness, &mut engine);
        assert_eq!(
            recorded(&mut harness, module, id),
            released,
            "the touch ended"
        );
    }
}
