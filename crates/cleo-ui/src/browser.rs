//! The browser: the module types to add and the samples to import.

use crate::file_dialog::FileKind;
use crate::keys;
use crate::state::BrowserTab;
use crate::strings::Strings;
use crate::widgets::{ModuleDrag, SampleFileDrag};
use cleo_module::{Kind, ModuleType};
use cleo_modules::MODULE_TYPES;
use egui::{Label, ScrollArea, Sense, TextEdit, Ui};
use std::cmp::Ordering;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The catalogue's name of the module type `id`; an id this version does not know shows as it
/// is.
pub(crate) fn module_name(strings: &Strings, id: &str) -> String {
    if MODULE_TYPES.iter().any(|module_type| module_type.id == id) {
        strings.get(&format!("module-{id}"))
    } else {
        id.to_owned()
    }
}

/// What the window keeps of the browser while it runs.
#[derive(Default)]
pub(crate) struct Browser {
    /// The name filter over the shown list.
    pub(crate) filter: String,
    /// The favourite folders' listings, in their order.
    folders: Vec<Folder>,
    /// The pass the Samples tab was last drawn in.
    drawn: Option<u64>,
    focused: Option<bool>,
}

struct Folder {
    favourite: PathBuf,
    /// The favourite or a subfolder entered from it.
    shown: PathBuf,
    entries: Vec<Entry>,
}

#[derive(Debug, PartialEq)]
struct Entry {
    /// The entry's own, a link's too.
    name: String,
    path: PathBuf,
    folder: bool,
}

/// What a frame of the browser asks of the window.
#[derive(Default)]
pub(crate) struct Asked {
    /// The module type double-clicked.
    pub(crate) added: Option<&'static ModuleType>,
    pub(crate) add_folder: bool,
    /// A file to listen to.
    pub(crate) listen: Option<PathBuf>,
    /// Stop listening.
    pub(crate) stop: bool,
    /// Files dropped from the system over the browser.
    pub(crate) dropped: Vec<PathBuf>,
}

/// The tabs, the filter and the shown list; `listening` is the file Listen plays.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    browser: &mut Browser,
    tab: &mut BrowserTab,
    favourites: &mut Vec<PathBuf>,
    listening: Option<&Path>,
) -> Asked {
    let mut asked = Asked::default();
    let ctx = ui.ctx().clone();
    let pointer = ctx.input(|input| input.pointer.latest_pos());
    // Where the system gives no position during its drag, a drop anywhere counts.
    if pointer.is_none_or(|pos| ui.max_rect().contains(pos)) {
        asked.dropped = ctx.input(|input| {
            let files = input.raw.dropped_files.iter();
            files.map(|file| file.path().to_owned()).collect()
        });
    }
    ui.horizontal(|ui| {
        let modules = strings.get(keys::BROWSER_MODULES);
        ui.selectable_value(tab, BrowserTab::Modules, modules);
        let samples = strings.get(keys::BROWSER_SAMPLES);
        ui.selectable_value(tab, BrowserTab::Samples, samples);
    });
    let label = strings.get(keys::BROWSER_FILTER);
    let field = TextEdit::singleline(&mut browser.filter)
        .hint_text(&label)
        .desired_width(f32::INFINITY);
    let field = ui.add(field);
    ctx.accesskit_node_builder(field.id, |node| node.set_label(label.as_str()));
    let needle = browser.filter.to_lowercase();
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
                            asked.added = Some(module_type);
                        }
                    }
                }
            }
            // shortcut: no song's samples until their group.
            BrowserTab::Samples => {
                let pass = ctx.cumulative_pass_nr();
                let focused = ctx.input(|input| input.viewport().focused);
                let regained = (focused == Some(true)) && (browser.focused == Some(false));
                let hidden = browser.drawn.is_none_or(|drawn| drawn + 1 < pass);
                (browser.drawn, browser.focused) = (Some(pass), focused);
                browser.sync(favourites, hidden || regained);
                if ui.button(strings.get(keys::BROWSER_ADD_FOLDER)).clicked() {
                    asked.add_folder = true;
                }
                for (index, folder) in browser.folders.iter_mut().enumerate() {
                    if folder.show(ui, strings, &needle, listening, &mut asked) {
                        favourites.remove(index);
                        break;
                    }
                }
            }
        });
    asked
}

