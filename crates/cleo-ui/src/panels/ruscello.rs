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
        panels.properties = sample_grid::show(ui, strings, grid, &mut panels.drops, model, uid)
            .or(panels.properties);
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
    use crate::browser::tests::{Dropped, TempDir, write_wav};
    use crate::editors::sample_grid::{Stands, cells};
    use crate::state::UiState;
    use cleo_engine::{Engine, NodeId};
    use cleo_model::undo;
    use cleo_model::{Broken, FilePreferences};
    use cleo_module::{Depth, SampleData, Samples};
    use cleo_modules::{ModuleState, Pattern, RuscelloCell, RuscelloPattern};
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Role, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::sync::Arc;
    use std::time::Duration;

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

    fn button(
        harness: &mut Harness<'static, App>,
        pos: Pos2,
        button: PointerButton,
        pressed: bool,
        modifiers: Modifiers,
    ) {
        let event = Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        };
        // shortcut: kittest's modifier events break a plain click in the app's harness, so only
        // a modified press sends them; find why if a test needs a modified click.
        if modifiers.is_none() {
            harness.event(event);
        } else {
            harness.event_modifiers(event, modifiers);
        }
        harness.run();
    }

    fn click(harness: &mut Harness<'static, App>, pos: Pos2) {
        harness.hover_at(pos);
        for pressed in [true, false] {
            button(
                harness,
                pos,
                PointerButton::Primary,
                pressed,
                Modifiers::NONE,
            );
        }
    }

    fn right_click(harness: &mut Harness<'static, App>, pos: Pos2) {
        harness.hover_at(pos);
        for pressed in [true, false] {
            button(
                harness,
                pos,
                PointerButton::Secondary,
                pressed,
                Modifiers::NONE,
            );
        }
    }

    /// Presses at `from`, drags to `to`, presses Escape there when `cancel`, and releases with
    /// `modifiers`.
    fn drag(
        harness: &mut Harness<'static, App>,
        (from, to): (Pos2, Pos2),
        cancel: bool,
        modifiers: Modifiers,
    ) {
        harness.hover_at(from);
        button(harness, from, PointerButton::Primary, true, Modifiers::NONE);
        harness.hover_at(from + vec2(10.0, 0.0));
        harness.run();
        harness.hover_at(to);
        harness.run();
        if cancel {
            harness.key_press(Key::Escape);
            harness.run();
        }
        button(harness, to, PointerButton::Primary, false, modifiers);
    }

    fn undo_key(harness: &mut Harness<'static, App>) -> Option<&'static str> {
        (harness.state_mut().model_mut().undo_name()).map(|name| name.key)
    }

    /// The cell at step 32 row 2: 24 points wide from x 192, from y 49 to 72 in the rows.
    fn loop_cell(rows: Rect) -> Rect {
        Rect::from_min_size(rows.min + vec2(192.0, 49.0), vec2(24.0, 23.0))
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
        let undo = harness.state_mut().model_mut().undo_name().cloned();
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
            undo.as_ref(),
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

    #[test]
    fn move_is_one_undo_step_and_escape_keeps_the_cell() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let before = pattern(&mut harness, uid);
        let rows = rows(&harness);
        let from = loop_cell(rows).center();
        let to = from + vec2(8.0 * 6.0, 24.0);
        let undo = undo_key(&mut harness);

        drag(&mut harness, (from, to), true, Modifiers::NONE);
        assert_eq!(pattern(&mut harness, uid), before, "Escape keeps it");
        let below = pos2(from.x, rows.bottom() + 40.0);
        drag(&mut harness, (from, below), false, Modifiers::NONE);
        assert_eq!(
            pattern(&mut harness, uid),
            before,
            "a drop outside keeps it"
        );
        assert_eq!(undo_key(&mut harness), undo);

        drag(&mut harness, (from, to), false, Modifiers::NONE);
        let moved = pattern(&mut harness, uid);
        assert_eq!(moved.cell(32, 2), None);
        assert_eq!(moved.cell(40, 3), before.cell(32, 2));
        assert_eq!(undo_key(&mut harness), Some(undo::MOVE_CELL));
        harness.state_mut().model_mut().undo();
        assert_eq!(pattern(&mut harness, uid), before, "one step");

        drag(&mut harness, (from, to), false, Modifiers::COMMAND);
        let copied = pattern(&mut harness, uid);
        assert_eq!(copied.cell(32, 2), before.cell(32, 2));
        assert_eq!(copied.cell(40, 3), before.cell(32, 2));
        assert_eq!(undo_key(&mut harness), Some(undo::COPY_CELL));
    }

    #[test]
    fn length_drag_stops_at_the_grid_end() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let mut shown = pattern(&mut harness, uid);
        let mut cell = shown.cell(32, 2).unwrap();
        cell.length = 2;
        shown.set_cell(60, 0, Some(cell));
        let model = harness.state_mut().model_mut();
        model.set_pattern(uid, 0, Pattern::Ruscello(shown));
        harness.run();
        let rows = rows(&harness);
        // Step 60's two steps end at x 372; row 0's cell is 23 points high.
        let edge = rows.min + vec2(371.0, 15.0);
        drag(
            &mut harness,
            (edge, edge + vec2(100.0, 0.0)),
            false,
            Modifiers::NONE,
        );
        assert_eq!(pattern(&mut harness, uid).cell(60, 0).unwrap().length, 4);
        assert_eq!(undo_key(&mut harness), Some(undo::CELL_LENGTH));

        right_click(&mut harness, rows.min + vec2(363.0, 15.0));
        harness.get_by_label("Natural length").click();
        harness.run();
        assert_eq!(pattern(&mut harness, uid).cell(60, 0).unwrap().length, 0);
    }

    #[test]
    fn press_without_change_adds_no_undo_step() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let before = pattern(&mut harness, uid);
        let cell = loop_cell(rows(&harness));
        let undo = undo_key(&mut harness);
        let (right, top) = (cell.right() - 1.0, cell.top() + 1.0);
        for pos in [
            pos2(right, cell.center().y),
            pos2(cell.center().x, top),
            cell.center(),
        ] {
            click(&mut harness, pos);
            assert_eq!(pattern(&mut harness, uid), before);
            assert_eq!(undo_key(&mut harness), undo);
        }

        let top = pos2(cell.center().x, top);
        drag(
            &mut harness,
            (top, top + vec2(0.0, 20.0)),
            false,
            Modifiers::NONE,
        );
        assert_eq!(
            pattern(&mut harness, uid).cell(32, 2).unwrap().volume,
            4,
            "the quietest"
        );
        assert_eq!(undo_key(&mut harness), Some(undo::CELL_VOLUME));
    }

    #[test]
    fn delete_and_the_menu_act_on_the_selected_cell() {
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let rows = rows(&harness);
        let tracks = harness.state_mut().model_mut().song().tracks.len();
        click(&mut harness, loop_cell(rows).center());
        harness.key_press(Key::Delete);
        harness.run();
        assert_eq!(pattern(&mut harness, uid).cell(32, 2), None);
        assert_eq!(undo_key(&mut harness), Some(undo::REMOVE_CELL));
        assert_eq!(
            harness.state_mut().model_mut().song().tracks.len(),
            tracks,
            "the module stays"
        );

        let first = rows.min + vec2(36.0, 37.0);
        right_click(&mut harness, first);
        harness.get_by_label("Remove").click();
        harness.run();
        assert_eq!(pattern(&mut harness, uid).cell(4, 1), None);

        right_click(&mut harness, rows.min + vec2(20.0 * 6.0 + 4.0, 20.0));
        harness.get_by_label("Sample properties…").click();
        harness.run();
        harness.get_by_label("Sample properties");
    }

    /// Drops the files at `pos` and waits for the drop's undo step, if any.
    fn drop_files(harness: &mut Harness<'static, App>, pos: Pos2, files: &[std::path::PathBuf]) {
        let undo = undo_key(harness);
        harness.hover_at(pos);
        let files = files
            .iter()
            .map(|file| Arc::new(Dropped(file.clone())) as _);
        harness.input_mut().dropped_files.extend(files);
        for _ in 0..200 {
            harness.step();
            if undo_key(harness) != undo {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        harness.run();
    }

    #[test]
    fn unreadable_drop_shows_the_error_and_adds_nothing() {
        let dir = TempDir::new();
        let names = ["one.wav", "bad.wav", "two.wav", "three.wav"];
        for name in names {
            write_wav(&dir.0.join(name), 0.0, 0.25);
        }
        std::fs::write(dir.0.join("bad.wav"), b"not audio").unwrap();
        let mut engine = None;
        let (mut harness, uid) = harness(&mut engine);
        let before = pattern(&mut harness, uid);
        let rows = rows(&harness);
        let samples = |harness: &mut Harness<'static, App>| {
            harness.state_mut().model_mut().song().samples.len()
        };
        let had = samples(&mut harness);
        let undo = undo_key(&mut harness);
        // Step 10, row 2.
        let at = rows.min + vec2(63.0, 60.0);
        drop_files(&mut harness, at, &[dir.0.join("bad.wav")]);
        assert_eq!(pattern(&mut harness, uid), before);
        assert_eq!(undo_key(&mut harness), undo, "no step");
        assert_eq!(samples(&mut harness), had);
        harness.get_by_label_contains("bad.wav");

        let files: Vec<_> = names.iter().map(|name| dir.0.join(name)).collect();
        drop_files(&mut harness, at, &files);
        let dropped = pattern(&mut harness, uid);
        let model = harness.state_mut().model_mut();
        let name = model.undo_name().expect("the drop's step");
        assert_eq!((name.key, name.count), (undo::ADD_SAMPLES, Some(2)));
        let samples = &model.song().samples;
        let placed: Vec<&str> = (0..4)
            .filter_map(|row| Some(samples[&dropped.cell(10, row)?.sample].name.as_str()))
            .collect();
        assert_eq!(
            placed,
            ["one", "two"],
            "from row 2 down, the bad one left out, three past the last row"
        );
        let cell = dropped.cell(10, 2).unwrap();
        assert_eq!((cell.volume, cell.transpose), (RuscelloCell::VOLUME, 0));
    }
}
