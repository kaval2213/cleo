//! The rack: every track's panel in the song's order, stacked and scrolled vertically.

use crate::editors::overviews::Overviews;
use crate::file_dialog::{FileKind, Mode};
use crate::panels::{self, Panels};
use crate::strings::Strings;
use crate::theme;
use crate::widgets::{self, ModuleDrag};
use crate::{keys, mixer};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_model::clipboard::Owner;
use cleo_module::ModuleType;
use egui::{Align, DragAndDrop, Frame, Layout, ScrollArea, Stroke, Ui, vec2};

const HEADER: f32 = 24.0;

#[derive(Default)]
pub(crate) struct Rack {
    /// The scroll offset as last drawn: a change is a scroll, which latches the wheel.
    offset: f32,
    /// Scrolled into view when next drawn.
    pub(crate) scroll_to: Option<NodeId>,
    pub(crate) panels: Panels,
}

/// What the window does for the rack.
#[derive(Default)]
pub(crate) struct Asked {
    pub(crate) preset_file: Option<(NodeId, FileKind, Mode)>,
    /// A module type dropped before the track at the index.
    pub(crate) dropped: Option<(&'static ModuleType, usize)>,
    /// The module whose current pattern a Shift+click asks for in the piano roll.
    pub(crate) piano_roll: Option<NodeId>,
    /// The sample a panel asks Sample properties for.
    pub(crate) properties: Option<u32>,
}

/// The rack's selection, which is also the clipboard's owner.
pub(crate) fn select(model: &mut Model, selected: &mut Option<NodeId>, uid: NodeId) {
    *selected = Some(uid);
    model.set_owner(Some(Owner::Module(uid)));
}

pub(crate) fn show(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    rack: &mut Rack,
    selected: &mut Option<NodeId>,
    overviews: &Overviews,
) -> Asked {
    let mut asked = Asked::default();
    let area = ui.max_rect();
    let (pressed, released) = ui.input(|input| {
        let pointer = &input.pointer;
        (pointer.any_pressed(), pointer.any_released())
    });
    let dragging = DragAndDrop::has_payload_of_type::<ModuleDrag>(ui.ctx());
    let uids: Vec<NodeId> = model.song().tracks.iter().map(|track| track.uid).collect();
    let shown = ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (index, uid) in uids.into_iter().enumerate() {
                let stroke = if *selected == Some(uid) {
                    Stroke::new(1.0, theme::palette(ui).accent)
                } else {
                    ui.visuals().widgets.noninteractive.bg_stroke
                };
                let frame = Frame::group(ui.style()).stroke(stroke).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let file = header(ui, model, strings, uid);
                    asked.preset_file = asked
                        .preset_file
                        .or(file.map(|(kind, mode)| (uid, kind, mode)));
                    if panels::panel(ui, model, strings, &mut rack.panels, overviews, uid) {
                        asked.piano_roll = Some(uid);
                    }
                });
                let owner_taken = std::mem::take(&mut rack.panels.owner_taken);
                let rect = frame.response.rect;
                // The clip: a panel scrolled out lies under the other panels.
                if ui.rect_contains_pointer(rect) {
                    if (pressed) && (owner_taken) {
                        *selected = Some(uid);
                    } else if pressed {
                        select(model, selected, uid);
                    }
                    if dragging {
                        let line = Stroke::new(2.0, theme::palette(ui).accent);
                        ui.painter().hline(rect.x_range(), rect.top() - 1.0, line);
                    }
                    if released
                        && let Some(dragged) = DragAndDrop::take_payload::<ModuleDrag>(ui.ctx())
                    {
                        asked.dropped = Some((dragged.0, index));
                    }
                }
                if rack.scroll_to == Some(uid) {
                    frame.response.scroll_to_me(Some(Align::Min));
                    rack.scroll_to = None;
                }
            }
        });
    let offset = shown.state.clamped_offset().y;
    // A tenth of a point is no visible scroll.
    if (offset - rack.offset).abs() > 0.1 {
        rack.offset = offset;
        widgets::rack_scrolled(ui.ctx());
    }
    if released
        && ui.rect_contains_pointer(area)
        && let Some(dragged) = DragAndDrop::take_payload::<ModuleDrag>(ui.ctx())
    {
        asked.dropped = Some((dragged.0, model.song().tracks.len()));
    }
    asked.properties = rack.panels.properties.take();
    asked
}

