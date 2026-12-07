use crate::browser::{self, Browser, Listened, SampleAsked};
use crate::connections;
use crate::dialogs::{self, Buttons, Kind, Notice, SkippedAnswer};
use crate::editors::assistant::{self, AssistantWindow, At};
use crate::editors::beatrice;
use crate::editors::piano_roll::{self, PianoRoll, Target};
use crate::editors::take_view;
use crate::editors::track_view::{
    self, Asked, BarDialog, KeyStrip, Row, TrackSelection, TrackView,
};
use crate::export::ExportDialog;
use crate::file_dialog::{FileDialog, FileKind, Mode};
use crate::keys;
use crate::missing_samples::{self, MissingSamples};
use crate::mixer;
use crate::rack::{self, Rack};
use crate::sample_properties;
use crate::shortcuts::{Action, KeyMapEditor, Shortcuts};
use crate::song_properties::{self, SongProperties};
use crate::state::{BrowserTab, PanelLayout, Tab, UiState};
use crate::strings::Strings;
use crate::tool_bar::{self, ToolBar};
use crate::widgets::{self, Scope, ScopeSettings, StepsDrag};
use cleo_engine::{BARS, Command, NodeId, RenderProgress, StripId, TapPoint};
use cleo_formats::SampleFile;
use cleo_model::clipboard::Owner;
use cleo_model::{
    Answer, Done, Event, Export, Exported, FilePreferences, Files, Job, JobId, Loop, Model,
    Request, SampleWorker, SaveMode, Settings, Static,
};
use cleo_module::ModuleType;
use cleo_modules::ModuleState;
use cleo_theory::romantext::Skipped;
use egui::{
    CentralPanel, Checkbox, Context, Id, Panel, Rect, Response, Role, Ui, ViewportCommand,
    WidgetInfo, Window, pos2, vec2,
};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::task::Poll;
use std::time::{Duration, Instant};

/// Meters move and the transport runs at this frame time.
const FRAME: Duration = Duration::from_millis(33);
/// −90 dBFS: a strip's peak above it keeps the meters repainting.
const SILENT: f32 = 3.1622776e-5;

/// The window over the model: the song is the truth, the window draws it.
pub struct App {
    model: Model,
    files: Files,
    samples: SampleWorker,
    state: UiState,
    strings: Strings,
    /// Shown one at a time, the oldest first.
    notices: Vec<Notice>,
    /// A `RomanText` import's bars and what it left out, sorted by line, while its dialog shows.
    skipped: Option<(u16, Vec<Skipped>)>,
    file_dialog: Option<FileDialog>,
    /// The track a preset file dialog is for.
    preset_track: Option<NodeId>,
    key_map_editor: Option<KeyMapEditor>,
    shortcuts: Shortcuts,
    /// The file actions let the window close.
    quitting: bool,
    tool_bar: ToolBar,
    /// The window's title as last sent.
    title: String,
    scopes: Vec<ScopeWindow>,
    /// Numbers the scopes' windows.
    next_scope: u64,
    rack: Rack,
    pub(crate) track_view: TrackView,
    pub(crate) piano_roll: PianoRoll,
    pub(crate) track_selection: Option<TrackSelection>,
    /// What the last MIDI import did to Beatrice, while its strip shows.
    pub(crate) key_strip: Option<KeyStrip>,
    bar_dialog: Option<BarDialog>,
    /// The rack's selection; the track headers show and set it too.
    pub(crate) selected: Option<NodeId>,
    /// The module the Remove module question is about.
    removing: Option<NodeId>,
    browser: Browser,
    /// What Listen plays, with a file's decode until it is done.
    listened: Option<(Listened, Option<JobId>)>,
    /// The sample a decode or tempo job is for.
    imports: BTreeMap<JobId, u32>,
    /// The song sample an Export or Locate dialog is for.
    sample_dialog: Option<u32>,
    /// The used sample the delete question is about.
    deleting: Option<u32>,
    /// The sample the Sample properties dialog is open for.
    properties: Option<u32>,
    song_info: Option<SongProperties>,
    /// The Save mode dialog's choice while it shows.
    save_mode: Option<SaveMode>,
    missing: Option<MissingSamples>,
    connections: bool,
    export: Option<ExportDialog>,
    /// The export rendering, its progress shown until it ends.
    rendering: Option<Arc<RenderProgress>>,
    assistant: Option<AssistantWindow>,
}

/// A floating scope window.
struct ScopeWindow {
    scope: Scope,
    id: Id,
    /// Its outer rectangle, as last drawn.
    rect: Rect,
}

impl App {
    pub fn new(ctx: &Context, model: Model, preferences: FilePreferences, state: UiState) -> Self {
        ctx.set_theme(state.theme);
        ctx.set_zoom_factor(state.zoom);
        let mut fonts = egui::FontDefinitions::default();
        // The proportional font lacks → and ←, which an imported Atlante voice's name shows; the
        // monospace font has them.
        (fonts.families.get_mut(&egui::FontFamily::Proportional))
            .expect("egui's proportional family")
            .push("Hack".to_owned());
        ctx.set_fonts(fonts);
        let wake = ctx.clone();
        let saved = state.scopes.clone();
        let mut app = Self {
            model,
            files: Files::new(preferences, move || wake.request_repaint()),
            samples: SampleWorker::new(),
            state,
            strings: Strings::english(),
            notices: Vec::new(),
            skipped: None,
            file_dialog: None,
            preset_track: None,
            key_map_editor: None,
            shortcuts: Shortcuts::default(),
            quitting: false,
            tool_bar: ToolBar::default(),
            title: String::new(),
            scopes: Vec::new(),
            next_scope: 0,
            rack: Rack::default(),
            track_view: TrackView::default(),
            piano_roll: PianoRoll::default(),
            track_selection: None,
            key_strip: None,
            assistant: None,
            bar_dialog: None,
            selected: None,
            removing: None,
            browser: Browser::default(),
            listened: None,
            imports: BTreeMap::new(),
            sample_dialog: None,
            deleting: None,
            properties: None,
            song_info: None,
            save_mode: None,
            missing: None,
            connections: false,
            export: None,
            rendering: None,
        };
        for scope in saved {
            app.open_scope(scope.point, scope.settings, scope.rect);
        }
        app
    }

    /// View > New scope: a floating scope window over `point`; none once the engine has every
    /// tap it can open.
    pub fn new_scope(&mut self, point: TapPoint) {
        let offset = 24.0 * (self.scopes.len() % 10) as f32;
        let rect = Rect::from_min_size(pos2(160.0 + offset, 120.0 + offset), vec2(520.0, 320.0));
        self.open_scope(point, ScopeSettings::default(), rect);
    }

    fn open_scope(&mut self, point: TapPoint, settings: ScopeSettings, rect: Rect) {
        if let Some(scope) = Scope::open(self.model.remote(), point, settings) {
            let id = Id::unique(("scope", self.next_scope));
            self.next_scope += 1;
            self.scopes.push(ScopeWindow { scope, id, rect });
        }
    }

    /// The scopes' taps on a new song's engine; the old engine's went with it.
    fn reopen_scopes(&mut self) {
        for window in std::mem::take(&mut self.scopes) {
            let ScopeWindow { scope, id, rect } = window;
            let point = scope.point();
            if let Some(scope) = Scope::open(self.model.remote(), point, scope.settings) {
                self.scopes.push(ScopeWindow { scope, id, rect });
            }
        }
    }

    /// The scopes, Beatrice's and the assistant's windows.
    fn floating_windows(&mut self, ctx: &Context) {
        self.scope_windows(ctx);
        let bar = self.first_selected_bar();
        let (model, strings) = (&mut self.model, &self.strings);
        beatrice::window(ctx, model, strings, &mut self.tool_bar.beatrice);
        if let Some(window) = &mut self.assistant {
            let at = At {
                bar,
                tempo: model.song().transport.timeline.tempo_at(bar),
                colour: self.tool_bar.colour,
            };
            if let Some(error) = assistant::window(ctx, strings, model, window, &at) {
                self.notices.push(Notice::failure(strings, &error));
            }
        }
    }

    /// A closed one closes its tap.
    fn scope_windows(&mut self, ctx: &Context) {
        let (model, strings) = (&mut self.model, &self.strings);
        self.scopes.retain_mut(|window| {
            let point = point_name(model, strings, window.scope.point());
            let title = strings.format(keys::SCOPE_TITLE, &[("point", point.into())]);
            let mut open = true;
            let shown = Window::new(title)
                .id(window.id)
                .open(&mut open)
                .default_rect(window.rect)
                .show(ctx, |ui| window.scope.show(ui, strings, true));
            if let Some(shown) = shown {
                window.rect = shown.response.rect;
            }
            if !open {
                model.remote().send(Command::CloseTap(window.scope.tap()));
            }
            open
        });
        self.state.scopes = (self.scopes.iter())
            .map(|window| window.scope.state(window.rect))
            .collect();
    }

    pub fn state(&self) -> &UiState {
        &self.state
    }

    /// The View menu's items show and hide the panels here.
    pub fn state_mut(&mut self) -> &mut UiState {
        &mut self.state
    }

    /// Open's file dialog, then "save first" if the song is modified.
    pub fn open_song(&mut self, frame: &eframe::Frame) {
        let dialog = FileDialog::new(
            &self.strings,
            &self.state,
            frame,
            FileKind::Song,
            Mode::Open,
        );
        self.file_dialog = Some(dialog);
    }

    /// The preset chooser's Save preset file or Load preset file, or Atlante's Import…, for the
    /// track.
    pub fn preset_file(&mut self, frame: &eframe::Frame, uid: NodeId, kind: FileKind, mode: Mode) {
        let dialog = FileDialog::new(&self.strings, &self.state, frame, kind, mode);
        self.file_dialog = Some(dialog);
        self.preset_track = Some(uid);
    }

    /// The device's xruns since its streams opened, for the tool bar's counter; the shell sets
    /// them each frame.
    pub fn set_xruns(&mut self, total: u64) {
        self.tool_bar.xruns = total;
    }

    /// View > Equaliser rows.
    pub fn toggle_equaliser_rows(&mut self) {
        self.state.equaliser_rows = !self.state.equaliser_rows;
    }

    /// Studio > Add instrument or Add effect, or a module dropped on the rack: its track goes
    /// before the one at `index`, selected and scrolled into view.
    pub fn add_module(&mut self, module_type: &'static ModuleType, index: usize) {
        let module = ModuleState::new(module_type.id).expect("a type of the list");
        let name = browser::module_name(&self.strings, module_type.id);
        let uid = self.model.add(module, &name);
        self.model.move_track(uid, index);
        rack::select(&mut self.model, &mut self.selected, uid);
        self.rack.scroll_to = Some(uid);
    }

    /// Listen to a file or a song sample, one at a time, or stop with `None`.
    fn listen(&mut self, listened: Option<Listened>) {
        if let Some((_, Some(job))) = self.listened.take() {
            self.samples.cancel(job);
        }
        self.model.listen(None);
        self.listened = listened.map(|listened| match listened {
            Listened::File(file) => {
                let job = self.samples.submit(Job::Decode(file.clone()));
                (Listened::File(file), Some(job))
            }
            Listened::Sample(id) => {
                let sample = &self.model.song().samples[&id];
                let settings = sample.settings.over(sample.file_settings);
                self.model
                    .listen(Some((Arc::clone(&sample.data), settings)));
                (Listened::Sample(id), None)
            }
        });
    }

