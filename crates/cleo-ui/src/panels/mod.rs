//! Each module type's panel, the rack's body below its header: its groups left to right in one
//! row, scrolled horizontally when wider than the rack.

mod angelica;
mod armida;
mod astolfo;
mod ferrau;
mod margutte;
mod rodomonte;

use crate::dialogs::note_name;
use crate::editors::chord_steps::ChordSteps;
use crate::editors::chord_view::ChordView;
use crate::editors::note_roll::NoteRoll;
use crate::editors::step_roll::StepRoll;
use crate::keys;
use crate::strings::Strings;
use crate::widgets::{self, Param, Size};
use cleo_engine::{NodeId, StripId};
use cleo_model::Model;
use cleo_modules::Pattern;
use egui::{
    Align, Frame, Label, Layout, Role, ScrollArea, Sense, Shape, Stroke, TextWrapMode, Ui,
    UiBuilder, pos2, vec2,
};
use std::collections::{HashMap, HashSet};

/// A knob's column, its label wrapping under it.
const KNOB_COLUMN: f32 = 56.0;
/// The step roll's height with its modes and its value lane.
const ROLL_HEIGHT: f32 = 300.0;
/// The wave picture's size.
const PICTURE: egui::Vec2 = vec2(40.0, 16.0);
/// The octave switch's positions.
const OCTAVES: u8 = 4;

/// What the panels keep between frames, by module.
#[derive(Default)]
pub(crate) struct Panels {
    step_rolls: HashMap<NodeId, StepRoll>,
    chord_steps: HashMap<NodeId, ChordSteps>,
    note_rolls: HashMap<NodeId, NoteRoll>,
    chord_views: HashMap<NodeId, ChordView>,
    /// Armida's shown pad page, by its index in the switch.
    pad_pages: HashMap<NodeId, usize>,
    /// The modules whose bottom row is folded, while the song is open.
    folded: HashSet<NodeId>,
}

/// The module's panel by its type's id, a type without one drawing nothing; whether a
/// Shift+click asks for the module's current pattern in the piano roll.
pub(crate) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    let draw: fn(&mut Ui, &mut Model, &Strings, &mut Panels, NodeId) -> bool =
        match model.song().track(uid).module.module_type().id {
            "rodomonte" => rodomonte::panel,
            "ferrau" => ferrau::panel,
            "angelica" => angelica::panel,
            "astolfo" => astolfo::panel,
            "armida" => armida::panel,
            "margutte" => margutte::panel,
            _ => return false,
        };
    // Its own scope, so that the editors' ids differ between two modules' panels.
    ui.push_id(("panel", uid), |ui| {
        ScrollArea::horizontal().show(ui, |ui| {
            // Past the view's width nothing is left to wrap into: text keeps its own width.
            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
            ui.horizontal_top(|ui| draw(ui, model, strings, panels, uid))
                .inner
        })
    })
    .inner
    .inner
}

/// A group: its title above a frame holding `content` in a row, one AccessKit group node
/// named by the title.
fn group<R>(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui) -> R) -> R {
    let builder = UiBuilder::new()
        .layout(Layout::top_down(Align::Min))
        .accessibility_role(Role::Group)
        .accessibility_label(title);
    ui.scope_builder(builder, |ui| {
        ui.label(title);
        Frame::group(ui.style())
            .show(ui, |ui| ui.horizontal_top(content).inner)
            .inner
    })
    .inner
}

/// An instrument's first group: the 64 layout of the pattern chooser.
fn pattern_group(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    group(ui, &strings.get(keys::GROUP_PATTERN), |ui| {
        let chooser = widgets::Chooser::Module(uid);
        widgets::pattern_chooser(ui, model, strings, chooser, widgets::Layout::Banks);
    });
}

/// The index of the module's parameter of that id.
fn index(model: &Model, uid: NodeId, id: &str) -> usize {
    let params = model.song().track(uid).module.module_type().params;
    (params.iter().position(|desc| desc.id == id)).unwrap_or_else(|| panic!("a parameter {id}"))
}

/// The module's indicator of that id, as the engine last published it.
fn indicator(model: &Model, uid: NodeId, id: &str) -> f32 {
    let indicators = model.song().track(uid).module.module_type().indicators;
    let index = (indicators.iter().position(|desc| desc.id == id))
        .unwrap_or_else(|| panic!("an indicator {id}"));
    let values = model.values(StripId::Node(uid)).expect("a live strip");
    values.indicator(index)
}

/// The module parameter of that id, in the group titled `group`.
fn param<'a>(model: &Model, uid: NodeId, id: &str, group: &'a str) -> Param<'a> {
    Param::module(uid, index(model, uid, id), Some(group))
}

/// A 32-point knob with its name under it.
fn knob(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) {
    let layout = Layout::top_down(Align::Center);
    ui.allocate_ui_with_layout(vec2(KNOB_COLUMN, 0.0), layout, |ui| {
        widgets::knob(ui, model, strings, param, Size::Medium);
        let desc = widgets::desc_of(model.song(), param.strip, param.control);
        ui.add(Label::new(strings.get(desc.name)).wrap());
    });
}

