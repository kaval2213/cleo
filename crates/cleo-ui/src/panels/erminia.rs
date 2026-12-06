//! Erminia's panel: Pattern, Notes, then the machine's sections left to right after the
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
            ("bender", Kind::Bend),
            ("bend-dco", Kind::Knob),
            ("bend-vcf", Kind::Knob),
            ("octave", Kind::Switch),
            ("lfo-trig", Kind::Momentary),
        ],
    ),
    (
        keys::GROUP_LFO,
        &[
            ("lfo-rate", Kind::Slider),
            ("lfo-delay", Kind::Slider),
            ("lfo-mode", Kind::Switch),
        ],
    ),
    (
        keys::GROUP_DCO,
        &[
            ("range", Kind::Switch),
            ("dco-lfo", Kind::Slider),
            ("pwm", Kind::Slider),
            ("pwm-mode", Kind::Switch),
            ("pulse", Kind::Switch),
            ("saw", Kind::Switch),
            ("sub", Kind::Switch),
            ("sub-level", Kind::Slider),
            ("noise", Kind::Slider),
        ],
    ),
    (keys::GROUP_HPF, &[("hpf", Kind::Switch)]),
    (
        keys::GROUP_VCF,
        &[
            ("vcf-freq", Kind::Slider),
            ("vcf-res", Kind::Slider),
            ("vcf-env", Kind::Slider),
            ("vcf-polarity", Kind::Switch),
            ("vcf-lfo", Kind::Slider),
            ("vcf-kybd", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_VCA,
        &[("vca-mode", Kind::Switch), ("vca-level", Kind::Slider)],
    ),
    (
        keys::GROUP_ENV,
        &[
            ("attack", Kind::Slider),
            ("decay", Kind::Slider),
            ("sustain", Kind::Slider),
            ("release", Kind::Slider),
        ],
    ),
    (
        keys::GROUP_CHORUS,
        &[("chorus-1", Kind::Switch), ("chorus-2", Kind::Switch)],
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
    use crate::App;
    use crate::app::tests::{model, process};
    use crate::state::UiState;
    use crate::widgets::value_text;
    use crate::{Strings, keys};
    use cleo_engine::{Command, Control, Engine, NodeId};
    use cleo_model::FilePreferences;
    use cleo_modules::{MODULE_TYPES, ModuleState};
    use egui::{Event, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// Blocks of 256 frames past a sixteenth at 120 BPM and 48 kHz.
    const SIXTEENTH_BLOCKS: usize = 24;

    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let (model, built) = model(|song| {
            song.add(ModuleState::new("erminia").unwrap(), "Poly");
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

    fn poly(harness: &mut Harness<'static, App>) -> NodeId {
        let song = harness.state_mut().model_mut().song();
        (song.tracks.iter())
            .find(|track| track.name == "Poly")
            .unwrap()
            .uid
    }

    fn index(id: &str) -> usize {
        let erminia = MODULE_TYPES.iter().find(|t| t.id == "erminia").unwrap();
        (erminia.params.iter())
            .position(|desc| desc.id == id)
            .unwrap()
    }

    fn param(harness: &mut Harness<'static, App>, id: &str) -> f32 {
        let uid = poly(harness);
        harness
            .state_mut()
            .model_mut()
            .song()
            .track(uid)
            .module
            .params()[index(id)]
    }

    fn button(harness: &mut Harness<'static, App>, pos: Pos2, pressed: bool) {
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

    /// The entries recorded on LFO TRIG's lane.
    fn recorded(harness: &mut Harness<'static, App>) -> Vec<u8> {
        let uid = poly(harness);
        let control = Control::Param(index("lfo-trig") as u16);
        let lanes = &harness.state_mut().model_mut().song().track(uid).lanes;
        (lanes.iter())
            .find(|(held, _)| *held == control)
            .map_or_else(Vec::new, |(_, lane)| {
                lane.iter().flatten().copied().collect()
            })
    }

    #[test]
    fn lfo_trig_is_on_and_recorded_only_while_pressed() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let remote = harness.state_mut().model_mut().remote();
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        let at = (harness.get_by_role_and_label(Role::Slider, "Poly · Controller · LFO TRIG"))
            .rect()
            .center();
        button(&mut harness, at, true);
        assert_eq!(param(&mut harness, "lfo-trig"), 1.0, "on while pressed");
        sixteenth(&mut harness, &mut engine);
        sixteenth(&mut harness, &mut engine);
        let held = recorded(&mut harness);
        assert!(
            (!held.is_empty()) && (held.iter().all(|&entry| entry == 127)),
            "touched, then on: {held:?}"
        );
        button(&mut harness, at, false);
        assert_eq!(param(&mut harness, "lfo-trig"), 0.0, "off on release");
        sixteenth(&mut harness, &mut engine);
        let released = recorded(&mut harness);
        sixteenth(&mut harness, &mut engine);
        assert_eq!(recorded(&mut harness), released, "the touch ended");
    }

    #[test]
    fn bend_returns_to_the_centre_on_release() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let lever = harness.get_by_role_and_label(Role::Slider, "Poly · Controller · Bend");
        let from = lever.rect().center();
        button(&mut harness, from, true);
        harness.hover_at(from - vec2(0.0, 30.0));
        harness.run();
        assert!(param(&mut harness, "bender") > 0.2, "the drag bends up");
        button(&mut harness, from - vec2(0.0, 30.0), false);
        assert_eq!(param(&mut harness, "bender"), 0.0);
    }

    #[test]
    fn value_texts_give_a_unit_or_the_panel_s_scale() {
        let strings = Strings::english();
        let erminia = MODULE_TYPES.iter().find(|t| t.id == "erminia").unwrap();
        let text = |id: &str, value: f32| value_text(&strings, &erminia.params[index(id)], value);
        assert_eq!(text("vca-level", 0.5), "−12.0 dB");
        assert_eq!(text("vcf-freq", 0.5), "5.0");
        assert_eq!(text("bend-dco", 1.0), "+700.0 ct");
        assert_eq!(text("attack", 1.0), "3.00 s");
        assert_eq!(text("lfo-rate", 0.0), "0.300 Hz");
        assert_eq!(text("saw", 1.0), strings.get(keys::SWITCH_ON));
    }
}
