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
        panels.owner_taken = take_view::show(ui, strings, view, model, overviews, uid);
    });
    false
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::model;
    use crate::state::UiState;
    use cleo_engine::{Engine, NodeId};
    use cleo_model::FilePreferences;
    use cleo_model::clipboard::Owner;
    use cleo_model::undo;
    use cleo_module::{Depth, SampleData, Samples};
    use cleo_modules::{MemoriaState, ModuleState};
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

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