impl Browser {
    /// A listing a favourite, read again when `reread`.
    fn sync(&mut self, favourites: &[PathBuf], reread: bool) {
        let mut old = std::mem::take(&mut self.folders);
        self.folders = (favourites.iter())
            .map(
                |favourite| match old.iter().position(|folder| &folder.favourite == favourite) {
                    Some(index) => {
                        let mut folder = old.swap_remove(index);
                        if reread {
                            folder.entries = read_folder(&folder.shown);
                        }
                        folder
                    }
                    None => Folder {
                        favourite: favourite.clone(),
                        shown: favourite.clone(),
                        entries: read_folder(favourite),
                    },
                },
            )
            .collect();
    }
}

impl Folder {
    /// Its heading and entries; true when Remove is chosen.
    fn show(
        &mut self,
        ui: &mut Ui,
        strings: &Strings,
        needle: &str,
        listening: Option<&Path>,
        asked: &mut Asked,
    ) -> bool {
        let mut removed = false;
        ui.horizontal(|ui| {
            let favourite = &self.favourite;
            let name = (favourite.file_name()).map_or_else(
                || favourite.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            );
            let heading = ui
                .strong(name)
                .on_hover_text(self.shown.display().to_string());
            heading.context_menu(|ui| {
                removed = ui
                    .button(strings.get(keys::BROWSER_REMOVE_FOLDER))
                    .clicked();
            });
            if ui
                .small_button(strings.get(keys::BROWSER_REFRESH))
                .clicked()
            {
                self.entries = read_folder(&self.shown);
            }
        });
        let mut entered = None;
        if (self.shown != self.favourite)
            && ui.add(Label::new("..").sense(Sense::click())).clicked()
        {
            entered = self.shown.parent().map(Path::to_owned);
        }
        let shown =
            (self.entries.iter()).filter(|entry| entry.name.to_lowercase().contains(needle));
        for entry in shown {
            if entry.folder {
                let label = Label::new(format!("{}/", entry.name)).sense(Sense::click());
                if ui.add(label).clicked() {
                    entered = Some(entry.path.clone());
                }
                continue;
            }
            let label = Label::new(&entry.name).sense(Sense::click_and_drag());
            let response = ui.add(label);
            response.dnd_set_drag_payload(SampleFileDrag(entry.path.clone()));
            response.context_menu(|ui| {
                if listening == Some(entry.path.as_path()) {
                    asked.stop = ui.button(strings.get(keys::BROWSER_STOP)).clicked();
                } else if ui.button(strings.get(keys::BROWSER_LISTEN)).clicked() {
                    asked.listen = Some(entry.path.clone());
                }
            });
        }
        if let Some(folder) = entered {
            self.entries = read_folder(&folder);
            self.shown = folder;
        }
        removed
    }
}

/// The folder's own entries, one level: its subfolders, then its audio files, each in
/// [`natural`] order, a link under its own name. An unreadable folder lists nothing and an
/// unreadable entry or a broken link is passed over.
// shortcut: read on the UI's thread, so a slow (network) folder stalls the frame; read it on
// the sample worker if a user meets one.
fn read_folder(folder: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = (read.flatten())
        .filter_map(|entry| {
            let path = entry.path();
            let folder = std::fs::metadata(&path).ok()?.is_dir();
            let name = entry.file_name().to_string_lossy().into_owned();
            (folder || is_audio(&path)).then_some(Entry { name, path, folder })
        })
        .collect();
    entries.sort_by(|a, b| (b.folder.cmp(&a.folder)).then_with(|| natural(&a.name, &b.name)));
    entries
}

fn is_audio(path: &Path) -> bool {
    let extension = path.extension().and_then(OsStr::to_str);
    extension.is_some_and(|extension| {
        let extension = extension.to_lowercase();
        FileKind::Sample.extensions().contains(&extension.as_str())
    })
}

