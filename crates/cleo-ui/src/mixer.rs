//! The mixer: a strip per track in the song's order, then the master, scrolled sideways.

use crate::keys;
use crate::strings::Strings;
use crate::theme;
use crate::widgets::{self, Axis, METER_RANGE, Param, Size};
use cleo_engine::{Band, Control, NodeId, SendSettings, StripControl, StripId};
use cleo_model::{Error, Model};
use cleo_module::Kind;
use egui::{
    Align, Button, ComboBox, Layout, Response, ScrollArea, Sense, Stroke, Ui, UiBuilder, vec2,
};

const WIDTH: f32 = 72.0;
const VOLUME_LENGTH: f32 = 120.0;
const SENDS: [&str; 3] = [keys::STRIP_SEND_1, keys::STRIP_SEND_2, keys::STRIP_SEND_3];
/// A new send's, the original's.
const NEW_SEND_LEVEL: u8 = 100;

/// The payload of a strip dragged by its name field's background.
#[derive(Clone, Copy)]
struct StripDrag(NodeId);

/// The strips; a send that would close a loop is the error, its slot left as it was.
pub(crate) fn show(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    equaliser_rows: bool,
) -> Option<Error> {
    let mut failed = None;
    ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let uids: Vec<NodeId> = model.song().tracks.iter().map(|t| t.uid).collect();
                let strips = uids.iter().map(|&uid| StripId::Node(uid));
                for (index, strip) in strips.chain([StripId::Master]).enumerate() {
                    let shown = self::strip(ui, model, strings, strip, equaliser_rows);
                    failed = failed.take().or(shown.failed);
                    let response = shown.response;
                    if response.dnd_hover_payload::<StripDrag>().is_some() {
                        let line = Stroke::new(2.0, theme::palette(ui).accent);
                        let left = response.rect.left() - 1.0;
                        ui.painter().vline(left, response.rect.y_range(), line);
                    }
                    if let Some(dragged) = response.dnd_release_payload::<StripDrag>() {
                        model.move_track(dragged.0, index);
                    }
                }
            });
        });
    failed
}

struct Shown {
    /// The whole strip, a drop target (it senses hover only).
    response: Response,
    failed: Option<Error>,
}

fn strip(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    strip: StripId,
    equaliser_rows: bool,
) -> Shown {
    let group = strings.get(keys::STRIP_GROUP);
    let track = match strip {
        StripId::Master => strings.get(keys::MASTER),
        StripId::Node(uid) => model.song().track(uid).name.clone(),
    };
    let named = |text: &str| format!("{track} · {group} · {text}");
    let param = |control| Param {
        strip,
        control,
        group: Some(&group),
    };
    let mut failed = None;
    let layout = Layout::top_down(Align::Center);
    let shown = ui.allocate_ui_with_layout(vec2(WIDTH, ui.available_height()), layout, |ui| {
        ui.set_width(WIDTH);
        match strip {
            StripId::Node(uid) => {
                name_row(ui, model, strings, uid);
                for slot in 0..3 {
                    failed = failed
                        .take()
                        .or(send(ui, model, strings, uid, slot, &named, &param));
                }
            }
            StripId::Master => {
                ui.label(&track);
            }
        }
        let settings = match strip {
            StripId::Master => model.song().master.strip,
            StripId::Node(uid) => model.song().track(uid).strip,
        };
        if equaliser_rows {
            let text = strings.get(keys::STRIP_EQUALISER);
            if toggle(ui, settings.equaliser, &text, named(&text)) {
                model.set_strip(strip, StripControl::Equaliser(!settings.equaliser));
            }
            let rows = [
                [Control::Band(Band::Treble), Control::Band(Band::Medium)],
                [Control::MediumFrequency, Control::Band(Band::Bass)],
            ];
            for row in rows {
                ui.horizontal(|ui| {
                    for control in row {
                        widgets::knob(ui, model, strings, param(control), Size::Small);
                    }
                });
            }
        }
        widgets::knob(ui, model, strings, param(Control::Pan), Size::Medium);
        ui.horizontal(|ui| {
            let text = strings.get(keys::STRIP_MUTE);
            if toggle(ui, settings.muted, &text, named(&text)) {
                model.set_strip(strip, StripControl::Mute(!settings.muted));
            }
            if let StripId::Node(uid) = strip {
                let solo = model.song().track(uid).solo;
                let text = strings.get(keys::STRIP_SOLO);
                if toggle(ui, solo, &text, named(&text)) {
                    model.set_solo(uid, !solo);
                }
            }
        });
        ui.horizontal(|ui| {
            let volume = param(Control::Volume);
            let size = vec2(widgets::SLIDER_WIDTH, VOLUME_LENGTH);
            widgets::slider(ui, model, strings, volume, Axis::Vertical, size);
            let peaks = model.values(strip).expect("a live strip").peaks();
            widgets::meter(ui, &peaks, METER_RANGE, Axis::Vertical, VOLUME_LENGTH);
        });
    });
    Shown {
        response: shown.response,
        failed,
    }
}

