//! Each module type's panel, the rack's body below its header: its groups left to right in one
//! row, scrolled horizontally when wider than the rack.

mod angelica;
mod armida;
mod astolfo;
mod atlante;
mod baiardo;
mod brigliadoro;
mod brunello;
mod casella;
mod circuit;
mod clorinda;
mod erminia;
mod ferrau;
mod fortuna;
mod francesca;
mod gradasso;
mod marfisa;
mod margutte;
mod melissa;
mod memoria;
mod orrilo;
mod rabicano;
mod rinaldo;
mod rodomonte;
mod ruscello;
mod scintilla;

use crate::dialogs::note_name;
use crate::editors::chord_steps::ChordSteps;
use crate::editors::chord_view::ChordView;
use crate::editors::drops::Drops;
use crate::editors::drum_grid::{self, DrumGrid};
use crate::editors::note_roll::NoteRoll;
use crate::editors::overviews::Overviews;
use crate::editors::sample_grid::SampleGrid;
use crate::editors::step_roll::StepRoll;
use crate::editors::take_view::TakeView;
use crate::keys;
use crate::strings::Strings;
use crate::widgets::{self, Axis, Param, Size};
use cleo_engine::{NodeId, StripId};
use cleo_model::Model;
use cleo_modules::Pattern;
use egui::{
    Align, Frame, Label, Layout, Role, ScrollArea, Sense, Shape, Stroke, TextStyle, TextWrapMode,
    Ui, UiBuilder, pos2, style::ScrollStyle, vec2,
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
    drum_grids: HashMap<NodeId, DrumGrid>,
    /// Armida's shown pad page, by its index in the switch.
    pad_pages: HashMap<NodeId, usize>,
    /// Baiardo's shown noise line and osc line.
    line_pages: HashMap<NodeId, [usize; 2]>,
    pub(crate) take_views: HashMap<NodeId, TakeView>,
    sample_grids: HashMap<NodeId, SampleGrid>,
    pub(crate) drops: Drops,
    /// The sample whose properties a panel asked for on this frame.
    pub(crate) properties: Option<u32>,
    /// An editor in the panel drawn last took the clipboard on this frame's press.
    pub(crate) owner_taken: bool,
    /// The modules whose bottom row is folded, while the song is open.
    folded: HashSet<NodeId>,
}

/// The module's panel by its type's id, a type without one drawing nothing; whether a
/// Shift+click asks for the module's current pattern in the piano roll.
pub(crate) use atlante::header as atlante_header;
pub(crate) use circuit::module_controls;