/// By name ignoring case, a run of digits by its value (`kick2` before `kick10`); names equal
/// so by their characters.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let order = match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let (m, n) = (digits(&mut x), digits(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                (m.len().cmp(&n.len())).then_with(|| m.cmp(n))
            }
            (Some(p), Some(q)) => {
                x.next();
                y.next();
                p.to_lowercase().cmp(q.to_lowercase())
            }
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

fn digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    std::iter::from_fn(|| chars.next_if(char::is_ascii_digit)).collect()
}

#[cfg(test)]
mod tests {
    use super::read_folder;
    use crate::App;
    use crate::state::{BrowserTab, MIN_WINDOW, UiState};
    use cleo_engine::{Engine, EngineSetup};
    use cleo_model::{FilePreferences, Model, Song};
    use cleo_module::{Depth, SampleData, Samples};
    use cleo_modules::ModuleState;
    use egui::{DroppedFile, Event, Modifiers, PointerButton, Pos2, Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "cleo-ui-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Mono 16-bit at 8000 Hz: `seconds` of 5 ms clicks at `bpm`, or of silence for 0 BPM.
    fn write_wav(path: &Path, bpm: f64, seconds: f64) {
        let fs = 8000.0;
        let beat = if bpm > 0.0 {
            (fs * 60.0 / bpm) as usize
        } else {
            usize::MAX
        };
        let frames: Box<[i16]> = (0..(fs * seconds) as usize)
            .map(|i| if i % beat < 40 { 26000 } else { 0 })
            .collect();
        let samples = Samples::I16 {
            channels: [frames].into(),
            scale: 1.0 / 32768.0,
        };
        let data = SampleData::new(fs, Depth::Int(16), samples);
        cleo_formats::write_wav(File::create(path).unwrap(), &data).unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        read_folder(dir)
            .into_iter()
            .map(|entry| entry.name)
            .collect()
    }

    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            fs::read(&self.0).map_err(|error| error.to_string())
        }
    }

    /// One Probe track; the bottom panel hidden.
    fn harness(engine: &mut Option<Engine>) -> Harness<'static, App> {
        harness_with(engine, UiState::default())
    }

    /// The Samples tab over `favourite`.
    fn samples_harness(engine: &mut Option<Engine>, favourite: &Path) -> Harness<'static, App> {
        let state = UiState {
            browser_tab: BrowserTab::Samples,
            favourites: vec![favourite.to_owned()],
            ..UiState::default()
        };
        harness_with(engine, state)
    }

    fn harness_with(engine: &mut Option<Engine>, mut state: UiState) -> Harness<'static, App> {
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
        state.bottom.shown = false;
        let mut harness = Harness::builder()
            .with_size(MIN_WINDOW)
            .with_step_dt(1.0 / 60.0)
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, preferences, state));
        harness.run();
        harness
    }

    fn track_names(harness: &mut Harness<'_, App>) -> Vec<String> {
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
        assert_eq!(track_names(&mut harness), ["Lead", "Probe effect"]);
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
        assert_eq!(
            track_names(&mut harness),
            ["Probe", "Lead"],
            "before the panel"
        );
    }

    #[test]
    fn entries_sort_folders_first_natural_ignoring_case() {
        let dir = TempDir::new();
        for name in ["Kick10.wav", "kick2.wav", "notes.txt", "Snare.AIF"] {
            File::create(dir.0.join(name)).unwrap();
        }
        fs::create_dir(dir.0.join("a")).unwrap();
        assert_eq!(names(&dir.0), ["a", "kick2.wav", "Kick10.wav", "Snare.AIF"]);
    }

    #[cfg(unix)]
    #[test]
    fn link_shows_under_its_own_name() {
        let dir = TempDir::new();
        File::create(dir.0.join("kick.wav")).unwrap();
        fs::create_dir(dir.0.join("drums")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("kick.wav"), dir.0.join("alias.wav")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("drums"), dir.0.join("kits")).unwrap();
        let entries = read_folder(&dir.0);
        let listed: Vec<(&str, bool)> = (entries.iter())
            .map(|entry| (entry.name.as_str(), entry.folder))
            .collect();
        assert_eq!(
            listed,
            [
                ("drums", true),
                ("kits", true),
                ("alias.wav", false),
                ("kick.wav", false),
            ]
        );
    }

    #[test]
    fn folder_is_reread_when_shown_and_on_refresh() {
        let dir = TempDir::new();
        File::create(dir.0.join("one.wav")).unwrap();
        let mut engine = None;
        let mut harness = samples_harness(&mut engine, &dir.0);
        assert!(harness.query_by_label("one.wav").is_some());
        File::create(dir.0.join("two.wav")).unwrap();
        harness.run();
        assert!(
            harness.query_by_label("two.wav").is_none(),
            "nothing watches"
        );
        harness.get_by_label("Modules").click();
        harness.run();
        harness.get_by_label("Samples").click();
        harness.run();
        assert!(harness.query_by_label("two.wav").is_some(), "shown again");
        File::create(dir.0.join("three.wav")).unwrap();
        harness.get_by_label("Refresh").click();
        harness.run();
        assert!(harness.query_by_label("three.wav").is_some());
    }

    #[test]
    fn subfolder_lists_in_place_under_dot_dot() {
        let dir = TempDir::new();
        fs::create_dir(dir.0.join("kits")).unwrap();
        File::create(dir.0.join("kits").join("kick.wav")).unwrap();
        let mut engine = None;
        let mut harness = samples_harness(&mut engine, &dir.0);
        harness.get_by_label("kits/").click();
        harness.run();
        assert!(harness.query_by_label("kick.wav").is_some());
        harness.get_by_label("..").click();
        harness.run();
        assert!(harness.query_by_label("kick.wav").is_none());
        assert!(harness.query_by_label("kits/").is_some());
    }

    /// Steps until `done`, the worker's results arriving meanwhile.
    fn wait(harness: &mut Harness<'_, App>, mut done: impl FnMut(&mut App) -> bool) {
        for _ in 0..400 {
            harness.step();
            if done(harness.state_mut()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the worker did not answer");
    }

    #[test]
    fn dropped_wav_imports_and_gets_its_tempo() {
        let dir = TempDir::new();
        let wav = dir.0.join("Loop.wav");
        write_wav(&wav, 120.0, 10.0);
        let mut engine = None;
        let mut harness = harness(&mut engine);
        let browser = harness.get_by_label("Filter").rect().center();
        harness.hover_at(browser);
        harness
            .input_mut()
            .dropped_files
            .push(Arc::new(Dropped(wav)));
        wait(&mut harness, |app| {
            let samples = &app.model_mut().song().samples;
            samples
                .values()
                .any(|sample| sample.file_settings.tempo_bpm.is_some())
        });
        let app = harness.state_mut();
        let sample = app.model_mut().song().samples.values().next().unwrap();
        assert_eq!(sample.name, "Loop");
        let bpm = sample.file_settings.tempo_bpm.unwrap();
        assert!((bpm - 120.0).abs() < 2.0, "{bpm} BPM");
        assert!(app.model_mut().modified());
    }

    /// Chooses the context menu's `item` over the file `hit.wav`.
    fn choose(harness: &mut Harness<'_, App>, item: &str) {
        harness.get_by_label("hit.wav").click_secondary();
        harness.run();
        harness.get_by_label(item).click();
        harness.run();
    }

    #[test]
    fn listen_plays_a_file_and_stop_stops_it() {
        let dir = TempDir::new();
        write_wav(&dir.0.join("hit.wav"), 0.0, 4.0);
        let mut engine = None;
        let mut harness = samples_harness(&mut engine, &dir.0);
        choose(&mut harness, "Listen");
        wait(&mut harness, |app| {
            engine
                .as_mut()
                .unwrap()
                .process(&[], &mut [], 64, std::time::Instant::now());
            app.model_mut().remote().previewing()
        });
        choose(&mut harness, "Stop");
        harness.step();
        engine
            .as_mut()
            .unwrap()
            .process(&[], &mut [], 64, std::time::Instant::now());
        assert!(!harness.state_mut().model_mut().remote().previewing());
    }
}
