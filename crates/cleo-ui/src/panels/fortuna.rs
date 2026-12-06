//! Fortuna's panel: the left deck, the crossfader, then the right deck mirrored.

use super::{Panels, group, indicator, param};
use crate::editors::drops::{self, Drops, Place};
use crate::keys;
use crate::strings::Strings;
use crate::theme;
use crate::widgets::{self, Axis};
use cleo_engine::{Command, Control, NodeId, StripId};
use cleo_model::Model;
use cleo_modules::{FortunaState, ModuleState};
use egui::accesskit::Action;
use egui::{PointerButton, Response, Sense, Stroke, Ui, Vec2, WidgetInfo, vec2};
use std::f32::consts::TAU;

/// Each deck's parameters' and indicators' id prefix.
const PREFIX: [&str; 2] = ["left", "right"];
const PITCH_LENGTH: f32 = 96.0;
const CROSSFADER_LENGTH: f32 = 128.0;
const RECORD: f32 = 72.0;
/// The record's label in the middle, a share of its radius.
const LABEL: f32 = 0.33;
/// Points dragged up a turn of the record.
const POINTS_A_TURN: f64 = 500.0;
/// The crossfader's move a point dragged right on a record.
const CROSSFADER_A_POINT: f32 = 0.01;

/// The hand on a record between frames: the points dragged since the press and the
/// crossfader's value at it.
#[derive(Clone, Copy)]
struct Grab {
    moved: Vec2,
    crossfader: f32,
}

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
    let prefix = PREFIX[deck];
    let title = match deck {
        0 => strings.get(keys::FORTUNA_LEFT_DECK),
        _ => strings.get(keys::FORTUNA_RIGHT_DECK),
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
            record(ui, model, strings, &mut panels.drops, uid, &title, deck);
            controls(ui, model, panels);
        } else {
            controls(ui, model, panels);
            record(ui, model, strings, &mut panels.drops, uid, &title, deck);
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

/// The deck's record: a press grabs it, a drag up turns it and right moves the crossfader, the
/// release lets go of both; Mod+click learns its turntable; the first file or browser entry
/// dropped on it loads the deck. To AccessKit a slider of the deck's position in seconds, a
/// step a point of a drag.
fn record(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    drops: &mut Drops,
    uid: NodeId,
    title: &str,
    deck: usize,
) {
    let prefix = PREFIX[deck];
    let turntable = param(model, uid, &format!("{prefix}-turntable"), title);
    let learning = widgets::learning(ui);
    let (_, response) = ui.allocate_exact_size(Vec2::splat(RECORD), Sense::click_and_drag());
    let held = hand(ui, model, &response, uid, deck, learning);
    if let Some((mut files, _, true)) = drops::dragged_files(ui, response.rect) {
        files.truncate(1);
        drops.drop(uid, Place::Deck(deck), files);
    }
    let steps = ui.input(|input| {
        input.num_accesskit_action_requests(response.id, Action::Increment) as f64
            - input.num_accesskit_action_requests(response.id, Action::Decrement) as f64
    });
    if steps != 0.0 {
        // A turn by the hand that lets go at once.
        for turns in [Some(steps / POINTS_A_TURN), None] {
            let edit = FortunaState::hand(deck, turns);
            model.remote().send(Command::Edit { node: uid, edit });
        }
    }
    let position = indicator(model, uid, &format!("{prefix}-position"));
    let label = widgets::param_label(model, strings, turntable);
    response.widget_info(|| WidgetInfo::slider(true, f64::from(position), &label));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
    });
    widgets::learn_popup(ui, model, strings, &response, turntable, learning);
    if ui.is_rect_visible(response.rect) {
        draw(ui, model, &response, uid, prefix, deck, held);
    }
}

/// The press holds the turntable and the crossfader and grabs the record, the drag moves
/// both from where they were, the release lets go of what the press took; whether the hand
/// holds the record.
fn hand(
    ui: &Ui,
    model: &mut Model,
    response: &Response,
    uid: NodeId,
    deck: usize,
    learning: bool,
) -> bool {
    let id = response.id;
    let strip = StripId::Node(uid);
    let turntable = Control::Param((FortunaState::TURNTABLE + deck) as u16);
    let crossfader = Control::Param(FortunaState::CROSSFADER as u16);
    let pressed = response.is_pointer_button_down_on()
        && ui.input(|input| input.pointer.button_down(PointerButton::Primary));
    let mut grab: Option<Grab> = ui.data(|data| data.get_temp(id)).flatten();
    let mut turns = None;
    match grab {
        None if pressed && !learning => {
            model.touch(strip, turntable, true);
            model.touch(strip, crossfader, true);
            let at = model.song().track(uid).module.params()[FortunaState::CROSSFADER];
            grab = Some(Grab {
                moved: Vec2::ZERO,
                crossfader: at,
            });
            turns = Some(Some(0.0));
        }
        Some(_) if !pressed => {
            model.touch(strip, turntable, false);
            model.touch(strip, crossfader, false);
            grab = None;
            turns = Some(None);
        }
        _ => {}
    }
    if let Some(grab) = &mut grab {
        let delta = ui.input(|input| input.pointer.delta());
        grab.moved += delta;
        if delta.y != 0.0 {
            turns = Some(Some(f64::from(-grab.moved.y) / POINTS_A_TURN));
        }
        if delta.x != 0.0 {
            let value = grab.crossfader + CROSSFADER_A_POINT * grab.moved.x;
            model.set_param(uid, FortunaState::CROSSFADER, value);
        }
    }
    if let Some(turns) = turns {
        let edit = FortunaState::hand(deck, turns);
        model.remote().send(Command::Edit { node: uid, edit });
    }
    ui.data_mut(|data| data.insert_temp(id, grab));
    grab.is_some()
}

