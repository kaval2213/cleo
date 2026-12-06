//! Fortuna's panel: the left deck, the crossfader, then the right deck mirrored.

use super::{Panels, group, indicator, param};
use crate::keys;
use crate::strings::Strings;
use crate::theme;
use crate::widgets::{self, Axis};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::ModuleState;
use egui::{Sense, Stroke, Ui, Vec2, vec2};
use std::f32::consts::TAU;

const PITCH_LENGTH: f32 = 96.0;
const CROSSFADER_LENGTH: f32 = 128.0;
const RECORD: f32 = 72.0;
/// The record's label in the middle, a share of its radius.
const LABEL: f32 = 0.33;

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    deck(ui, model, strings, panels, uid, 0);
    let title = strings.get(keys::FORTUNA_MIXER);
    group(ui, &title, |ui| {
        let crossfader = param(model, uid, "crossfader", &title);
        let size = vec2(CROSSFADER_LENGTH, widgets::SLIDER_WIDTH);
        widgets::slider(ui, model, strings, crossfader, Axis::Horizontal, size);
    });
    deck(ui, model, strings, panels, uid, 1);
    false
}

/// Pitch, the record, then Motor, Loop bars and the sample's name; the right deck from the
/// outside in, its pitch at the panel's edge.
fn deck(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
    deck: usize,
) {
    let (prefix, title) = match deck {
        0 => ("left", strings.get(keys::FORTUNA_LEFT_DECK)),
        _ => ("right", strings.get(keys::FORTUNA_RIGHT_DECK)),
    };
    group(ui, &title, |ui| {
        let pitch = |ui: &mut Ui, model: &mut Model| {
            let pitch = param(model, uid, &format!("{prefix}-pitch"), &title);
            let size = vec2(widgets::SLIDER_WIDTH, PITCH_LENGTH);
            widgets::slider(ui, model, strings, pitch, Axis::Vertical, size);
        };
        let controls = |ui: &mut Ui, model: &mut Model, panels: &mut Panels| {
            ui.vertical(|ui| {
                let motor = param(model, uid, &format!("{prefix}-motor"), &title);
                widgets::switch(ui, model, strings, motor);
                let loop_bars = param(model, uid, &format!("{prefix}-loop-bars"), &title);
                widgets::stepper(ui, model, strings, loop_bars);
                sample_name(ui, model, strings, panels, uid, deck);
            });
        };
        if deck == 0 {
            pitch(ui, model);
            record(ui, model, uid, prefix, deck);
            controls(ui, model, panels);
        } else {
            controls(ui, model, panels);
            record(ui, model, uid, prefix, deck);
            pitch(ui, model);
        }
    });
}

fn loaded(model: &Model, uid: NodeId, deck: usize) -> Option<u32> {
    let ModuleState::Fortuna(state) = &model.song().track(uid).module else {
        unreachable!("the panel is Fortuna's");
    };
    state.decks()[deck]
}

/// The deck's sample's name, a click asking for its properties.
fn sample_name(
    ui: &mut Ui,
    model: &Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
    deck: usize,
) {
    let sample = loaded(model, uid, deck)
        .and_then(|id| Some((id, model.song().samples.get(&id)?.name.clone())));
    match sample {
        Some((id, name)) => {
            if ui.link(name).clicked() {
                panels.properties = Some(id);
            }
        }
        None => {
            ui.add_enabled(
                false,
                egui::Label::new(strings.get(keys::FORTUNA_NO_SAMPLE)),
            );
        }
    }
}