    /// What a frame of the browser asked.
    fn browsed(&mut self, frame: &eframe::Frame, browsed: browser::Asked) {
        if let Some(module_type) = browsed.added {
            self.add_module(module_type, self.model.song().tracks.len());
        }
        if browsed.add_folder {
            let (kind, mode) = (FileKind::Sample, Mode::Folder);
            let dialog = FileDialog::new(&self.strings, &self.state, frame, kind, mode);
            self.file_dialog = Some(dialog);
        }
        if browsed.stop {
            self.listen(None);
        }
        if let Some(file) = browsed.listen {
            self.listen(Some(Listened::File(file)));
        }
        if let Some((id, asked)) = browsed.sample {
            self.sample_asked(frame, id, asked);
        }
        self.import(browsed.dropped);
        if let Some(StepsDrag(uid, range)) = browsed.steps {
            self.model.steps_sample(uid, range);
        }
    }

    /// A song sample's context menu item.
    fn sample_asked(&mut self, frame: &eframe::Frame, id: u32, asked: SampleAsked) {
        let dialog = |kind, mode| FileDialog::new(&self.strings, &self.state, frame, kind, mode);
        match asked {
            SampleAsked::Listen => self.listen(Some(Listened::Sample(id))),
            SampleAsked::Properties => self.properties = Some(id),
            SampleAsked::Export => {
                self.file_dialog = Some(dialog(FileKind::SampleExport, Mode::Save));
                self.sample_dialog = Some(id);
            }
            SampleAsked::Locate => {
                self.file_dialog = Some(dialog(FileKind::Sample, Mode::Open));
                self.sample_dialog = Some(id);
            }
            SampleAsked::Delete if self.model.song().sample_users(id).is_empty() => {
                self.delete_sample(id);
            }
            SampleAsked::Delete => self.deleting = Some(id),
        }
    }

    /// Deletes the sample, cancelling its jobs and its Listen.
    fn delete_sample(&mut self, id: u32) {
        let jobs = self.imports.iter().filter(|(_, sample)| **sample == id);
        for job in jobs.map(|(&job, _)| job).collect::<Vec<_>>() {
            self.imports.remove(&job);
            self.samples.cancel(job);
        }
        if matches!(self.listened, Some((Listened::Sample(listened), _)) if listened == id) {
            self.listen(None);
        }
        self.model.delete_sample(id);
    }

    /// Files dropped from the system: each a sample of the song, its job submitted.
    fn import(&mut self, files: Vec<PathBuf>) {
        for file in files {
            match self.model.import_sample(&file) {
                Ok((id, job)) => {
                    if let Some(job) = job {
                        self.imports.insert(self.samples.submit(job), id);
                    }
                }
                Err(error) => (self.notices).push(Notice::format_failure(&self.strings, &error)),
            }
        }
    }

    /// The sample worker's results, for Listen, the song's samples, the takes' overviews and the
    /// drum machines' takes; then the takes the song's tracks still need are asked for. True
    /// while results are awaited that no event wakes the UI for.
    fn drain_samples(&mut self) -> bool {
        // First, so a decode's first frames find the overview they grow.
        let overviews = (self.track_view.overviews).update(self.model.song(), &mut self.samples);
        let reading = self.rack.panels.drops.update(&mut self.samples);
        for (job, done) in self.samples.drain() {
            let Some(done) = self.rack.panels.drops.done(job, done) else {
                continue;
            };
            if let Done::Overview(overview) = done {
                self.track_view.overviews.done(job, overview);
                continue;
            }
            if let Done::Resources(module, takes, errors) = done {
                for error in &errors {
                    self.notices.push(Notice::failure(&self.strings, error));
                }
                self.model.takes_loaded(module, takes);
                continue;
            }
            if let Some((_, listening @ Some(_))) = &mut self.listened
                && *listening == Some(job)
            {
                if let Done::Decoded(decoded) = done {
                    *listening = None;
                    match decoded {
                        Ok(file) => {
                            let sample = (Arc::new(file.data), Settings::default());
                            self.model.listen(Some(sample));
                        }
                        Err(error) => {
                            self.listened = None;
                            (self.notices).push(Notice::format_failure(&self.strings, &error));
                        }
                    }
                }
                continue;
            }
            let search = self
                .missing
                .as_ref()
                .and_then(|missing| missing.search.as_ref());
            if search.is_some_and(|(search, _)| *search == job) {
                self.searched(job, done);
                continue;
            }
            let Some(&id) = self.imports.get(&job) else {
                continue;
            };
            match done {
                Done::Decoded(decoded) => {
                    self.imports.remove(&job);
                    if let Err(error) = &decoded {
                        (self.notices).push(Notice::format_failure(&self.strings, error));
                    }
                    self.model.set_sample_data(id, decoded);
                }
                Done::Tempo(bpm) => {
                    self.imports.remove(&job);
                    if let Some(bpm) = bpm {
                        self.model.set_detected_tempo(id, bpm);
                    }
                }
                Done::Frames(frames) => self.track_view.overviews.grow(id, &frames),
                // shortcut: a decode's progress is dropped until a view shows it.
                _ => {}
            }
        }
        let placed = self.rack.panels.drops.place(&mut self.model);
        for error in &placed.errors {
            (self.notices).push(Notice::format_failure(&self.strings, error));
        }
        for (job, id) in placed.jobs {
            self.imports.insert(self.samples.submit(job), id);
        }
        if let Some(missing) = &mut self.missing
            && let Some((search, _)) = missing.search
            && !self.samples.is_running(search)
        {
            missing.search = None;
        }
        for job in self.model.resource_jobs() {
            self.samples.submit(job);
        }
        overviews || reading || !self.imports.is_empty()
    }

    /// A search's result: an exact find taken at once, a case-only one kept for Use.
    fn searched(&mut self, job: JobId, done: Done) {
        let missing = self.missing.as_mut().expect("a search's dialog");
        match done {
            Done::Searching(folder) => missing.search = Some((job, folder)),
            Done::Found(id, path, file) => {
                let rows = self.model.song().missing_samples();
                let Some(row) = rows.iter().find(|row| row.id == id) else {
                    return;
                };
                if path.file_name() == Some(OsStr::new(&row.file_name)) {
                    self.locate(id, &path, file);
                } else {
                    missing.found.insert(id, (path, file));
                }
            }
            _ => {}
        }
    }

    /// The file found for a broken sample becomes its data; its tempo job is submitted.
    fn locate(&mut self, id: u32, path: &Path, file: SampleFile) {
        if let Some(missing) = &mut self.missing {
            missing.found.remove(&id);
        }
        if let Some(job) = self.model.locate_sample(id, path, file) {
            self.imports.insert(self.samples.submit(job), id);
        }
    }

    /// The arrows: the next or previous module, the first when none is selected.
    fn move_selection(&mut self, down: bool) {
        let tracks = &self.model.song().tracks;
        let at = (self.selected).and_then(|uid| tracks.iter().position(|track| track.uid == uid));
        let index = match at {
            None => 0,
            Some(at) if down => (at + 1).min(tracks.len() - 1),
            Some(at) => at.saturating_sub(1),
        };
        let Some(track) = tracks.get(index) else {
            return;
        };
        let uid = track.uid;
        rack::select(&mut self.model, &mut self.selected, uid);
        self.rack.scroll_to = Some(uid);
    }

    /// For the shell's menus and the widgets the panels place.
    pub fn model_mut(&mut self) -> &mut Model {
        &mut self.model
    }

    /// File > Song properties.
    pub fn song_properties(&mut self) {
        self.song_info = Some(SongProperties::new(&self.model, &self.state, false));
    }

    /// The Missing samples dialog, for the File menu.
    pub fn missing_samples(&mut self) {
        self.missing.get_or_insert_default();
    }

    /// The Connections dialog, for the shell's Settings.
    pub fn connections(&mut self) {
        self.connections = true;
    }

    /// File > Export audio; MP3 is offered when `encoder` (the preferences' path) or one on
    /// the system is found.
    pub fn export_audio(&mut self, encoder: Option<&Path>) {
        let mp3 = cleo_formats::find_mp3_encoder(encoder).ok();
        self.export = Some(ExportDialog::new(&self.model, None, mp3));
    }

    /// File > Export stems: the track view's selected tracks over its bars, else the rack's
    /// selected track over the loop.
    pub fn export_stems(&mut self) {
        let rows = track_view::rows(self.model.song());
        let selected = (self.track_selection).and_then(|selection| selection.stems(&rows));
        let Some((checked, start, end)) = selected else {
            let checked = self.selected.map(StripId::Node).into_iter().collect();
            self.export = Some(ExportDialog::new(&self.model, Some(checked), None));
            return;
        };
        let mut export = ExportDialog::new(&self.model, Some(checked), None);
        (export.start, export.end) = (start, end);
        self.export = Some(export);
    }

    /// Export audio over the track view's selected bars.
    fn export_range(&mut self) {
        let rows = track_view::rows(self.model.song());
        let Some((_, start, end)) =
            (self.track_selection).and_then(|selection| selection.stems(&rows))
        else {
            return;
        };
        // shortcut: only an encoder on the system's path, not the preferences' one, until the
        // shell hands the window its preferences.
        let mp3 = cleo_formats::find_mp3_encoder(None).ok();
        let mut export = ExportDialog::new(&self.model, None, mp3);
        (export.start, export.end) = (start, end);
        self.export = Some(export);
    }

    /// Edit on a track's bar: the piano roll shows the bar's sequence scrolled to the bar,
    /// else the pattern playing there scrolled to the pattern's bar.
    fn edit_bar(&mut self, uid: NodeId, bar: u16) {
        let track = self.model.song().track(uid);
        let (target, bar) =
            if let Some(sequence) = track_view::sequence_at(&track.sequences, usize::from(bar)) {
                let first_bar = sequence.first_bar();
                (Target::Sequence { uid, first_bar }, bar)
            } else if let Some((index, bar)) = track.pattern_at(usize::from(bar)) {
                (Target::Pattern { uid, index }, bar)
            } else {
                return;
            };
        self.piano_roll.show(target, Some(bar));
        (self.state.tab, self.state.bottom.shown) = (Tab::PianoRoll, true);
    }

    /// View > Piano roll: what it shows, else the track view's selected bar's sequence or
    /// pattern, else the rack's module's current pattern, else its first lane.
    pub fn show_piano_roll(&mut self) {
        let rows = track_view::rows(self.model.song());
        let selected = (self.track_selection).and_then(|selection| selection.ranges(&rows));
        if let (None, Some((tracks, bars))) = (self.piano_roll.shown(), selected)
            && let Row::Track(uid) = rows[*tracks.start()]
        {
            self.edit_bar(uid, *bars.start() as u16);
        }
        if let (None, Some(uid)) = (self.piano_roll.shown(), self.selected) {
            let track = self.model.song().track(uid);
            let index = track.pattern;
            let target = if track.module.pattern(index).is_some() {
                Some(Target::Pattern { uid, index })
            } else {
                (track.lanes.first()).map(|&(control, _)| Target::Lane {
                    strip: StripId::Node(uid),
                    control,
                })
            };
            if let Some(target) = target {
                self.piano_roll.show(target, None);
            }
        }
        (self.state.tab, self.state.bottom.shown) = (Tab::PianoRoll, true);
    }

    /// Studio > Progression assistant: its window, at first in Beatrice's key at the track
    /// view's first selected bar.
    pub fn show_assistant(&mut self) {
        let key = self
            .model
            .song()
            .beatrice
            .step_at(self.first_selected_bar(), 0);
        (self
            .assistant
            .get_or_insert_with(|| AssistantWindow::new(key)))
        .open = true;
    }

    /// The track view's first selected bar, bar 0 without a selection.
    fn first_selected_bar(&self) -> usize {
        let rows = track_view::rows(self.model.song());
        let selected = (self.track_selection).and_then(|selection| selection.ranges(&rows));
        selected.map_or(0, |(_, bars)| *bars.start())
    }

