//! The main window over a new song of two Probe tracks and a Rodomonte track, its engine run a
//! block a frame with no audio device. The song starts modified, so closing the window asks
//! "save first". Open… and Keys… stand for the menu bar, New scope for View's item over the
//! master; the first track is the focused editor, so a copy names its pattern on the system
//! clipboard. A knob a parameter and a row of the other controls over the first track, with a
//! latch keyboard, the two layouts of the pattern chooser and the preset chooser, stand for the
//! panels Probe has not; Rodomonte's, Ferrau's and Angelica's panels are in the rack.

use cleo_engine::{Engine, EngineSetup, StripId, TapPoint};
use cleo_model::clipboard::Owner;
use cleo_model::{FilePreferences, Info, Model, Song};
use cleo_modules::ModuleState;
use cleo_ui::file_dialog::FileKind;
use cleo_ui::widgets::{self, Axis, Chooser, Layout, Lit, Param, Size};
use cleo_ui::{App, Strings, UiState};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

const BLOCK: usize = 256;

struct Preview {
    app: App,
    engine: Engine,
    strings: Strings,
    /// The latch keyboard's keys.
    chord: BTreeSet<u8>,
}

impl eframe::App for Preview {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.logic(ctx, frame);
        let mut outputs = [[0.0; BLOCK]; 2];
        let mut outputs: Vec<&mut [f32]> = outputs.iter_mut().map(|o| &mut o[..]).collect();
        self.engine
            .process(&[], &mut outputs, BLOCK, Instant::now());
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        egui::Panel::top("preview").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Open…").clicked() {
                    self.app.open_song(frame);
                }
                if ui.button("Keys…").clicked() {
                    self.app.edit_keys();
                }
                if ui.button("New scope").clicked() {
                    self.app.new_scope(TapPoint::Post(StripId::Master));
                }
                let model = self.app.model_mut();
                let tracks: Vec<_> = (model.song().tracks.iter())
                    .map(|track| (track.uid, track.module.module_type().params.len()))
                    .collect();
                for &(uid, params) in &tracks {
                    for index in 0..params {
                        let param = Param::module(uid, index, None);
                        widgets::knob(ui, model, &self.strings, param, Size::Medium);
                    }
                }
            });
            let mut preset_file = None;
            ui.horizontal(|ui| {
                let model = self.app.model_mut();
                let strings = &self.strings;
                let uid = model.song().tracks[0].uid;
                let param = |index| Param::module(uid, index, None);
                ui.push_id("slider", |ui| {
                    let size = egui::vec2(120.0, widgets::SLIDER_WIDTH);
                    widgets::slider(ui, model, strings, param(0), Axis::Horizontal, size)
                });
                ui.push_id("stepper", |ui| {
                    widgets::stepper(ui, model, strings, param(0))
                });
                ui.push_id("switch", |ui| widgets::switch(ui, model, strings, param(1)));
                ui.push_id("selector", |ui| {
                    widgets::selector(ui, model, strings, param(1))
                });
                ui.push_id("pad", |ui| {
                    widgets::xy_pad(ui, model, strings, [param(0), param(1)], 80.0, None)
                });
                widgets::led(ui, Lit::Blinking);
                let peaks = (model.values(StripId::Master)).expect("the master").peaks();
                widgets::meter(ui, &peaks, widgets::METER_RANGE, Axis::Horizontal, 120.0);
                let keys = widgets::Keys::Latch(&mut self.chord);
                widgets::keyboard(ui, "Chord", 2, keys, egui::vec2(180.0, 40.0));
                widgets::pattern_chooser(ui, model, strings, Chooser::Module(uid), Layout::Banks);
                let second = model.song().tracks[1].uid;
                widgets::pattern_chooser(ui, model, strings, Chooser::Module(second), Layout::Row);
                let (_, file) = widgets::preset_chooser(ui, model, strings, uid);
                preset_file = file.map(|mode| (uid, mode));
                widgets::name_field(ui, model, strings, uid);
            });
            if let Some((uid, mode)) = preset_file {
                self.app.preset_file(frame, uid, FileKind::Preset, mode);
            }
        });
        self.app.ui(ui, frame);
    }
}

fn main() -> eframe::Result {
    let mut song = Song::new(120);
    for name in ["Probe 1", "Probe 2"] {
        song.add(ModuleState::new("probe").expect("the test module"), name);
    }
    song.add(ModuleState::new("rodomonte").expect("Rodomonte"), "Bass");
    song.add(ModuleState::new("ferrau").expect("Ferrau"), "String bass");
    song.add(ModuleState::new("angelica").expect("Angelica"), "Chords");
    song.add(ModuleState::new("astolfo").expect("Astolfo"), "Pad");
    song.add(ModuleState::new("armida").expect("Armida"), "Chord synth");
    song.add(ModuleState::new("margutte").expect("Margutte"), "Acid bass");
    let setup = EngineSetup {
        fs: 48000.0,
        max_block: BLOCK,
        driver_inputs: 2,
        driver_outputs: 2,
        workers: 0,
        realtime: false,
    };
    let first = song.tracks[0].uid;
    let (mut model, engine) = Model::new(song, setup);
    model.set_resources(std::env::var_os("CLEO_RESOURCES").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources"),
        PathBuf::from,
    ));
    model.set_owner(Some(Owner::Module(first)));
    model.set_info(Info {
        name: "Preview".to_owned(),
        ..Info::default()
    });
    let preferences = FilePreferences {
        tempo: 120,
        autoplay: false,
        save_mode: None,
    };
    let state = UiState::default();
    let options = eframe::NativeOptions {
        viewport: cleo_ui::viewport(&state).with_title("Cleo preview"),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        "Cleo preview",
        options,
        Box::new(|cc| {
            let app = App::new(&cc.egui_ctx, model, preferences, state);
            Ok(Box::new(Preview {
                app,
                engine,
                strings: Strings::english(),
                chord: BTreeSet::new(),
            }))
        }),
    )
}