/// The name field over a background that drags the strip.
fn name_row(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let height = ui.spacing().interact_size.y;
    // Before the field, so the field's own clicks and a text drag go to it.
    let (rect, background) = ui.allocate_exact_size(vec2(WIDTH, height), Sense::drag());
    background.dnd_set_drag_payload(StripDrag(uid));
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    widgets::name_field(&mut row, model, strings, uid);
}

/// A send slot: its effect, and with one its level and Pre; another effect keeps them.
fn send<'g>(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    slot: usize,
    named: &dyn Fn(&str) -> String,
    param: &dyn Fn(Control) -> Param<'g>,
) -> Option<Error> {
    let song = model.song();
    let sent = song.track(uid).sends[slot];
    let effects: Vec<(NodeId, String)> = (song.tracks.iter())
        .filter(|track| (track.uid != uid) && (track.module.module_type().kind == Kind::Effect))
        .map(|track| (track.uid, track.name.clone()))
        .collect();
    let none = strings.get(keys::STRIP_SEND_NONE);
    let shown_name = sent.map_or(none.clone(), |sent| song.track(sent.target).name.clone());
    let mut chosen = None;
    let combo = ComboBox::from_id_salt(("send", uid, slot))
        .width(ui.available_width())
        .truncate()
        .selected_text(shown_name)
        .show_ui(ui, |ui| {
            if ui.selectable_label(sent.is_none(), &none).clicked() {
                chosen = Some(None);
            }
            for (target, name) in &effects {
                let selected = sent.is_some_and(|sent| sent.target == *target);
                if ui.selectable_label(selected, name).clicked() {
                    chosen = Some(Some(*target));
                }
            }
        });
    let send_name = strings.get(SENDS[slot]);
    let label = named(&strings.format(keys::STRIP_SEND_EFFECT, &[("send", send_name.into())]));
    (ui.ctx()).accesskit_node_builder(combo.response.id, |node| node.set_label(label.as_str()));
    let mut failed = None;
    if let Some(target) = chosen
        && (target != sent.map(|sent| sent.target))
    {
        let new = target.map(|target| SendSettings {
            target,
            ..sent.unwrap_or(SendSettings {
                target,
                pre: true,
                level: NEW_SEND_LEVEL,
            })
        });
        failed = model.set_send(uid, slot, new).err();
    }
    if let Some(sent) = model.song().track(uid).sends[slot] {
        ui.horizontal(|ui| {
            widgets::knob(ui, model, strings, param(Control::Send(slot)), Size::Small);
            let text = strings.get(keys::STRIP_PRE);
            if toggle(ui, sent.pre, &text, named(&text)) {
                let flipped = SendSettings {
                    pre: !sent.pre,
                    ..sent
                };
                (model.set_send(uid, slot, Some(flipped)))
                    .expect("the same effect closes no new loop");
            }
        });
    }
    failed
}