    /// Static mode's target: the track view's selection, nothing without one, and the
    /// recording colour.
    fn static_target(&self) -> Static {
        let rows = track_view::rows(self.model.song());
        let selected = (self.track_selection).and_then(|selection| selection.ranges(&rows));
        let (rows, bars) = selected.map_or((Vec::new(), 0..=0), |(tracks, bars)| {
            (rows[tracks].to_vec(), bars)
        });
        Static {
            rows,
            bars,
            colour: self.tool_bar.colour,
        }
    }

    /// The track view was the last editor clicked: it has a selection and owns the clipboard.
    fn track_view_focused(&self) -> bool {
        (self.model.owner() == Some(Owner::Bars)) && (self.track_selection.is_some())
    }

    /// The arrows on the track view: a cell, Shift+Left and Right a group.
    fn move_bars(&mut self, down: isize, right: isize) {
        let group = if self.shortcuts.shifted() { 4 } else { 1 };
        let rows = track_view::rows(self.model.song());
        self.track_selection = (self.track_selection)
            .and_then(|selection| selection.moved(&rows, down, right * group));
    }

    /// The key map editor, for the shell's Settings.
    pub fn edit_keys(&mut self) {
        self.key_map_editor = Some(KeyMapEditor::default());
    }

    /// Closing the window is Quit: "save first" when the song is modified.
    fn close_requested(&mut self, ctx: &Context) {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        self.quit();
    }

    fn quit(&mut self) {
        // An action already waits for its answer.
        if self.files.request().is_none() {
            self.files.quit(&self.model);
        }
    }

    fn act(&mut self, ctx: &Context, frame: &eframe::Frame, action: Action) {
        let in_static = self.model.static_target().is_some();
        let remote = self.model.remote();
        let transport = remote.transport();
        let bar = transport.position().round();
        match action {
            Action::PlayStop if transport.playing() => {
                remote.send(Command::Stop);
                self.model.set_static(None);
            }
            Action::PlayStop => {
                self.track_view.follow = true;
                remote.send(Command::Play);
            }
            Action::Record if in_static => {}
            Action::Record => remote.send(Command::Record(!transport.recording())),
            Action::Static if in_static => self.model.set_static(None),
            Action::Static => {
                if transport.recording() {
                    remote.send(Command::Record(false));
                }
                let target = self.static_target();
                self.model.set_static(Some(target));
            }
            Action::ToStart => remote.send(Command::Locate(0.0)),
            Action::Back => remote.send(Command::Locate((bar - 1.0).max(0.0))),
            Action::Forward => {
                let last = (BARS - 1) as f64;
                remote.send(Command::Locate((bar + 1.0).min(last)));
            }
            Action::Loop => {
                let looping = self.model.song().transport.looping;
                self.model.set_loop(Loop {
                    on: !looping.on,
                    ..looping
                });
            }
            Action::New => self.files.new_song(&self.model),
            Action::Open => self.open_song(frame),
            Action::Save => self.files.save(&self.model),
            Action::SaveAs => self.files.save_as(),
            Action::Quit => self.quit(),
            Action::Undo => self.model.undo(),
            Action::Redo => self.model.redo(),
            Action::Cut | Action::Copy | Action::Paste => self.clipboard(ctx, action),
            Action::Delete
                if (self.track_view_focused())
                    || (self.model.owner() == Some(Owner::Lane))
                    || (matches!(self.model.owner(), Some(Owner::Takes(_)))) =>
            {
                self.clipboard(ctx, action);
            }
            Action::Delete if self.model.owner() == Some(Owner::Notes) => {
                piano_roll::delete(&mut self.model, &mut self.piano_roll);
            }
            Action::Delete => self.removing = self.selected,
            Action::Up | Action::Down | Action::Left | Action::Right
                if self.model.owner() == Some(Owner::Notes) =>
            {
                let by = match action {
                    Action::Up => (0, 1),
                    Action::Down => (0, -1),
                    Action::Left => (-1, 0),
                    _ => (1, 0),
                };
                let (state, shifted) = (&mut self.state, self.shortcuts.shifted());
                piano_roll::nudge(&mut self.model, &mut self.piano_roll, state, by, shifted);
            }
            Action::Up | Action::Down | Action::Left | Action::Right
                if self.track_view_focused() =>
            {
                let (down, right) = match action {
                    Action::Up => (-1, 0),
                    Action::Down => (1, 0),
                    Action::Left => (0, -1),
                    _ => (0, 1),
                };
                self.move_bars(down, right);
            }
            Action::Up => self.move_selection(false),
            Action::Down => self.move_selection(true),
            Action::SelectAll if self.model.owner() == Some(Owner::Notes) => {
                self.piano_roll.select_all(self.model.song());
            }
            Action::SelectAll => {
                let rows = track_view::rows(self.model.song());
                self.track_selection = Some(TrackSelection::all(&rows));
                self.model.set_owner(Some(Owner::Bars));
            }
            Action::SongProperties => self.song_properties(),
            Action::MuteBars => {
                if let Some(selection) = self.track_selection {
                    track_view::toggle_mute(&mut self.model, selection);
                }
            }
            // shortcut: these keys do nothing until the steps that draw what they act on: the
            // editors, and the shell's Settings and help.
            Action::Left | Action::Right | Action::Settings | Action::Help => {}
        }
    }

    /// A new sequence on each selected track that takes them.
    fn new_sequences(&mut self, selection: TrackSelection, convert: bool) {
        let rows = track_view::rows(self.model.song());
        let Some((tracks, bars)) = selection.tracks(&rows) else {
            return;
        };
        for uid in tracks {
            if self.model.song().track(uid).module.module_type().sequences {
                let colour = self.tool_bar.colour;
                self.model.new_sequence(uid, bars.clone(), convert, colour);
            }
        }
    }

    /// Cut, copy and paste on the internal clipboard, with the focused editor; Delete on the
    /// track view, the control lane and the take view.
    fn clipboard(&mut self, ctx: &Context, action: Action) {
        let (pattern, owner) = match self.model.owner() {
            Some(Owner::Module(uid)) => {
                let values = self.model.values(StripId::Node(uid));
                let pattern = values.expect("the owner's strip").pattern();
                (pattern, self.model.song().track(uid).name.clone())
            }
            Some(Owner::Beatrice) => (
                self.model.song().beatrice.pattern,
                self.strings.get(keys::BEATRICE),
            ),
            Some(Owner::Bars) => return self.bars_clipboard(ctx, action),
            Some(Owner::Notes) => return self.notes_clipboard(ctx, action),
            Some(Owner::Lane) => return self.lane_clipboard(ctx, action),
            Some(Owner::Takes(uid)) => {
                let view = self.rack.panels.take_views.entry(uid).or_default();
                return take_view::edit(ctx, &self.strings, &mut self.model, view, uid, action);
            }
            None => return,
        };
        let copied = match action {
            Action::Cut => self.model.cut(pattern),
            Action::Copy => self.model.copy(pattern),
            _ => {
                self.model.paste(pattern);
                false
            }
        };
        // shortcut: egui-winit sends Paste only while the system clipboard holds something, so
        // the item's name goes there; when another program empties it, Mod+V does nothing and
        // Edit > Paste still works. Upgrade to `clipboard_shortcuts` off with the port's own
        // text paste if users meet it.
        if copied {
            let name = (self.strings).format(keys::CLIPBOARD_PATTERN, &[("module", owner.into())]);
            ctx.copy_text(name);
        }
    }

    /// The piano roll's selection: the system clipboard gets its text, as a pattern's name.
    fn notes_clipboard(&mut self, ctx: &Context, action: Action) {
        let text = self.piano_roll.text(self.model.song(), &self.strings);
        let copied = match action {
            Action::Copy => piano_roll::copy(&mut self.model, &self.piano_roll),
            Action::Cut => piano_roll::cut(&mut self.model, &mut self.piano_roll),
            _ => {
                piano_roll::paste(&mut self.model, &mut self.piano_roll, &mut self.state);
                false
            }
        };
        if let (true, Some(text)) = (copied, text) {
            ctx.copy_text(text);
        }
    }

    /// The control lane's selection: the system clipboard gets its lane's name, as a pattern's.
    fn lane_clipboard(&mut self, ctx: &Context, action: Action) {
        let lane = self.piano_roll.lane();
        let copied = match action {
            Action::Copy => lane.copy(&mut self.model),
            Action::Cut => lane.cut(&mut self.model),
            Action::Delete => return lane.delete(&mut self.model),
            _ => return lane.paste(&mut self.model),
        };
        if let (true, Some(text)) = (copied, lane.text(self.model.song(), &self.strings)) {
            ctx.copy_text(text);
        }
    }

    /// The track view's selection: the system clipboard gets its text, as a pattern's name.
    fn bars_clipboard(&mut self, ctx: &Context, action: Action) {
        let rows = track_view::rows(self.model.song());
        let Some(selection) = self.track_selection else {
            return;
        };
        let Some((tracks, bars)) = selection.ranges(&rows) else {
            return;
        };
        let selected = &rows[tracks];
        match action {
            Action::Copy => self.model.copy_bars(selected, bars),
            Action::Cut => self.model.cut_bars(selected, bars),
            Action::Delete => return self.model.delete_bars(selected, bars),
            _ => {
                let track = selected.iter().find_map(|&row| match row {
                    Row::Track(uid) => Some(uid),
                    Row::Beatrice | Row::Master => None,
                });
                let colour = self.tool_bar.colour;
                if let Some(copied) = self.model.paste_bars(*bars.start(), track, colour) {
                    let moved = selection.moved(&rows, 0, copied.cast_signed());
                    self.track_selection = moved;
                }
                return;
            }
        }
        if let Some(text) = selection.text(self.model.song(), &self.strings, &rows) {
            ctx.copy_text(text);
        }
    }

    fn poll_files(&mut self, ctx: &Context) {
        for event in self.files.poll(&mut self.model, &mut self.samples) {
            match event {
                Event::Failed(error) => {
                    // The export is the last job while its progress shows.
                    self.rendering = None;
                    self.notices.push(Notice::failure(&self.strings, &error));
                }
                Event::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                // shortcut: a new song's engine is dropped, so it plays nowhere, and the other
                // results are ignored, until the shell takes the engine and their dialogs exist.
                Event::Started { tempo_jobs, .. } => {
                    self.selected = None;
                    self.removing = None;
                    self.deleting = None;
                    self.properties = None;
                    let missing = !self.model.song().missing_samples().is_empty();
                    self.missing = missing.then(MissingSamples::default);
                    // The worker's jobs were cancelled with the old song.
                    self.listened = None;
                    self.imports = tempo_jobs.into_iter().collect();
                    self.reopen_scopes();
                    self.track_view.forget_song();
                    self.track_selection = None;
                    self.piano_roll = PianoRoll::default();
                    self.key_strip = None;
                    self.assistant = None;
                    // A new song's tracks take the old uids: no panel state carries over.
                    self.rack = Rack::default();
                }
                Event::Exported(Exported::Stems(_)) => {
                    self.rendering = None;
                    self.state.browser_tab = BrowserTab::Samples;
                }
                Event::Exported(Exported::File(_)) => self.rendering = None,
                // Closing the progress cleared it, and a later export's progress may show now.
                Event::ExportCancelled => {}
                Event::MidiImported { key, .. } => self.key_strip = Some(KeyStrip::new(key)),
                Event::RomanTextImported { bars, mut skipped } => {
                    skipped.sort_by_key(|part| part.line);
                    self.skipped = (!skipped.is_empty()).then_some((bars, skipped));
                }
                Event::Exported(Exported::MusicXml { moved, .. }) => {
                    if moved > 0 {
                        self.notices.push(Notice {
                            kind: Kind::Information,
                            text: (self.strings)
                                .format(keys::MUSICXML_MOVED, &[("moved", moved.into())]),
                            reason: None,
                        });
                    }
                }
            }
        }
    }

