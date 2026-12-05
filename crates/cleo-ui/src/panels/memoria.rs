//! Memoria's panel: Record, then Takes.

use super::{Panels, group, indicator, param};
use crate::editors::overviews::Overviews;
use crate::editors::take_view;
use crate::strings::Strings;
use crate::widgets::{self, Lit};
use crate::{connections, keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::{Popup, PopupCloseBehavior, Ui};

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    overviews: &Overviews,
    uid: NodeId,
) -> bool {
    let title = strings.get(keys::GROUP_RECORD);
    group(ui, &title, |ui| {
        let lit = match indicator(model, uid, "recording") {
            1.0 => Lit::Blinking,
            2.0 => Lit::On,
            _ => Lit::Off,
        };
        let rec = param(model, uid, "rec", &title);
        widgets::switch_lit(ui, model, strings, rec, Some(lit));
        for id in ["thru", "mode"] {
            widgets::switch(ui, model, strings, param(model, uid, id, &title));
        }
        let input = ui.button(strings.get(keys::MEMORIA_INPUT));
        Popup::from_toggle_button_response(&input)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| connections::module_inputs(ui, strings, model, uid));
    });
    group(ui, &strings.get(keys::GROUP_TAKES), |ui| {
        let view = panels.take_views.entry(uid).or_default();
        panels.owner_taken =
            take_view::show(ui, strings, view, &mut panels.drops, model, overviews, uid);
    });
    false
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::model;
    use crate::browser::tests::{Dropped, TempDir, write_wav};
    use crate::state::UiState;
    use cleo_engine::{Engine, NodeId};
    use cleo_model::FilePreferences;
    use cleo_model::clipboard::Owner;
    use cleo_model::undo;
    use cleo_module::{Depth, SampleData, Samples};
    use cleo_modules::{MemoriaEntry, MemoriaState, ModuleState};
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::sync::Arc;
    use std::time::Duration;

    /// The tracks Probe and a Memoria "Voice" whose take fills bar 1.
    fn harness(engine: &mut Option<Engine>) -> (Harness<'static, App>, NodeId) {
        let mut uid = None;
        let (model, built) = model(|song| {
            let added = song.add(ModuleState::new("memoria").unwrap(), "Voice");
            let channels = vec![vec![0.5_f32; 1000].into()];
            let data = SampleData::new(48000.0, Depth::Float, Samples::F32(channels.into()));
            let take = song.create_sample("Take", data);
            let ModuleState::Memoria(state) = &mut song.track_mut(added).module else {
                unreachable!("added above");
            };
            state.place_take(take, 16, 16);
            uid = Some(added);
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
        (harness, uid.unwrap())
    }

    fn button(harness: &mut Harness<'static, App>, pos: Pos2, pressed: bool) {
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.run();
    }

    fn score(harness: &mut Harness<'static, App>, uid: NodeId) -> MemoriaState {
        let module = &harness.state_mut().model_mut().song().track(uid).module;
        let ModuleState::Memoria(state) = module else {
            unreachable!("the track is Memoria's");
        };
        state.clone()
    }

    #[test]
    fn dropped_files_land_in_turn_as_one_undo_step() {
        let dir = TempDir::new();
        let names = ["one.wav", "bad.wav", "two.wav", "three.wav"];
        let seconds = [0.5, 0.0, 1.0, 0.25];
        for (name, seconds) in names.iter().zip(seconds) {
            write_wav(&dir.0.join(name), 0.0, seconds);
        }
        std::fs::write(dir.0.join("bad.wav"), b"not audio").unwrap();
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let view = (harness.get_by_role_and_label(Role::Canvas, "Take view")).rect();
        // Bar 3, sixteenth 32: 96 points a bar, the lanes 8 points under the strip.
        harness.hover_at(view.left_top() + vec2(193.0, 30.0));
        let files = names.iter().map(|name| Dropped(dir.0.join(name)));
        let input = harness.input_mut();
        input
            .dropped_files
            .extend(files.map(|file| Arc::new(file) as _));
        for _ in 0..400 {
            harness.step();
            let model = harness.state_mut().model_mut();
            if model.undo_name().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let model = harness.state_mut().model_mut();
        let name = model.undo_name().expect("the drop's step");
        assert_eq!((name.key, name.count), (undo::DROP_SAMPLES, Some(3)));
        let tempo = f64::from(model.song().transport.timeline.tempo);
        let steps = |seconds: f64| (4.0 * seconds * tempo / 60.0) as u32;
        let samples = &model.song().samples;
        let id = |name: &str| {
            let stem = name.trim_end_matches(".wav");
            (samples.iter())
                .find_map(|(&id, sample)| (sample.name == stem).then_some(id))
                .expect("imported")
        };
        assert_eq!(
            samples.len(),
            4,
            "the take and three files, the bad one not added"
        );
        let mut expected = Vec::new();
        for (name, seconds) in [("one", 0.5), ("two", 1.0), ("three", 0.25)] {
            let take = id(name);
            expected.extend((0..steps(seconds)).map(|step| Some(MemoriaEntry { take, step })));
        }
        let state = score(&mut harness, uid);
        let placed = state.steps(32..32 + expected.len() as u32 + 1).0;
        assert_eq!(&placed[..expected.len()], expected, "one after the other");
        assert_eq!(placed[expected.len()], None, "nothing after the last");
        harness.run();
        harness.get_by_label_contains("bad.wav");

        harness.state_mut().model_mut().undo();
        let state = score(&mut harness, uid);
        assert!(
            state.steps(32..64).0.iter().all(Option::is_none),
            "one step undoes all"
        );
    }

    /// Presses at `from`, drags to `to`, presses Escape there when `cancel`, and releases.
    fn drag(harness: &mut Harness<'static, App>, from: Pos2, to: Pos2, cancel: bool) {
        harness.hover_at(from);
        button(harness, from, true);
        harness.hover_at(from + vec2(10.0, 0.0));
        harness.run();
        harness.hover_at(to);
        harness.run();
        if cancel {
            harness.key_press(Key::Escape);
            harness.run();
        }
        button(harness, to, false);
    }

    #[test]
    fn drag_out_makes_a_sample_only_on_drop() {
        let mut engine = None;
        let (mut harness, _) = harness(&mut engine);
        let view = (harness.get_by_role_and_label(Role::Canvas, "Take view")).rect();
        let browser = harness.get_by_label("Filter").rect().center();
        // Four bars shown: 96 points a bar, the lanes 8 points under the strip; bar 2's first
        // half selected.
        let at = |x: f32| view.left_top() + vec2(x, 30.0);
        drag(&mut harness, at(96.0), at(144.0), false);
        let samples = |harness: &mut Harness<'static, App>| {
            harness.state_mut().model_mut().song().samples.len()
        };
        drag(&mut harness, at(120.0), browser, true);
        assert_eq!(samples(&mut harness), 1, "a cancelled drag adds none");
        drag(&mut harness, at(120.0), at(300.0), false);
        assert_eq!(samples(&mut harness), 1, "a drop on its own view adds none");
        drag(&mut harness, at(120.0), browser, false);
        let song = harness.state_mut().model_mut().song();
        assert_eq!(song.samples.len(), 2, "a drop on the browser adds one");
        let data = &song.samples.last_key_value().unwrap().1.data;
        assert_eq!(
            (data.fs(), data.depth(), data.frames()),
            (48000.0, Depth::Float, 500),
            "the take's half at its rate, 32-bit float",
        );
    }

    #[test]
    fn a_press_on_the_take_view_owns_the_clipboard_for_delete() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let view = (harness.get_by_role_and_label(Role::Canvas, "Take view")).rect();
        // Four bars shown: 96 points a bar, the lanes 8 points under the strip.
        let (from, to) = (
            view.left_top() + vec2(96.0, 30.0),
            view.left_top() + vec2(144.0, 30.0),
        );
        harness.hover_at(from);
        button(&mut harness, from, true);
        harness.hover_at(from + vec2(10.0, 0.0));
        harness.run();
        harness.hover_at(to);
        harness.run();
        button(&mut harness, to, false);
        assert_eq!(
            harness.state_mut().model_mut().owner(),
            Some(Owner::Takes(uid))
        );
        harness.key_press(Key::Delete);
        harness.run();
        let state = score(&mut harness, uid);
        let entries = &state.score[&1];
        assert!(
            entries[..8].iter().all(Option::is_none),
            "the selected steps cleared"
        );
        assert!(entries[8..].iter().all(Option::is_some), "the others kept");
        let model = harness.state_mut().model_mut();
        assert_eq!(
            model.undo_name().map(|name| name.key),
            Some(undo::DELETE_STEPS)
        );

        let input = harness.get_by_role_and_label(Role::Button, "Input").rect();
        button(&mut harness, input.center(), true);
        button(&mut harness, input.center(), false);
        let app = harness.state_mut();
        assert_eq!(
            app.model_mut().owner(),
            Some(Owner::Module(uid)),
            "a press elsewhere"
        );
    }
}
