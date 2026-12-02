//! Rodomonte's panel: Pattern, Notes, Oscillator, Amplifier, Filter, Filter envelope.

use super::{
    Panels, ROLL_HEIGHT, group, index, knob, octave_switch, param, pattern_group, wave_picture,
};
use crate::editors::step_roll::{self, ROWS, StepRoll};
use crate::strings::Strings;
use crate::{keys, widgets};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::rodomonte_width;
use egui::Ui;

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
    let title = strings.get(keys::GROUP_OSCILLATOR);
    group(ui, &title, |ui| {
        ui.vertical(|ui| {
            widgets::switch(ui, model, strings, param(model, uid, "wave", &title));
            let params = model.song().track(uid).module.params();
            let pulse = params[index(model, uid, "wave")] >= 0.5;
            let width = rodomonte_width(params[index(model, uid, "width")], 0.0);
            wave_picture(ui, pulse, width as f32);
        });
        knob(ui, model, strings, param(model, uid, "width", &title));
    });
    for (key, ids) in [
        (keys::GROUP_AMPLIFIER, &["attack", "decay"][..]),
        (keys::GROUP_FILTER, &["cutoff", "resonance"]),
        (
            keys::GROUP_FILTER_ENVELOPE,
            &["amount", "mod-attack", "mod-decay"],
        ),
    ] {
        let title = strings.get(key);
        group(ui, &title, |ui| {
            for id in ids {
                knob(ui, model, strings, param(model, uid, id, &title));
            }
        });
    }
    piano_roll
}

#[cfg(test)]
mod tests {
    use crate::app::tests::model;
    use crate::state::UiState;
    use crate::{App, Tab};
    use cleo_engine::Engine;
    use cleo_model::FilePreferences;
    use cleo_modules::{ModuleState, Pattern};
    use egui::{Event, Modifiers, PointerButton, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// A Rodomonte track "Bass", the bottom panel hidden.
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let (model, built) = model(|song| {
            song.add(ModuleState::new("rodomonte").unwrap(), "Bass");
        });
        *engine = Some(built);
        let preferences = FilePreferences {
            tempo: 120,
            autoplay: false,
            save_mode: None,
        };
        let mut state = UiState::default();
        state.bottom.shown = false;
        state.rack.size = 1400.0;
        let mut harness = Harness::builder()
            .with_size(vec2(1600.0, 1200.0))
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, preferences, state));
        harness.run();
        harness
    }

    #[test]
    fn octave_switch_names_each_position_by_its_keys() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        for (octave, text) in ["C0–C3", "C1–C4", "C2–C5", "C3–C6"].into_iter().enumerate() {
            harness.get_by_label(text).click();
            harness.run();
            let song = harness.state_mut().model_mut().song();
            let track = song
                .tracks
                .iter()
                .find(|track| track.name == "Bass")
                .unwrap();
            let Some(Pattern::Rodomonte(pattern)) = track.module.pattern(track.pattern) else {
                panic!("Rodomonte's pattern");
            };
            assert_eq!(usize::from(pattern.octave), octave, "{text}");
        }
    }

    #[test]
    fn shift_click_shows_the_pattern_in_the_piano_roll() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let pos = harness
            .get_by_role_and_label(Role::Grid, "Step roll")
            .rect()
            .center();
        harness.hover_at(pos);
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::SHIFT,
            };
            harness.event_modifiers(event, Modifiers::SHIFT);
            harness.run();
        }
        let state = harness.state().state();
        assert_eq!(state.tab, Tab::PianoRoll);
        assert!(state.bottom.shown);
    }
}