    /// A file dialog's answer, by what the dialog was for.
    pub(crate) fn file_chosen(&mut self, purpose: (FileKind, Mode), chosen: Option<PathBuf>) {
        match (purpose, chosen) {
            ((FileKind::Song, Mode::Save), chosen) => {
                self.files.answer_save_file(&self.model, chosen);
            }
            ((FileKind::Song, Mode::Open), Some(path)) => self.files.open(&self.model, path),
            ((FileKind::Sample, Mode::Folder), Some(folder)) if self.missing.is_some() => {
                let rows = self.model.song().missing_samples();
                let job = self.samples.submit(Job::Search {
                    folder: folder.clone(),
                    rows,
                });
                let missing = self.missing.as_mut().expect("checked above");
                missing.search = Some((job, folder));
            }
            ((FileKind::Sample, Mode::Folder), Some(path)) => {
                if !self.state.favourites.contains(&path) {
                    self.state.favourites.push(path);
                }
            }
            ((FileKind::Export, Mode::Save), chosen) => {
                let dialog = self.export.take().expect("an export dialog's choices");
                if let Some(path) = chosen {
                    let format = dialog.format();
                    self.render(&dialog, Export::File { path, format });
                }
            }
            ((FileKind::SampleExport, Mode::Save), Some(path)) => {
                let id = self.sample_dialog.expect("an export dialog's sample");
                if let Err(error) = self.model.export_sample(id, &path) {
                    self.notices.push(Notice::failure(&self.strings, &error));
                }
            }
            // shortcut: read on the UI's thread, so a long MP3 stalls the frame while it decodes;
            // decode it on the sample worker if a user minds.
            ((FileKind::Sample, Mode::Open), Some(path)) => {
                let id = self.sample_dialog.expect("a locate dialog's sample");
                match cleo_formats::read_sample(&path) {
                    Ok(file) => self.locate(id, &path, file),
                    Err(error) => {
                        (self.notices).push(Notice::format_failure(&self.strings, &error));
                    }
                }
            }
            ((FileKind::Picture, Mode::Open), Some(path)) => {
                let dialog = self
                    .song_info
                    .as_mut()
                    .expect("a picture dialog's song properties");
                match song_properties::read_picture(&self.strings, &path) {
                    Ok(picture) => dialog.set_picture(picture),
                    Err(notice) => self.notices.push(notice),
                }
            }
            ((FileKind::Preset, mode), Some(path)) => {
                let uid = self.preset_track.expect("a preset dialog's track");
                let done = match mode {
                    Mode::Save => self.model.save_preset_file(uid, path),
                    Mode::Open | Mode::Folder => self.model.load_preset_file(uid, &path),
                };
                if let Err(error) = done {
                    self.notices.push(Notice::failure(&self.strings, &error));
                }
            }
            ((FileKind::SysEx, _), Some(path)) => {
                let uid = self.preset_track.expect("an import dialog's track");
                match self.model.import_sysex(uid, &path) {
                    Ok(warnings) if warnings.is_empty() => {}
                    Ok(warnings) => self.notices.push(Notice {
                        kind: Kind::Warning,
                        text: self.strings.get(keys::SYSEX_WARNINGS),
                        reason: Some(dialogs::sysex_warnings(&self.strings, &warnings)),
                    }),
                    Err(error) => self.notices.push(Notice::failure(&self.strings, &error)),
                }
            }
            (_, _) => {}
        }
    }

    /// Remove module's question first (it waits on nothing else), then a notice, the Skipped
    /// list, an open file dialog, the key map editor, then the question a file action waits for; true while one
    /// shows.
    fn dialogs(&mut self, ctx: &Context, frame: &eframe::Frame) -> bool {
        if self.remove_question(ctx) || self.delete_question(ctx) {
            return true;
        }
        let strings = &self.strings;
        if let Some(notice) = self.notices.first() {
            if notice.show(ctx, strings).is_some() {
                self.notices.remove(0);
            }
            return true;
        }
        if let Some((bars, skipped)) = &self.skipped {
            match dialogs::skipped(ctx, strings, *bars, skipped) {
                Some(SkippedAnswer::Copy) => ctx.copy_text(dialogs::skipped_text(strings, skipped)),
                Some(SkippedAnswer::Close) => self.skipped = None,
                None => {}
            }
            return true;
        }
        if let Some(dialog) = &mut self.file_dialog {
            if let Poll::Ready(chosen) = dialog.show(ctx, strings, &mut self.state) {
                let purpose = dialog.purpose();
                self.file_dialog = None;
                self.file_chosen(purpose, chosen);
            }
            return true;
        }
        if self.sample_properties(ctx)
            || self.song_properties_dialog(ctx, frame)
            || self.missing_samples_dialog(ctx, frame)
            || self.connections_dialog(ctx)
            || self.export_dialog(ctx, frame)
            || self.bar_dialog(ctx)
        {
            return true;
        }
        let strings = &self.strings;
        if let Some(editor) = &mut self.key_map_editor {
            if editor.show(ctx, strings, &mut self.state.keys) {
                self.key_map_editor = None;
            }
            return true;
        }
        match self.files.request() {
            Some(Request::SaveFirst) => {
                let text = strings.format(
                    keys::SAVE_FIRST,
                    &[("song", song_name(&self.model, strings).into())],
                );
                let buttons = Buttons {
                    affirmative: (strings.get(keys::SAVE), Answer::Yes),
                    others: vec![
                        (strings.get(keys::DONT_SAVE), Answer::No),
                        (strings.get(keys::CANCEL), Answer::Cancel),
                    ],
                    cancel: Answer::Cancel,
                };
                let id = Id::unique("save first");
                if let Some(answer) =
                    dialogs::message(ctx, strings, id, Kind::Question, &text, None, &buttons)
                {
                    self.files.answer_save_first(&self.model, answer);
                }
                true
            }
            Some(Request::UnknownModules(skipped)) => {
                let text = strings.format(
                    keys::UNKNOWN_MODULES,
                    &[("modules", skipped.join(", ").into())],
                );
                let buttons = Buttons {
                    affirmative: (strings.get(keys::OPEN_WITHOUT), true),
                    others: vec![(strings.get(keys::CANCEL), false)],
                    cancel: false,
                };
                let id = Id::unique("unknown modules");
                if let Some(keep) =
                    dialogs::message(ctx, strings, id, Kind::Warning, &text, None, &buttons)
                {
                    let (model, samples) = (&mut self.model, &mut self.samples);
                    self.files.answer_unknown_modules(model, samples, keep);
                }
                true
            }
            Some(Request::SongInfo) => {
                self.song_info = Some(SongProperties::new(&self.model, &self.state, true));
                true
            }
            Some(Request::SaveFile) => {
                let dialog =
                    FileDialog::new(strings, &self.state, frame, FileKind::Song, Mode::Save);
                self.file_dialog = Some(dialog);
                true
            }
            Some(Request::SaveMode) => self.save_mode_dialog(ctx),
            None => false,
        }
    }
}

impl App {
    /// Remove module: removal clears the history, so the window asks first; true while it
    /// shows.
    fn remove_question(&mut self, ctx: &Context) -> bool {
        let Some(uid) = self.removing else {
            return false;
        };
        let strings = &self.strings;
        let module = self.model.song().track(uid).name.clone();
        let text = strings.format(keys::REMOVE_MODULE, &[("module", module.into())]);
        // Removal is destructive, so Cancel is the default.
        let buttons = Buttons {
            affirmative: (strings.get(keys::CANCEL), false),
            others: vec![(strings.get(keys::REMOVE), true)],
            cancel: false,
        };
        let id = Id::unique("remove module");
        if let Some(remove) =
            dialogs::message(ctx, strings, id, Kind::Warning, &text, None, &buttons)
        {
            self.removing = None;
            if remove {
                self.model.remove(uid);
                self.selected = None;
            }
        }
        true
    }
}

impl App {
    /// Delete of a used sample names its users first; true while it shows.
    fn delete_question(&mut self, ctx: &Context) -> bool {
        let Some(id) = self.deleting else {
            return false;
        };
        let strings = &self.strings;
        let song = self.model.song();
        let users: Vec<&str> = (song.sample_users(id).into_iter())
            .map(|uid| song.track(uid).name.as_str())
            .collect();
        let args = [
            ("sample", song.samples[&id].name.as_str().into()),
            ("tracks", users.join(", ").into()),
        ];
        let text = strings.format(keys::DELETE_SAMPLE, &args);
        // Deletion is destructive, so Cancel is the default.
        let buttons = Buttons {
            affirmative: (strings.get(keys::CANCEL), false),
            others: vec![(strings.get(keys::SAMPLE_DELETE), true)],
            cancel: false,
        };
        let dialog = Id::unique("delete sample");
        if let Some(delete) =
            dialogs::message(ctx, strings, dialog, Kind::Warning, &text, None, &buttons)
        {
            self.deleting = None;
            if delete {
                self.delete_sample(id);
            }
        }
        true
    }
}

impl App {
    /// Sample properties, its changes applied as they are made; true while it shows.
    fn sample_properties(&mut self, ctx: &Context) -> bool {
        let Some(id) = self.properties else {
            return false;
        };
        let listening = listening(self.listened.as_ref(), self.model.remote().previewing())
            == Some(&Listened::Sample(id));
        let model = &mut self.model;
        match sample_properties::show(ctx, &self.strings, model, id, listening) {
            Some(sample_properties::Asked::Listen) => self.listen(Some(Listened::Sample(id))),
            Some(sample_properties::Asked::Stop) => self.listen(None),
            Some(sample_properties::Asked::Close) => self.properties = None,
            None => {}
        }
        true
    }
}

impl App {
    /// Set tempo… or Set length…; true while it shows.
    fn bar_dialog(&mut self, ctx: &Context) -> bool {
        let Some(dialog) = &mut self.bar_dialog else {
            return false;
        };
        if dialog.show(ctx, &self.strings, &mut self.model) {
            self.bar_dialog = None;
        }
        true
    }
}

impl App {
    /// Save mode: include, compress, Save or Cancel; true while it shows.
    fn save_mode_dialog(&mut self, ctx: &Context) -> bool {
        let strings = &self.strings;
        let initial = self.model.save_mode().unwrap_or(SaveMode::ByPath);
        let mode = self.save_mode.get_or_insert(initial);
        let mut include = *mode != SaveMode::ByPath;
        let mut compress = *mode == SaveMode::Compress;
        let buttons = Buttons {
            affirmative: (strings.get(keys::SAVE), true),
            others: vec![(strings.get(keys::CANCEL), false)],
            cancel: false,
        };
        let id = Id::unique("save mode");
        let confirmed = dialogs::modal(ctx, strings, id, false, &buttons, |ui| {
            ui.heading(strings.get(keys::SAVE_MODE_TITLE));
            ui.checkbox(&mut include, strings.get(keys::SAVE_MODE_INCLUDE));
            let compress = Checkbox::new(&mut compress, strings.get(keys::SAVE_MODE_COMPRESS));
            ui.add_enabled(include, compress);
        });
        *mode = match (include, compress) {
            (false, _) => SaveMode::ByPath,
            (true, false) => SaveMode::Include,
            (true, true) => SaveMode::Compress,
        };
        if let Some(confirmed) = confirmed {
            let mode = self.save_mode.take().filter(|_| confirmed);
            self.files.answer_save_mode(&self.model, mode);
        }
        true
    }

    /// Connections, while it is open; true while it shows.
    fn connections_dialog(&mut self, ctx: &Context) -> bool {
        if !self.connections {
            return false;
        }
        let (strings, model) = (&self.strings, &mut self.model);
        let id = Id::unique("connections");
        let buttons = Buttons::ok(strings);
        let closed = dialogs::modal(ctx, strings, id, false, &buttons, |ui| {
            ui.heading(strings.get(keys::CONNECTIONS_TITLE));
            connections::show(ui, strings, model);
        });
        self.connections = closed.is_none();
        true
    }

