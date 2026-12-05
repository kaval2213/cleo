//! The browser: the module types to add and the samples to import.

use crate::file_dialog::FileKind;
use crate::keys;
use crate::state::BrowserTab;
use crate::strings::Strings;
use crate::widgets::{ModuleDrag, SampleFileDrag, StepsDrag};
use cleo_model::{Location, Model};
use cleo_module::{Kind, ModuleType};
use cleo_modules::MODULE_TYPES;
use egui::{DragAndDrop, Label, ScrollArea, Sense, TextEdit, Ui};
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

/// What Listen plays: a folder's file or a song sample.
#[derive(Debug, PartialEq)]
pub(crate) enum Listened {
    File(PathBuf),
    Sample(u32),
}

/// A song sample's context menu item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleAsked {
    Listen,
    Properties,
    Export,
    Locate,
    Delete,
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
    /// Memoria's steps dropped on the browser, to become a song sample.
    pub(crate) steps: Option<StepsDrag>,
    /// A song sample's menu item chosen.
    pub(crate) sample: Option<(u32, SampleAsked)>,
}

/// The tabs, the filter and the shown list; `listening` is what Listen plays.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    model: &Model,
    browser: &mut Browser,
    tab: &mut BrowserTab,
    favourites: &mut Vec<PathBuf>,
    listening: Option<&Listened>,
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
    let released = ctx.input(|input| input.pointer.any_released());
    if (released) && (ui.rect_contains_pointer(ui.max_rect())) {
        asked.steps = DragAndDrop::take_payload::<StepsDrag>(&ctx).map(|steps| (*steps).clone());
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
            BrowserTab::Samples => {
                let pass = ctx.cumulative_pass_nr();
                let focused = ctx.input(|input| input.viewport().focused);
                let regained = (focused == Some(true)) && (browser.focused == Some(false));
                let hidden = browser.drawn.is_none_or(|drawn| drawn + 1 < pass);
                (browser.drawn, browser.focused) = (Some(pass), focused);
                browser.sync(favourites, hidden || regained);
                song_samples(ui, strings, model, &needle, listening, &mut asked);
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
        listening: Option<&Listened>,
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
                if matches!(listening, Some(Listened::File(file)) if *file == entry.path) {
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

/// The song's samples as a group named after the song, in [`natural`] order, each with its
/// context menu.
fn song_samples(
    ui: &mut Ui,
    strings: &Strings,
    model: &Model,
    needle: &str,
    listening: Option<&Listened>,
    asked: &mut Asked,
) {
    let song = model.song();
    ui.strong(crate::app::song_name(model, strings));
    let mut shown: Vec<_> = (song.samples.iter())
        .filter(|(_, sample)| sample.name.to_lowercase().contains(needle))
        .collect();
    shown.sort_by(|(_, a), (_, b)| natural(&a.name, &b.name));
    for (&id, sample) in shown {
        let users: Vec<&str> = (song.sample_users(id).into_iter())
            .map(|uid| song.track(uid).name.as_str())
            .collect();
        let broken = sample.broken.is_some();
        let named = |key| strings.format(key, &[("sample", sample.name.as_str().into())]);
        let text = match (broken, users.is_empty()) {
            (true, _) => named(keys::SAMPLE_BROKEN),
            (false, true) => named(keys::SAMPLE_UNUSED),
            (false, false) => sample.name.clone(),
        };
        let mut tooltip = vec![sample.name.clone()];
        if broken {
            tooltip.push(strings.get(keys::SAMPLE_BROKEN_TOOLTIP));
        }
        tooltip.push(if users.is_empty() {
            strings.get(keys::SAMPLE_UNUSED_TOOLTIP)
        } else {
            let tracks = users.join(", ");
            strings.format(keys::SAMPLE_USERS_TOOLTIP, &[("tracks", tracks.into())])
        });
        let entry = ui.add(Label::new(text).sense(Sense::click()));
        let entry = entry.on_hover_text(tooltip.join("\n"));
        let mut stop = false;
        let mut item = |ui: &mut Ui, key, chosen| {
            if ui.button(strings.get(key)).clicked() {
                asked.sample = Some((id, chosen));
            }
        };
        entry.context_menu(|ui| {
            if broken {
                item(ui, keys::SAMPLE_LOCATE, SampleAsked::Locate);
                item(ui, keys::SAMPLE_DELETE, SampleAsked::Delete);
                return;
            }
            if listening == Some(&Listened::Sample(id)) {
                stop = ui.button(strings.get(keys::BROWSER_STOP)).clicked();
            } else {
                item(ui, keys::BROWSER_LISTEN, SampleAsked::Listen);
            }
            item(ui, keys::SAMPLE_PROPERTIES, SampleAsked::Properties);
            if sample.location == Location::Embedded {
                item(ui, keys::SAMPLE_EXPORT, SampleAsked::Export);
            }
            item(ui, keys::SAMPLE_DELETE, SampleAsked::Delete);
        });
        asked.stop |= stop;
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
pub(crate) mod tests {
    use super::read_folder;
    use crate::App;
    use crate::app::tests::in_pane;
    use crate::state::{BrowserTab, MIN_WINDOW, UiState};
    use cleo_engine::{Engine, EngineSetup};
    use cleo_model::{Broken, FilePreferences, Model, Song};
    use cleo_module::{Depth, SampleData, Samples};
    use cleo_modules::ModuleState;
    use egui::{DroppedFile, Event, Modifiers, PointerButton, Pos2, Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    pub(crate) struct TempDir(pub(crate) PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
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
    pub(crate) fn write_wav(path: &Path, bpm: f64, seconds: f64) {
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
    pub(crate) struct Dropped(pub(crate) PathBuf);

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

    /// One Probe track, Lead.
    fn lead_song() -> (Song, cleo_engine::NodeId) {
        let mut song = Song::new(120);
        let lead = song.add(ModuleState::new("probe").unwrap(), "Lead");
        (song, lead)
    }

    fn harness_with(engine: &mut Option<Engine>, state: UiState) -> Harness<'static, App> {
        song_harness(engine, lead_song().0, state)
    }

    fn song_harness(
        engine: &mut Option<Engine>,
        song: Song,
        mut state: UiState,
    ) -> Harness<'static, App> {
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
        let lead = in_pane(&harness, "Rack", Role::Label, "Lead").rect();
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

    /// Lead playing the sample Take, broken if `broken`, and the unused sample Spare, on the
    /// Samples tab.
    fn samples_song_harness(engine: &mut Option<Engine>, broken: bool) -> Harness<'static, App> {
        let (mut song, lead) = lead_song();
        let data = || SampleData::new(8000.0, Depth::Float, Samples::F32([[0.5; 8].into()].into()));
        let take = song.create_sample("Take", data());
        song.create_sample("Spare", data());
        if broken {
            song.samples.get_mut(&take).unwrap().broken = Some(Broken {
                cause: "gone".to_owned(),
                relative: None,
            });
        }
        if let ModuleState::Probe(probe) = &mut song.track_mut(lead).module {
            probe.sample = Some(take);
        }
        let state = UiState {
            browser_tab: BrowserTab::Samples,
            ..UiState::default()
        };
        song_harness(engine, song, state)
    }

    fn sample_names(harness: &mut Harness<'_, App>) -> Vec<String> {
        let samples = &harness.state_mut().model_mut().song().samples;
        samples.values().map(|sample| sample.name.clone()).collect()
    }

    fn choose_on(harness: &mut Harness<'_, App>, entry: &str, item: &str) {
        harness.get_by_label(entry).click_secondary();
        harness.run();
        harness.get_by_label(item).click();
        harness.run();
    }

    #[test]
    fn used_sample_delete_asks_naming_its_users() {
        let mut engine = None;
        let mut harness = samples_song_harness(&mut engine, false);
        assert!(
            harness.query_by_label("Untitled").is_some(),
            "the song's group"
        );
        choose_on(&mut harness, "Take", "Delete");
        let question = "Delete the sample Take? Lead will no longer play it.";
        assert!(harness.query_by_label(question).is_some());
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.query_by_label(question).is_none());
        assert_eq!(
            sample_names(&mut harness),
            ["Take", "Spare"],
            "Cancel the default"
        );
        choose_on(&mut harness, "Take", "Delete");
        harness.get_by_label("Delete").click();
        harness.run();
        assert_eq!(sample_names(&mut harness), ["Spare"]);
        let app = harness.state_mut();
        let ModuleState::Probe(probe) = &app.model_mut().song().tracks[0].module else {
            unreachable!("a Probe track");
        };
        assert_eq!(probe.sample, None, "its user dropped it");
    }

    #[test]
    fn unused_sample_deletes_at_once() {
        let mut engine = None;
        let mut harness = samples_song_harness(&mut engine, false);
        choose_on(&mut harness, "Spare (unused)", "Delete");
        assert!(harness.query_by_label("Warning").is_none(), "no question");
        assert_eq!(sample_names(&mut harness), ["Take"]);
    }

    #[test]
    fn broken_sample_offers_locate_and_delete() {
        let mut engine = None;
        let mut harness = samples_song_harness(&mut engine, true);
        harness.get_by_label("Take (broken)").click_secondary();
        harness.run();
        assert!(harness.query_by_label("Locate…").is_some());
        assert!(harness.query_by_label("Delete").is_some());
        assert!(harness.query_by_label("Listen").is_none());
        assert!(harness.query_by_label("Export…").is_none());
    }

    #[test]
    fn song_sample_listens_and_stops() {
        let mut engine = None;
        let mut harness = samples_song_harness(&mut engine, false);
        let mut process = |harness: &mut Harness<'_, App>| {
            harness.step();
            let now = std::time::Instant::now();
            engine.as_mut().unwrap().process(&[], &mut [], 4, now);
            harness.state_mut().model_mut().remote().previewing()
        };
        choose_on(&mut harness, "Take", "Listen");
        assert!(process(&mut harness));
        choose_on(&mut harness, "Take", "Stop");
        assert!(!process(&mut harness));
    }

    #[test]
    fn unset_value_shows_the_files_and_reset_returns_to_it() {
        let mut engine = None;
        let (mut song, _) = lead_song();
        let data = SampleData::new(8000.0, Depth::Float, Samples::F32([[0.5; 8].into()].into()));
        let take = song.create_sample("Take", data);
        song.samples.get_mut(&take).unwrap().file_settings.tempo_bpm = Some(120.0);
        let state = UiState {
            browser_tab: BrowserTab::Samples,
            ..UiState::default()
        };
        let mut harness = song_harness(&mut engine, song, state);
        choose_on(&mut harness, "Take (unused)", "Properties…");
        let tempo = |harness: &Harness<'_, App>| {
            let field = harness.get_by_role_and_label(Role::TextInput, "Tempo (BPM)");
            field.value().unwrap_or_default()
        };
        let reset = |harness: &Harness<'_, App>| {
            let mut buttons = harness.get_all_by_role_and_label(Role::Button, "Reset");
            let button = buttons.next().expect("the tempo's reset");
            button.accesskit_node().is_disabled()
        };
        let own = |harness: &mut Harness<'_, App>| {
            let samples = &harness.state_mut().model_mut().song().samples;
            samples[&take].settings.tempo_bpm
        };
        assert_eq!(tempo(&harness), "120", "the file's");
        assert!(reset(&harness), "nothing to reset");

        harness
            .get_by_role_and_label(Role::TextInput, "Tempo (BPM)")
            .focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, egui::Key::A);
        let field = harness.get_by_role_and_label(Role::TextInput, "Tempo (BPM)");
        field.type_text("90");
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(
            own(&mut harness),
            Some(90.0),
            "Enter took it and pressed OK"
        );
        choose_on(&mut harness, "Take (unused)", "Properties…");
        assert_eq!(tempo(&harness), "90");
        assert!(!reset(&harness));

        (harness.get_all_by_role_and_label(Role::Button, "Reset"))
            .next()
            .unwrap()
            .click();
        harness.run();
        assert_eq!(own(&mut harness), None);
        assert_eq!(tempo(&harness), "120", "the file's again");
    }
}