/// The current pattern's octave, the highest on top, each position named by the keys it
/// gives; pattern data, so no learn and no undo.
fn octave_switch(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let track = model.song().track(uid);
    let index = track.pattern;
    let Some(mut current) = track.module.pattern(index) else {
        return;
    };
    let Some(&mut now) = octave_mut(&mut current) else {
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
            if let Some(at) = octave_mut(&mut pattern) {
                *at = octave;
            }
            let keys = pattern.notes().keys();
            let text = format!("{}–{}", note_name(*keys.start()), note_name(*keys.end()));
            let selected = now.min(OCTAVES - 1) == octave;
            if ui.selectable_label(selected, text).clicked() && !selected {
                chosen = Some(pattern);
            }
        }
        chosen
    });
    if let Some(pattern) = chosen.inner {
        model.set_pattern(uid, index, pattern);
    }
}

/// The octave of a pattern that has one.
fn octave_mut(pattern: &mut Pattern) -> Option<&mut u8> {
    match pattern {
        Pattern::Rodomonte(pattern) => Some(&mut pattern.octave),
        Pattern::Margutte(pattern) => Some(&mut pattern.octave),
        _ => None,
    }
}

/// Two periods of the saw or the pulse at the width `w` (0 to 0.5): the saw's two ramps fall alike
/// and step back up at `w` and at the period's end.
fn wave_picture(ui: &mut Ui, pulse: bool, w: f32) {
    let (rect, _) = ui.allocate_exact_size(PICTURE, Sense::hover());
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
    use crate::App;
    use crate::state::UiState;
    use cleo_engine::{Engine, EngineSetup};
    use cleo_model::{FilePreferences, Model, Song};
    use cleo_module::{ModuleType, ParamDesc};
    use cleo_modules::{MODULE_TYPES, ModuleState};
    use egui::{Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// The types whose panel is drawn: not the test modules.
    fn with_panels() -> impl Iterator<Item = &'static &'static ModuleType> {
        (MODULE_TYPES.iter()).filter(|t| !t.id.starts_with("probe"))
    }

    /// Whether the panel shows the parameter at first: not Armida's preset parameters, which
    /// have no control, nor her pad pages but the first.
    fn shown_at_first(module_type: &ModuleType, desc: &ParamDesc) -> bool {
        // shortcut: Marfisa has no panel yet, so none of its line sliders shows; drop this
        // with its panel.
        if module_type.id == "marfisa" {
            return false;
        }
        let hidden_pages = super::armida::PAGES[1..].iter().flat_map(|(_, ids)| ids);
        (module_type.id != "armida")
            || ((desc.automated) && (!hidden_pages.into_iter().any(|&id| id == desc.id)))
    }

    /// A track of each module type with a panel, the rack `rack` points wide.
    fn harness(engine: &mut Option<Engine>, rack: f32) -> Harness<'static, App> {
        let mut song = Song::new(120);
        for module_type in with_panels() {
            let module = ModuleState::new(module_type.id).unwrap();
            song.add(module, module_type.id);
        }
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
        state.browser.shown = false;
        state.rack.size = rack;
        let mut harness = Harness::builder()
            .with_size(vec2(rack + 100.0, 2400.0))
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, preferences, state));
        harness.run();
        harness
    }

    #[test]
    fn every_control_shows_once_under_its_group() {
        let mut engine = None;
        let harness = harness(&mut engine, 1800.0);
        for module_type in with_panels() {
            for desc in (module_type.params.iter()).filter(|d| shown_at_first(module_type, d)) {
                let control = crate::Strings::english().get(desc.name);
                let named = |label: &str| {
                    label.starts_with(&format!("{} · ", module_type.id))
                        && label.ends_with(&format!(" · {control}"))
                };
                let found: Vec<_> = (harness.get_all_by_role(Role::Slider))
                    .filter(|node| node.accesskit_node().label().is_some_and(|l| named(&l)))
                    .collect();
                assert_eq!(found.len(), 1, "{} {}", module_type.id, desc.id);
                let label = found[0].accesskit_node().label().unwrap();
                let group = label.split(" · ").nth(1).expect("a group");
                let mut parent = found[0].parent();
                while let Some(node) = parent.filter(|node| {
                    (node.accesskit_node().role() != Role::Group)
                        || (node.accesskit_node().label().as_deref() != Some(group))
                }) {
                    parent = node.parent();
                }
                assert!(parent.is_some(), "{label} under the group {group}");
            }
        }
    }

    #[test]
    fn group_titles_and_knob_names_keep_their_width_in_a_narrow_rack() {
        let mut engine = None;
        let harness = harness(&mut engine, 600.0);
        let strings = crate::Strings::english();
        let titles = [
            crate::keys::GROUP_FILTER_ENVELOPE,
            crate::keys::GROUP_AMPLIFIER,
        ];
        let names = ["angelica-mod-attack", "rodomonte-cutoff"];
        for text in (titles.iter().chain(&names)).map(|key| strings.get(key)) {
            for node in harness.get_all_by_label(&text) {
                if node.accesskit_node().role() == Role::Label {
                    let rect = node.rect();
                    assert!(rect.width() > 20.0, "{text} is {rect:?}");
                }
            }
        }
    }
}