/// The platter, and the record turned by the deck's position with a mark at its rim, the
/// hand's grip at its edge while held; an empty platter without a sample.
fn draw(
    ui: &Ui,
    model: &Model,
    response: &Response,
    uid: NodeId,
    prefix: &str,
    deck: usize,
    held: bool,
) {
    let rect = response.rect;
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
    if held {
        let grip = Stroke::new(2.0, visuals.widgets.active.fg_stroke.color);
        painter.circle_stroke(centre, radius - 1.0, grip);
    }
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::{model, process};
    use crate::browser::tests::{Dropped, TempDir, write_wav};
    use crate::state::UiState;
    use cleo_engine::{Control, Engine, NodeId};
    use cleo_model::{FilePreferences, undo};
    use cleo_modules::{FortunaState, ModuleState};
    use egui::{Event, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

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

    fn record(deck: &str) -> String {
        format!("Decks · {deck} deck · {deck} turntable")
    }

    #[test]
    fn learn_names_the_three_controls() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        harness.get_by_role_and_label(Role::Slider, CROSSFADER);
        for (deck, name) in [(0, "Left"), (1, "Right")] {
            (harness.get_by_role_and_label(Role::Slider, &record(name)))
                .click_modifiers(Modifiers::COMMAND);
            harness.run();
            harness.get_by_label("On").click();
            harness.run();
            harness.key_press(egui::Key::Escape);
            harness.run();
            let learned = &harness.state_mut().model_mut().song().track(uid).learned;
            let control = Control::Param((FortunaState::TURNTABLE + deck) as u16);
            assert_eq!(learned.last().map(|l| l.control), Some(control), "{name}");
        }
    }

    #[test]
    fn release_lets_go_only_of_its_press() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let centre = (harness.get_by_role_and_label(Role::Slider, &record("Left")))
            .rect()
            .center();
        drag(&mut harness, centre, Modifiers::NONE);
        let moved = crossfader(&mut harness, uid);
        assert!((moved - 0.6).abs() < 1e-6, "the drag's right part: {moved}");
        let motor = (harness.get_by_label("Decks · Left deck · Motor"))
            .rect()
            .center();
        drag(&mut harness, motor, Modifiers::NONE);
        assert_eq!(crossfader(&mut harness, uid), moved);
    }

    fn decks(harness: &mut Harness<'static, App>, uid: NodeId) -> [Option<String>; 2] {
        let song = harness.state_mut().model_mut().song();
        let ModuleState::Fortuna(state) = &song.track(uid).module else {
            unreachable!("the track is Fortuna's");
        };
        state
            .decks()
            .map(|id| Some(song.samples[&id?].name.clone()))
    }

    /// Drops the files on the deck's record and waits until `done`.
    fn drop_on(
        harness: &mut Harness<'static, App>,
        deck: &str,
        files: &[PathBuf],
        done: impl Fn(&mut Harness<'static, App>) -> bool,
    ) {
        let centre = (harness.get_by_role_and_label(Role::Slider, &record(deck)))
            .rect()
            .center();
        harness.hover_at(centre);
        let files = files
            .iter()
            .map(|file| Arc::new(Dropped(file.clone())) as _);
        harness.input_mut().dropped_files.extend(files);
        for _ in 0..200 {
            harness.step();
            if done(harness) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        harness.run();
    }

    #[test]
    fn dropped_file_loads_the_deck_it_falls_on() {
        let dir = TempDir::new();
        for name in ["one.wav", "two.wav"] {
            write_wav(&dir.0.join(name), 0.0, 0.25);
        }
        std::fs::write(dir.0.join("bad.wav"), b"not audio").unwrap();
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let shown = |harness: &mut Harness<'static, App>| {
            harness.query_by_label_contains("bad.wav").is_some()
        };
        drop_on(&mut harness, "Right", &[dir.0.join("bad.wav")], shown);
        assert_eq!(decks(&mut harness, uid), [None, None]);
        harness.get_by_label_contains("bad.wav");

        let files = [dir.0.join("one.wav"), dir.0.join("two.wav")];
        let loaded = |harness: &mut Harness<'static, App>| decks(harness, uid) != [None, None];
        drop_on(&mut harness, "Right", &files, loaded);
        assert_eq!(
            decks(&mut harness, uid),
            [None, Some("one".into())],
            "the first"
        );
        let model = harness.state_mut().model_mut();
        assert_eq!(model.undo_name().unwrap().key, undo::LOAD_RIGHT_DECK);
        model.undo();
        assert_eq!(decks(&mut harness, uid), [None, None]);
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
