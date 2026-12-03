//! Baiardo's panel: Pattern, Lines, Noise, Osc; each of the last two a switch of its four lines
//! and the shown line's knobs.

use super::{Panels, group, knob, pattern_group};
use crate::editors::drum_grid;
use crate::keys;
use crate::strings::Strings;
use crate::widgets::Param;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::{Align, Layout, Role, Ui, UiBuilder};
use std::ops::Range;

/// The pages' groups: the title and the lines of its switch.
pub(super) const PAGES: [(&str, Range<usize>); 2] =
    [(keys::GROUP_NOISE, 0..4), (keys::GROUP_OSC, 4..8)];

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    pattern_group(ui, model, strings, uid);
    let grid = panels.drum_grids.entry(uid).or_default();
    let pressed = grid.selected;
    group(ui, &strings.get(keys::DRUM_LINES), |ui| {
        drum_grid::show(ui, strings, grid, model, uid);
    });
    let shown = (panels.line_pages.entry(uid)).or_insert(PAGES.map(|page| page.1.start));
    for (page, (key, lines)) in PAGES.into_iter().enumerate() {
        if (grid.selected != pressed) && (lines.contains(&grid.selected)) {
            shown[page] = grid.selected;
        }
        group(ui, &strings.get(key), |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    for line in lines {
                        let name = strings.get(model.song().track(uid).module.lines()[line].name);
                        if ui.selectable_value(&mut shown[page], line, name).clicked() {
                            grid.selected = line;
                        }
                    }
                });
                line_knobs(ui, model, strings, uid, shown[page]);
            });
        });
    }
    false
}

/// The line's knobs in a row, one AccessKit group named by the line.
fn line_knobs(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId, line: usize) {
    let module = &model.song().track(uid).module;
    let name = strings.get(module.lines()[line].name);
    let indices: Vec<usize> = (0..module.module_type().params.len())
        .filter(|&index| module.param_line(index) == Some(line))
        .collect();
    let builder = UiBuilder::new()
        .layout(Layout::left_to_right(Align::Min))
        .accessibility_role(Role::Group)
        .accessibility_label(&name);
    ui.scope_builder(builder, |ui| {
        for index in indices {
            knob(ui, model, strings, Param::module(uid, index, Some(&name)));
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::Strings;
    use crate::app::tests::model;
    use crate::state::UiState;
    use crate::widgets::value_text;
    use cleo_engine::{Engine, NodeId};
    use cleo_model::FilePreferences;
    use cleo_model::clipboard::Owner;
    use cleo_modules::{MODULE_TYPES, ModuleState};
    use egui::{Event, Modifiers, PointerButton, Pos2, Role, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// The tracks Probe and a Baiardo "Drums".
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        let (model, built) = model(|song| {
            song.add(ModuleState::new("baiardo").unwrap(), "Drums");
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
        harness
    }

    fn uid(harness: &mut Harness<'static, App>, name: &str) -> NodeId {
        let song = harness.state_mut().model_mut().song();
        (song.tracks.iter())
            .find(|track| track.name == name)
            .unwrap()
            .uid
    }

    fn click(harness: &mut Harness<'static, App>, pos: Pos2) {
        harness.hover_at(pos);
        harness.run();
        for pressed in [true, false] {
            harness.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        harness.run();
    }

    fn knobs(harness: &Harness<'static, App>, label: &str) -> usize {
        harness
            .query_all_by_role_and_label(Role::Slider, label)
            .count()
    }

    #[test]
    fn any_knob_press_selects_the_module() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        harness
            .get_by_role_and_label(Role::Button, "Noise 3")
            .click();
        harness.run();
        let probe = uid(&mut harness, "Probe");
        let app = harness.state_mut();
        app.selected = Some(probe);
        app.model_mut().set_owner(Some(Owner::Module(probe)));

        let label = "Drums · Noise 3 · Cutoff";
        let cutoff = harness.get_by_role_and_label(Role::Slider, label).rect();
        click(&mut harness, cutoff.center());
        let drums = uid(&mut harness, "Drums");
        let app = harness.state_mut();
        assert_eq!(app.selected, Some(drums));
        assert_eq!(app.model_mut().owner(), Some(Owner::Module(drums)));
    }

    #[test]
    fn a_grid_row_click_shows_its_lines_page() {
        let mut engine = None;
        let mut harness = harness(&mut engine);
        assert_eq!(knobs(&harness, "Drums · Osc 2 · Pitch"), 0);
        // Osc 2's name, the grid's sixth row
        let grid = harness
            .get_by_role_and_label(Role::Grid, "Drum grid")
            .rect();
        click(&mut harness, grid.left_top() + vec2(-10.0, 5.5 * 14.0));
        assert_eq!(knobs(&harness, "Drums · Osc 1 · Pitch"), 0);
        assert_eq!(knobs(&harness, "Drums · Osc 2 · Pitch"), 1);
        assert_eq!(
            knobs(&harness, "Drums · Noise 1 · Cutoff"),
            1,
            "the noise page kept"
        );
    }

    #[test]
    fn knobs_read_in_their_curves_units() {
        let strings = Strings::english();
        let baiardo = MODULE_TYPES.iter().find(|t| t.id == "baiardo").unwrap();
        let text = |id: &str, position: f32| {
            let desc = baiardo.params.iter().find(|desc| desc.id == id).unwrap();
            value_text(&strings, desc, position)
        };
        let cases = [
            ("noise-1-cutoff", 0.0, "99.9 Hz"),
            ("noise-1-cutoff", 127.0, "7.95 kHz"),
            ("noise-1-resonance", 0.0, "Q 1.00"),
            ("noise-1-resonance", 127.0, "Q 20.0"),
            ("noise-1-attack", 0.0, "4.50 ms"),
            ("noise-1-attack", 64.0, "22.4 ms"),
            ("noise-1-attack", 127.0, "2.30 s"),
            ("noise-1-decay", 0.0, "9.47 ms"),
            ("osc-1-decay", 127.0, "997 ms"),
            ("noise-1-level", 0.0, "−∞ dB"),
            ("noise-1-level", 127.0, "+14.0 dB"),
            ("osc-1-level", 127.0, "+12.0 dB"),
            ("noise-1-pan", 0.0, "L 100 %"),
            ("noise-1-pan", 127.0, "R 100 %"),
            ("osc-1-pitch", 0.0, "20.0 Hz"),
            ("osc-1-pitch", 127.0, "2.00 kHz"),
            ("osc-1-amount", 127.0, "2.00 kHz"),
            ("osc-1-mod-attack", 0.0, "0.998 ms"),
            ("osc-1-mod-decay", 127.0, "2.00 s"),
        ];
        for (id, position, expected) in cases {
            assert_eq!(text(id, position), expected, "{id} at {position}");
        }
    }
}
