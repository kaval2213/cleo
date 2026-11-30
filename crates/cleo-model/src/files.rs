//! The file actions on the UI thread: New, Open, Save, Save As, imports, exports and quit, with the
//! questions they ask the user, run on the song worker in the order asked.

use crate::export::Rendered;
use crate::midi_import::{set_tempos, with_patterns};
use crate::undo::{self, Edit};
use crate::writing::with_extension;
use crate::{
    Error, Export, Exported, ImportedKey, ImportedTrack, Info, JobId, Model, SampleWorker,
    SaveMode, Song, SongDone, SongJob, SongWorker,
};
use cleo_engine::{Command, Engine, RenderProgress};
use cleo_theory::romantext::Skipped;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

/// The shell's preferences the actions follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilePreferences {
    /// New's tempo.
    pub tempo: u16,
    /// An opened song with no problem starts playing.
    pub autoplay: bool,
    /// The mode every save takes, from the include and compress preferences; `None` asks.
    pub save_mode: Option<SaveMode>,
}

/// What the UI must ask, answered by the `answer_` method of its name.
#[derive(Debug, PartialEq, Eq)]
pub enum Request<'a> {
    /// Yes, no or cancel before the song is replaced or the shell quits.
    SaveFirst,
    /// Save As's song info dialog, on the song's info.
    SongInfo,
    /// Save As's file dialog.
    SaveFile,
    SaveMode,
    /// The ids of the modules the opened song skipped: keep the rest, or cancel for New's song.
    UnknownModules(&'a [String]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Cancel,
}

pub enum Event {
    /// The new song's engine for the stream, and the tempo jobs submitted by sample id.
    Started {
        engine: Box<Engine>,
        tempo_jobs: Vec<(JobId, u32)>,
    },
    /// A failed open (the song in memory kept), save (the song still modified), import or
    /// export (the song unchanged).
    Failed(Error),
    /// The tracks of a MIDI file, its tempos and key already set.
    MidiImported {
        tracks: Vec<ImportedTrack>,
        key: ImportedKey,
    },
    /// A `RomanText` file's `bars` set on Beatrice and the bar lengths from bar 0, and what it
    /// left out.
    RomanTextImported { bars: u16, skipped: Vec<Skipped> },
    /// A file written, or the stems added to the song, a modification.
    Exported(Exported),
    /// No file left of it, the song unchanged.
    ExportCancelled,
    /// For the shell's hooks, then the shell's quit.
    Quit,
}

#[derive(Debug)]
enum Action {
    New,
    Open(PathBuf),
    Quit,
}

impl Action {
    fn job(self) -> SongJob {
        match self {
            Self::New => SongJob::New,
            Self::Open(path) => SongJob::Open(path),
            Self::Quit => SongJob::Quit,
        }
    }
}

/// Each holds the action a "save first" guards, if any.
enum Waiting {
    SaveFirst(Action),
    SongInfo(Option<Action>),
    SaveFile(Option<Action>),
    SaveMode {
        path: PathBuf,
        then: Option<Action>,
    },
    UnknownModules {
        path: PathBuf,
        song: Box<Song>,
        skipped: Vec<String>,
    },
}

/// The song worker and the question an action waits for; the shell's [`Model`] and
/// [`SampleWorker`] are passed in.
pub struct Files {
    pub preferences: FilePreferences,
    worker: SongWorker,
    waiting: Option<Waiting>,
    events: Vec<Event>,
}

impl Files {
    /// `wake` runs on the song worker's thread after each result, so the UI polls again.
    pub fn new(preferences: FilePreferences, wake: impl Fn() + Send + 'static) -> Self {
        Self {
            preferences,
            worker: SongWorker::new(wake),
            waiting: None,
            events: Vec::new(),
        }
    }

