//! The main window over a new song of Probe tracks, its engine built but not driven. The song
//! starts modified, so closing the window asks "save first".

use cleo_engine::EngineSetup;
use cleo_model::{FilePreferences, Info, Model, Song};
use cleo_modules::ModuleState;
use cleo_ui::{App, UiState};

fn main() -> eframe::Result {
    let mut song = Song::new(120);
    for name in ["Probe 1", "Probe 2"] {
        song.add(ModuleState::new("probe").expect("the test module"), name);
    }
    let setup = EngineSetup {
        fs: 48000.0,
        max_block: 256,
        driver_inputs: 2,
        driver_outputs: 2,
        workers: 0,
        realtime: false,
    };
    let (mut model, _engine) = Model::new(song, setup);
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
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, model, preferences, state)))),
    )
}
