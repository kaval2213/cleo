//! Angelica's panel: Pattern, Chords, Oscillators, Amplifier, Filter, Filter envelope.

use super::{Panels, group, index, knob, param, pattern_group, wave_picture};
use crate::dialogs::note_name;
use crate::editors::chord_steps;
use crate::strings::Strings;
use crate::{keys, widgets};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::{ANGELICA_TRANSPOSE, AngelicaPattern, Pattern, angelica_width};
use egui::{Slider, Ui};

/// The transpose slider's length: the chord steps' height.
const TRANSPOSE_LENGTH: f32 = 80.0;

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    pattern_group(ui, model, strings, uid);
    let steps = panels.chord_steps.entry(uid).or_default();
    let piano_roll = group(ui, &strings.get(keys::GROUP_CHORDS), |ui| {
        transpose(ui, model, strings, uid);
        chord_steps::show(ui, strings, steps, model, uid)
    });
    let title = strings.get(keys::GROUP_OSCILLATORS);
    group(ui, &title, |ui| {
        ui.vertical(|ui| {
            widgets::switch(ui, model, strings, param(model, uid, "wave", &title));
            let params = model.song().track(uid).module.params();
            let pulse = params[index(model, uid, "wave")] >= 0.5;
            let width = angelica_width(params[index(model, uid, "width")], pulse);
            wave_picture(ui, pulse, width as f32);
        });
        knob(ui, model, strings, param(model, uid, "width", &title));
    });
    for (key, ids) in [
        (keys::GROUP_AMPLIFIER, &["decay", "release"][..]),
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

/// The current pattern's lowest key, which its chords fold into, one key a step; pattern data, so
/// no learn and no undo.
fn transpose(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let track = model.song().track(uid);
    let index = track.pattern;
    let Some(Pattern::Angelica(current)) = track.module.pattern(index) else {
        return;
    };
    let mut key = current
        .transpose
        .clamp(*ANGELICA_TRANSPOSE.start(), *ANGELICA_TRANSPOSE.end());
    ui.spacing_mut().slider_width = TRANSPOSE_LENGTH;
    let slider = Slider::new(&mut key, ANGELICA_TRANSPOSE)
        .vertical()
        .integer()
        .custom_formatter(|key, _| note_name(key as u8))
        .text(strings.get(keys::PATTERN_TRANSPOSE));
    if (ui.add(slider).changed()) && (key != current.transpose) {
        let pattern = AngelicaPattern {
            transpose: key,
            ..current
        };
        model.set_pattern(uid, index, Pattern::Angelica(pattern));
    }
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::model;
    use crate::state::UiState;
    use cleo_engine::Engine;
    use cleo_model::FilePreferences;
    use cleo_modules::{AngelicaPattern, ModuleState, Pattern};
    use egui::{Key, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// An Angelica track "Chords", its current pattern transposed to key 24.
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let (model, built) = model(|song| {
            let mut module = ModuleState::new("angelica").unwrap();
            let low = AngelicaPattern {
                transpose: 24,
                ..AngelicaPattern::default()
            };
            module.set_pattern(0, Pattern::Angelica(low));
            song.add(module, "Chords");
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

    fn transpose(harness: &mut Harness<'static, App>) -> u8 {
        let song = harness.state_mut().model_mut().song();
        let track = (song.tracks.iter())
            .find(|track| track.name == "Chords")
            .unwrap();
        let Some(Pattern::Angelica(pattern)) = track.module.pattern(track.pattern) else {
            panic!("Angelica's pattern");
        };
        pattern.transpose
    }

    #[test]
    fn transpose_steps_through_keys_24_to_96_one_key_a_step() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        harness
            .get_by_role_and_label(Role::Slider, "Transpose")
            .focus();
        harness.run();
        let mut keys = vec![transpose(&mut harness)];
        for _ in 0..80 {
            harness.key_press(Key::ArrowUp);
            harness.run();
            keys.push(transpose(&mut harness));
        }
        let mut stepped: Vec<u8> = (24..=96).collect();
        stepped.resize(81, 96);
        assert_eq!(keys, stepped);
    }
}
