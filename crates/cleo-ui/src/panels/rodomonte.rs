//! Rodomonte's panel: Pattern, Notes, Oscillator, Amplifier, Filter, Filter envelope.

use super::{Panels, group, index, knob, param};
use crate::dialogs::note_name;
use crate::editors::step_roll::{self, ROWS, StepRoll};
use crate::strings::Strings;
use crate::{keys, widgets};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::{Pattern, PatternNotes, rodomonte_width};
use egui::{Align, Layout, Role, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};

/// The step roll's height with its modes and its value lane.
const ROLL_HEIGHT: f32 = 300.0;
const OCTAVES: u8 = 4;
const PICTURE: egui::Vec2 = vec2(40.0, 16.0);

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    let title = strings.get(keys::GROUP_PATTERN);
    group(ui, &title, |ui| {
        let chooser = widgets::Chooser::Module(uid);
        widgets::pattern_chooser(ui, model, strings, chooser, widgets::Layout::Banks);
    });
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
            wave_picture(ui, model, uid);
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

/// The current pattern's octave, the highest on top, each position named by the keys it
/// gives; pattern data, so no learn and no undo.
fn octave_switch(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let track = model.song().track(uid);
    let index = track.pattern;
    let Some(Pattern::Rodomonte(current)) = track.module.pattern(index) else {
        return;
    };
    let builder = UiBuilder::new()
        .layout(Layout::top_down_justified(Align::Min))
        .accessibility_role(Role::RadioGroup)
        .accessibility_label(strings.get(keys::PATTERN_OCTAVE));
    let chosen = ui.scope_builder(builder, |ui| {
        let mut chosen = None;
        for octave in (0..OCTAVES).rev() {
            let mut pattern = current.clone();
            pattern.octave = octave;
            let keys = pattern.keys();
            let text = format!("{}–{}", note_name(*keys.start()), note_name(*keys.end()));
            let selected = current.octave.min(OCTAVES - 1) == octave;
            if ui.selectable_label(selected, text).clicked() && !selected {
                chosen = Some(pattern);
            }
        }
        chosen
    });
    if let Some(pattern) = chosen.inner {
        model.set_pattern(uid, index, Pattern::Rodomonte(pattern));
    }
}

/// Two periods of the chosen wave at the current Width.
fn wave_picture(ui: &mut Ui, model: &Model, uid: NodeId) {
    let (rect, _) = ui.allocate_exact_size(PICTURE, Sense::hover());
    let params = model.song().track(uid).module.params();
    let pulse = params[index(model, uid, "wave")] >= 0.5;
    let w = rodomonte_width(params[index(model, uid, "width")], 0.0) as f32;
    // One period from 0 to 1, +1 at its start.
    let period = if pulse {
        [(0.0, 1.0), (w, 1.0), (w, -1.0), (1.0, -1.0), (1.0, 1.0)]
    } else {
        let fall = 2.0 + 4.0 * w;
        [
            (0.0, 1.0),
            (w, 1.0 - fall * w),
            (w, 1.0),
            (1.0, 1.0 - fall * (1.0 - w)),
            (1.0, 1.0),
        ]
    };
    let low = period.iter().map(|&(_, y)| y).fold(1.0, f32::min);
    let points = (0..2)
        .flat_map(|repeat| period.map(|(x, y)| (x + repeat as f32, y)))
        .map(|(x, y)| {
            let across = rect.left() + rect.width() * x / 2.0;
            let up = (y - low) / (1.0 - low);
            pos2(across, rect.bottom() - rect.height() * up)
        })
        .collect();
    let stroke = Stroke::new(1.0, ui.visuals().text_color());
    ui.painter().add(Shape::line(points, stroke));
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