/// A toggle button showing `text`, named `label` for the tooltip and AccessKit; true when
/// clicked.
pub(crate) fn toggle(ui: &mut Ui, on: bool, text: &str, label: String) -> bool {
    let response = ui.add(Button::new(text).selected(on));
    (ui.ctx()).accesskit_node_builder(response.id, |node| node.set_label(label.as_str()));
    response.on_hover_text(label).clicked()
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::in_pane;
    use crate::state::{MIN_WINDOW, UiState};
    use cleo_engine::{Engine, EngineSetup, NodeId, SendSettings};
    use cleo_model::{FilePreferences, Model, Song};
    use cleo_modules::ModuleState;
    use egui::{Event, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// Probe, then the effects Echo and Hall; the rack hidden, so each name shows once.
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        song.add(ModuleState::new("probe-effect").unwrap(), "Echo");
        song.add(ModuleState::new("probe-effect").unwrap(), "Hall");
        let setup = EngineSetup {
            fs: 48000.0,
            max_block: 256,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        };
        let (model, built) = Model::new(song, setup);
        *engine = Some(built);
        let preferences = FilePreferences {
            tempo: 120,
            autoplay: false,
            save_mode: None,
        };
        let mut state = UiState::default();
        state.rack.shown = false;
        state.browser.shown = false;
        let mut harness = Harness::builder()
            .with_size(MIN_WINDOW)
            .with_step_dt(1.0 / 60.0)
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, preferences, state));
        harness.run();
        harness
    }

    fn uid(harness: &mut Harness<'_, App>, name: &str) -> NodeId {
        let tracks = &harness.state_mut().model_mut().song().tracks;
        tracks.iter().find(|track| track.name == name).unwrap().uid
    }

    fn sends(harness: &mut Harness<'_, App>, name: &str) -> [Option<SendSettings>; 3] {
        let uid = uid(harness, name);
        harness.state_mut().model_mut().song().track(uid).sends
    }

    /// Opens the strip's first send slot and picks `effect`.
    fn choose(harness: &mut Harness<'_, App>, strip: &str, effect: &str) {
        harness
            .get_by_label(&format!("{strip} · Strip · Send 1 effect"))
            .click();
        harness.run();
        harness.get_by_role_and_label(Role::Button, effect).click();
        harness.run();
    }

    #[test]
    fn new_send_is_pre_at_100() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        choose(&mut harness, "Probe", "Echo");
        let echo = uid(&mut harness, "Echo");
        let expected = SendSettings {
            target: echo,
            pre: true,
            level: 100,
        };
        assert_eq!(sends(&mut harness, "Probe"), [Some(expected), None, None]);
        assert!(harness.query_by_label("Probe · Strip · Pre").is_some());
        assert!(
            harness.query_by_label("Probe · Strip · Send 1").is_some(),
            "the level"
        );
    }

    #[test]
    fn send_loop_shows_the_error_and_keeps_the_slot() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        choose(&mut harness, "Echo", "Hall");
        choose(&mut harness, "Hall", "Echo");
        assert!(harness.query_by_label("Error").is_some(), "the error icon");
        assert_eq!(sends(&mut harness, "Hall"), [None; 3]);
        assert!(sends(&mut harness, "Echo")[0].is_some());
    }

    #[test]
    fn equaliser_rows_hide_every_strips_equaliser() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let count = |harness: &Harness<'_, App>, control: &str| {
            harness
                .query_all_by_label_contains(&format!("· Strip · {control}"))
                .count()
        };
        for control in ["Equaliser", "Treble", "Medium", "Frequency", "Bass"] {
            assert_eq!(count(&harness, control), 4, "{control} on every strip");
        }
        harness.state_mut().toggle_equaliser_rows();
        harness.run();
        for control in ["Equaliser", "Treble", "Medium", "Frequency", "Bass"] {
            assert_eq!(count(&harness, control), 0, "{control} hidden");
        }
        assert_eq!(count(&harness, "Pan"), 4);
    }

    #[test]
    fn master_has_no_sends_and_no_solo() {
        let mut engine = None;
        let harness = harness(&mut engine);
        in_pane(&harness, "Mixer", Role::Button, "Master · Strip · Mute");
        assert!(harness.query_by_label("Master · Strip · Volume").is_some());
        assert!(harness.query_by_label("Master · Strip · Solo").is_none());
        assert!(
            (harness.query_all_by_label_contains("Master · Strip · Send"))
                .next()
                .is_none(),
            "no sends"
        );
        in_pane(&harness, "Mixer", Role::Button, "Probe · Strip · Solo");
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// The strips' names from left to right.
    fn shown_order(harness: &Harness<'_, App>) -> Vec<String> {
        let mut names: Vec<(f32, String)> = ["Probe", "Echo", "Hall"]
            .into_iter()
            .map(|name| {
                let node = in_pane(harness, "Mixer", Role::Label, name);
                (node.rect().left(), name.to_owned())
            })
            .collect();
        names.sort_by(|a, b| a.0.total_cmp(&b.0));
        names.into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn strip_drag_moves_the_track_in_both_views() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let probe = in_pane(&harness, "Mixer", Role::Label, "Probe").rect();
        // The name field's background, right of the name.
        let from = probe.right_center() + vec2(8.0, 0.0);
        let to = in_pane(&harness, "Mixer", Role::Label, "Hall")
            .rect()
            .center();
        harness.hover_at(from);
        harness.event(button(from, true));
        harness.step();
        harness.event(Event::PointerMoved(from + vec2(10.0, 0.0)));
        harness.step();
        harness.event(Event::PointerMoved(to));
        harness.step();
        harness.event(button(to, false));
        harness.run();
        let model = harness.state_mut().model_mut();
        let order: Vec<String> = (model.song().tracks.iter())
            .map(|track| track.name.clone())
            .collect();
        assert_eq!(order, ["Echo", "Probe", "Hall"], "dropped before Hall");
        assert!(model.modified());
        assert!(model.undo_name().is_none(), "no undo step");
        assert_eq!(
            shown_order(&harness),
            order,
            "the mixer follows the song's one list"
        );

        let name = in_pane(&harness, "Mixer", Role::Label, "Probe");
        name.click();
        name.click();
        harness.run();
        assert!(
            harness.query_by_label("Module name").is_some(),
            "the name itself still edits"
        );
    }
}