/// The name field, Astolfo's and Armida's Link, the module controls (Atlante's NAME, POLY MONO
/// and TRANSPOSE: the others are on its page), Atlante's Import… and the preset chooser; the file dialog the chooser or Import… asks for.
fn header(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
) -> Option<(FileKind, Mode)> {
    let layout = Layout::right_to_left(Align::Center);
    let size = vec2(ui.available_width(), HEADER);
    let shown = ui.allocate_ui_with_layout(size, layout, |ui| {
        let (_, file) = widgets::preset_chooser(ui, model, strings, uid);
        let mut file = file.map(|mode| (FileKind::Preset, mode));
        let track = model.song().track(uid);
        if track.module.module_type().id == "atlante" {
            let label = format!(
                "{} · {}",
                track.name,
                strings.get(keys::PRESET_IMPORT_LABEL)
            );
            let button = ui.button(strings.get(keys::PRESET_IMPORT));
            (ui.ctx()).accesskit_node_builder(button.id, |node| node.set_label(label.as_str()));
            if button.on_hover_text(label).clicked() {
                file = Some((FileKind::SysEx, Mode::Open));
            }
            if ui.button(strings.get(keys::ATLANTE_VOICE_INIT)).clicked() {
                model.init_voice(uid);
            }
        }
        if model.song().track(uid).module.module_type().id == "atlante" {
            panels::atlante_header(ui, model, strings, uid);
        } else {
            panels::module_controls(ui, model, strings, uid);
        }
        let track = model.song().track(uid);
        if matches!(track.module.module_type().id, "astolfo" | "armida") {
            let linked = track.linked();
            let label = format!("{} · {}", track.name, strings.get(keys::PRESET_LINK_LABEL));
            let text = strings.get(keys::PRESET_LINK);
            let clicked = ui
                .add_enabled_ui(track.preset.is_some(), |ui| {
                    mixer::toggle(ui, linked, &text, label)
                })
                .inner;
            if clicked {
                model.set_pattern_link(uid, !linked);
            }
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            widgets::name_field(ui, model, strings, uid);
        });
        file
    });
    shown.inner
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::in_pane;
    use crate::state::{MIN_WINDOW, UiState};
    use crate::widgets::ModuleDrag;
    use cleo_engine::{Engine, EngineSetup, NodeId};
    use cleo_model::clipboard::Owner;
    use cleo_model::{FilePreferences, Model, Song};
    use cleo_modules::{MODULE_TYPES, ModuleState};
    use egui::{DragAndDrop, Event, Key, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// The tracks Probe, Echo and Hall; the bottom panel hidden, so each name shows once.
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
        state.bottom.shown = false;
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

    fn names(harness: &mut Harness<'_, App>) -> Vec<String> {
        let tracks = &harness.state_mut().model_mut().song().tracks;
        tracks.iter().map(|track| track.name.clone()).collect()
    }

    fn button(harness: &mut Harness<'_, App>, pos: Pos2, pressed: bool) {
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    /// A press on the panel's frame left of its name, which leaves the focus where it was.
    fn press_frame(harness: &mut Harness<'_, App>, name: &str) {
        let rect = in_pane(harness, "Rack", Role::Label, name).rect();
        let pos = rect.left_center() - vec2(3.0, 0.0);
        harness.hover_at(pos);
        button(harness, pos, true);
        button(harness, pos, false);
        harness.run();
    }

    #[test]
    fn press_in_a_panel_selects_its_module() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        press_frame(&mut harness, "Echo");
        let echo = uid(&mut harness, "Echo");
        let app = harness.state_mut();
        assert_eq!(app.selected, Some(echo));
        assert_eq!(app.model_mut().owner(), Some(Owner::Module(echo)));

        in_pane(&harness, "Rack", Role::Label, "Hall").click();
        harness.run();
        let hall = uid(&mut harness, "Hall");
        assert_eq!(harness.state().selected, Some(hall), "a press on a widget");
    }

    #[test]
    fn delete_asks_and_removal_clears_the_history() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let probe = uid(&mut harness, "Probe");
        harness.state_mut().model_mut().clear_pattern(probe, 0);
        press_frame(&mut harness, "Echo");
        harness.key_press(Key::Delete);
        harness.run();
        assert!(harness.query_by_label("Warning").is_some(), "asks");
        harness.key_press(Key::Enter);
        harness.run();
        assert!(harness.query_by_label("Warning").is_none());
        assert_eq!(
            names(&mut harness),
            ["Probe", "Echo", "Hall"],
            "Enter cancels"
        );

        harness.key_press(Key::Delete);
        harness.run();
        harness
            .get_by_role_and_label(Role::Button, "Remove")
            .click();
        harness.run();
        assert_eq!(names(&mut harness), ["Probe", "Hall"]);
        let app = harness.state_mut();
        assert_eq!(app.selected, None);
        assert!(app.model_mut().undo_name().is_none(), "the history cleared");
    }

    #[test]
    fn dropped_module_goes_where_dropped_and_is_selected() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let effect = (MODULE_TYPES.iter())
            .find(|module_type| module_type.id == "probe-effect")
            .unwrap();
        let drop_at = |harness: &mut Harness<'_, App>, pos: Pos2| {
            DragAndDrop::set_payload(&harness.ctx, ModuleDrag(effect));
            harness.hover_at(pos);
            button(harness, pos, false);
            harness.run();
        };
        let echo = in_pane(&harness, "Rack", Role::Label, "Echo").rect();
        drop_at(&mut harness, echo.center());
        assert_eq!(
            names(&mut harness),
            ["Probe", "Probe effect", "Echo", "Hall"]
        );
        let added = uid(&mut harness, "Probe effect");
        assert_eq!(harness.state().selected, Some(added));

        // Below every panel.
        let rack = harness.get_by_label("Rack").rect();
        drop_at(&mut harness, rack.center_bottom() - vec2(0.0, 20.0));
        let order = names(&mut harness);
        assert_eq!(order.last().unwrap(), "Probe effect (2)", "last: {order:?}");
        let added = uid(&mut harness, "Probe effect (2)");
        assert_eq!(harness.state().selected, Some(added));
    }

    #[test]
    fn arrows_move_the_selection() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let order = ["Probe", "Echo", "Hall", "Hall", "Echo"];
        let keys = [
            Key::ArrowDown,
            Key::ArrowDown,
            Key::ArrowDown,
            Key::ArrowDown,
            Key::ArrowUp,
        ];
        for (key, name) in keys.into_iter().zip(order) {
            harness.key_press(key);
            harness.run();
            let expected = uid(&mut harness, name);
            assert_eq!(
                harness.state().selected,
                Some(expected),
                "{key:?} to {name}"
            );
        }
    }
}