    /// Export audio or stems, then the file dialog for audio, then the render's progress, which
    /// cancels when closed; true while one shows.
    fn export_dialog(&mut self, ctx: &Context, frame: &eframe::Frame) -> bool {
        let strings = &self.strings;
        if let Some(progress) = &self.rendering {
            let total = progress.total.load(Relaxed);
            let done = match total {
                0 => 0.0,
                total => progress.frames.load(Relaxed) as f32 / total as f32,
            };
            let text = strings.get(keys::EXPORT_RENDERING);
            let id = Id::unique("export progress");
            if dialogs::progress(ctx, strings, id, &text, done, true) {
                progress.cancel.store(true, Relaxed);
                self.rendering = None;
            }
            ctx.request_repaint_after(FRAME);
            return true;
        }
        let Some(dialog) = &mut self.export else {
            return false;
        };
        match dialog.show(ctx, strings, &self.model) {
            Some(true) => {
                if let Some(stems) = dialog.stems(&self.model, strings) {
                    let dialog = self.export.take().expect("the dialog shown");
                    self.render(&dialog, Export::Stems(stems));
                } else {
                    let (kind, mode) = (FileKind::Export, Mode::Save);
                    let file = FileDialog::new(strings, &self.state, frame, kind, mode);
                    self.file_dialog = Some(file);
                }
            }
            Some(false) => self.export = None,
            None => {}
        }
        true
    }

    fn render(&mut self, dialog: &ExportDialog, export: Export) {
        let bars = dialog.start..dialog.end;
        let progress = self.files.export(&self.model, dialog.fs, bars, export);
        self.rendering = Some(progress);
    }

    /// Missing samples, while it is open; true while it shows.
    fn missing_samples_dialog(&mut self, ctx: &Context, frame: &eframe::Frame) -> bool {
        let Some(missing) = &mut self.missing else {
            return false;
        };
        let rows = self.model.song().missing_samples();
        match missing.show(ctx, &self.strings, &rows) {
            Some(missing_samples::Asked::Select(id)) => {
                self.sample_asked(frame, id, SampleAsked::Locate);
            }
            Some(missing_samples::Asked::Use(id)) => {
                let (path, file) = missing.found.remove(&id).expect("a find shown");
                self.locate(id, &path, file);
            }
            Some(missing_samples::Asked::Search) => {
                let (kind, mode) = (FileKind::Sample, Mode::Folder);
                let dialog = FileDialog::new(&self.strings, &self.state, frame, kind, mode);
                self.file_dialog = Some(dialog);
            }
            Some(missing_samples::Asked::CancelSearch) => {
                if let Some((search, _)) = missing.search.take() {
                    self.samples.cancel(search);
                }
            }
            Some(missing_samples::Asked::Close) => {
                if let Some((search, _)) = self.missing.take().and_then(|missing| missing.search) {
                    self.samples.cancel(search);
                }
            }
            None => {}
        }
        true
    }

    /// Song properties, answering Save As's request or editing the song; true while it shows.
    fn song_properties_dialog(&mut self, ctx: &Context, frame: &eframe::Frame) -> bool {
        let Some(dialog) = &mut self.song_info else {
            return false;
        };
        match dialog.show(ctx, &self.strings) {
            Some(song_properties::Asked::ChoosePicture) => {
                let kind = FileKind::Picture;
                let picture = FileDialog::new(&self.strings, &self.state, frame, kind, Mode::Open);
                self.file_dialog = Some(picture);
            }
            Some(song_properties::Asked::Closed { confirmed }) => {
                let dialog = self.song_info.take().expect("the dialog shown");
                let info = confirmed.then_some(dialog.info);
                if let Some(info) = &info {
                    let state = &mut self.state;
                    let lasts = [
                        (&mut state.last_author, &info.author),
                        (&mut state.last_email, &info.email),
                        (&mut state.last_website, &info.website),
                    ];
                    for (last, field) in lasts {
                        if !field.is_empty() {
                            field.clone_into(last);
                        }
                    }
                }
                if dialog.answering {
                    self.files.answer_song_info(&mut self.model, info);
                } else if let Some(info) = info.filter(|info| *info != self.model.song().info) {
                    self.model.set_info(info);
                }
            }
            None => {}
        }
        true
    }
}

/// What Listen plays while it plays, a file's decode included.
fn listening(listened: Option<&(Listened, Option<JobId>)>, previewing: bool) -> Option<&Listened> {
    listened
        .filter(|(_, decoding)| decoding.is_some() || previewing)
        .map(|(listened, _)| listened)
}

/// "• name — Cleo", the bullet while the song is modified.
fn title(model: &Model, strings: &Strings) -> String {
    let key = if model.modified() {
        keys::TITLE_MODIFIED
    } else {
        keys::TITLE
    };
    strings.format(key, &[("song", song_name(model, strings).into())])
}

/// A scope's tap point by its track's name.
fn point_name(model: &Model, strings: &Strings, point: TapPoint) -> String {
    let (key, strip) = match point {
        TapPoint::Pre(strip) => (keys::SCOPE_PRE, strip),
        TapPoint::Post(strip) => (keys::SCOPE_POST, strip),
        TapPoint::Input(uid) => (keys::SCOPE_INPUT, StripId::Node(uid)),
    };
    let StripId::Node(uid) = strip else {
        return strings.get(keys::SCOPE_MASTER);
    };
    match model.song().tracks.iter().find(|track| track.uid == uid) {
        Some(track) => strings.format(key, &[("track", track.name.clone().into())]),
        None => strings.get(keys::SCOPE_REMOVED),
    }
}

/// The song's file name, or Untitled.
pub(crate) fn song_name(model: &Model, strings: &Strings) -> String {
    (model.file().and_then(Path::file_stem)).map_or_else(
        || strings.get(keys::UNTITLED),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl eframe::App for App {
    /// Runs while the window is hidden too, as long as a repaint is asked.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if let Some(controller) = self.model.drain_recorded() {
            widgets::learnt(ctx, controller);
        }
        for uid in self.model.drain_takes() {
            let track = self.model.song().track(uid).name.clone();
            self.notices.push(Notice {
                kind: Kind::Warning,
                text: (self.strings).format(keys::MEMORIA_POOL_RAN_OUT, &[("track", track.into())]),
                reason: None,
            });
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.quitting {
            self.close_requested(ctx);
        }
        self.poll_files(ctx);
        let awaiting = self.drain_samples();
        let title = title(&self.model, &self.strings);
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if let Some(assistant) = &mut self.assistant
            && let Some(next) = assistant.advance(&mut self.model, Instant::now())
        {
            ctx.request_repaint_after(next);
        }
        self.model.remote().flush();
        let tracks = self.model.song().tracks.iter();
        let strips = tracks.map(|track| StripId::Node(track.uid));
        let sounding = (strips.chain([StripId::Master]))
            .filter_map(|strip| self.model.values(strip))
            .any(|values| values.peaks().iter().any(|&peak| peak > SILENT));
        let inputs = self.model.setup().driver_inputs;
        let remote = self.model.remote();
        let metering =
            self.connections && (0..inputs).any(|driver| remote.input_peak(driver) > SILENT);
        let taking = self.model.writing_takes();
        let transport = self.model.remote().transport();
        if transport.playing()
            || transport.recording()
            || sounding
            || metering
            || awaiting
            || taking
        {
            ctx.request_repaint_after(FRAME);
        }
        ctx.input(|input| {
            let viewport = input.viewport();
            let window = &mut self.state.window;
            window.maximised = viewport.maximized.unwrap_or(window.maximised);
            if !window.maximised {
                if let Some(rect) = viewport.inner_rect {
                    window.inner_size = rect.size();
                }
                if let Some(rect) = viewport.outer_rect {
                    window.position = Some(rect.min);
                }
            }
        });
        self.state.zoom = ctx.zoom_factor();
        self.state.theme = ctx.options(|options| options.theme_preference);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.model.static_target().is_some() {
            let target = self.static_target();
            self.model.set_static(Some(target));
        }
        let asked = tool_bar::show(ui, &self.strings, &mut self.model, &mut self.tool_bar);
        for action in asked {
            self.act(&ctx, frame, action);
        }
        let strings = &self.strings;
        let state = &mut self.state;
        let (model, notices) = (&mut self.model, &mut self.notices);
        // First, so it spans the side panels too.
        bottom(ui, strings, state, model, notices, &mut self.piano_roll);
        let label = strings.get(keys::BROWSER);
        let mut browsed = browser::Asked::default();
        let listening = listening(self.listened.as_ref(), model.remote().previewing());
        side(
            ui,
            Panel::left("browser"),
            &mut state.browser,
            &label,
            |ui| {
                let (tab, favourites) = (&mut state.browser_tab, &mut state.favourites);
                let own = &mut self.browser;
                browsed = browser::show(ui, strings, model, own, tab, favourites, listening);
            },
        );
        let mut asked = rack::Asked::default();
        let (rack, selected) = (&mut self.rack, &mut self.selected);
        let overviews = &self.track_view.overviews;
        let label = strings.get(keys::RACK);
        side(ui, Panel::right("rack"), &mut state.rack, &label, |ui| {
            asked = rack::show(ui, model, strings, rack, selected, overviews);
        });
        if let Some((uid, kind, mode)) = asked.preset_file {
            self.preset_file(frame, uid, kind, mode);
        }
        if let Some((module_type, index)) = asked.dropped {
            self.add_module(module_type, index);
        }
        if let Some(id) = asked.properties {
            self.properties = Some(id);
        }
        if let Some(uid) = asked.piano_roll {
            let index = self.model.song().track(uid).pattern;
            self.piano_roll.show(Target::Pattern { uid, index }, None);
            (self.state.tab, self.state.bottom.shown) = (Tab::PianoRoll, true);
        }
        self.browsed(frame, browsed);
        let strings = &self.strings;
        let (model, view, state) = (&mut self.model, &mut self.track_view, &mut self.state);
        let (selection, selected) = (&mut self.track_selection, self.selected);
        let tracks = CentralPanel::default().show(ui, |ui| {
            track_view::key_strip(ui, model, strings, &mut self.key_strip);
            let ended = track_view::static_strip(ui, model, strings);
            let mut shown = track_view::show(ui, model, strings, view, state, selection, selected);
            shown.asked = shown.asked.or(ended);
            shown
        });
        name(&tracks.response, &strings.get(keys::TRACKS));
        if let Some(uid) = tracks.inner.picked {
            rack::select(&mut self.model, &mut self.selected, uid);
            self.rack.scroll_to = Some(uid);
        }
        if tracks.inner.focused {
            self.model.set_owner(Some(Owner::Bars));
        }
        match (tracks.inner.asked, self.track_selection) {
            (Some(Asked::Edit { uid, bar }), _) => self.edit_bar(uid, bar),
            (Some(Asked::Clipboard(action)), _) => self.clipboard(&ctx, action),
            (Some(Asked::Set(value)), Some(selection)) => {
                self.bar_dialog = BarDialog::new(self.model.song(), value, selection);
            }
            (Some(Asked::ExportRange), _) => self.export_range(),
            (Some(Asked::NewSequence { convert }), Some(selection)) => {
                self.new_sequences(selection, convert);
            }
            (Some(Asked::Static), _) => self.act(&ctx, frame, Action::Static),
            (_, _) => {}
        }
        self.floating_windows(&ctx);
        // After every widget, so a focused one takes its keys first.
        if !self.dialogs(&ctx, frame) {
            for action in self.shortcuts.take(&ctx, &self.state.keys) {
                self.act(&ctx, frame, action);
            }
        }
    }
}

/// The bottom panel: the Mixer and Piano roll tabs, named by the shown tab.
fn bottom(
    ui: &mut Ui,
    strings: &Strings,
    state: &mut UiState,
    model: &mut Model,
    notices: &mut Vec<Notice>,
    piano: &mut PianoRoll,
) {
    if !state.bottom.shown {
        return;
    }
    let shown = Panel::bottom("bottom")
        .resizable(true)
        .default_size(state.bottom.size)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.tab, Tab::Mixer, strings.get(keys::MIXER));
                ui.selectable_value(
                    &mut state.tab,
                    Tab::PianoRoll,
                    strings.get(keys::PIANO_ROLL),
                );
            });
            match state.tab {
                Tab::Mixer => {
                    let rows = state.equaliser_rows;
                    if let Some(error) = mixer::show(ui, model, strings, rows) {
                        notices.push(Notice::failure(strings, &error));
                    }
                }
                Tab::PianoRoll => {
                    if let Some(owner) = piano_roll::show(ui, model, strings, piano, state) {
                        model.set_owner(Some(owner));
                    }
                    ui.take_available_space();
                }
            }
        });
    state.bottom.size = shown.response.rect.height();
    let tab = match state.tab {
        Tab::Mixer => keys::MIXER,
        Tab::PianoRoll => keys::PIANO_ROLL,
    };
    name(&shown.response, &strings.get(tab));
}

