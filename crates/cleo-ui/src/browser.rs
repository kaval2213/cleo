//! The browser: the module types to add and the samples to import.

use crate::keys;
use crate::state::BrowserTab;
use crate::strings::Strings;
use crate::widgets::ModuleDrag;
use cleo_module::{Kind, ModuleType};
use cleo_modules::MODULE_TYPES;
use egui::{Label, ScrollArea, Sense, TextEdit, Ui};

/// The catalogue's name of the module type `id`; an id this version does not know shows as it
/// is.
pub(crate) fn module_name(strings: &Strings, id: &str) -> String {
    if MODULE_TYPES.iter().any(|module_type| module_type.id == id) {
        strings.get(&format!("module-{id}"))
    } else {
        id.to_owned()
    }
}

/// The tabs, the filter and the shown list; returns the module type double-clicked.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    tab: &mut BrowserTab,
    filter: &mut String,
) -> Option<&'static ModuleType> {
    ui.horizontal(|ui| {
        let modules = strings.get(keys::BROWSER_MODULES);
        ui.selectable_value(tab, BrowserTab::Modules, modules);
        let samples = strings.get(keys::BROWSER_SAMPLES);
        ui.selectable_value(tab, BrowserTab::Samples, samples);
    });
    let label = strings.get(keys::BROWSER_FILTER);
    let field = TextEdit::singleline(filter)
        .hint_text(&label)
        .desired_width(f32::INFINITY);
    let field = ui.add(field);
    (ui.ctx()).accesskit_node_builder(field.id, |node| node.set_label(label.as_str()));
    let needle = filter.to_lowercase();
    let mut added = None;
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match tab {
            BrowserTab::Modules => {
                let groups = [
                    (Kind::Instrument, keys::BROWSER_INSTRUMENTS),
                    (Kind::Effect, keys::BROWSER_EFFECTS),
                ];
                for (kind, heading) in groups {
                    let shown: Vec<_> = (MODULE_TYPES.iter())
                        .filter(|module_type| module_type.kind == kind)
                        .map(|module_type| (*module_type, module_name(strings, module_type.id)))
                        .filter(|(_, name)| name.to_lowercase().contains(&needle))
                        .collect();
                    if shown.is_empty() {
                        continue;
                    }
                    ui.strong(strings.get(heading));
                    for (module_type, name) in shown {
                        let tooltip = strings.get(&format!("module-{}-tooltip", module_type.id));
                        let entry = Label::new(name).sense(Sense::click_and_drag());
                        let entry = ui.add(entry).on_hover_text(tooltip);
                        entry.dnd_set_drag_payload(ModuleDrag(module_type));
                        if entry.double_clicked() {
                            added = Some(module_type);
                        }
                    }
                }
            }
            // shortcut: the Samples tab is empty until its folders and the song's samples.
            BrowserTab::Samples => {}
        });
    added
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::state::{MIN_WINDOW, UiState};
    use cleo_engine::{Engine, EngineSetup};
    use cleo_model::{FilePreferences, Model, Song};
    use cleo_modules::ModuleState;
    use egui::{Event, Modifiers, PointerButton, Pos2, Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// One Probe track; the bottom panel hidden.
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Lead");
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

    #[test]
    fn filter_hides_modules_by_substring_ignoring_case() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        assert!(harness.query_by_label("Probe").is_some());
        assert!(harness.query_by_label("Probe effect").is_some());
        harness.get_by_label("Filter").click();
        harness.run();
        harness.get_by_label("Filter").type_text("EFF");
        harness.run();
        assert!(harness.query_by_label("Probe").is_none());
        assert!(
            harness.query_by_label("Instruments").is_none(),
            "an empty group"
        );
        assert!(harness.query_by_label("Probe effect").is_some());
    }

    #[test]
    fn double_click_adds_a_named_selected_module() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let entry = harness.get_by_label("Probe effect").rect().center();
        harness.hover_at(entry);
        for pressed in [true, false, true, false] {
            button(&mut harness, entry, pressed);
        }
        harness.run();
        assert_eq!(names(&mut harness), ["Lead", "Probe effect"]);
        let app = harness.state_mut();
        let added = app.model_mut().song().tracks[1].uid;
        assert_eq!(app.selected, Some(added));
    }

    #[test]
    fn dragged_module_drops_on_the_rack() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let entry = harness.get_by_label("Probe").rect().center();
        let lead = harness.get_by_role_and_label(Role::Label, "Lead").rect();
        // Stepped: the entry's tooltip keeps repainting.
        harness.hover_at(entry);
        button(&mut harness, entry, true);
        harness.step();
        for step in 1..=10 {
            let pos = entry + (lead.center() - entry) * (step as f32 / 10.0);
            harness.hover_at(pos);
            harness.step();
        }
        button(&mut harness, lead.center(), false);
        harness.run();
        assert_eq!(names(&mut harness), ["Probe", "Lead"], "before the panel");
    }
}