    pub fn request(&self) -> Option<Request<'_>> {
        Some(match self.waiting.as_ref()? {
            Waiting::SaveFirst(_) => Request::SaveFirst,
            Waiting::SongInfo(_) => Request::SongInfo,
            Waiting::SaveFile(_) => Request::SaveFile,
            Waiting::SaveMode { .. } => Request::SaveMode,
            Waiting::UnknownModules { skipped, .. } => Request::UnknownModules(skipped),
        })
    }

    pub fn new_song(&mut self, model: &Model) {
        self.act(model, Action::New);
    }

    pub fn open(&mut self, model: &Model, path: PathBuf) {
        self.act(model, Action::Open(path));
    }

    pub fn quit(&mut self, model: &Model) {
        self.act(model, Action::Quit);
    }

    /// Adds to the song, so no "save first"; stops and rewinds first.
    pub fn import_midi(&mut self, model: &mut Model, path: PathBuf) {
        model.remote().send(Command::Stop);
        model.remote().send(Command::Locate(0.0));
        self.worker.submit(vec![SongJob::ImportMidi(path)]);
    }

    /// Renders the song as it is now at `fs` over `bars`, end exclusive, after the jobs before
    /// it; the progress shows and cancels it. The live engine plays on untouched.
    pub fn export(
        &mut self,
        model: &Model,
        fs: u32,
        bars: Range<u16>,
        export: Export,
    ) -> Arc<RenderProgress> {
        let progress = Arc::default();
        let job = model.export_job(fs, bars, export, Arc::clone(&progress));
        self.worker.submit(vec![job]);
        progress
    }

    /// Writes the song's MIDI sequences as they are now as a `MusicXML` score, after the jobs
    /// before it; a name without an extension gets `.musicxml`.
    pub fn export_musicxml(&mut self, model: &Model, path: PathBuf) {
        let job = crate::musicxml::job(model.song(), path);
        self.worker.submit(vec![SongJob::ExportMusicXml(job)]);
    }

    /// Sets Beatrice and the bar lengths, so no "save first".
    pub fn import_romantext(&mut self, path: PathBuf) {
        self.worker.submit(vec![SongJob::ImportRomanText(path)]);
    }

    /// Writes Beatrice's score as it is now, after the jobs before it; a name without an
    /// extension gets `.rntxt`.
    pub fn export_romantext(&mut self, model: &Model, path: PathBuf) {
        let text = crate::romantext::export(model.song());
        self.worker
            .submit(vec![SongJob::ExportRomanText { path, text }]);
    }

    pub fn save(&mut self, model: &Model) {
        self.save_then(model, None);
    }

    pub fn save_as(&mut self) {
        self.waiting = Some(Waiting::SongInfo(None));
    }

    fn act(&mut self, model: &Model, action: Action) {
        if model.modified() {
            self.waiting = Some(Waiting::SaveFirst(action));
        } else {
            self.worker.submit(vec![action.job()]);
        }
    }

    fn save_then(&mut self, model: &Model, then: Option<Action>) {
        match model.file() {
            None => self.waiting = Some(Waiting::SongInfo(then)),
            Some(path) => self.ask_mode(model, path.to_owned(), model.save_mode(), then),
        }
    }

    /// Save reuses the song's mode, Save As passes none.
    fn ask_mode(
        &mut self,
        model: &Model,
        path: PathBuf,
        reused: Option<SaveMode>,
        then: Option<Action>,
    ) {
        let mode = if model.song().samples.is_empty() {
            // Holds no audio, so the mode is any.
            let any = self.preferences.save_mode.unwrap_or(SaveMode::ByPath);
            Some(model.save_mode().unwrap_or(any))
        } else {
            self.preferences.save_mode.or(reused)
        };
        match mode {
            Some(mode) => self.submit_save(model, path, mode, then),
            None => self.waiting = Some(Waiting::SaveMode { path, then }),
        }
    }

    /// A failed save drops the action after it.
    fn submit_save(&mut self, model: &Model, path: PathBuf, mode: SaveMode, then: Option<Action>) {
        let mut jobs = vec![model.save_job(path, mode)];
        jobs.extend(then.map(Action::job));
        self.worker.submit(jobs);
    }

    pub fn answer_save_first(&mut self, model: &Model, answer: Answer) {
        let Some(Waiting::SaveFirst(action)) = self.waiting.take() else {
            panic!("no save first asked");
        };
        match answer {
            Answer::Yes => self.save_then(model, Some(action)),
            Answer::No => self.worker.submit(vec![action.job()]),
            Answer::Cancel => {}
        }
    }

    /// `None` cancels the save and the action it guards.
    pub fn answer_song_info(&mut self, model: &mut Model, info: Option<Info>) {
        let Some(Waiting::SongInfo(then)) = self.waiting.take() else {
            panic!("no song info asked");
        };
        if let Some(info) = info {
            model.set_info(info);
            self.waiting = Some(Waiting::SaveFile(then));
        }
    }

    /// A name without an extension gets `.cleo`; `None` cancels.
    pub fn answer_save_file(&mut self, model: &Model, path: Option<PathBuf>) {
        let Some(Waiting::SaveFile(then)) = self.waiting.take() else {
            panic!("no file asked");
        };
        if let Some(path) = path {
            self.ask_mode(model, with_extension(path, "cleo"), None, then);
        }
    }

    /// `None` cancels.
    pub fn answer_save_mode(&mut self, model: &Model, mode: Option<SaveMode>) {
        let Some(Waiting::SaveMode { path, then }) = self.waiting.take() else {
            panic!("no save mode asked");
        };
        if let Some(mode) = mode {
            self.submit_save(model, path, mode, then);
        }
    }

    /// Keeps the opened song without its unknown modules, or starts New's song.
    pub fn answer_unknown_modules(
        &mut self,
        model: &mut Model,
        samples: &mut SampleWorker,
        keep: bool,
    ) {
        let Some(Waiting::UnknownModules { path, song, .. }) = self.waiting.take() else {
            panic!("no unknown modules listed");
        };
        let opened = keep.then_some((*song, path));
        self.start(model, samples, opened, false);
    }

    /// Applies the song worker's results; once a frame.
    pub fn poll(&mut self, model: &mut Model, samples: &mut SampleWorker) -> Vec<Event> {
        for done in self.worker.drain() {
            match done {
                SongDone::Opened(path, Ok((song, skipped))) => {
                    if skipped.is_empty() {
                        let play = self.preferences.autoplay && song.missing_samples().is_empty();
                        self.start(model, samples, Some((*song, path)), play);
                    } else {
                        self.waiting = Some(Waiting::UnknownModules {
                            path,
                            song,
                            skipped,
                        });
                    }
                }
                SongDone::Opened(_, Err(error))
                | SongDone::Exported(Err(error))
                | SongDone::ImportedRomanText(Err(error)) => {
                    self.events.push(Event::Failed(error));
                }
                SongDone::Saved(saved) => {
                    if let Err(error) = model.apply_saved(saved) {
                        self.events.push(Event::Failed(error));
                    }
                }
                SongDone::ImportedMidi(Ok(import)) => {
                    if !import.tempos.is_empty() {
                        let mut timeline = model.song().transport.timeline.clone();
                        set_tempos(&mut timeline, &import.tempos);
                        model.set_timeline(timeline);
                    }
                    let bars = (import.tracks.iter())
                        .map(|track| track.sequence.bars())
                        .max()
                        .unwrap_or(0);
                    let key = match import.key {
                        None => ImportedKey::NotFound,
                        Some((key, runner_up)) => match with_patterns(
                            &model.song().beatrice,
                            &vec![[key; 8]; usize::from(bars.div_ceil(4))],
                            0,
                        ) {
                            Ok((patterns, beatrice)) => {
                                let pattern = patterns[0];
                                model.step(undo::IMPORT_KEY, Edit::Beatrice(Box::new(beatrice)));
                                ImportedKey::Set {
                                    pattern,
                                    key,
                                    runner_up,
                                }
                            }
                            Err(_) => ImportedKey::NoFreePattern { key },
                        },
                    };
                    self.events.push(Event::MidiImported {
                        tracks: import.tracks,
                        key,
                    });
                }
                SongDone::ImportedRomanText(Ok(import)) => {
                    self.events
                        .push(match crate::romantext::apply(model, &import) {
                            Ok(()) => Event::RomanTextImported {
                                bars: import.bar_lengths.len() as u16,
                                skipped: import.skipped,
                            },
                            Err(error) => Event::Failed(error),
                        });
                }
                SongDone::ImportedMidi(Err(error)) => {
                    self.events.push(Event::Failed(Error::Format(error)));
                }
                SongDone::Exported(Ok(Some(Rendered::File(path)))) => {
                    self.events.push(Event::Exported(Exported::File(path)));
                }
                SongDone::Exported(Ok(Some(Rendered::Stems(stems, settings)))) => {
                    let ids = model.add_stems(stems, settings);
                    self.events.push(Event::Exported(Exported::Stems(ids)));
                }
                SongDone::Exported(Ok(Some(Rendered::MusicXml { path, moved }))) => {
                    self.events
                        .push(Event::Exported(Exported::MusicXml { path, moved }));
                }
                SongDone::Exported(Ok(None)) => self.events.push(Event::ExportCancelled),
                SongDone::New => self.start(model, samples, None, false),
                SongDone::Quit => self.events.push(Event::Quit),
            }
        }
        std::mem::take(&mut self.events)
    }

    /// Replaces the model with the opened song's, or New's for `None`.
    fn start(
        &mut self,
        model: &mut Model,
        samples: &mut SampleWorker,
        opened: Option<(Song, PathBuf)>,
        play: bool,
    ) {
        // Their results name the old song's samples.
        samples.cancel_all();
        let (mut new, engine) = match opened {
            Some((song, path)) => model.renewed(song, Some(path)),
            None => model.renewed(Song::new(self.preferences.tempo), None),
        };
        let tempo_jobs = (new.song().samples.keys())
            .filter_map(|&id| Some((samples.submit(new.song().tempo_job(id)?), id)))
            .collect();
        if play {
            // After the build's commands, so the engine plays the song as soon as it runs.
            new.remote().send(Command::Play);
        }
        *model = new;
        self.events.push(Event::Started {
            engine: Box::new(engine),
            tempo_jobs,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::song_to_ron;
    use crate::samples::tests::{data, write_sample};
    use crate::writing::tests::TempDir;
    use crate::{Done, save_song};
    use cleo_engine::{EngineSetup, StripId};
    use cleo_modules::ModuleState;
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::Path;
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Instant;
    use std::{fs, thread};

    const PREFERENCES: FilePreferences = FilePreferences {
        tempo: 125,
        autoplay: true,
        save_mode: None,
    };

    fn setup() -> EngineSetup {
        EngineSetup {
            fs: 8000.0,
            max_block: 512,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        }
    }

    struct Shell {
        files: Files,
        model: Model,
        engine: Engine,
        samples: SampleWorker,
    }

    impl Shell {
        fn new() -> Self {
            let (model, engine) = Model::new(Song::new(120), setup());
            Self {
                files: Files::new(PREFERENCES, || {}),
                model,
                engine,
                samples: SampleWorker::new(),
            }
        }

        /// The events of everything submitted so far: a marker job's failure comes after them.
        fn settle(&mut self) -> Vec<Event> {
            let marker = PathBuf::from("no such folder/marker.cleo");
            self.files
                .worker
                .submit(vec![SongJob::Open(marker.clone())]);
            let mut events = Vec::new();
            while !matches!(
                events.last(),
                Some(Event::Failed(Error::Read { path, .. })) if path == &marker
            ) {
                events.extend(self.files.poll(&mut self.model, &mut self.samples));
                thread::yield_now();
            }
            events.pop();
            for event in &mut events {
                if let Event::Started { engine, .. } = event {
                    std::mem::swap(&mut self.engine, &mut **engine);
                }
            }
            events
        }

        fn playing_after_a_block(&mut self) -> bool {
            self.engine.process(&[], &mut [], 512, Instant::now());
            self.model.remote().flush();
            self.model.remote().transport().playing()
        }
    }

    fn probe_song() -> Song {
        let mut song = Song::new(100);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        song
    }

    #[test]
    fn cancelled_save_first_stops_the_action() {
        let dir = TempDir::new();
        let other = dir.0.join("other.cleo");
        save_song(&other, &mut probe_song(), SaveMode::Include).unwrap();
        let actions: [fn(&mut Shell, &Path); 3] = [
            |shell, _| shell.files.new_song(&shell.model),
            |shell, other| shell.files.open(&shell.model, other.to_owned()),
            |shell, _| shell.files.quit(&shell.model),
        ];
        let failing_save = dir.0.join("missing/song.cleo");
        for action in actions {
            // Cancelled at the song info, the file and the mode, then a save that fails.
            for cancel_at in 0..4 {
                let mut shell = Shell::new();
                shell.model.create_sample("Take", data(0.5, 10));
                let song = shell.model.song().clone();
                action(&mut shell, &other);
                assert_eq!(shell.files.request(), Some(Request::SaveFirst));
                shell.files.answer_save_first(&shell.model, Answer::Yes);
                assert_eq!(shell.files.request(), Some(Request::SongInfo));
                let info = (cancel_at > 0).then(|| song.info.clone());
                shell.files.answer_song_info(&mut shell.model, info);
                if cancel_at > 0 {
                    let file = (cancel_at > 1).then(|| failing_save.clone());
                    shell.files.answer_save_file(&shell.model, file);
                }
                if cancel_at > 1 {
                    let mode = (cancel_at > 2).then_some(SaveMode::Include);
                    shell.files.answer_save_mode(&shell.model, mode);
                }
                assert_eq!(shell.files.request(), None);
                let events = shell.settle();
                if cancel_at == 3 {
                    assert!(
                        matches!(&events[..], [Event::Failed(Error::Write { .. })]),
                        "only the failed save",
                    );
                } else {
                    assert!(events.is_empty(), "cancelled at {cancel_at}");
                }
                assert_eq!(shell.model.song(), &song);
                assert!(shell.model.modified());
            }

            let mut shell = Shell::new();
            shell.model.create_sample("Take", data(0.5, 10));
            action(&mut shell, &other);
            shell.files.answer_save_first(&shell.model, Answer::No);
            assert_eq!(shell.settle().len(), 1, "no goes on without saving");
        }
    }

    #[test]
    fn autoplay_starts_when_loading_ends() {
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        save_song(&path, &mut probe_song(), SaveMode::Include).unwrap();
        for autoplay in [false, true] {
            let mut shell = Shell::new();
            shell.files.preferences.autoplay = autoplay;
            shell.files.open(&shell.model, path.clone());
            assert!(matches!(&shell.settle()[..], [Event::Started { .. }]));
            assert_eq!(shell.playing_after_a_block(), autoplay);
            shell.model.remote().send(Command::Stop);
            assert!(!shell.playing_after_a_block(), "stopped");
            assert!(!shell.playing_after_a_block(), "and stays so: no timer");
        }
    }

    #[test]
    fn open_with_unknown_modules_cancel_empties_and_continue_keeps_the_rest() {
        let dir = TempDir::new();
        let path = dir.0.join("future.cleo");
        let mut song = probe_song();
        song.add(ModuleState::new("probe-effect").unwrap(), "Effect");
        let text = song_to_ron(&song, &BTreeMap::new()).replacen(
            "module: \"probe-effect\"",
            "module: \"from-the-future\"",
            1,
        );
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("song.ron", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
        zip.finish().unwrap();
        let mut known = song.clone();
        known.remove(known.tracks[1].uid);

        for keep in [false, true] {
            let mut shell = Shell::new();
            shell.files.open(&shell.model, path.clone());
            assert!(shell.settle().is_empty());
            assert_eq!(
                shell.files.request(),
                Some(Request::UnknownModules(&["from-the-future".to_owned()])),
            );
            shell
                .files
                .answer_unknown_modules(&mut shell.model, &mut shell.samples, keep);
            assert!(matches!(&shell.settle()[..], [Event::Started { .. }]));
            if keep {
                assert_eq!(shell.model.song(), &known);
                assert_eq!(shell.model.file(), Some(path.as_path()));
            } else {
                assert_eq!(shell.model.song(), &Song::new(PREFERENCES.tempo));
                assert_eq!(shell.model.file(), None);
            }
            assert!(!shell.playing_after_a_block(), "no autoplay");
        }
    }

    #[test]
    fn save_as_adds_cleo_to_a_bare_name_and_keeps_another_extension() {
        let dir = TempDir::new();
        for (name, saved) in [("song", "song.cleo"), ("song.zip", "song.zip")] {
            let mut shell = Shell::new();
            shell.files.save_as();
            let info = shell.model.song().info.clone();
            shell.files.answer_song_info(&mut shell.model, Some(info));
            shell
                .files
                .answer_save_file(&shell.model, Some(dir.0.join(name)));
            assert_eq!(shell.files.request(), None, "no sample, no mode asked");
            assert!(shell.settle().is_empty());
            assert_eq!(shell.model.file(), Some(dir.0.join(saved).as_path()));
        }
    }

    #[test]
    fn refused_file_names_file_and_reason() {
        let dir = TempDir::new();
        let path = dir.0.join("broken.mid");
        fs::write(&path, b"MThd\0\0\0\x06\0").unwrap();
        let mut shell = Shell::new();
        let song = shell.model.song().clone();
        shell.files.import_midi(&mut shell.model, path);
        let events = shell.settle();
        let [Event::Failed(error)] = &events[..] else {
            panic!("one failure expected");
        };
        let message = error.to_string();
        assert!(message.contains("broken.mid"), "{message}");
        assert!(message.contains("damaged MIDI file: "), "{message}");
        assert_eq!(shell.model.song(), &song);
        assert!(!shell.model.modified());
    }

    #[test]
    fn a_midi_import_stops_rewinds_and_sets_its_tempos_and_key() {
        let dir = TempDir::new();
        let path = dir.0.join("song.mid");
        // A quarter of 96 ticks: 100 BPM at 0, two notes on channels 1 and 10 to bar 2.
        let mut events = vec![0x00, 0xFF, 0x51, 0x03, 0x09, 0x27, 0xC0];
        events.extend([0x00, 0x90, 60, 100, 0x00, 0x99, 36, 100]);
        events.extend([
            0x86, 0x00, 0x80, 60, 0, 0x00, 0x89, 36, 0, 0x00, 0xFF, 0x2F, 0x00,
        ]);
        let mut bytes = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
        bytes.extend_from_slice(&u32::try_from(events.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(&events);
        fs::write(&path, bytes).unwrap();

        let mut shell = Shell::new();
        shell.model.remote().send(Command::Play);
        assert!(shell.playing_after_a_block());
        shell.files.import_midi(&mut shell.model, path);
        assert!(!shell.playing_after_a_block(), "stopped");
        assert_eq!(shell.model.remote().transport().position(), 0.0);
        let events = shell.settle();
        let [Event::MidiImported { tracks, key }] = &events[..] else {
            panic!("one import expected");
        };
        assert!(matches!(key, ImportedKey::Set { pattern: 0, .. }));
        assert_eq!(
            shell.model.song().beatrice.score[..5],
            [Some(0), None, None, None, None]
        );
        assert_eq!(
            shell.model.undo_name().map(|name| name.key),
            Some(undo::IMPORT_KEY)
        );
        let song = shell.model.song().clone();
        shell.model.undo();
        assert_eq!(shell.model.song().beatrice, Song::new(120).beatrice);
        shell.model.redo();
        assert_eq!(shell.model.song().beatrice, song.beatrice);
        let channels: Vec<_> = tracks
            .iter()
            .map(|track| (track.channel, track.bank))
            .collect();
        assert_eq!(channels, [(0, 0), (9, crate::DRUM_BANK)]);
        assert_eq!(shell.model.song().transport.timeline.tempo, 100);
        assert!(shell.model.modified());
    }

    #[test]
    fn an_opened_wavs_tempo_is_detected() {
        let dir = TempDir::new();
        let wav = dir.0.join("Loop.wav");
        write_sample(&wav, 0.5, 10);
        let mut song = Song::new(120);
        let (id, _) = song.import_sample(&wav).unwrap();
        let path = dir.0.join("song.cleo");
        save_song(&path, &mut song, SaveMode::ByPath).unwrap();

        let mut shell = Shell::new();
        shell.files.open(&shell.model, path);
        let events = shell.settle();
        let [Event::Started { tempo_jobs, .. }] = &events[..] else {
            panic!("one start expected");
        };
        assert_eq!(
            tempo_jobs.iter().map(|&(_, id)| id).collect::<Vec<_>>(),
            [id]
        );
        let (job, _) = tempo_jobs[0];
        loop {
            let done = shell.samples.drain();
            if let Some((_, result)) = done.into_iter().find(|&(of, _)| of == job) {
                assert!(matches!(result, Done::Tempo(None)), "too short for a tempo");
                break;
            }
            thread::yield_now();
        }
    }

    #[test]
    fn cancelled_stems_leave_the_song_as_it_was() {
        let mut shell = Shell::new();
        shell.model = Model::new(probe_song(), setup()).0;
        let uid = shell.model.song().tracks[0].uid;
        let stems = Export::Stems(vec![
            (StripId::Node(uid), "Probe".into()),
            (StripId::Master, "Master".into()),
        ]);
        let song = shell.model.song().clone();
        // All 400 bars: the cancel comes long before the render's end.
        let progress = shell
            .files
            .export(&shell.model, 8000, 0..400, stems.clone());
        progress.cancel.store(true, Relaxed);
        assert!(matches!(&shell.settle()[..], [Event::ExportCancelled]));
        assert_eq!(shell.model.song(), &song);
        assert!(!shell.model.modified());

        shell.files.export(&shell.model, 8000, 0..1, stems);
        let events = shell.settle();
        let [Event::Exported(Exported::Stems(ids))] = &events[..] else {
            panic!("the stems are added");
        };
        let samples = &shell.model.song().samples;
        let names: Vec<&str> = ids.iter().map(|id| samples[id].name.as_str()).collect();
        assert_eq!(names, ["Probe", "Master"]);
        assert!(shell.model.modified());
    }
}