/// `content` fills the panel: a panel shrinks to its contents.
fn side(
    ui: &mut Ui,
    panel: Panel,
    layout: &mut PanelLayout,
    label: &str,
    content: impl FnOnce(&mut Ui),
) {
    if !layout.shown {
        return;
    }
    let shown = panel
        .resizable(true)
        .default_size(layout.size)
        .show(ui, content);
    layout.size = shown.response.rect.width();
    name(&shown.response, label);
}

/// A screen reader's name of a panel.
fn name(panel: &Response, label: &str) {
    panel.widget_info(|| WidgetInfo::labeled(Role::Pane, true, label));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tool_bar::redo_label;
    use cleo_engine::{Engine, EngineSetup};
    use cleo_model::{Colour, Song};
    use cleo_modules::ModuleState;
    use egui::{ViewportEvent, ViewportId};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::path::PathBuf;

    const PREFERENCES: FilePreferences = FilePreferences {
        tempo: 120,
        autoplay: false,
        save_mode: None,
    };

    /// The node inside the panel labelled `pane`: a track's name and strip controls also show
    /// in its track header.
    pub(crate) fn in_pane<'t>(
        harness: &'t Harness<'_, App>,
        pane: &str,
        role: Role,
        label: &'t str,
    ) -> egui_kittest::Node<'t> {
        let area = harness.get_by_role_and_label(Role::Pane, pane).rect();
        (harness.get_all_by_role_and_label(role, label))
            .find(|node| area.contains_rect(node.rect()))
            .unwrap_or_else(|| panic!("{label} in {pane}"))
    }

    pub(crate) fn model(song_with: impl FnOnce(&mut Song)) -> (Model, Engine) {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        song_with(&mut song);
        let setup = EngineSetup {
            fs: 48000.0,
            max_block: 256,
            driver_inputs: 2,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        };
        Model::new(song, setup)
    }

    /// The engine is kept, not driven.
    pub(crate) fn harness(engine: &mut Option<Engine>, state: UiState) -> Harness<'static, App> {
        harness_with(engine, state, |_| {})
    }

    /// The song changed before the model opens it, so unmodified.
    pub(crate) fn harness_with(
        engine: &mut Option<Engine>,
        state: UiState,
        song_with: impl FnOnce(&mut Song),
    ) -> Harness<'static, App> {
        let (model, built) = model(song_with);
        *engine = Some(built);
        Harness::builder()
            .with_size(crate::state::MIN_WINDOW)
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, PREFERENCES, state))
    }

    fn layout<'s>(state: &'s mut UiState, label: &str) -> &'s mut PanelLayout {
        match label {
            "Browser" => &mut state.browser,
            "Rack" => &mut state.rack,
            _ => &mut state.bottom,
        }
    }

    #[test]
    fn each_panel_hides_and_shows() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        let pane = |harness: &Harness<'_, App>, label| {
            (harness.query_by_role_and_label(Role::Pane, label)).is_some()
        };
        for label in ["Browser", "Rack", "Mixer"] {
            assert!(pane(&harness, label), "{label} shown");
            let size = layout(harness.state_mut().state_mut(), label).size;
            layout(harness.state_mut().state_mut(), label).shown = false;
            harness.run();
            assert!(!pane(&harness, label), "{label} hidden");
            layout(harness.state_mut().state_mut(), label).shown = true;
            harness.run();
            assert!(pane(&harness, label), "{label} shown again");
            assert_eq!(
                layout(harness.state_mut().state_mut(), label).size,
                size,
                "{label}'s size"
            );
        }
    }

    #[test]
    fn saved_panel_size_is_restored() {
        let mut engine = None;
        let mut state = UiState::default();
        state.browser.size = 300.0;
        let mut harness = harness(&mut engine, state);
        harness.run();
        assert_eq!(harness.state().state().browser.size, 300.0);
    }

    #[test]
    fn idle_window_asks_no_repaint() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        let output = &harness.output().viewport_output[&ViewportId::ROOT];
        assert_eq!(output.repaint_delay, Duration::MAX);
    }

    type Action = fn(&mut Harness<'_, App>);

    fn modify(app: &mut App) {
        let mut info = app.model.song().info.clone();
        info.author = "A".to_owned();
        app.model.set_info(info);
    }

    fn request_close(harness: &mut Harness<'_, App>) {
        let viewport = harness.input_mut().viewports.entry(ViewportId::ROOT);
        viewport.or_default().events.push(ViewportEvent::Close);
    }

    /// Steps while the song worker may still answer.
    fn settle(harness: &mut Harness<'_, App>) {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
        }
    }

    fn closes(harness: &Harness<'_, App>) -> bool {
        let commands = &harness.output().viewport_output[&ViewportId::ROOT].commands;
        commands.contains(&ViewportCommand::Close)
    }

    #[test]
    fn save_first_closed_by_its_close_button_does_not_quit() {
        let actions: [(&str, Action); 3] = [
            ("quit", request_close),
            ("new", |harness| {
                let app = harness.state_mut();
                app.files.new_song(&app.model);
            }),
            ("open", |harness| {
                let app = harness.state_mut();
                app.files.open(&app.model, PathBuf::from("other.cleo"));
            }),
        ];
        for (action, start) in actions {
            let mut engine = None;
            let mut harness = harness(&mut engine, UiState::default());
            modify(harness.state_mut());
            harness.run();
            start(&mut harness);
            harness.run();
            assert!(
                harness.query_by_label("Question").is_some(),
                "{action} asks"
            );
            harness.get_by_label("Close").click();
            settle(&mut harness);
            let app = harness.state();
            assert!(app.files.request().is_none(), "{action}: answered");
            assert!(!app.quitting && !closes(&harness), "{action}: no quit");
            assert_eq!(app.model.song().info.author, "A", "{action}: the song kept");
            assert!(app.model.modified(), "{action}: still modified");
        }
    }

    #[test]
    fn dont_save_quits() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        modify(harness.state_mut());
        harness.run();
        request_close(&mut harness);
        harness.run();
        harness.get_by_label("Don't save").click();
        let mut closed = false;
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
            closed |= closes(&harness);
        }
        assert!(harness.state().quitting && closed);
    }

    #[test]
    fn keys_act_on_the_song_and_the_clipboard() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        harness.key_press(egui::Key::L);
        harness.run();
        assert!(harness.state().model.song().transport.looping.on, "L");

        let app = harness.state_mut();
        let uid = app.model.song().tracks[0].uid;
        app.model.set_owner(Some(Owner::Module(uid)));
        harness.event(egui::Event::Copy);
        // The frame that copies.
        harness.step();
        let commands = &harness.output().platform_output.commands;
        let named = egui::OutputCommand::CopyText("Probe pattern".to_owned());
        assert!(commands.contains(&named), "{commands:?}");
        assert!(harness.state().model.can_paste());
    }

    /// Applies the queued commands, so the transport's atomics follow them.
    pub(crate) fn process(engine: &mut Option<Engine>) {
        let mut outputs = [[0.0; 256]; 2];
        let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(|o| &mut o[..]).collect();
        let engine = engine.as_mut().unwrap();
        engine.process(&[], &mut slices, 256, std::time::Instant::now());
    }

    fn toggled(harness: &Harness<'_, App>, label: &str) -> bool {
        let node = harness.get_by_role_and_label(Role::Button, label);
        node.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    }

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cleo-model/tests/data/song-v1.cleo")
    }

    #[test]
    fn transport_buttons_draw_the_model_state() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        assert!(!toggled(&harness, "Loop"));

        let app = harness.state_mut();
        app.files.open(&app.model, fixture());
        settle(&mut harness);
        assert!(harness.state().model.song().transport.looping.on);
        assert!(toggled(&harness, "Loop"), "Open");

        let app = harness.state_mut();
        app.files.new_song(&app.model);
        settle(&mut harness);
        assert!(!toggled(&harness, "Loop"), "New");

        harness.key_press(egui::Key::L);
        harness.run();
        assert!(toggled(&harness, "Loop"), "the L key");

        // A new song's engine is dropped (`Event::Started`), so record on the first one.
        let mut engine = None;
        let mut harness = self::harness(&mut engine, UiState::default());
        harness.run();
        harness.get_by_label("Record on or off").click();
        harness.run();
        process(&mut engine);
        harness.run();
        assert!(toggled(&harness, "Record on or off"), "recording");
        assert!(!toggled(&harness, "Play or stop"));
    }

    #[test]
    fn static_item_reads_end_while_recording() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        let item = |harness: &Harness<'_, App>| {
            let app = harness.state();
            tool_bar::static_item(&app.strings, &app.model)
        };
        assert_eq!(item(&harness), "Begin static recording");
        harness.get_by_label("Record on or off").click();
        harness.run();
        process(&mut engine);
        harness.key_press(egui::Key::S);
        harness.run();
        process(&mut engine);
        harness.run();
        assert_eq!(item(&harness), "End static recording");
        assert!(toggled(&harness, "End static recording"), "the button");
        assert!(!toggled(&harness, "Record on or off"), "recording stops");
        let record = harness.get_by_label("Record on or off");
        assert!(record.accesskit_node().is_disabled(), "record is disabled");
        harness.key_press(egui::Key::R);
        harness.run();
        process(&mut engine);
        harness.run();
        assert!(!toggled(&harness, "Record on or off"), "the R key");
        harness.get_by_role_and_label(Role::Button, "End").click();
        harness.run();
        assert_eq!(item(&harness), "Begin static recording", "the strip's End");
        harness.key_press(egui::Key::S);
        harness.run();
        harness.get_by_label("Play or stop").click();
        harness.run();
        process(&mut engine);
        harness.run();
        harness.get_by_label("Play or stop").click();
        harness.run();
        assert_eq!(item(&harness), "Begin static recording", "stop");
    }

    #[test]
    fn only_a_left_click_toggles() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        harness.get_by_label("Loop").click_secondary();
        harness.run();
        assert!(
            !harness.state().model.song().transport.looping.on,
            "a right click"
        );

        let centre = harness.get_by_label("Loop").rect().center();
        harness.hover_at(centre);
        let press = |pressed| egui::Event::PointerButton {
            pos: centre,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        // Steps, not runs: a press held past 0.8 s is no click.
        harness.event(press(true));
        harness.step();
        let app = harness.state_mut();
        let looping = app.model.song().transport.looping;
        app.model.set_loop(Loop {
            on: true,
            ..looping
        });
        harness.step();
        assert!(toggled(&harness, "Loop"), "drawn on while held");
        harness.event(press(false));
        harness.step();
        assert!(
            !harness.state().model.song().transport.looping.on,
            "one toggle"
        );
        harness.run();
        assert!(!toggled(&harness, "Loop"), "drawn off at the next frame");
    }

    fn type_into(harness: &mut Harness<'_, App>, label: &str, text: &str) {
        harness
            .get_by_role_and_label(Role::TextInput, label)
            .focus();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness
            .get_by_role_and_label(Role::TextInput, label)
            .type_text(text);
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
    }

    #[test]
    fn typed_tempo_is_clamped_and_a_non_number_restores() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        for (typed, tempo) in [("5", 10), ("500", 400), ("abc", 400), ("133", 133)] {
            type_into(&mut harness, "Tempo", typed);
            let timeline = &harness.state().model.song().transport.timeline;
            assert_eq!(timeline.tempo, tempo, "{typed:?}");
            let shown = harness
                .get_by_role_and_label(Role::TextInput, "Tempo")
                .value();
            assert_eq!(shown, Some(tempo.to_string()), "{typed:?} shown");
        }
    }

    #[test]
    fn position_entry_reaches_the_last_bar() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        // 120 BPM: a bar is 2 s.
        for (typed, position) in [
            ("100:4.1", 399.0),
            ("2:1.3", 4.125),
            ("0:06", 3.0),
            ("200:1", 399.0 + 15.0 / 16.0),
            ("99:00", 399.0 + 15.0 / 16.0),
        ] {
            type_into(&mut harness, "Position", typed);
            process(&mut engine);
            harness.run();
            let position_now = harness.state_mut().model.remote().transport().position();
            assert_eq!(position_now, position, "{typed:?}");
        }
        let shown = harness
            .get_by_role_and_label(Role::TextInput, "Position")
            .value();
        assert_eq!(shown.as_deref(), Some("100:4.16"));
    }

    #[test]
    fn colour_button_steps_once_a_click() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        for colour in [Some(Colour::Blue), Some(Colour::Red), Some(Colour::Green)] {
            harness.get_by_label_contains("Recording colour").click();
            harness.run();
            assert_eq!(harness.state().tool_bar.colour, colour);
        }
        assert!(harness.query_by_label("Recording colour: Green").is_some());
    }

    #[test]
    fn key_button_shows_and_flashes_on_key_change() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        assert!(!toggled(&harness, "Beatrice's key: C"), "unlit at first");
        let step = |key, minor, octave| cleo_model::Step { key, minor, octave };
        let set = |harness: &mut Harness<'_, App>, index, value| {
            harness.state_mut().model.set_beatrice_step(0, index, value);
            harness.run();
        };
        set(&mut harness, 5, step(7, false, false));
        assert!(
            !toggled(&harness, "Beatrice's key: C"),
            "a step not playing"
        );
        set(&mut harness, 0, step(0, false, true));
        assert!(!toggled(&harness, "Beatrice's key: C"), "an octave");
        set(&mut harness, 0, step(9, true, false));
        assert!(toggled(&harness, "Beatrice's key: Am"), "lit on a change");
        for _ in 0..4 {
            harness.step();
        }
        assert!(!toggled(&harness, "Beatrice's key: Am"), "a second later");

        // Bar 3's second half plays step 5.
        harness
            .state_mut()
            .model
            .remote()
            .send(Command::Locate(2.5));
        process(&mut engine);
        harness.run();
        assert!(
            toggled(&harness, "Beatrice's key: G"),
            "the play position's"
        );
    }

    #[test]
    fn assistant_opens_in_beatrices_key_and_goes_with_the_song() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let a_minor = cleo_model::Step {
            key: 9,
            minor: true,
            octave: true,
        };
        harness.state_mut().model.set_beatrice_step(0, 0, a_minor);
        harness.state_mut().show_assistant();
        harness.run();
        assert!(harness.query_by_label("Progression assistant").is_some());
        let key = harness.state().assistant.as_ref().unwrap().key;
        assert_eq!((key.key, key.minor), (9, true), "bar 0 without a selection");

        let app = harness.state_mut();
        app.files.new_song(&app.model);
        harness.run();
        harness.get_by_label("Don't save").click();
        for _ in 0..200 {
            harness.run_steps(1);
            if harness.state().assistant.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(harness.state().assistant.is_none(), "forgotten");
    }

    #[test]
    fn key_button_opens_beatrice_on_her_selected_pattern() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.state_mut().model.select_beatrice_pattern(5);
        harness.run();
        assert!(harness.query_by_label("Chord wheel").is_none());
        harness.get_by_label_contains("Beatrice's key").click();
        harness.run();
        let wheel = harness.get_by_label("Chord wheel").rect();
        let g = wheel.center() + vec2(40.0 * 0.5, -40.0 * 0.75_f32.sqrt());
        harness.hover_at(g);
        let press = |pressed| egui::Event::PointerButton {
            pos: g,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        // A press on a window repaints until released.
        harness.event(press(true));
        harness.step();
        harness.event(press(false));
        harness.run();
        let step = harness.state().model.song().beatrice.patterns[5][0];
        assert_eq!(
            (step.key, step.minor),
            (7, false),
            "G set on the shown pattern"
        );
    }

    #[test]
    fn pattern_change_remarks_the_wheel() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let g = cleo_model::Step {
            key: 7,
            minor: false,
            octave: false,
        };
        harness.state_mut().model.set_beatrice_step(4, 0, g);
        harness.get_by_label_contains("Beatrice's key").click();
        harness.run();
        let marked = |harness: &Harness<'_, App>| harness.get_by_label("Chord wheel").value();
        assert_eq!(marked(&harness).as_deref(), Some("Step 1: C"));
        harness.get_by_label("First digit 2").click();
        harness.run();
        assert_eq!(harness.state().model.song().beatrice.pattern, 4);
        assert_eq!(marked(&harness).as_deref(), Some("Step 1: G"), "A21's");
        assert_eq!(harness.state().model.owner(), Some(Owner::Beatrice));
    }

    #[test]
    fn saved_scopes_reopen_and_a_closed_one_is_forgotten() {
        let mut engine = None;
        let rect = Rect::from_min_size(pos2(540.0, 250.0), vec2(400.0, 300.0));
        let saved = widgets::ScopeState {
            point: TapPoint::Post(StripId::Master),
            settings: ScopeSettings::default(),
            rect,
        };
        let state = UiState {
            scopes: vec![saved.clone()],
            ..UiState::default()
        };
        let mut harness = harness(&mut engine, state);
        let uid = harness.state().model.song().tracks[0].uid;
        harness
            .state_mut()
            .new_scope(TapPoint::Pre(StripId::Node(uid)));
        // A scope repaints while open, so the harness steps rather than runs to idle.
        harness.run_steps(3);
        harness.get_by_label("Scope · Master");
        harness.get_by_label("Scope · Probe · Before the strip");
        let scopes = &harness.state().state().scopes;
        assert_eq!(scopes.len(), 2);
        assert_eq!(scopes[0].point, saved.point);
        assert!(
            (scopes[0].rect.min - rect.min).length() < 1.0
                && (scopes[0].rect.size() - rect.size()).length() < 1.0,
            "where and as large as it was: {:?}",
            scopes[0].rect
        );

        let master = harness.get_by_label("Scope · Master");
        master.get_by_label("Close window").click();
        harness.run_steps(3);
        assert_eq!(harness.state().state().scopes.len(), 1);
        assert!(harness.query_by_label("Scope · Master").is_none());

        // The first tap a new engine opens is numbered as the closed one was.
        let app = harness.state_mut();
        app.files.new_song(&app.model);
        let before = app.scopes[0].scope.tap();
        for _ in 0..200 {
            harness.run_steps(1);
            if harness.state().scopes[0].scope.tap() != before {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_ne!(
            harness.state().scopes[0].scope.tap(),
            before,
            "on the new engine"
        );
    }

    #[test]
    fn xrun_counter_resets_on_click_and_counts_from_there() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        assert!(!toggled(&harness, "Dropouts: 0"));
        harness.state_mut().set_xruns(3);
        harness.run();
        assert!(toggled(&harness, "Dropouts: 3"), "lit while it grows");
        for _ in 0..4 {
            harness.step();
        }
        assert!(!toggled(&harness, "Dropouts: 3"), "a second later");
        harness.get_by_label("Dropouts: 3").click();
        harness.run();
        assert!(!toggled(&harness, "Dropouts: 0"), "reset");
        harness.state_mut().set_xruns(5);
        harness.run();
        assert!(toggled(&harness, "Dropouts: 2"), "counted from the click");
    }

    #[test]
    fn undo_buttons_name_the_step_and_are_disabled_when_empty() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        assert!(harness.get_by_label("Undo").accesskit_node().is_disabled());
        assert!(harness.get_by_label("Redo").accesskit_node().is_disabled());

        let app = harness.state_mut();
        let uid = app.model.song().tracks[0].uid;
        app.model.clear_pattern(uid, 5);
        harness.run();
        let undo = harness.get_by_label("Undo Clear pattern A22");
        assert!(!undo.accesskit_node().is_disabled());
        undo.click();
        harness.run();
        assert!(harness.get_by_label("Undo").accesskit_node().is_disabled());
        assert!(harness.query_by_label("Redo Clear pattern A22").is_some());
        let app = harness.state();
        assert_eq!(
            redo_label(&app.strings, &app.model),
            "Redo Clear pattern A22"
        );
    }

    #[test]
    fn title_marks_a_modified_song() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        assert_eq!(harness.state().title, "Untitled — Cleo");
        modify(harness.state_mut());
        harness.step();
        let commands = &harness.output().viewport_output[&ViewportId::ROOT].commands;
        let title = ViewportCommand::Title("• Untitled — Cleo".to_owned());
        assert!(commands.contains(&title), "{commands:?}");
        harness.state_mut().model.undo();
        harness.run();
        assert_eq!(
            harness.state().title,
            "• Untitled — Cleo",
            "an edit, not a step"
        );
    }

    #[test]
    fn cancelled_song_properties_cancel_save_as() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        let shift_command = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        harness.key_press_modifiers(shift_command, egui::Key::S);
        harness.run();
        assert!(harness.query_by_label("Song properties").is_some(), "asked");
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(harness.query_by_label("Song properties").is_none());
        let app = harness.state();
        assert!(app.files.request().is_none(), "answered");
        assert!(
            app.file_dialog.is_none(),
            "no file dialog: the save cancelled"
        );
    }

    #[test]
    fn closing_the_save_mode_dialog_cancels_the_save() {
        let dir = crate::browser::tests::TempDir::new();
        let wav = dir.0.join("Loop.wav");
        crate::browser::tests::write_wav(&wav, 0.0, 0.1);
        let song = dir.0.join("song.cleo");
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.state_mut().model.import_sample(&wav).unwrap();
        let close = |harness: &mut Harness<App>| harness.get_by_label("Close").click();
        let escape = |harness: &mut Harness<App>| harness.key_press(egui::Key::Escape);
        let include = |harness: &mut Harness<App>| {
            harness
                .get_by_label("Include the samples in the song")
                .click();
            harness.run();
            harness.get_by_role_and_label(Role::Button, "Save").click();
        };
        let answers = [
            ("the close button", close as fn(&mut Harness<App>), false),
            ("Escape", escape, false),
            ("Save with Include", include, true),
        ];
        for (how, answer, saved) in answers {
            let app = harness.state_mut();
            app.files.save_as();
            let info = app.model.song().info.clone();
            app.files.answer_song_info(&mut app.model, Some(info));
            app.file_chosen((FileKind::Song, Mode::Save), Some(song.clone()));
            harness.run();
            assert_eq!(harness.state().files.request(), Some(Request::SaveMode));
            answer(&mut harness);
            // Steps, not `run`: a save ending meanwhile retitles the window, more passes than
            // `run` allows.
            harness.run_steps(2);
            assert!(harness.query_by_label("Save mode").is_none(), "{how}");
            assert!(harness.state().files.request().is_none(), "{how}: answered");
            for _ in 0..200 {
                if harness.state().model.save_mode().is_some() {
                    break;
                }
                harness.step();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(song.exists(), saved, "{how}");
        }
        let mode = harness.state().model.save_mode();
        assert_eq!(mode, Some(SaveMode::Include), "the mode chosen");
    }

    #[test]
    fn case_only_find_is_taken_only_on_use() {
        let dir = crate::browser::tests::TempDir::new();
        let (gone, found) = (dir.0.join("gone"), dir.0.join("found"));
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::create_dir_all(&found).unwrap();
        crate::browser::tests::write_wav(&gone.join("Kick.wav"), 0.0, 0.1);
        let found_wav = found.join("kick.wav");
        crate::browser::tests::write_wav(&found_wav, 0.0, 0.1);
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let app = harness.state_mut();
        let (id, _) = app.model.import_sample(&gone.join("Kick.wav")).unwrap();
        std::fs::remove_dir_all(&gone).unwrap();
        let unread = cleo_formats::read_sample(&gone.join("Kick.wav"));
        app.model.set_sample_data(id, unread);
        app.missing_samples();
        app.file_chosen((FileKind::Sample, Mode::Folder), Some(found));
        let broken =
            |harness: &Harness<App>| harness.state().model.song().samples[&id].broken.is_some();
        for _ in 0..400 {
            harness.run();
            if harness.query_by_label("found as kick.wav").is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(harness.query_by_label("found as kick.wav").is_some());
        assert!(broken(&harness), "still broken until Use");
        harness.get_by_label("Use").click();
        harness.run();
        assert!(!broken(&harness), "taken on Use");
        let sample = &harness.state().model.song().samples[&id];
        assert_eq!(
            sample.location,
            cleo_model::Location::File(found_wav.canonicalize().unwrap()),
        );
        assert!(
            harness
                .query_by_label("Every sample of the song is found.")
                .is_some()
        );
    }

    #[test]
    fn input_gain_shows_the_current_gain_in_db() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.state_mut().model.set_input_gain(1, 0.5);
        for _ in 0..2 {
            harness.state_mut().connections();
            harness.run();
            let shown = |input| {
                (harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, input))
                    .value()
                    .unwrap_or_default()
            };
            assert_eq!(shown("Input 2"), "−6.0 dB");
            assert_eq!(shown("Input 1"), "0.0 dB", "no gain is 0 dB");
            harness.key_press(egui::Key::Escape);
            harness.run();
            assert!(!harness.state().connections, "Escape closes it");
        }
        let gains = &harness.state().model.song().routing.input_gains;
        assert_eq!(
            gains,
            &BTreeMap::from([(1, 0.5)]),
            "showing changed no gain"
        );
    }

    #[test]
    fn plugging_an_output_unplugs_what_played_there() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let probe = StripId::Node(harness.state().model.song().tracks[0].uid);
        harness.state_mut().connections();
        harness.run();
        harness.get_by_label("Probe · Output left").click();
        harness.run();
        harness.get_by_label("2").click();
        harness.run();
        let outputs = |harness: &Harness<App>| harness.state().model.song().routing.outputs.clone();
        let both = BTreeMap::from([(0, (StripId::Master, 0)), (1, (probe, 0))]);
        assert_eq!(outputs(&harness), both, "the master's right unplugged");
        harness.get_by_label("2").click();
        harness.run();
        let left = BTreeMap::from([(0, (StripId::Master, 0))]);
        assert_eq!(outputs(&harness), left, "a second click unplugs it");
    }

    #[test]
    fn failed_save_is_an_error_naming_the_file_and_the_reason() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let error = cleo_model::Error::Write {
            path: PathBuf::from("song.cleo"),
            source: std::io::Error::other("disk full"),
        };
        let app = harness.state_mut();
        let notice = Notice::failure(&app.strings, &error);
        app.notices.push(notice);
        harness.run();
        assert!(harness.query_by_label("Error").is_some(), "the error icon");
        assert!(
            harness
                .query_by_label("Could not write song.cleo.")
                .is_some()
        );
        assert!(harness.query_by_label("disk full").is_some());
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().notices.is_empty(), "OK dismisses it");
    }

    #[test]
    fn export_offers_mp3() {
        let dir = crate::browser::tests::TempDir::new();
        let encoder = dir.0.join("lame");
        std::fs::write(&encoder, "").unwrap();
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.state_mut().export_audio(Some(&encoder));
        harness.run();
        harness.get_by_label("Format").click();
        harness.run();
        harness.get_by_label("MP3").click();
        harness.run();
        let format = harness.state().export.as_ref().unwrap().format();
        assert_eq!(format, cleo_model::AudioFormat::Mp3 { encoder });
    }

    #[test]
    fn closing_export_progress_cancels_the_export() {
        let dir = crate::browser::tests::TempDir::new();
        let file = dir.0.join("mix.wav");
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let close = |harness: &mut Harness<App>| harness.get_by_label("Close").click();
        let escape = |harness: &mut Harness<App>| harness.key_press(egui::Key::Escape);
        for (how, cancel) in [
            ("the close button", close as fn(&mut Harness<App>)),
            ("Escape", escape),
        ] {
            let app = harness.state_mut();
            app.export_audio(None);
            let dialog = app.export.as_mut().unwrap();
            // All 400 bars: the cancel comes long before the render's end.
            (dialog.start, dialog.end) = (0, 400);
            app.file_chosen((FileKind::Export, Mode::Save), Some(file.clone()));
            harness.run();
            assert!(harness.query_by_label("Rendering…").is_some(), "{how}");
            let progress = Arc::clone(harness.state().rendering.as_ref().unwrap());
            cancel(&mut harness);
            harness.run();
            assert!(progress.cancel.load(Relaxed), "{how}: the cancel sent");
            assert!(harness.query_by_label("Rendering…").is_none(), "{how}");
            // The render drops its share once it has deleted what it wrote and dropped its engine,
            // which can take over a second on a loaded CI runner.
            for _ in 0..2000 {
                if Arc::strong_count(&progress) == 1 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(Arc::strong_count(&progress), 1, "{how}: the render ended");
            assert!(!file.exists(), "{how}: no file left");
        }
    }

    #[test]
    fn exported_stems_join_the_songs_samples() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let uid = harness.state().model.song().tracks[0].uid;
        let app = harness.state_mut();
        app.selected = Some(uid);
        app.export_stems();
        harness.run();
        harness
            .get_by_role_and_label(Role::CheckBox, "Master")
            .click();
        harness.run();
        harness
            .get_by_role_and_label(Role::Button, "Export")
            .click();
        for _ in 0..200 {
            harness.run();
            if harness.state().rendering.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let samples = &harness.state().model.song().samples;
        let mut names: Vec<&str> = samples
            .values()
            .map(|sample| sample.name.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["Master", "Probe"]);
        assert_eq!(harness.state().state.browser_tab, BrowserTab::Samples);
    }
    /// Runs frames until `done` holds, the file worker's events among them.
    fn run_until(harness: &mut Harness<App>, done: impl Fn(&App) -> bool) {
        for _ in 0..200 {
            harness.run();
            if done(harness.state()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("not done after a second");
    }

    #[test]
    fn skipped_list_is_sorted_by_line() {
        let dir = crate::browser::tests::TempDir::new();
        let file = dir.0.join("pivot.rntxt");
        std::fs::write(&file, "m1 C: I\nm2 vi G: ii\nm3 V :||\n").unwrap();
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let app = harness.state_mut();
        app.files.import_romantext(file);
        run_until(&mut harness, |app| app.skipped.is_some());
        let label = "Imported 3 bars, 2 parts skipped";
        assert!(harness.query_by_label(label).is_some());
        harness.get_by_label("Copy").click();
        harness.step();
        let copied =
            (harness.output().platform_output.commands.iter()).find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.as_str()),
                _ => None,
            });
        let lines = "line 2: `ii`: pivot chord\nline 3: `:||`: repeat mark";
        assert_eq!(copied, Some(lines));
        harness.run();
        assert!(
            harness.query_by_label(label).is_some(),
            "Copy keeps it open"
        );
        harness.get_by_label("OK").click();
        harness.run();
        assert!(harness.state().skipped.is_none());
    }

    #[test]
    fn nothing_skipped_shows_no_dialog() {
        let dir = crate::browser::tests::TempDir::new();
        let file = dir.0.join("clean.rntxt");
        std::fs::write(&file, "m1 C: I\nm2 V\n").unwrap();
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        let app = harness.state_mut();
        let before = app.model.revision();
        app.files.import_romantext(file);
        run_until(&mut harness, |app| app.model.revision() != before);
        assert!(harness.state().skipped.is_none());
        assert!(harness.query_by_label("OK").is_none());
    }

    #[test]
    fn musicxml_message_counts_the_moved_notes() {
        let dir = crate::browser::tests::TempDir::new();
        let mut engine = None;
        let mut harness = harness_with(&mut engine, UiState::default(), |song| {
            let note = |tick, key| cleo_engine::SeqEvent {
                tick,
                kind: cleo_engine::SeqKind::Note {
                    channel: 0,
                    key,
                    velocity: 100,
                    length: 24,
                },
            };
            // 96 ticks a quarter: 25 and 49 are off the sixteenth grid, 72 on it.
            let events = vec![note(25, 60), note(49, 62), note(72, 64)];
            song.tracks[0].sequences = vec![cleo_engine::Sequence::new(0, 1, 96, events)];
        });
        let app = harness.state_mut();
        app.files.export_musicxml(&app.model, dir.0.join("moved"));
        run_until(&mut harness, |app| !app.notices.is_empty());
        let notice = &harness.state().notices[0];
        assert_eq!(notice.kind, Kind::Information);
        assert_eq!(notice.text, "2 notes moved to the nearest sixteenth");
    }

    #[test]
    fn atlante_s_import_of_a_bulk_adds_32_presets_and_one_warning_dialog_a_refused_voice_none() {
        let dir = crate::browser::tests::TempDir::new();
        let mut bulk = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../cleo-modules/tests/data/atlante/sysex-bulk.syx",
        ))
        .unwrap();
        let at = bulk.len() - 2;
        bulk[at] ^= 1;
        let path = dir.0.join("bank.syx");
        std::fs::write(&path, &bulk).unwrap();
        let mut engine = None;
        let mut harness = harness_with(&mut engine, UiState::default(), |song| {
            song.add(ModuleState::new("atlante").unwrap(), "FM");
        });
        harness.run();
        let uid = harness.state().model.song().tracks[1].uid;
        let import = "FM · Import voices from a SysEx file";
        assert!(
            harness.query_by_label(import).is_some(),
            "Import… in the header"
        );
        let app = harness.state_mut();
        app.preset_track = Some(uid);
        app.file_chosen((FileKind::SysEx, Mode::Open), Some(path.clone()));
        harness.run();
        let notices = &harness.state().notices;
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].kind, Kind::Warning);
        let reason = notices[0].reason.as_deref().unwrap();
        assert!(reason.starts_with("Message 1: checksum"), "{reason}");
        let track = harness.state().model.song().track(uid);
        assert_eq!(track.presets.len(), 32);
        assert!(
            track
                .presets
                .iter()
                .all(|p| p.group.as_deref() == Some("bank"))
        );
        assert_eq!(track.preset, Some(cleo_model::PresetId::User(0)));
        harness.get_by_label("OK").click();
        harness.run();

        std::fs::write(&path, &bulk[..100]).unwrap();
        let app = harness.state_mut();
        app.file_chosen((FileKind::SysEx, Mode::Open), Some(path));
        let notices = &harness.state().notices;
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].kind, Kind::Error, "{notices:?}");
        assert_eq!(
            harness.state().model.song().track(uid).presets.len(),
            32,
            "none added"
        );
    }
}