/// The platter, and the record turned by the deck's position with a mark at its rim; an empty
/// platter without a sample.
fn record(ui: &mut Ui, model: &Model, uid: NodeId, prefix: &str, deck: usize) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(RECORD), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let (centre, radius) = (rect.center(), RECORD / 2.0);
    let visuals = ui.visuals();
    painter.circle_filled(centre, radius, visuals.widgets.inactive.bg_fill);
    let spindle = visuals.text_color();
    if loaded(model, uid, deck).is_none() {
        painter.circle_filled(centre, 2.0, spindle);
        return;
    }
    let turn = indicator(model, uid, &format!("{prefix}-turn"));
    let accent = theme::palette(ui).accent;
    painter.circle_filled(centre, radius - 2.0, visuals.extreme_bg_color);
    painter.circle_filled(centre, radius * LABEL, accent);
    painter.circle_filled(centre, 2.0, spindle);
    let angle = TAU * turn;
    let along = vec2(angle.sin(), -angle.cos());
    let mark = [
        centre + along * radius * LABEL,
        centre + along * (radius - 2.0),
    ];
    painter.line_segment(mark, Stroke::new(2.0, accent));
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::{model, process};
    use crate::state::UiState;
    use cleo_engine::{Engine, NodeId};
    use cleo_model::FilePreferences;
    use cleo_modules::{FortunaState, ModuleState};
    use egui::{Event, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    const CROSSFADER: &str = "Decks · Mixer · Crossfader";

    /// Fortuna "Decks", its left loop bars at 4.
    fn harness(engine: &mut Option<Engine>) -> (Harness<'static, App>, NodeId) {
        let mut uid = None;
        let (model, built) = model(|song| {
            let added = song.add(ModuleState::new("fortuna").unwrap(), "Decks");
            (song.track_mut(added).module).set_param(FortunaState::LOOP_BARS, 4.0);
            uid = Some(added);
        });
        *engine = Some(built);
        // The loaded values are published from the engine's first block.
        process(engine);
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

    fn crossfader(harness: &mut Harness<'static, App>, uid: NodeId) -> f32 {
        let module = &harness.state_mut().model_mut().song().track(uid).module;
        module.params()[FortunaState::CROSSFADER]
    }

    /// A press at `from` with `modifiers` held, the pointer 10 points right, the release there.
    fn drag(harness: &mut Harness<'static, App>, from: Pos2, modifiers: Modifiers) {
        let to = from + vec2(10.0, 0.0);
        harness.event(Event::ModifiersChanged(modifiers));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        harness.hover_at(from);
        harness.event(button(from, true));
        harness.run();
        harness.hover_at(to);
        harness.run();
        harness.event(button(to, false));
        harness.event(Event::ModifiersChanged(Modifiers::NONE));
        harness.run();
    }

    #[test]
    fn crossfader_press_outside_the_handle_does_not_jump() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let slider = harness
            .get_by_role_and_label(Role::Slider, CROSSFADER)
            .rect();
        drag(
            &mut harness,
            slider.left_center() + vec2(3.0, 0.0),
            Modifiers::NONE,
        );
        let value = crossfader(&mut harness, uid);
        let expected = 0.5 + 10.0 / 128.0;
        assert!(
            (value - expected).abs() < 1e-6,
            "moved from its own value, not the press's: {value}"
        );
    }

    #[test]
    fn mod_click_learns_and_does_not_move() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let slider = harness
            .get_by_role_and_label(Role::Slider, CROSSFADER)
            .rect();
        drag(&mut harness, slider.center(), Modifiers::COMMAND);
        assert_eq!(crossfader(&mut harness, uid), 0.5, "Mod+drag");
        (harness.get_by_role_and_label(Role::Slider, CROSSFADER))
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        assert_eq!(crossfader(&mut harness, uid), 0.5, "Mod+click");
        harness.get_by_label("Learn");
    }

    #[test]
    fn loop_bars_show_the_loaded_value() {
        let mut engine = None;
        let (harness, _) = harness(&mut engine);
        let shown = |label: &str| {
            let node = harness.get_by_role_and_label(Role::Slider, label);
            node.accesskit_node().value().expect("a value text")
        };
        assert_eq!(shown("Decks · Left deck · Loop bars"), "4 bars");
        assert_eq!(shown("Decks · Right deck · Loop bars"), "Off");
    }
}
