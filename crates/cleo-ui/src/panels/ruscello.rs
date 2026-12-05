//! Ruscello's panel: Pattern, Cells, then Transpose over the selected cell.

use super::{Panels, group, pattern_group};
use crate::editors::sample_grid;
use crate::keys;
use crate::strings::Strings;
use crate::widgets::{self, Keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_modules::Pattern;
use egui::{Ui, vec2};

/// The keyboard's octaves, its middle C transpose 0: −12 to +12.
const OCTAVES: u8 = 2;
const MIDDLE: i8 = 12;
const KEYBOARD: egui::Vec2 = vec2(150.0, 48.0);

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    pattern_group(ui, model, strings, uid);
    let grid = panels.sample_grids.entry(uid).or_default();
    group(ui, &strings.get(keys::RUSCELLO_CELLS), |ui| {
        sample_grid::show(ui, strings, grid, model, uid);
    });
    let track = model.song().track(uid);
    let index = track.pattern;
    let mut selected = match (track.module.pattern(index), grid.selected) {
        (Some(Pattern::Ruscello(pattern)), Some((step, row))) => pattern
            .cell(step, row)
            .map(|cell| (pattern, step, row, cell)),
        _ => None,
    };
    let title = strings.get(keys::RUSCELLO_TRANSPOSE);
    group(ui, &title, |ui| {
        let transpose = selected.as_ref().map_or(0, |(.., cell)| cell.transpose);
        let mut key = (transpose.clamp(-12, 12) + MIDDLE).cast_unsigned();
        ui.add_enabled_ui(selected.is_some(), |ui| {
            widgets::keyboard(ui, &title, OCTAVES, Keys::Pick(&mut key), KEYBOARD);
        });
        let picked = key.cast_signed() - MIDDLE;
        if let Some((pattern, step, row, cell)) = &mut selected
            && (picked != transpose)
        {
            cell.transpose = picked;
            pattern.set_cell(*step, *row, Some(*cell));
            model.set_pattern(uid, index, Pattern::Ruscello(pattern.clone()));
        }
    });
    false
}

#[cfg(test)]
mod tests {
    use crate::App;
    use crate::app::tests::model;
    use crate::editors::sample_grid::{Stands, cells};
    use crate::state::UiState;
    use cleo_engine::{Engine, NodeId};
    use cleo_model::{Broken, FilePreferences};
    use cleo_module::{Depth, SampleData, Samples};
    use cleo_modules::{ModuleState, Pattern, RuscelloCell, RuscelloPattern};
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Role, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    /// Ruscello "Loops": Loop at step 4 row 1 transposed +3, Loop at step 32 row 2, the broken
    /// Gone at step 20 row 0.
    fn harness(engine: &mut Option<Engine>) -> (Harness<'static, App>, NodeId) {
        let mut uid = None;
        let (model, built) = model(|song| {
            let added = song.add(ModuleState::new("ruscello").unwrap(), "Loops");
            let channels = vec![vec![0.5_f32; 24000].into()];
            let data = SampleData::new(48000.0, Depth::Float, Samples::F32(channels.into()));
            let looped = song.create_sample("Loop", data);
            let empty = SampleData::new(48000.0, Depth::Float, Samples::F32(Vec::new().into()));
            let gone = song.create_sample("Gone", empty);
            song.samples.get_mut(&gone).unwrap().broken = Some(Broken {
                cause: "Gone.wav: not found".into(),
                relative: Some("Gone.wav".into()),
            });
            let cell = |sample, transpose| {
                Some(RuscelloCell {
                    sample,
                    length: 0,
                    volume: RuscelloCell::VOLUME,
                    transpose,
                })
            };
            let mut pattern = RuscelloPattern::default();
            pattern.set_cell(4, 1, cell(looped, 3));
            pattern.set_cell(32, 2, cell(looped, 0));
            pattern.set_cell(20, 0, cell(gone, 0));
            let module = &mut song.track_mut(added).module;
            module.set_pattern(0, Pattern::Ruscello(pattern));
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

    fn pattern(harness: &mut Harness<'static, App>, uid: NodeId) -> RuscelloPattern {
        let track = harness.state_mut().model_mut().song().track(uid);
        let Some(Pattern::Ruscello(pattern)) = track.module.pattern(track.pattern) else {
            unreachable!("the track is Ruscello's");
        };
        pattern
    }

    fn click(harness: &mut Harness<'static, App>, pos: Pos2) {
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            harness.run();
        }
    }

    /// The grid's rows, without the playing-step bar.
    fn rows(harness: &Harness<'static, App>) -> Rect {
        let grid = harness.get_by_role_and_label(Role::Grid, "Cells").rect();
        Rect::from_min_size(grid.min, vec2(grid.width(), grid.height() - 2.0))
    }

    #[test]
    fn cell_shows_its_transpose() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let rows = rows(&harness);
        let shown = pattern(&mut harness, uid);
        let song = harness.state_mut().model_mut().song();
        let strings = crate::Strings::english();
        let drawn = cells(rows, &shown, &song.samples, 120, &strings);
        let transposes: Vec<_> = drawn
            .iter()
            .map(|cell| (cell.step, cell.transpose.as_deref()))
            .collect();
        assert_eq!(transposes, [(4, Some("+3")), (20, None), (32, None)]);
        // Half a second at 120 is four sixteenths.
        assert_eq!(drawn[0].rect.width(), 24.0);
        let undo = harness.state_mut().model_mut().undo_name();
        click(&mut harness, drawn[2].rect.center());
        let keyboard = harness.get_by_role_and_label(Role::Slider, "Transpose");
        assert_eq!(keyboard.accesskit_node().numeric_value(), Some(12.0));
        // G above the middle C, the 12th white key: +7.
        let keys = keyboard.rect();
        let white = keys.width() / 15.0;
        click(
            &mut harness,
            pos2(keys.left() + 11.5 * white, keys.bottom() - 4.0),
        );
        assert_eq!(pattern(&mut harness, uid).cell(32, 2).unwrap().transpose, 7);
        assert_eq!(pattern(&mut harness, uid).cell(4, 1).unwrap().transpose, 3);
        assert_eq!(
            harness.state_mut().model_mut().undo_name(),
            undo,
            "not undoable"
        );
    }

    #[test]
    fn missing_sample_cell_stays_drawn_as_missing() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let before = pattern(&mut harness, uid);
        let rows = rows(&harness);
        click(
            &mut harness,
            pos2(rows.left() + 20.0 * 6.0 + 4.0, rows.top() + 20.0),
        );
        harness.run();
        assert_eq!(pattern(&mut harness, uid), before);
        let song = harness.state_mut().model_mut().song();
        let strings = crate::Strings::english();
        let drawn = cells(rows, &before, &song.samples, 120, &strings);
        let gone = drawn.iter().find(|cell| cell.step == 20).unwrap();
        assert_eq!((gone.stands, gone.name.as_str()), (Stands::Missing, "Gone"));
        let missing = song.missing_samples();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].name, "Gone");
    }
}