pub(crate) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    overviews: &Overviews,
    uid: NodeId,
) -> bool {
    let memoria = |ui: &mut Ui, model: &mut Model, strings: &Strings, panels: &mut Panels, uid| {
        memoria::panel(ui, model, strings, panels, overviews, uid)
    };
    let draw: &dyn Fn(&mut Ui, &mut Model, &Strings, &mut Panels, NodeId) -> bool =
        match model.song().track(uid).module.module_type().id {
            "rodomonte" => &rodomonte::panel,
            "ferrau" => &ferrau::panel,
            "angelica" => &angelica::panel,
            "astolfo" => &astolfo::panel,
            "armida" => &armida::panel,
            "margutte" => &margutte::panel,
            "marfisa" => &marfisa::panel,
            "brigliadoro" => &brigliadoro::panel,
            "baiardo" => &baiardo::panel,
            "rabicano" => &rabicano::panel,
            "scintilla" => &scintilla::panel,
            "memoria" => &memoria,
            "ruscello" => &ruscello::panel,
            "fortuna" => &fortuna::panel,
            "erminia" => &erminia::panel,
            "brunello" => &brunello::panel,
            "atlante" => &atlante::panel,
            "melissa" => &melissa::panel,
            "gradasso" => &gradasso::panel,
            "rinaldo" => &rinaldo::panel,
            "clorinda" => &clorinda::panel,
            "orrilo" => &orrilo::panel,
            "casella" => &casella::panel,
            "francesca" => &francesca::panel,
            _ => return false,
        };
    // Its own scope, so that the editors' ids differ between two modules' panels.
    ui.push_id(("panel", uid), |ui| {
        // A floating bar would cover the last row: a folded panel's Unfold button.
        ui.spacing_mut().scroll = ScrollStyle::solid();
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

/// The bottom row after its fold button, drawn unless folded.
fn foldable(
    ui: &mut Ui,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
    bottom: impl FnOnce(&mut Ui),
) {
    ui.horizontal_top(|ui| {
        let folded = panels.folded.contains(&uid);
        let text = strings.get(if folded {
            keys::PANEL_UNFOLD
        } else {
            keys::PANEL_FOLD
        });
        if ui.button(text).clicked() {
            if folded {
                panels.folded.remove(&uid);
            } else {
                panels.folded.insert(uid);
            }
        }
        if !folded {
            bottom(ui);
        }
    });
}

/// An instrument's first group: the 64 layout of the pattern chooser.
fn pattern_group(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    group(ui, &strings.get(keys::GROUP_PATTERN), |ui| {
        let chooser = widgets::Chooser::Module(uid);
        widgets::pattern_chooser(ui, model, strings, chooser, widgets::Layout::Banks);
    });
}

/// A sample or circuit drum machine's panel: Pattern, then Lines, the drum grid with each
/// line's Pitch and Decay sliders.
fn drum_machine(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) {
    pattern_group(ui, model, strings, uid);
    let grid = panels.drum_grids.entry(uid).or_default();
    group(ui, &strings.get(keys::DRUM_LINES), |ui| {
        drum_grid::show(ui, strings, grid, model, uid);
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
    column(ui, model, strings, param, |ui, model| {
        widgets::knob(ui, model, strings, param, Size::Medium);
    });
}

/// A vertical slider `length` points with its name under it.
fn slider(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>, length: f32) {
    column(ui, model, strings, param, |ui, model| {
        let size = vec2(widgets::SLIDER_WIDTH, length);
        widgets::slider(ui, model, strings, param, Axis::Vertical, size);
    });
}

/// A control drawn by `control` with the parameter's name under it, in a knob's column.
fn column(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    control: impl FnOnce(&mut Ui, &mut Model),
) {
    let layout = Layout::top_down(Align::Center);
    ui.allocate_ui_with_layout(vec2(KNOB_COLUMN, 0.0), layout, |ui| {
        control(ui, model);
        let desc = widgets::desc_of(model.song(), param.strip, param.control);
        ui.add(Label::new(strings.get(desc.name)).wrap());
    });
}

/// A switch or a selector under its name.
fn named<'a>(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'a>,
    control: impl FnOnce(&mut Ui, &mut Model, &Strings, Param<'a>) -> egui::Response,
) -> egui::Response {
    let desc = widgets::desc_of(model.song(), param.strip, param.control);
    ui.label(strings.get(desc.name));
    control(ui, model, strings, param)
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
    let octaves: Vec<(u8, Pattern, String)> = ((0..OCTAVES).rev())
        .map(|octave| {
            let mut pattern = current.clone();
            if let Some(at) = octave_mut(&mut pattern) {
                *at = octave;
            }
            let keys = (pattern.notes().expect("an octave's pattern holds notes")).keys();
            let text = format!("{}–{}", note_name(*keys.start()), note_name(*keys.end()));
            (octave, pattern, text)
        })
        .collect();
    let font = TextStyle::Button.resolve(ui.style());
    let widest = (octaves.iter())
        .map(|(_, _, text)| {
            (ui.painter())
                .layout_no_wrap(text.clone(), font.clone(), ui.visuals().text_color())
                .size()
                .x
        })
        .fold(0.0, f32::max);
    let chosen = ui.scope_builder(builder, |ui| {
        // Justified fills the row to its end unless held to the widest label.
        ui.set_max_width(widest + 2.0 * ui.spacing().button_padding.x);
        let mut chosen = None;
        for (octave, pattern, text) in octaves {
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
        Pattern::Rodomonte(pattern)
        | Pattern::Brunello(pattern)
        | Pattern::Gradasso(pattern)
        | Pattern::Orrilo(pattern)
        | Pattern::Casella(pattern) => Some(&mut pattern.octave),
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
    use egui::{Event, Modifiers, PointerButton, Pos2, Role, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::collections::HashSet;

    /// The types whose panel is drawn: not the test modules.
    fn with_panels() -> impl Iterator<Item = &'static &'static ModuleType> {
        (MODULE_TYPES.iter()).filter(|t| !t.id.starts_with("probe"))
    }

    /// Whether the parameter's control is in the rack header: the module controls, but
    /// Atlante's own two there and none of its others, which are on its page.
    fn in_header(module_type: &ModuleType, desc: &ParamDesc) -> bool {
        if module_type.id == "atlante" {
            return matches!(desc.id, "transpose" | "poly-mono");
        }
        let module = ModuleState::new(module_type.id).unwrap();
        module.module_controls().contains(&desc.id)
    }

    /// Whether the panel shows the parameter at first: not Memoria's punch, nor Armida's preset
    /// parameters, which have no control, nor her pad pages but the first; a drum machine's of the rows its grid shows, Baiardo's of its pages' first
    /// lines.
    fn shown_at_first(module_type: &ModuleType, desc: &ParamDesc) -> bool {
        let module = ModuleState::new(module_type.id).unwrap();
        let index = (module_type.params.iter()).position(|d| d.id == desc.id);
        if let Some(line) = index.and_then(|index| module.param_line(index)) {
            if module_type.id == "baiardo" {
                return super::baiardo::PAGES
                    .iter()
                    .any(|page| page.1.start == line);
            }
            return (line as f32) < crate::editors::drum_grid::ROWS;
        }
        if module_type.id == "memoria" {
            // The punch is drawn in the take view, not as controls.
            return !desc.id.starts_with("punch");
        }
        if module_type.id == "atlante" {
            // The name is one text field.
            return !desc.id.starts_with("name-");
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

    /// The parameter's one control, under the group its label names; namesakes on no line
    /// (Erminia's two LFOs) each once, in groups of their own; a module control once in the
    /// header, under no group.
    fn shows_once_under_its_group(
        harness: &Harness<'_, App>,
        module_type: &ModuleType,
        desc: &ParamDesc,
    ) {
        let strings = crate::Strings::english();
        let control = strings.get(desc.name);
        let module = ModuleState::new(module_type.id).unwrap();
        let index = (module_type.params.iter()).position(|d| d.id == desc.id);
        let line = (index.and_then(|index| module.param_line(index)))
            .map(|line| strings.get(module.lines()[line].name));
        // Fortuna's decks name their controls alike.
        let deck = match (module_type.id, desc.id.split('-').next()) {
            ("fortuna", Some("left")) => Some(strings.get(crate::keys::FORTUNA_LEFT_DECK)),
            ("fortuna", Some("right")) => Some(strings.get(crate::keys::FORTUNA_RIGHT_DECK)),
            _ => None,
        };
        let line = line.or(deck);
        let named = |label: &str| {
            label.starts_with(&format!("{} · ", module_type.id))
                && label.ends_with(&format!(" · {control}"))
                && line
                    .as_ref()
                    .is_none_or(|line| label.contains(&format!(" · {line} · ")))
        };
        let found: Vec<_> = (harness.get_all_by_role(Role::Slider))
            .filter(|node| node.accesskit_node().label().is_some_and(|l| named(&l)))
            .collect();
        let labels: Vec<String> = (found.iter())
            .map(|node| node.accesskit_node().label().unwrap())
            .collect();
        if in_header(module_type, desc) {
            let header = format!("{} · {control}", module_type.id);
            assert_eq!(
                labels,
                [header],
                "{} {} in the header",
                module_type.id,
                desc.id
            );
            return;
        }
        let namesakes = if line.is_some() {
            1
        } else {
            (module_type.params.iter().enumerate())
                .filter(|(index, d)| {
                    (strings.get(d.name) == control) && (module.param_line(*index).is_none())
                })
                .count()
        };
        assert_eq!(found.len(), namesakes, "{} {}", module_type.id, desc.id);
        let groups: HashSet<&str> = (labels.iter())
            .map(|label| label.split(" · ").nth(1).expect("a group"))
            .collect();
        assert_eq!(groups.len(), namesakes, "{labels:?} in groups of their own");
        for (node, label) in found.iter().zip(&labels) {
            let group = label.split(" · ").nth(1).expect("a group");
            let mut parent = node.parent();
            while let Some(node) = parent.filter(|node| {
                (node.accesskit_node().role() != Role::Group)
                    || (node.accesskit_node().label().as_deref() != Some(group))
            }) {
                parent = node.parent();
            }
            assert!(parent.is_some(), "{label} under the group {group}");
        }
    }

    #[test]
    fn every_control_shows_once_under_its_group() {
        let mut engine = None;
        let harness = harness(&mut engine, 1800.0);
        for module_type in with_panels() {
            for desc in (module_type.params.iter()).filter(|d| shown_at_first(module_type, d)) {
                shows_once_under_its_group(&harness, module_type, desc);
            }
        }
    }

    fn button(harness: &mut Harness<'_, App>, pos: Pos2, pressed: bool) {
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    /// A press at `from`, the pointer at `to` the next frame, the release there.
    fn drag(harness: &mut Harness<'_, App>, from: Pos2, to: Pos2) {
        harness.hover_at(from);
        button(harness, from, true);
        harness.run();
        harness.hover_at(to);
        harness.run();
        button(harness, to, false);
        harness.run();
    }

    #[test]
    fn marfisas_rows_each_show_their_sliders_and_a_drag_sets_the_parameter() {
        let mut engine = None;
        let mut harness = harness(&mut engine, 1800.0);
        let marfisa = MODULE_TYPES.iter().find(|t| t.id == "marfisa").unwrap();
        // Marfisa's track comes first, as in `MODULE_TYPES`.
        let grid = (harness.get_all_by_role_and_label(Role::Grid, "Drum grid"))
            .next()
            .unwrap()
            .rect();
        let edge = pos2(grid.center().x, grid.bottom() + 2.0);
        drag(&mut harness, edge, edge + vec2(0.0, 61.0 * 14.0));
        for desc in marfisa.params {
            shows_once_under_its_group(&harness, marfisa, desc);
        }

        let label = "marfisa · Conga 2 · Pitch";
        let slider = harness.get_by_role_and_label(Role::Slider, label).rect();
        let from = slider.center();
        drag(&mut harness, from, from + vec2(32.0, 0.0));
        let song = harness.state_mut().model_mut().song();
        let track = (song.tracks.iter()).find(|track| track.module.module_type().id == "marfisa");
        let pitch = track.unwrap().module.params()[2];
        assert!(
            (pitch - 6.0).abs() < 0.01,
            "a quarter of the range up: {pitch}"
        );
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
