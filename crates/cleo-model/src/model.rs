use crate::clipboard::{self, Bars, Item, Owner, Row, RowBars};
use crate::export::{Export, ExportJob};
use crate::song_worker::{SaveJob, SavePoint, Saved, SongJob};
use crate::take_writer::{self, Written};
use crate::undo::{self, Edit, History, Step, StepName};
use crate::{
    Colour, Error, Imported, Info, Job, LearnedControl, Loop, Overview, Preset, PresetId, SaveMode,
    Settings, Song, Step as BeatriceStep, Track, open_preset, save_preset,
};
use cleo_dsp::Interpolator;
use cleo_engine::{
    BARS, Band, Command, Control, Engine, EngineSetup, Lane, Learned, NodeId, PortId, Preview,
    Recorded, Remote, RenderProgress, SendSettings, SeqEvent, SeqKind, Sequence, StripControl,
    StripId, StripSettings, StripValues, Timeline,
};
use cleo_module::{Depth, Midi, SampleData, Samples, Setup};
use cleo_modules::atlante_sysex::{self, Warning};
use cleo_modules::{
    FortunaState, LineState, MemoriaEntry, MemoriaState, ModuleState, PATTERNS, Pattern,
    RUSCELLO_ROWS, RUSCELLO_STEPS, RuscelloCell, RuscelloState, ScratchEntry, TAKE_BLOCK, Takes,
};
use rtrb::Consumer;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::{Range, RangeInclusive};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

/// The song and the engine that plays it: every edit changes both.
pub struct Model {
    song: Song,
    remote: Remote,
    setup: EngineSetup,
    /// Recorded note ons waiting for their offs.
    held: Vec<HeldNote>,
    history: History,
    /// The history's place at the last save.
    saved_place: Option<u64>,
    /// Edits outside undo, counted so that one made while a save runs is not taken as saved.
    edits: u64,
    saved_edits: u64,
    file: Option<PathBuf>,
    save_mode: Option<SaveMode>,
    clear_new_patterns: bool,
    clipboard: Option<Item>,
    owner: Option<Owner>,
    /// The shell's open MIDI inputs, by name.
    inputs: Vec<(PortId, String)>,
    /// The tracks taking MIDI input on channel All; not saved.
    armed: Vec<NodeId>,
    static_target: Option<Static>,
    /// The folder of the drum machines' takes; `None` loads none.
    resources: Option<PathBuf>,
    /// The resource tables asked of the sample worker and not yet loaded.
    requested: BTreeSet<&'static str>,
    /// What the take writers send.
    takes: (Sender<Written>, Receiver<Written>),
    writers: Vec<JoinHandle<()>>,
    /// The takes under way by their Memoria.
    recordings: HashMap<NodeId, Take>,
    /// Each Fortuna's queue of the scratch entries it records.
    scratch: Vec<(NodeId, Consumer<ScratchEntry>)>,
}

/// A Memoria's take while it records, as far as its writer has sent it.
#[derive(Debug, Default, PartialEq)]
pub struct Recording {
    /// The song sixteenth of its frame 0.
    pub start: u32,
    /// The sixteenths it has recorded so far, the last one partly.
    pub steps: u32,
    pub overview: Overview,
}

impl Recording {
    /// The song sixteenths it has recorded.
    pub fn sixteenths(&self) -> Range<u32> {
        self.start..self.start + self.steps
    }
}

/// A take under way and its frames.
struct Take {
    recording: Recording,
    fs: f64,
    // shortcut: the planes grow by doubling, up to twice a take's size at its end; size them
    // from the recording's length if long takes run short of memory.
    planes: [Vec<f32>; 2],
}

/// Static mode's target: the track view's selected rows and bars, and the colour the bars it
/// writes take where they have none.
#[derive(Clone, Debug, PartialEq)]
pub struct Static {
    pub rows: Vec<Row>,
    pub bars: RangeInclusive<usize>,
    pub colour: Option<Colour>,
}

struct HeldNote {
    node: NodeId,
    /// The cursor's, which picks the sequence.
    bar: u16,
    channel: u8,
    key: u8,
    velocity: u8,
    /// On the grid, in sixteenths from the song's start.
    start: u32,
}

impl HeldNote {
    fn is(&self, node: NodeId, channel: u8, key: u8) -> bool {
        (self.node == node) && (self.channel == channel) && (self.key == key)
    }
}

impl Model {
    /// The model of `song` and its engine, for the caller to hand to the audio stream whole;
    /// New's is `Song::new`'s.
    pub fn new(song: Song, setup: EngineSetup) -> (Self, Engine) {
        let (engine, remote) = Self::build(&song, setup);
        let mut model = Self {
            song,
            remote,
            setup,
            held: Vec::new(),
            history: History::default(),
            saved_place: None,
            edits: 0,
            saved_edits: 0,
            file: None,
            save_mode: None,
            clear_new_patterns: false,
            clipboard: None,
            owner: None,
            inputs: Vec::new(),
            armed: Vec::new(),
            static_target: None,
            resources: None,
            requested: BTreeSet::new(),
            takes: mpsc::channel(),
            writers: Vec::new(),
            recordings: HashMap::new(),
            scratch: Vec::new(),
        };
        let fortunas: Vec<NodeId> = (model.song.tracks.iter())
            .filter(|track| matches!(track.module, ModuleState::Fortuna(_)))
            .map(|track| track.uid)
            .collect();
        for uid in fortunas {
            model.give_scratch_queue(uid);
        }
        (model, engine)
    }

    fn give_scratch_queue(&mut self, uid: NodeId) {
        let (edit, queue) = FortunaState::scratch_queue();
        self.remote.send(Command::Edit { node: uid, edit });
        self.scratch.push((uid, queue));
    }

    /// The engine of `song`, for live play and export alike. Learned controls wait for
    /// `send_learned`: MIDI inputs open on the returned remote.
    pub fn build(song: &Song, setup: EngineSetup) -> (Engine, Remote) {
        let (engine, mut remote) = Engine::new(setup);
        let transport = &song.transport;
        remote.send(Command::Timeline(Box::new(transport.timeline.clone())));
        remote.send(Command::Shuffle(transport.shuffle));
        remote.send(Command::Loop {
            on: transport.looping.on,
            start: transport.looping.start,
            end: transport.looping.end,
        });
        // Every node before any send names it.
        for track in &song.tracks {
            add_node(&mut remote, &setup, song, track);
        }
        for track in &song.tracks {
            send_track(&mut remote, song, track);
        }
        send_beatrice(&mut remote, &song.beatrice);
        remote.send(Command::SelectBeatricePattern(song.beatrice.pattern));
        let master = &song.master;
        send_strip(
            &mut remote,
            StripId::Master,
            master.strip,
            master.strip.muted,
        );
        send_lanes(&mut remote, StripId::Master, &master.lanes);
        for driver in 0..setup.driver_outputs {
            remote.send(Command::PlugOutput {
                driver,
                source: song.routing.outputs.get(&driver).copied(),
            });
        }
        for (&driver, &gain) in &song.routing.input_gains {
            remote.send(Command::InputGain { driver, gain });
        }
        (engine, remote)
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    /// Changes with every edit, undo and redo, so the UI can tell that one happened.
    pub fn revision(&self) -> (u64, Option<u64>) {
        (self.edits, self.history.place())
    }

    /// Whether quit, New and Open ask to save first.
    pub fn modified(&self) -> bool {
        (self.edits != self.saved_edits) || (self.history.place() != self.saved_place)
    }

    /// New's or Open's model on this one's stream and preferences, its song in `file`.
    pub(crate) fn renewed(&self, song: Song, file: Option<PathBuf>) -> (Self, Engine) {
        let (mut model, engine) = Self::new(song, self.setup);
        model.file = file;
        model.clear_new_patterns = self.clear_new_patterns;
        model.resources.clone_from(&self.resources);
        (model, engine)
    }

    /// The song's file; `None` until it is saved or for a new song.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The mode the song was last saved in, which Save reuses.
    pub fn save_mode(&self) -> Option<SaveMode> {
        self.save_mode
    }

    /// The song as it is now, to save on the song worker while editing goes on.
    pub fn save_job(&self, path: PathBuf, mode: SaveMode) -> SongJob {
        SongJob::Save(SaveJob {
            path,
            song: Box::new(self.song.clone()),
            mode,
            point: self.save_point(),
        })
    }

    /// The song as it is now, rendered at `fs` over `bars`, end exclusive, on the song worker.
    pub(crate) fn export_job(
        &self,
        fs: u32,
        bars: Range<u16>,
        export: Export,
        progress: Arc<RenderProgress>,
    ) -> SongJob {
        SongJob::Export(ExportJob {
            song: Box::new(self.song.clone()),
            setup: self.setup,
            fs,
            bars,
            export,
            progress,
        })
    }

    /// Takes the samples the save moved (embedded or exported, also by a save that failed
    /// after), then for a written file the song's file, its mode and its state at the snapshot
    /// as saved.
    pub fn apply_saved(&mut self, saved: Saved) -> Result<(), Error> {
        for (id, location, format) in saved.moved {
            if let Some(sample) = self.song.samples.get_mut(&id) {
                sample.location = location;
                sample.format = format;
            }
        }
        saved.result?;
        self.mark_saved(saved.point);
        self.file = Some(saved.path);
        self.save_mode = Some(saved.mode);
        Ok(())
    }

    fn save_point(&self) -> SavePoint {
        SavePoint {
            place: self.history.place(),
            edits: self.edits,
        }
    }

    fn mark_saved(&mut self, point: SavePoint) {
        self.saved_place = point.place;
        self.saved_edits = point.edits;
    }

    /// Transport, taps, MIDI inputs and the frame's flush, which change no song.
    pub fn remote(&mut self) -> &mut Remote {
        &mut self.remote
    }

    /// The shell's open MIDI inputs, by name: the song's learned controls are sent for them,
    /// and one naming an input that is not open moves nothing.
    pub fn send_learned(&mut self, ports: &[(PortId, String)]) {
        self.inputs = ports.to_vec();
        self.resend_learned();
    }

    /// The open MIDI inputs `send_learned` last named.
    pub fn inputs(&self) -> &[(PortId, String)] {
        &self.inputs
    }

    /// The controller moving `control` of `strip`, `None` for none; not an undo step.
    pub fn set_learned(
        &mut self,
        strip: StripId,
        control: Control,
        learned: Option<LearnedControl>,
    ) {
        let all = match strip {
            StripId::Master => &mut self.song.master.learned,
            StripId::Node(uid) => &mut self.song.track_mut(uid).learned,
        };
        all.retain(|held| held.control != control);
        all.extend(learned);
        self.resend_learned();
        self.edits += 1;
    }

    fn resend_learned(&mut self) {
        let ports = &self.inputs;
        let tracks = self.song.tracks.iter().flat_map(|track| {
            track
                .learned
                .iter()
                .map(|learned| (StripId::Node(track.uid), learned))
        });
        let master = self
            .song
            .master
            .learned
            .iter()
            .map(|learned| (StripId::Master, learned));
        let table = tracks
            .chain(master)
            .filter_map(|(strip, learned)| {
                let port = match &learned.port {
                    None => None,
                    Some(name) => Some(ports.iter().find(|(_, open)| open == name)?.0),
                };
                Some(Learned {
                    port,
                    channel: learned.channel,
                    controller: learned.controller,
                    strip,
                    control: learned.control,
                })
            })
            .collect();
        self.remote.send(Command::Learned(table));
    }

    /// Each frame: what the engine recorded goes into the song, and each lane, score and
    /// sequence it changed back to the engine. Returns the controller learning waited for, as
    /// port, channel and controller, for the learn popup.
    pub fn drain_recorded(&mut self) -> Option<(PortId, u8, u8)> {
        let mut learnt = None;
        let mut moved = false;
        let mut lanes = Vec::new();
        let mut scores = Vec::new();
        let mut beatrice_score = false;
        let mut sequences = Vec::new();
        let recorded: Vec<Recorded> = self.remote.recorded().collect();
        // A track removed since its entries were recorded takes none.
        for recorded in recorded {
            match recorded {
                Recorded::Lane {
                    strip,
                    control,
                    bar,
                    sixteenth,
                    value,
                } => {
                    let Some(strip_lanes) = lanes_mut(&mut self.song, strip) else {
                        continue;
                    };
                    let lane = lane_mut(strip_lanes, control);
                    lane[usize::from(bar) * 16 + usize::from(sixteenth)] = Some(value);
                    if !lanes.contains(&(strip, control)) {
                        lanes.push((strip, control));
                    }
                }
                Recorded::Pattern { node, bar, pattern } => {
                    let Some(track) = track_mut(&mut self.song, node) else {
                        continue;
                    };
                    track.pattern_score[usize::from(bar)] = Some(pattern);
                    if !scores.contains(&node) {
                        scores.push(node);
                    }
                }
                Recorded::Recalled { node, pattern } => {
                    if let Some(track) = track_mut(&mut self.song, node) {
                        recalled(track, pattern);
                    }
                }
                Recorded::Beatrice { bar, pattern } => {
                    self.song.beatrice.score[usize::from(bar)] = Some(pattern);
                    beatrice_score = true;
                }
                Recorded::Midi {
                    node,
                    bar,
                    tick,
                    midi,
                } => {
                    if self.record_midi(node, bar, tick, midi) && !sequences.contains(&node) {
                        sequences.push(node);
                    }
                }
                Recorded::Moved {
                    strip,
                    control,
                    value,
                } => moved |= move_control(&mut self.song, strip, control, value),
                Recorded::Controller {
                    port,
                    channel,
                    controller,
                } => learnt = Some((port, channel, controller)),
            }
        }
        if moved
            || beatrice_score
            || !(lanes.is_empty() && scores.is_empty() && sequences.is_empty())
        {
            self.edits += 1;
        }
        if beatrice_score {
            let score = self.song.beatrice.score.clone();
            self.remote.send(Command::BeatriceScore(score));
        }
        for (strip, control) in lanes {
            let strip_lanes = lanes_mut(&mut self.song, strip).expect("written above");
            let lane = lane_mut(strip_lanes, control).clone();
            self.remote.send(Command::Lane {
                strip,
                control,
                lane: Some(lane),
            });
        }
        for node in scores {
            self.remote.send(Command::PatternScore {
                node,
                score: self.song.track(node).pattern_score.clone(),
            });
        }
        for node in sequences {
            self.remote.send(Command::Sequences {
                node,
                sequences: self.song.track(node).sequences.clone().into_boxed_slice(),
            });
        }
        learnt
    }

    /// Notes alone: an off ends its on as a note, both on the sixteenth grid, in the sequence
    /// under the cursor at the on. True when a sequence grew.
    fn record_midi(&mut self, node: NodeId, bar: u16, tick: u8, midi: Midi) -> bool {
        let at = u32::from(bar) * 16 + (u32::from(tick) + 3) / 6;
        let (channel, key) = match midi {
            Midi::NoteOn {
                channel,
                key,
                velocity,
            } => {
                self.held.retain(|held| !held.is(node, channel, key));
                self.held.push(HeldNote {
                    node,
                    bar,
                    channel,
                    key,
                    velocity,
                    start: at,
                });
                return false;
            }
            Midi::NoteOff { channel, key, .. } => (channel, key),
            _ => return false,
        };
        let Some(i) = self
            .held
            .iter()
            .position(|held| held.is(node, channel, key))
        else {
            return false;
        };
        let on = self.held.swap_remove(i);
        let Some(track) = track_mut(&mut self.song, node) else {
            return false;
        };
        // Of overlapping sequences the later plays, so it takes the note.
        let Some(sequence) = track.sequences.iter_mut().rev().find(|sequence| {
            (sequence.first_bar()..sequence.first_bar() + sequence.bars()).contains(&on.bar)
        }) else {
            return false;
        };
        let first = u32::from(sequence.first_bar()) * 16;
        let resolution = u32::from(sequence.resolution());
        let ticks = |sixteenth: u32| ((sixteenth - first) * resolution + 2) / 4;
        let start = ticks(on.start);
        // A sixteenth at least, and a tick at a coarse resolution.
        let length = (ticks(at.max(on.start + 1)) - start).max(1);
        sequence.insert(SeqEvent {
            tick: start,
            kind: SeqKind::Note {
                channel,
                key,
                velocity: on.velocity,
                length,
            },
        });
        true
    }

    /// With `clear_new_patterns`, a pattern module's patterns are cleared as a step of its own.
    pub fn add(&mut self, module: ModuleState, name: &str) -> NodeId {
        let uid = self.song.add(module, name);
        let track = self.song.track(uid);
        add_node(&mut self.remote, &self.setup, &self.song, track);
        send_track(&mut self.remote, &self.song, track);
        self.edits += 1;
        let has_patterns = track.module.pattern(0).is_some();
        if matches!(track.module, ModuleState::Fortuna(_)) {
            self.give_scratch_queue(uid);
        }
        self.send_mutes();
        if self.clear_new_patterns && has_patterns {
            self.clear_all_patterns(uid);
        }
        uid
    }

    /// The id of the file's sample in the song, a new one marking the song modified, and the
    /// job to submit for it: the decode of an MP3, whose `Decoded` goes to
    /// [`set_sample_data`](Self::set_sample_data), or a WAV's tempo detection.
    pub fn import_sample(
        &mut self,
        path: &std::path::Path,
    ) -> Result<(u32, Option<Job>), cleo_formats::Error> {
        let (id, imported) = self.song.import_sample(path)?;
        Ok(match imported {
            Imported::Reused => (id, None),
            Imported::New => {
                self.edits += 1;
                (id, self.song.tempo_job(id))
            }
            Imported::Decoding(job) => {
                self.edits += 1;
                (id, Some(job))
            }
        })
    }

    /// The sample's decoded data, played at once by its users, or the decode's error, which
    /// makes it broken.
    pub fn set_sample_data(
        &mut self,
        id: u32,
        file: Result<cleo_formats::SampleFile, cleo_formats::Error>,
    ) {
        for (node, edit) in self.song.set_sample_data(id, file) {
            self.remote.send(Command::Edit { node, edit });
        }
    }

    /// The folder [`resource_jobs`](Self::resource_jobs) loads the drum machines' takes from.
    pub fn set_resources(&mut self, folder: PathBuf) {
        self.resources = Some(folder);
    }

    /// A job a resource table the song's tracks play and neither hold nor have asked for, whose
    /// `Done::Resources` goes to [`takes_loaded`](Self::takes_loaded); call it after any change
    /// to the tracks.
    pub fn resource_jobs(&mut self) -> Vec<Job> {
        let Some(folder) = &self.resources else {
            return Vec::new();
        };
        let mut jobs = Vec::new();
        for module in self
            .song
            .tracks
            .iter()
            .filter_map(|track| track.module.resources())
        {
            if !self.song.takes.contains_key(module) && self.requested.insert(module) {
                jobs.push(Job::Resources {
                    folder: folder.clone(),
                    module,
                });
            }
        }
        jobs
    }

    /// A resource table's takes, played at once by every track of its module.
    pub fn takes_loaded(&mut self, module: &'static str, takes: Arc<Takes>) {
        self.requested.remove(module);
        for track in &self.song.tracks {
            if track.module.resources() == Some(module) {
                let edit = track.module.takes_loaded(&takes);
                (self.remote).send(Command::Edit {
                    node: track.uid,
                    edit,
                });
            }
        }
        self.song.takes.insert(module, takes);
    }

    /// The file found for a missing sample, by [`Song::locate_sample`], played at once by its
    /// users; returns its tempo job, as an import's.
    pub fn locate_sample(
        &mut self,
        id: u32,
        path: &std::path::Path,
        file: cleo_formats::SampleFile,
    ) -> Option<Job> {
        for (node, edit) in self.song.locate_sample(id, path, file) {
            self.remote.send(Command::Edit { node, edit });
        }
        self.edits += 1;
        self.song.tempo_job(id)
    }

    /// Listen: plays the sample after the master at its own rate times the fine tune, times the
    /// gain, stopping the one before; `None` stops.
    pub fn listen(&mut self, sample: Option<(Arc<SampleData>, Settings)>) {
        let preview = sample.map(|(sample, settings)| {
            let cents = f64::from(settings.fine_tune_cents.unwrap_or(0.0));
            let db = settings.gain_db.unwrap_or(0.0);
            Preview {
                sample,
                interpolator: Interpolator::shared(),
                rate: 1.000577789_f64.powf(cents),
                gain: 10.0_f32.powf(db / 20.0),
            }
        });
        self.remote.send(Command::Preview(preview));
    }

    /// A tempo job's result, by [`Song::set_detected_tempo`]. Not a modification: a load
    /// detects it again.
    pub fn set_detected_tempo(&mut self, id: u32, bpm: f32) {
        for (node, edit) in self.song.set_detected_tempo(id, bpm) {
            self.remote.send(Command::Edit { node, edit });
        }
    }

    /// A new embedded sample of recorded or rendered audio.
    pub fn create_sample(&mut self, name: &str, data: cleo_module::SampleData) -> u32 {
        self.edits += 1;
        self.song.create_sample(name, data)
    }

    /// A finished stem export's samples, each with the render's tempo and steps as its file's.
    pub(crate) fn add_stems(
        &mut self,
        stems: Vec<(String, SampleData)>,
        settings: Settings,
    ) -> Vec<u32> {
        (stems.into_iter())
            .map(|(name, data)| {
                let id = self.create_sample(&name, data);
                let sample = self.song.samples.get_mut(&id).expect("created above");
                sample.file_settings = settings;
                id
            })
            .collect()
    }

    /// Writes the sample as a new file, which it then plays from; returns the file written.
    pub fn export_sample(
        &mut self,
        id: u32,
        path: &std::path::Path,
    ) -> Result<std::path::PathBuf, crate::Error> {
        let written = self.song.export_sample(id, path)?;
        self.edits += 1;
        Ok(written)
    }

    /// Removes the sample and stops its users playing it; the UI asks first when it has any.
    pub fn delete_sample(&mut self, id: u32) {
        for (node, edit) in self.song.delete_sample(id) {
            self.remote.send(Command::Edit { node, edit });
        }
        self.edits += 1;
    }

    /// The sample's name and its own settings, each `None` the file's, within the settings'
    /// ranges (a tempo 1–999 BPM, a length of at least a sixteenth), played at once by its
    /// users; not an undo step.
    pub fn set_sample(&mut self, id: u32, name: &str, settings: Settings) {
        let sample = (self.song.samples.get_mut(&id)).expect("the UI names samples of the song");
        name.clone_into(&mut sample.name);
        sample.settings = settings.limited();
        for (node, edit) in self.song.settings_edits(id) {
            self.remote.send(Command::Edit { node, edit });
        }
        self.edits += 1;
    }

    /// The setting `song.clearpatterns`, which the shell reads.
    pub fn set_clear_new_patterns(&mut self, on: bool) {
        self.clear_new_patterns = on;
    }

    /// Empties the history: its steps may name the track. The track stops owning the
    /// clipboard.
    pub fn remove(&mut self, uid: NodeId) {
        if (self.owner == Some(Owner::Module(uid))) || (self.owner == Some(Owner::Takes(uid))) {
            self.owner = None;
        }
        self.armed.retain(|&armed| armed != uid);
        self.scratch.retain(|(node, _)| *node != uid);
        self.song.remove(uid);
        self.remote.send(Command::Remove(uid));
        self.send_mutes();
        self.history.clear();
        self.edits += 1;
    }

    /// The name of the step Undo takes back, `None` when there is none.
    pub fn undo_name(&self) -> Option<&StepName> {
        self.history.undo_name()
    }

    pub fn redo_name(&self) -> Option<&StepName> {
        self.history.redo_name()
    }

    pub fn undo(&mut self) {
        if let Some(step) = self.history.undo.pop() {
            let edit = self.apply(step.edit);
            self.history.redo.push(Step {
                id: step.id,
                name: step.name,
                edit,
            });
        }
    }

    pub fn redo(&mut self) {
        if let Some(step) = self.history.redo.pop() {
            let edit = self.apply(step.edit);
            self.history.undo.push(Step {
                id: step.id,
                name: step.name,
                edit,
            });
        }
    }

    /// Applies the edit as one finished gesture named by its catalogue key.
    pub fn step(&mut self, name: &'static str, edit: Edit) {
        let name = StepName {
            key: name,
            ..StepName::default()
        };
        self.named_step(name, edit);
    }

    fn named_step(&mut self, name: StepName, edit: Edit) {
        let undo = self.apply(edit);
        self.history.push(name, undo);
    }

    /// Writes the song and the engine; returns the inverse.
    fn apply(&mut self, edit: Edit) -> Edit {
        match edit {
            Edit::Patterns { uid, patterns } => {
                let module = &mut self.song.track_mut(uid).module;
                let before = module.sample_ids();
                // `set_pattern` checks that the module has the pattern.
                let (replaced, edits): (Vec<_>, Vec<_>) = patterns
                    .into_iter()
                    .map(|(index, pattern)| {
                        let old = module.pattern(index);
                        let edit = module.set_pattern(index, pattern);
                        (old.map(|old| (index, old)), edit)
                    })
                    .unzip();
                if matches!(module, ModuleState::Ruscello(_)) {
                    let after = module.sample_ids();
                    self.send_ruscello_samples(uid, before, after);
                }
                for edit in edits {
                    self.remote.send(Command::Edit { node: uid, edit });
                }
                Edit::Patterns {
                    uid,
                    patterns: replaced.into_iter().flatten().collect(),
                }
            }
            Edit::Beatrice(mut beatrice) => {
                // Her selection is not an undo step.
                beatrice.pattern = self.song.beatrice.pattern;
                std::mem::swap(&mut self.song.beatrice, &mut beatrice);
                send_beatrice(&mut self.remote, &self.song.beatrice);
                Edit::Beatrice(beatrice)
            }
            Edit::Bars(bars) => Edit::Bars(Box::new(self.write_bars(*bars))),
            Edit::Lines { uid, states } => {
                let module = &mut self.song.track_mut(uid).module;
                let old = module.line_states().to_vec();
                let edit = module.set_line_states(&states);
                self.remote.send(Command::Edit { node: uid, edit });
                Edit::Lines { uid, states: old }
            }
            Edit::Sequences { uid, sequences } => {
                self.remote.send(Command::Sequences {
                    node: uid,
                    sequences: sequences.clone().into_boxed_slice(),
                });
                let track = self.song.track_mut(uid);
                let sequences = std::mem::replace(&mut track.sequences, sequences);
                Edit::Sequences { uid, sequences }
            }
            Edit::Harmony {
                mut beatrice,
                mut bar_lengths,
            } => {
                beatrice.pattern = self.song.beatrice.pattern;
                std::mem::swap(&mut self.song.beatrice, &mut beatrice);
                send_beatrice(&mut self.remote, &self.song.beatrice);
                let timeline = &mut self.song.transport.timeline;
                std::mem::swap(&mut timeline.bar_lengths, &mut *bar_lengths);
                self.remote
                    .send(Command::Timeline(Box::new(timeline.clone())));
                Edit::Harmony {
                    beatrice,
                    bar_lengths,
                }
            }
            Edit::Steps {
                uid,
                start,
                entries,
                takes,
            } => {
                let ModuleState::Memoria(state) = &mut self.song.track_mut(uid).module else {
                    unreachable!("only Memoria has steps");
                };
                let (entries, takes) = state.write_steps(start, &entries, &takes);
                self.send_score(uid);
                Edit::Steps {
                    uid,
                    start,
                    entries,
                    takes,
                }
            }
            Edit::Deck { uid, deck, sample } => Edit::Deck {
                uid,
                deck,
                sample: self.write_deck(uid, deck, sample),
            },
            Edit::Load { uid, values } => Edit::Load {
                uid,
                values: self.write_load(uid, values),
            },
            Edit::Several(edits) => {
                let mut inverses: Vec<Edit> =
                    edits.into_iter().map(|edit| self.apply(edit)).collect();
                inverses.reverse();
                Edit::Several(inverses)
            }
        }
    }

    /// Writes the values with the module's preset load; returns the values they replaced.
    fn write_load(&mut self, uid: NodeId, values: Vec<(usize, f32)>) -> Vec<(usize, f32)> {
        let module = &self.song.track(uid).module;
        let params = module.params();
        let old = (values.iter())
            .map(|&(index, _)| (index, params[index]))
            .collect();
        if let Some(load) = module.preset_load() {
            self.remote.send(Command::Edit {
                node: uid,
                edit: load.edit,
            });
        }
        for (index, value) in values {
            self.set_param(uid, index, value);
        }
        old
    }

    /// Sends Ruscello `uid` the slots of its samples before and after a pattern edit when it
    /// gained one: the samples it played stay, so a sounding cell removed by the edit plays on.
    fn send_ruscello_samples(&mut self, uid: NodeId, before: Vec<u32>, after: Vec<u32>) {
        if after.iter().all(|id| before.contains(id)) {
            return;
        }
        let ids: Vec<u32> = (before.into_iter().chain(after))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (samples, settings) = (self.song.samples_of(&ids), self.song.settings_of(&ids));
        let edit = RuscelloState::samples_edit(&ids, &samples, &settings);
        self.remote.send(Command::Edit { node: uid, edit });
    }

    /// Puts the sample on Fortuna `uid`'s deck, song and engine; gives the one it had.
    fn write_deck(&mut self, uid: NodeId, deck: usize, sample: Option<u32>) -> Option<u32> {
        let ModuleState::Fortuna(state) = &mut self.song.track_mut(uid).module else {
            unreachable!("only Fortuna has decks");
        };
        let old = state.set_deck(deck, sample);
        let loaded = sample.map(|id| {
            let (mut data, mut settings) =
                (self.song.samples_of(&[id]), self.song.settings_of(&[id]));
            (id, data.remove(0), settings.remove(0))
        });
        let edit = FortunaState::deck_edit(deck, loaded);
        self.remote.send(Command::Edit { node: uid, edit });
        old
    }

    /// The UI offers the pattern steps for a pattern module only.
    pub fn clear_pattern(&mut self, uid: NodeId, index: u8) {
        let name = StepName {
            key: undo::CLEAR_PATTERN,
            pattern: Some(index),
            ..StepName::default()
        };
        self.write_patterns(name, uid, index..=index, |module, _| {
            module.cleared_pattern()
        });
    }

    pub fn reset_pattern(&mut self, uid: NodeId, index: u8) {
        let name = StepName {
            key: undo::RESET_PATTERN,
            pattern: Some(index),
            ..StepName::default()
        };
        self.write_patterns(name, uid, index..=index, |module, index| {
            module.factory_pattern(index)
        });
    }

    /// Every step C minor at octave 0.
    pub fn clear_beatrice_pattern(&mut self, index: u8) {
        let name = StepName {
            key: undo::CLEAR_PATTERN,
            pattern: Some(index),
            ..StepName::default()
        };
        self.write_chords(name, index, CLEARED_CHORDS);
    }

    /// Every step C major at octave 0.
    pub fn reset_beatrice_pattern(&mut self, index: u8) {
        let name = StepName {
            key: undo::RESET_PATTERN,
            pattern: Some(index),
            ..StepName::default()
        };
        self.write_chords(name, index, [BeatriceStep::default(); 8]);
    }

    /// A MIDI import's runner-up: `key` on every step of `index`, each step's octave kept.
    pub fn use_runner_up(&mut self, index: u8, key: BeatriceStep) {
        let name = StepName {
            key: undo::USE_KEY,
            chord: Some(key),
            ..StepName::default()
        };
        let steps = self.song.beatrice.patterns[usize::from(index)].map(|step| BeatriceStep {
            octave: step.octave,
            ..key
        });
        self.write_chords(name, index, steps);
    }

    fn write_chords(&mut self, name: StepName, index: u8, steps: [BeatriceStep; 8]) {
        let mut beatrice = self.song.beatrice.clone();
        beatrice.patterns[usize::from(index)] = steps;
        self.named_step(name, Edit::Beatrice(Box::new(beatrice)));
    }

    pub fn clear_all_patterns(&mut self, uid: NodeId) {
        let name = StepName {
            key: undo::CLEAR_ALL_PATTERNS,
            ..StepName::default()
        };
        self.write_patterns(name, uid, 0..PATTERNS, |module, _| module.cleared_pattern());
    }

    /// One step writing `pattern`'s pattern of each index.
    fn write_patterns(
        &mut self,
        name: StepName,
        uid: NodeId,
        indices: impl Iterator<Item = u8>,
        pattern: impl Fn(&ModuleState, u8) -> Option<Pattern>,
    ) {
        let module = &self.song.track(uid).module;
        let patterns = indices
            .filter_map(|index| pattern(module, index).map(|pattern| (index, pattern)))
            .collect();
        self.named_step(name, Edit::Patterns { uid, patterns });
    }

    /// The focused editor, which the UI sets; `None` when no editor is focused.
    pub fn set_owner(&mut self, owner: Option<Owner>) {
        self.owner = owner;
    }

    pub fn owner(&self) -> Option<Owner> {
        self.owner
    }

    /// Copies the owner's current pattern `pattern`; false, copying nothing, for a module without
    /// patterns.
    pub fn copy(&mut self, pattern: u8) -> bool {
        let copied = match self.owner {
            Some(Owner::Module(uid)) => {
                (self.song.track(uid).module.pattern(pattern)).map(Item::Pattern)
            }
            Some(Owner::Beatrice) => Some(Item::Chords(
                self.song.beatrice.patterns[usize::from(pattern)],
            )),
            _ => None,
        };
        let some = copied.is_some();
        if some {
            self.clipboard = copied;
        }
        some
    }

    /// Copies the owner's current pattern and clears it as one step; false as `copy`.
    pub fn cut(&mut self, pattern: u8) -> bool {
        let copied = self.copy(pattern);
        let name = StepName {
            key: undo::CUT,
            ..StepName::default()
        };
        match self.owner {
            Some(Owner::Module(uid)) if copied => {
                self.write_patterns(name, uid, pattern..=pattern, |module, _| {
                    module.cleared_pattern()
                });
            }
            Some(Owner::Beatrice) => self.write_chords(name, pattern, CLEARED_CHORDS),
            _ => {}
        }
        copied
    }

    /// Whether the owner accepts the clipboard's item; no other editor ever receives it.
    pub fn can_paste(&self) -> bool {
        match (&self.clipboard, self.owner) {
            (Some(Item::Pattern(pasted)), Some(Owner::Module(uid))) => {
                self.song.track(uid).module.accepts(pasted)
            }
            (Some(Item::Chords(_)), Some(Owner::Beatrice))
            | (Some(Item::Bars(_) | Item::Sequence(_)), Some(Owner::Bars))
            | (Some(Item::Notes(_)), Some(Owner::Notes))
            | (Some(Item::Lane { .. }), Some(Owner::Lane))
            | (Some(Item::Steps { .. }), Some(Owner::Takes(_))) => true,
            _ => false,
        }
    }

    /// Writes the item into the owner's current pattern as one step that stores the index.
    pub fn paste(&mut self, pattern: u8) {
        if !self.can_paste() {
            return;
        }
        match (self.clipboard.clone(), self.owner) {
            (Some(Item::Pattern(pasted)), Some(Owner::Module(uid))) => {
                let patterns = vec![(pattern, pasted)];
                self.step(undo::PASTE, Edit::Patterns { uid, patterns });
            }
            (Some(Item::Chords(steps)), _) => {
                let name = StepName {
                    key: undo::PASTE,
                    ..StepName::default()
                };
                self.write_chords(name, pattern, steps);
            }
            _ => {}
        }
    }

    /// Copies the rows' bars; one track's bars inside one MIDI sequence copy as that sequence.
    pub fn copy_bars(&mut self, rows: &[Row], bars: RangeInclusive<usize>) {
        let range = *bars.start()..bars.end() + 1;
        let sequence = match rows {
            [Row::Track(uid)] => one_sequence(self.song.track(*uid), range.clone()),
            _ => None,
        };
        let item = sequence.map_or_else(|| Item::Bars(self.take_bars(rows, range)), Item::Sequence);
        self.clipboard = Some(item);
    }

    /// Copies the bars and clears all but their mutes and lengths, as one step.
    pub fn cut_bars(&mut self, rows: &[Row], bars: RangeInclusive<usize>) {
        self.copy_bars(rows, bars.clone());
        self.clear_bars(undo::CUT, rows, bars);
    }

    /// Clears as cut does, leaving the clipboard.
    pub fn delete_bars(&mut self, rows: &[Row], bars: RangeInclusive<usize>) {
        self.clear_bars(undo::DELETE_BARS, rows, bars);
    }

    fn clear_bars(&mut self, name: &'static str, rows: &[Row], bars: RangeInclusive<usize>) {
        let taken = self.take_bars(rows, *bars.start()..bars.end() + 1);
        self.step(name, Edit::Bars(Box::new(taken.cleared())));
    }

    /// Pastes copied bars at bar `at` onto the rows they came from, or a copied sequence onto
    /// `track`, as one step; bars pasted without a colour get `colour`. The copied length in
    /// bars, `None` when nothing was pasted.
    pub fn paste_bars(
        &mut self,
        at: usize,
        track: Option<NodeId>,
        colour: Option<Colour>,
    ) -> Option<usize> {
        let (mut pasted, copied) = match self.clipboard.as_ref()? {
            Item::Bars(bars) => (bars.moved(at), bars.len()),
            Item::Sequence(sequence) => {
                let uid = track?;
                let copied = usize::from(sequence.bars());
                let end = (at + copied).min(BARS);
                let mut bars = self.take_bars(&[Row::Track(uid)], at..end);
                let moved = clipboard::placed(sequence, at as u16);
                bars.rows[0].1.sequences = (clipboard::cut(&moved, at as u16..end as u16))
                    .into_iter()
                    .collect();
                (bars, copied)
            }
            Item::Pattern(_)
            | Item::Chords(_)
            | Item::Notes(_)
            | Item::Lane { .. }
            | Item::Steps { .. } => return None,
        };
        let colours = pasted.rows.iter_mut().flat_map(|(_, row)| &mut row.colours);
        for bar in colours.filter(|bar| bar.is_none()) {
            *bar = colour;
        }
        self.step(undo::PASTE, Edit::Bars(Box::new(pasted)));
        Some(copied)
    }

    /// The rows' bars over `bars` as they are; a track removed since is skipped.
    pub(crate) fn take_bars(&self, rows: &[Row], bars: Range<usize>) -> Bars {
        let lanes = |lanes: &[(Control, Box<Lane>)]| {
            (lanes.iter())
                .map(|(control, lane)| (*control, lane[16 * bars.start..16 * bars.end].to_vec()))
                .collect()
        };
        let sequence_bars = bars.start as u16..bars.end as u16;
        let rows = (rows.iter())
            .filter_map(|&row| {
                let taken = match row {
                    Row::Track(uid) => {
                        let track = self.song.tracks.iter().find(|track| track.uid == uid)?;
                        RowBars {
                            lanes: lanes(&track.lanes),
                            patterns: track.pattern_score[bars.clone()].to_vec(),
                            sequences: (track.sequences.iter())
                                .filter_map(|sequence| {
                                    clipboard::cut(sequence, sequence_bars.clone())
                                })
                                .collect(),
                            colours: track.colours[bars.clone()].to_vec(),
                            mutes: track.mute_score[bars.clone()].to_vec(),
                        }
                    }
                    Row::Beatrice => RowBars {
                        patterns: self.song.beatrice.score[bars.clone()].to_vec(),
                        ..RowBars::default()
                    },
                    Row::Master => RowBars {
                        lanes: lanes(&self.song.master.lanes),
                        ..RowBars::default()
                    },
                };
                Some((row, taken))
            })
            .collect();
        let timeline = &self.song.transport.timeline;
        Bars {
            start: bars.start,
            rows,
            tempos: timeline.bar_tempos[bars.clone()].to_vec(),
            lengths: timeline.bar_lengths[bars].to_vec(),
        }
    }

    /// Writes the bars where they were taken, a removed track's skipped; returns what was there.
    fn write_bars(&mut self, mut bars: Bars) -> Bars {
        let range = bars.range();
        bars.rows.retain(|(row, _)| match row {
            Row::Track(uid) => self.song.tracks.iter().any(|track| track.uid == *uid),
            Row::Beatrice | Row::Master => true,
        });
        let rows: Vec<Row> = bars.rows.iter().map(|(row, _)| *row).collect();
        let mut previous = self.take_bars(&rows, range.clone());
        for ((_, before), (row, written)) in previous.rows.iter_mut().zip(bars.rows) {
            // A lane the write makes holds no entries before it.
            for (control, entries) in &written.lanes {
                if !before.lanes.iter().any(|(held, _)| held == control) {
                    before.lanes.push((*control, vec![None; entries.len()]));
                }
            }
            match row {
                Row::Track(uid) => {
                    let track = self.song.track_mut(uid);
                    let strip = StripId::Node(uid);
                    write_lanes(
                        &mut self.remote,
                        strip,
                        &mut track.lanes,
                        16 * range.start,
                        &written.lanes,
                    );
                    track.pattern_score[range.clone()].copy_from_slice(&written.patterns);
                    track.colours[range.clone()].copy_from_slice(&written.colours);
                    track.mute_score[range.clone()].copy_from_slice(&written.mutes);
                    // Rewritten only when changed: a rewrite splits the sequences across the
                    // range's ends.
                    if written.sequences != before.sequences {
                        let sequence_bars = range.start as u16..range.end as u16;
                        let mut sequences = clipboard::without(&track.sequences, sequence_bars);
                        sequences.extend(written.sequences);
                        sequences.sort_by_key(Sequence::first_bar);
                        track.sequences = sequences;
                    }
                    send_track_bars(&mut self.remote, track);
                }
                Row::Beatrice => {
                    let score = &mut self.song.beatrice.score;
                    score[range.clone()].copy_from_slice(&written.patterns);
                    self.remote.send(Command::BeatriceScore(score.clone()));
                }
                Row::Master => {
                    let lanes = &mut self.song.master.lanes;
                    write_lanes(
                        &mut self.remote,
                        StripId::Master,
                        lanes,
                        16 * range.start,
                        &written.lanes,
                    );
                }
            }
        }
        let timeline = &mut self.song.transport.timeline;
        timeline.bar_tempos[range.clone()].copy_from_slice(&bars.tempos);
        timeline.bar_lengths[range].copy_from_slice(&bars.lengths);
        self.remote
            .send(Command::Timeline(Box::new(timeline.clone())));
        previous
    }

    pub fn set_send(
        &mut self,
        uid: NodeId,
        slot: usize,
        send: Option<SendSettings>,
    ) -> Result<(), Error> {
        let old = self.song.track(uid).sends[slot];
        self.song.set_send(uid, slot, send)?;
        let send = self.song.track(uid).sends[slot];
        self.remote.send(Command::Send {
            node: uid,
            slot,
            send,
        });
        self.edits += 1;
        if let (Some(old), Some(send)) = (old, send)
            && (old.level != send.level)
        {
            self.record_static_lane(Row::Track(uid), Control::Send(slot), send.level);
        }
        Ok(())
    }

    /// A module parameter's value, clamped to its range; not an undo step, but in static mode
    /// an automated one's is written into the target's bars as one. Memoria's Rec on gets a
    /// recorder and its take writer first.
    pub fn set_param(&mut self, uid: NodeId, index: usize, value: f32) {
        let module = &mut self.song.track_mut(uid).module;
        if (matches!(module, ModuleState::Memoria(_)))
            && (index == MemoriaState::REC)
            && (value >= 0.5)
        {
            self.give_recorder(uid);
        }
        let module = &mut self.song.track_mut(uid).module;
        module.set_param(index, value);
        let value = module.params()[index];
        let desc = &module.module_type().params[index];
        self.remote.send(Command::Param {
            node: uid,
            index: index as u16,
            value,
        });
        self.edits += 1;
        if desc.automated {
            let control = Control::Param(index as u16);
            self.record_static_lane(Row::Track(uid), control, desc.to_midi(value));
        }
    }

    /// A pool of 2 s at the device rate, a block more for the part.
    fn give_recorder(&mut self, uid: NodeId) {
        let fs = self.setup.fs;
        let blocks = (2.0 * fs / TAKE_BLOCK as f64).ceil() as usize;
        let (recorder, writer) = cleo_modules::recorder(fs, blocks);
        self.remote.send(Command::Edit {
            node: uid,
            edit: Box::new(Some(recorder)),
        });
        let writer = take_writer::start(uid, writer, self.takes.0.clone());
        self.writers.push(writer);
    }

    /// Whether a take writer may still send a take, so the UI keeps draining.
    pub fn writing_takes(&self) -> bool {
        !self.writers.is_empty()
    }

    /// Memoria `uid`'s take under way, as far as its writer has sent it.
    pub fn recording(&self, uid: NodeId) -> Option<&Recording> {
        self.recordings.get(&uid).map(|take| &take.recording)
    }

    /// Each frame: a Memoria's take under way grows by what its writer sent; a finished take
    /// becomes a song sample named after its track, placed in its score from the sixteenth it
    /// started at, and Rec goes off; a Fortuna's recorded scratch entries go into its score;
    /// not an undo step. Returns the tracks whose take ran out of pool, for the message.
    pub fn drain_takes(&mut self) -> Vec<NodeId> {
        self.drain_scratch();
        // A writer sends before it finishes, so the takes of those dropped here are queued.
        self.writers.retain(|writer| !writer.is_finished());
        let mut ran_out = Vec::new();
        while let Ok(written) = self.takes.1.try_recv() {
            let (uid, pool_ran_out) = match written {
                Written::Frames {
                    node,
                    start,
                    steps,
                    left,
                    right,
                } => {
                    let fs = self.setup.fs;
                    let take = self.recordings.entry(node).or_insert_with(|| Take {
                        recording: Recording {
                            start,
                            ..Recording::default()
                        },
                        fs,
                        planes: [Vec::new(), Vec::new()],
                    });
                    take.recording.steps = steps;
                    take.recording.overview.push(&[&left, &right], |x| x);
                    take.planes[0].extend_from_slice(&left);
                    take.planes[1].extend_from_slice(&right);
                    continue;
                }
                Written::Dropped(node) => {
                    self.recordings.remove(&node);
                    continue;
                }
                Written::End { node, pool_ran_out } => (node, pool_ran_out),
            };
            let take = (self.recordings.remove(&uid)).expect("a take sends frames before its end");
            // A track removed while it recorded takes nothing.
            let Some(track) = self.song.tracks.iter().find(|track| track.uid == uid) else {
                continue;
            };
            let name = track.name.clone();
            let [left, right] = take.planes;
            let planes = Samples::F32([left.into(), right.into()].into());
            let id = self.create_sample(&name, SampleData::new(take.fs, Depth::Float, planes));
            let ModuleState::Memoria(state) = &mut self.song.track_mut(uid).module else {
                unreachable!("only Memoria records takes");
            };
            state.place_take(id, take.recording.start, take.recording.steps);
            self.send_score(uid);
            self.set_param(uid, MemoriaState::REC, 0.0);
            if pool_ran_out {
                ran_out.push(uid);
            }
        }
        ran_out
    }

    fn drain_scratch(&mut self) {
        let mut recorded = false;
        for (uid, queue) in &mut self.scratch {
            let ModuleState::Fortuna(state) = &mut self.song.track_mut(*uid).module else {
                unreachable!("only Fortuna records scratch entries");
            };
            while let Ok(entry) = queue.pop() {
                state.record(entry);
                recorded = true;
            }
        }
        self.edits += u64::from(recorded);
    }

    /// Sends Memoria `uid` its takes and score.
    fn send_score(&mut self, uid: NodeId) {
        let module = &self.song.track(uid).module;
        let ModuleState::Memoria(state) = module else {
            unreachable!("only Memoria has a score");
        };
        let edit = state.score_edit(&self.song.samples_of(&module.sample_ids()));
        self.remote.send(Command::Edit { node: uid, edit });
    }

    /// Copies Memoria `uid`'s song sixteenths `range`.
    pub fn copy_steps(&mut self, uid: NodeId, range: Range<u32>) {
        let ModuleState::Memoria(state) = &self.song.track(uid).module else {
            unreachable!("only Memoria has steps");
        };
        let (entries, takes) = state.steps(range);
        self.clipboard = Some(Item::Steps { entries, takes });
    }

    /// Memoria `uid`'s song sixteenths `range` as a new embedded sample named after the track:
    /// each step its take's part, an empty one a step of silence, stereo 32-bit float at the
    /// rate of the first take they name, with their steps and tempo as its file's; `None` when
    /// they name no take with data.
    // shortcut: a take at another rate than the first is copied frame for frame, so it plays at
    // the wrong speed; resample it when Memoria mixes rates in practice.
    pub fn steps_sample(&mut self, uid: NodeId, range: Range<u32>) -> Option<u32> {
        let track = self.song.track(uid);
        let ModuleState::Memoria(state) = &track.module else {
            unreachable!("only Memoria has steps");
        };
        let (entries, takes) = state.steps(range);
        let parts: Vec<Option<(&SampleData, Range<usize>)>> = (entries.iter())
            .map(|entry| {
                let entry = (*entry)?;
                let sample = self.song.samples.get(&entry.take);
                let data = &sample.filter(|sample| sample.data.frames() > 0)?.data;
                let frames = data.frames();
                let steps = takes[&entry.take].max(1) as usize;
                let step = entry.step as usize;
                let end = |step: usize| (step * frames / steps).min(frames);
                Some((&**data, end(step)..end(step + 1)))
            })
            .collect();
        let (first, frames) = parts.iter().flatten().next()?;
        let (fs, silence) = (first.fs(), frames.len());
        let mut planes = [Vec::new(), Vec::new()];
        for part in &parts {
            for (channel, plane) in planes.iter_mut().enumerate() {
                match part {
                    Some((data, frames)) => extend_plane(plane, data, channel, frames.clone()),
                    None => plane.resize(plane.len() + silence, 0.0),
                }
            }
        }
        let name = track.name.clone();
        let [left, right] = planes;
        let seconds = left.len() as f64 / fs;
        let samples = Samples::F32([left.into(), right.into()].into());
        let id = self.create_sample(&name, SampleData::new(fs, Depth::Float, samples));
        let steps = entries.len() as f32;
        let sample = self.song.samples.get_mut(&id).expect("created above");
        sample.file_settings.steps = Some(steps);
        sample.file_settings.tempo_bpm = Some((15.0 * f64::from(steps) / seconds) as f32);
        Some(id)
    }

    /// Copies Memoria `uid`'s song sixteenths `range` and clears them as one step.
    pub fn cut_steps(&mut self, uid: NodeId, range: Range<u32>) {
        self.copy_steps(uid, range.clone());
        self.clear_steps(undo::CUT, uid, range);
    }

    /// Clears Memoria `uid`'s song sixteenths `range` as one step.
    pub fn delete_steps(&mut self, uid: NodeId, range: Range<u32>) {
        self.clear_steps(undo::DELETE_STEPS, uid, range);
    }

    fn clear_steps(&mut self, name: &'static str, uid: NodeId, range: Range<u32>) {
        let entries = vec![None; range.len()];
        let (start, takes) = (range.start, BTreeMap::new());
        self.step(
            name,
            Edit::Steps {
                uid,
                start,
                entries,
                takes,
            },
        );
    }

    /// Pastes copied steps into Memoria `uid` from the song sixteenth `start` as one step,
    /// those past the song's end dropped; the sixteenths pasted, `None` with nothing to paste.
    pub fn paste_steps(&mut self, uid: NodeId, start: u32) -> Option<Range<u32>> {
        let Some(Item::Steps { entries, takes }) = self.clipboard.clone() else {
            return None;
        };
        let end = (start + entries.len() as u32).min((BARS * 16) as u32);
        self.step(
            undo::PASTE,
            Edit::Steps {
                uid,
                start,
                entries,
                takes,
            },
        );
        Some(start..end)
    }

    /// Places the samples in Memoria `uid` one after the other from the song sixteenth
    /// `start`, each over its steps at the song tempo, as one step; those past the song's end
    /// dropped.
    pub fn drop_samples(&mut self, uid: NodeId, start: u32, ids: &[u32]) {
        let tempo = self.song.transport.timeline.tempo;
        let mut entries = Vec::new();
        let mut takes = BTreeMap::new();
        for &id in ids {
            let sample = &self.song.samples[&id];
            let settings = sample.settings.over(sample.file_settings);
            let steps = crate::memoria_steps(settings, &sample.data, tempo);
            takes.insert(id, steps);
            entries.extend((0..steps).map(|step| Some(MemoriaEntry { take: id, step })));
        }
        entries.truncate((BARS * 16).saturating_sub(start as usize));
        let name = StepName {
            key: undo::DROP_SAMPLES,
            count: Some(ids.len()),
            ..StepName::default()
        };
        let edit = Edit::Steps {
            uid,
            start,
            entries,
            takes,
        };
        self.named_step(name, edit);
    }

    /// New cells of the samples in Ruscello `uid`'s pattern `index` at `step`, the first in
    /// `row`, the next in the rows below, those past the last row dropped, as one step: each
    /// at full volume, untransposed, as long as its sample's steps when it has a tempo and they
    /// fit the grid, replacing the cell there.
    pub fn add_cells(&mut self, uid: NodeId, index: u8, step: usize, row: usize, ids: &[u32]) {
        let Some(Pattern::Ruscello(mut pattern)) = self.song.track(uid).module.pattern(index)
        else {
            unreachable!("only Ruscello has cells");
        };
        let placed: Vec<(usize, u32)> = (row..RUSCELLO_ROWS).zip(ids.iter().copied()).collect();
        for &(row, id) in &placed {
            let sample = &self.song.samples[&id];
            let settings = sample.settings.over(sample.file_settings);
            let length = settings.tempo_bpm.map_or(0, |tempo| {
                let seconds = sample.data.frames() as f64 / sample.data.fs();
                let steps = (settings.steps)
                    .map_or(4.0 * seconds * f64::from(tempo) / 60.0, f64::from)
                    .round();
                if steps <= RUSCELLO_STEPS as f64 {
                    (steps as usize).min(RUSCELLO_STEPS - step) as u8
                } else {
                    0
                }
            });
            let cell = RuscelloCell {
                sample: id,
                length,
                volume: RuscelloCell::VOLUME,
                transpose: 0,
            };
            pattern.set_cell(step, row, Some(cell));
        }
        let name = StepName {
            key: undo::ADD_SAMPLES,
            count: Some(placed.len()),
            ..StepName::default()
        };
        let patterns = vec![(index, Pattern::Ruscello(pattern))];
        self.named_step(name, Edit::Patterns { uid, patterns });
    }

    /// Puts the sample on Fortuna `uid`'s deck, as one step.
    pub fn load_deck(&mut self, uid: NodeId, deck: usize, id: u32) {
        let key = match deck {
            0 => undo::LOAD_LEFT_DECK,
            _ => undo::LOAD_RIGHT_DECK,
        };
        let sample = Some(id);
        self.step(key, Edit::Deck { uid, deck, sample });
    }

    /// Starts static mode on `target`, or ends it with `None`; the UI keeps the target its
    /// selection and colour.
    pub fn set_static(&mut self, target: Option<Static>) {
        self.static_target = target;
    }

    pub fn static_target(&self) -> Option<&Static> {
        self.static_target.as_ref()
    }

    /// In static mode, `entry` in every sixteenth of the target's bars of the row's lane.
    fn record_static_lane(&mut self, row: Row, control: Control, entry: u8) {
        self.record_static(row, |bars, len| {
            let entries = vec![Some(entry); 16 * len];
            match bars.lanes.iter_mut().find(|(held, _)| *held == control) {
                Some((_, lane)) => *lane = entries,
                None => bars.lanes.push((control, entries)),
            }
        });
    }

    /// In static mode, one undo step writing the target's bars of `row` (given with their
    /// count) when it is a target row; the bars without a colour take the target's.
    fn record_static(&mut self, row: Row, write: impl FnOnce(&mut RowBars, usize)) {
        let Some(target) = &self.static_target else {
            return;
        };
        if !target.rows.contains(&row) {
            return;
        }
        let colour = target.colour;
        let range = *target.bars.start()..target.bars.end() + 1;
        let mut bars = self.take_bars(&[row], range);
        let before = bars.clone();
        let len = bars.len();
        let (_, written) = &mut bars.rows[0];
        write(written, len);
        for bar in written.colours.iter_mut().filter(|bar| bar.is_none()) {
            *bar = colour;
        }
        if bars != before {
            self.step(undo::STATIC, Edit::Bars(Box::new(bars)));
        }
    }

    /// A key the UI sounds through the track, on its MIDI channel (All: channel 1), until
    /// `release_note`.
    pub fn play_note(&mut self, uid: NodeId, key: u8, velocity: u8) {
        let channel = self.song.track(uid).channel.unwrap_or(0);
        let midi = Midi::NoteOn {
            channel,
            key,
            velocity,
        };
        self.remote.send(Command::Midi { node: uid, midi });
    }

    pub fn release_note(&mut self, uid: NodeId, key: u8) {
        let channel = self.song.track(uid).channel.unwrap_or(0);
        let midi = Midi::NoteOff {
            channel,
            key,
            velocity: 64,
        };
        self.remote.send(Command::Midi { node: uid, midi });
    }

    /// The mouse pressed or released a control: a held one skips its lane and learned CCs.
    pub fn touch(&mut self, strip: StripId, control: Control, held: bool) {
        self.remote.send(Command::Touch {
            strip,
            control,
            held,
        });
    }

    /// What the engine last published of a strip and its module; `None` for a removed track.
    pub fn values(&self, strip: StripId) -> Option<&StripValues> {
        self.remote.values(strip).map(Arc::as_ref)
    }

    /// A track's mute is the user's; the engine gets the effective one.
    pub fn set_strip(&mut self, strip: StripId, control: StripControl) {
        let settings = match strip {
            StripId::Master => &mut self.song.master.strip,
            StripId::Node(uid) => &mut self.song.track_mut(uid).strip,
        };
        match control {
            StripControl::Volume(volume) => settings.volume = volume,
            StripControl::Pan(pan) => settings.pan = pan,
            StripControl::Mute(muted) => settings.muted = muted,
            StripControl::Equaliser(on) => settings.equaliser = on,
            StripControl::Band(band, gain) => settings.bands[band as usize] = gain,
            StripControl::MediumFrequency(frequency) => settings.medium_frequency = frequency,
        }
        match (strip, control) {
            (StripId::Node(_), StripControl::Mute(_)) => self.send_mutes(),
            _ => self.remote.send(Command::Strip { strip, control }),
        }
        self.edits += 1;
        let lane = match control {
            StripControl::Volume(level) => Some((Control::Volume, level)),
            StripControl::Pan(level) => Some((Control::Pan, level)),
            StripControl::Band(band, level) => Some((Control::Band(band), level)),
            StripControl::MediumFrequency(level) => Some((Control::MediumFrequency, level)),
            StripControl::Mute(_) | StripControl::Equaliser(_) => None,
        };
        let row = match strip {
            StripId::Master => Row::Master,
            StripId::Node(uid) => Row::Track(uid),
        };
        if let Some((control, level)) = lane {
            self.record_static_lane(row, control, level);
        }
    }

    pub fn set_solo(&mut self, uid: NodeId, solo: bool) {
        self.song.track_mut(uid).solo = solo;
        self.send_mutes();
        self.edits += 1;
    }

    /// Whether the instrument takes MIDI input on channel All.
    pub fn armed(&self, uid: NodeId) -> bool {
        self.armed.contains(&uid)
    }

    /// Arming is not saved, so it marks nothing modified.
    pub fn arm(&mut self, uid: NodeId, on: bool) {
        self.armed.retain(|&armed| armed != uid);
        if on {
            self.armed.push(uid);
        }
        self.send_midi(uid);
    }

    /// The instrument's channel 0–15, `None` for All; not an undo step.
    pub fn set_channel(&mut self, uid: NodeId, channel: Option<u8>) {
        self.song.track_mut(uid).channel = channel;
        self.send_midi(uid);
        self.edits += 1;
    }

    fn send_midi(&mut self, uid: NodeId) {
        self.remote.send(Command::TrackMidi {
            node: uid,
            channel: self.song.track(uid).channel,
            armed: self.armed(uid),
        });
    }

    /// The driver's channel counts, which the routing's driver indexes are below.
    pub fn setup(&self) -> EngineSetup {
        self.setup
    }

    /// What a driver output plays, unplugging what played there; not an undo step.
    pub fn set_output(&mut self, driver: usize, source: Option<(StripId, usize)>) {
        let outputs = &mut self.song.routing.outputs;
        match source {
            Some(source) => outputs.insert(driver, source),
            None => outputs.remove(&driver),
        };
        self.remote.send(Command::PlugOutput { driver, source });
        self.edits += 1;
    }

    /// The driver inputs mixed into one of the module's two inputs; not an undo step.
    pub fn set_inputs(&mut self, uid: NodeId, channel: usize, drivers: Vec<usize>) {
        self.remote.send(Command::PlugInputs {
            node: uid,
            channel,
            driver: drivers.clone().into_boxed_slice(),
        });
        self.song.track_mut(uid).inputs[channel] = drivers;
        self.edits += 1;
    }

    /// A driver input's linear gain, shared by every module plugged there; not an undo step.
    pub fn set_input_gain(&mut self, driver: usize, gain: f32) {
        self.song.routing.input_gains.insert(driver, gain);
        self.remote.send(Command::InputGain { driver, gain });
        self.edits += 1;
    }

    /// Not an undo step; every view reads the track's name from the song.
    pub fn rename(&mut self, uid: NodeId, name: &str) {
        name.clone_into(&mut self.song.track_mut(uid).name);
        self.edits += 1;
    }

    /// Moves the track before the one now at `index` (`tracks.len()` is last), in the one
    /// order of the mixer and the track view; not an undo step. The engine's order is the send
    /// graph's, so it gets nothing.
    pub fn move_track(&mut self, uid: NodeId, index: usize) {
        let tracks = &mut self.song.tracks;
        let from = (tracks.iter())
            .position(|track| track.uid == uid)
            .expect("the UI names tracks of the song");
        let to = if index > from { index - 1 } else { index };
        if to == from {
            return;
        }
        let track = tracks.remove(from);
        tracks.insert(to, track);
        self.edits += 1;
    }

    /// Writes a lane's entries from the song's sixteenth `start`; not an undo step.
    pub fn set_lane(
        &mut self,
        strip: StripId,
        control: Control,
        start: usize,
        entries: Vec<Option<u8>>,
    ) {
        let Some(lanes) = lanes_mut(&mut self.song, strip) else {
            return;
        };
        write_lanes(&mut self.remote, strip, lanes, start, &[(control, entries)]);
        self.edits += 1;
    }

    /// Plays the pattern at once while stopped, from the next bar start while playing; not an
    /// undo step.
    pub fn select_pattern(&mut self, uid: NodeId, pattern: u8) {
        let pattern = pattern.min(PATTERNS - 1);
        self.song.track_mut(uid).pattern = pattern;
        self.remote
            .send(Command::SelectPattern { node: uid, pattern });
        self.edits += 1;
        self.record_static(Row::Track(uid), |bars, _| bars.patterns.fill(Some(pattern)));
    }

    /// Sets the preset's values (an id the module lacks is ignored); with the module's load
    /// (`ModuleState::preset_load`) one undo step, else none.
    pub fn select_preset(&mut self, uid: NodeId, id: PresetId) {
        let track = self.song.track(uid);
        let mut values = track.preset_values(id);
        if let Some(load) = track.module.preset_load() {
            values.extend_from_slice(load.module_controls);
            let name = StepName {
                key: undo::ATLANTE_LOAD,
                preset: Some(track.preset_of(id).name),
                ..StepName::default()
            };
            self.named_step(name, Edit::Load { uid, values });
        } else {
            for (index, value) in values {
                self.set_param(uid, index, value);
            }
        }
        self.song.track_mut(uid).preset = Some(id);
        self.edits += 1;
    }

    /// Atlante's VOICE INIT: every value but the module controls at its default, with the
    /// module's load, as one undo step.
    pub fn init_voice(&mut self, uid: NodeId) {
        let module = &self.song.track(uid).module;
        let module_controls = module.module_controls();
        let mut values: Vec<_> = (module.module_type().params.iter().enumerate())
            .filter(|(_, desc)| !module_controls.contains(&desc.id))
            .map(|(index, desc)| (index, desc.default))
            .collect();
        if let Some(load) = module.preset_load() {
            values.extend_from_slice(load.module_controls);
        }
        self.step(undo::ATLANTE_VOICE_INIT, Edit::Load { uid, values });
    }

    /// Atlante's "Copy envelope and scaling to OP `to`": operator `from`'s envelope and scaling
    /// (1–6) into `to`'s, with the module's load, as one undo step.
    pub fn copy_envelope(&mut self, uid: NodeId, from: usize, to: usize) {
        let params = self.song.track(uid).module.params();
        let values = cleo_modules::atlante_eg_copy(from, to)
            .map(|(source, target)| (target, params[source]))
            .collect();
        let name = StepName {
            key: undo::ATLANTE_COPY_ENVELOPE,
            operators: Some((from, to)),
            ..StepName::default()
        };
        self.named_step(name, Edit::Load { uid, values });
    }

    /// Link: whether the current pattern recalls the selected preset as it starts; not an undo
    /// step.
    pub fn set_pattern_link(&mut self, uid: NodeId, on: bool) {
        let track = self.song.track_mut(uid);
        track.pattern_presets[usize::from(track.pattern)] = track.preset.filter(|_| on);
        send_pattern_presets(&mut self.remote, self.song.track(uid));
        self.edits += 1;
    }

    /// Adds the module's current values but its module controls as a user preset and selects it.
    pub fn save_user_preset(&mut self, uid: NodeId, name: &str) {
        let track = self.song.track_mut(uid);
        let params = track.module.module_type().params;
        let module_controls = track.module.module_controls();
        let values = (params.iter().map(|desc| desc.id.to_owned()))
            .zip(track.module.params().iter().copied())
            .filter(|(id, _)| !module_controls.contains(&id.as_str()))
            .collect();
        track.presets.push(Preset {
            name: name.to_owned(),
            values,
            group: None,
        });
        track.preset = Some(PresetId::User(track.presets.len() - 1));
        self.edits += 1;
    }

    pub fn rename_preset(&mut self, uid: NodeId, index: usize, name: &str) {
        name.clone_into(&mut self.song.track_mut(uid).presets[index].name);
        self.edits += 1;
    }

    /// Deleting the selected user preset leaves none selected, and the patterns linked to it
    /// none; the values stay.
    pub fn delete_preset(&mut self, uid: NodeId, index: usize) {
        let track = self.song.track_mut(uid);
        track.presets.remove(index);
        let after_delete = |preset: Option<PresetId>| match preset {
            Some(PresetId::User(selected)) if selected == index => None,
            Some(PresetId::User(selected)) if selected > index => {
                Some(PresetId::User(selected - 1))
            }
            selected => selected,
        };
        track.preset = after_delete(track.preset);
        for preset in &mut *track.pattern_presets {
            *preset = after_delete(*preset);
        }
        send_pattern_presets(&mut self.remote, self.song.track(uid));
        self.edits += 1;
    }

    /// Load preset file: adds the file's preset to the user presets and selects it.
    pub fn load_preset_file(&mut self, uid: NodeId, path: &Path) -> Result<(), Error> {
        let module = self.song.track(uid).module.module_type().id;
        let (name, values) = open_preset(path, module)?;
        let track = self.song.track_mut(uid);
        track.presets.push(Preset {
            name,
            values,
            group: None,
        });
        let id = PresetId::User(track.presets.len() - 1);
        self.select_preset(uid, id);
        Ok(())
    }

    /// Atlante's import: each voice of the system exclusive file a user preset, a bulk's in a submenu named
    /// by the file, the first selected; the import's warnings. A file with no voice adds none.
    pub fn import_sysex(&mut self, uid: NodeId, path: &Path) -> Result<Vec<Warning>, Error> {
        let bytes = std::fs::read(path).map_err(|source| Error::Read {
            path: path.to_owned(),
            source,
        })?;
        let import = atlante_sysex::read(&bytes);
        if import.voices.is_empty() {
            return Err(Error::NoVoice {
                path: path.to_owned(),
                warnings: import.warnings,
            });
        }
        let file =
            (path.file_stem()).map_or_else(String::new, |stem| stem.to_string_lossy().into());
        let track = self.song.track_mut(uid);
        let first = track.presets.len();
        for (number, (voice, bulk)) in (1..).zip(&import.voices) {
            let name = atlante_sysex::name(voice);
            track.presets.push(Preset {
                name: if name.is_empty() {
                    format!("{file} {number}")
                } else {
                    name
                },
                values: (atlante_sysex::values(voice))
                    .map(|(id, value)| (id.to_owned(), value))
                    .collect(),
                group: bulk.then(|| file.clone()),
            });
        }
        self.select_preset(uid, PresetId::User(first));
        Ok(import.warnings)
    }

    /// Save preset file: writes the selected preset, its extension added to a name without one.
    pub fn save_preset_file(&self, uid: NodeId, path: PathBuf) -> Result<(), Error> {
        let track = self.song.track(uid);
        let preset = track.preset_of(track.preset.expect("a selected preset"));
        let path = crate::writing::with_extension(path, "cleopreset");
        let module = track.module.module_type().id;
        save_preset(&path, module, &preset.name, &preset.values)
    }

    /// The pattern the module selects at the bar's start, `None` to keep the bar before's.
    pub fn set_bar_pattern(&mut self, uid: NodeId, bar: usize, pattern: Option<u8>) {
        let track = self.song.track_mut(uid);
        track.pattern_score[bar] = pattern;
        self.remote.send(Command::PatternScore {
            node: uid,
            score: track.pattern_score.clone(),
        });
        self.edits += 1;
    }

    pub fn set_bar_mute(&mut self, uid: NodeId, bars: RangeInclusive<usize>, muted: bool) {
        let track = self.song.track_mut(uid);
        track.mute_score[bars].fill(muted);
        self.remote.send(Command::MuteScore {
            node: uid,
            score: track.mute_score.clone(),
        });
        self.edits += 1;
    }

    /// The song's tempo, its bar tempos and its bar lengths.
    pub fn set_timeline(&mut self, timeline: Timeline) {
        self.remote
            .send(Command::Timeline(Box::new(timeline.clone())));
        self.song.transport.timeline = timeline;
        self.edits += 1;
    }

    pub fn set_loop(&mut self, looping: Loop) {
        let Loop { on, start, end } = looping;
        self.remote.send(Command::Loop { on, start, end });
        self.song.transport.looping = looping;
        self.edits += 1;
    }

    /// The song's alone: the engine plays bars of any colour.
    pub fn set_colour(&mut self, uid: NodeId, bar: usize, colour: Option<Colour>) {
        self.song.track_mut(uid).colours[bar] = colour;
        self.edits += 1;
    }

    /// Copies notes of the track's sequence at `first_bar`, from the first one's tick.
    pub fn copy_notes(&mut self, uid: NodeId, first_bar: u16, notes: &[SeqEvent]) {
        let sequences = &self.song.track(uid).sequences;
        let sequence = (sequences.iter()).find(|sequence| sequence.first_bar() == first_bar);
        let (Some(sequence), Some(start)) = (sequence, notes.iter().map(|note| note.tick).min())
        else {
            return;
        };
        let events = (notes.iter())
            .map(|&note| SeqEvent {
                tick: note.tick - start,
                ..note
            })
            .collect();
        self.clipboard = Some(Item::Notes(clipboard::Notes {
            resolution: sequence.resolution(),
            events,
        }));
    }

    /// Copies a control lane's points, each value up to `max`.
    pub fn copy_points(&mut self, values: Vec<Option<u16>>, max: u16) {
        self.clipboard = Some(Item::Lane { values, max });
    }

    /// The copied points rescaled to values up to `max`, for the UI to write.
    pub fn copied_points(&self, max: u16) -> Option<Vec<Option<u16>>> {
        let Some(Item::Lane { values, max: from }) = &self.clipboard else {
            return None;
        };
        let (from, to) = (u32::from(*from), u32::from(max));
        let scaled = |value: u16| ((u32::from(value) * to + from / 2) / from) as u16;
        Some(values.iter().map(|value| value.map(scaled)).collect())
    }

    /// Pastes copied notes into the track's sequence at `first_bar` from tick `at`, keys kept,
    /// as one step; the notes pasted, at the sequence's resolution.
    pub fn paste_notes(&mut self, uid: NodeId, first_bar: u16, at: u32) -> Vec<SeqEvent> {
        let mut sequences = self.song.track(uid).sequences.clone();
        let held = (sequences.iter_mut()).find(|sequence| sequence.first_bar() == first_bar);
        let (Some(Item::Notes(notes)), Some(sequence)) = (&self.clipboard, held) else {
            return Vec::new();
        };
        let pasted = notes.placed(sequence, at);
        if pasted.is_empty() {
            return pasted;
        }
        let events = sequence.events().iter().chain(&pasted).copied().collect();
        *sequence = Sequence::new(first_bar, sequence.bars(), sequence.resolution(), events);
        self.step(undo::PASTE, Edit::Sequences { uid, sequences });
        pasted
    }

    /// The track's sequences replaced as one step, the piano roll's gesture.
    pub fn edit_sequences(&mut self, uid: NodeId, name: StepName, sequences: Vec<Sequence>) {
        self.named_step(name, Edit::Sequences { uid, sequences });
    }

    /// A pattern replaced as one step, the piano roll's gesture.
    pub fn edit_pattern(&mut self, uid: NodeId, index: u8, name: StepName, pattern: Pattern) {
        let patterns = vec![(index, pattern)];
        self.named_step(name, Edit::Patterns { uid, patterns });
    }

    /// A drum machine's line states replaced as one step, the drum grid's gesture.
    pub fn edit_lines(&mut self, uid: NodeId, name: StepName, states: Vec<LineState>) {
        self.named_step(name, Edit::Lines { uid, states });
    }

    /// A pattern replaced without an undo step, the panels' note editors' edit.
    pub fn set_pattern(&mut self, uid: NodeId, index: u8, pattern: Pattern) {
        let patterns = vec![(index, pattern)];
        self.apply(Edit::Patterns { uid, patterns });
        self.edits += 1;
    }

    pub fn set_sequences(&mut self, uid: NodeId, sequences: Vec<Sequence>) {
        self.remote.send(Command::Sequences {
            node: uid,
            sequences: sequences.clone().into_boxed_slice(),
        });
        self.song.track_mut(uid).sequences = sequences;
        self.edits += 1;
    }

    /// A sequence of 4 ticks a quarter over `bars` on `uid`: empty, or with `convert` holding
    /// the sequences' events there. It replaces the sequences over the bars, those across an end
    /// keeping their part outside; its bars without a colour get `colour`. No undo step.
    pub fn new_sequence(
        &mut self,
        uid: NodeId,
        bars: RangeInclusive<usize>,
        convert: bool,
        colour: Option<Colour>,
    ) {
        let range = *bars.start() as u16..*bars.end() as u16 + 1;
        let track = self.song.track_mut(uid);
        let events = if convert {
            let mut events = clipboard::joined(&track.sequences, range.clone(), 4);
            events.extend(pattern_events(track, range.clone()));
            events
        } else {
            Vec::new()
        };
        let mut sequences = clipboard::without(&track.sequences, range.clone());
        sequences.push(Sequence::new(
            range.start,
            range.end - range.start,
            4,
            events,
        ));
        sequences.sort_by_key(Sequence::first_bar);
        for bar in track.colours[bars].iter_mut().filter(|bar| bar.is_none()) {
            *bar = colour;
        }
        self.set_sequences(uid, sequences);
    }

    pub fn set_info(&mut self, info: Info) {
        self.song.info = info;
        self.edits += 1;
    }

    /// Not an undo step.
    pub fn select_beatrice_pattern(&mut self, pattern: u8) {
        let pattern = pattern.min(PATTERNS - 1);
        self.song.beatrice.pattern = pattern;
        self.remote.send(Command::SelectBeatricePattern(pattern));
        self.edits += 1;
        self.record_static(Row::Beatrice, |bars, _| bars.patterns.fill(Some(pattern)));
    }

    pub fn set_beatrice_step(&mut self, pattern: usize, step: usize, value: BeatriceStep) {
        self.song.beatrice.patterns[pattern][step] = value;
        let patterns = Box::new(self.song.beatrice.patterns);
        self.remote.send(Command::BeatricePatterns(patterns));
        self.edits += 1;
    }

    /// Whether the track takes Beatrice's chords; not an undo step.
    pub fn set_follow(&mut self, uid: NodeId, on: bool) {
        self.song.track_mut(uid).follow = on;
        self.remote.send(Command::Follow { node: uid, on });
        self.edits += 1;
    }

    fn send_mutes(&mut self) {
        for track in &self.song.tracks {
            self.remote.send(Command::Strip {
                strip: StripId::Node(track.uid),
                control: StripControl::Mute(self.song.silent(track)),
            });
        }
    }
}

const CLEARED_CHORDS: [BeatriceStep; 8] = [BeatriceStep {
    key: 0,
    minor: true,
    octave: false,
}; 8];

/// The pattern notes of the bars no sequence plays, a step a tick at 4 ticks a quarter, cut at
/// the bars' end.
/// Appends `data`'s channel `channel` over `frames` as `f32`, a mono sample's one channel for
/// each.
fn extend_plane(plane: &mut Vec<f32>, data: &SampleData, channel: usize, frames: Range<usize>) {
    match data.samples() {
        Samples::I16 { channels, scale } => {
            let source = &channels[channel.min(channels.len() - 1)][frames];
            plane.extend(source.iter().map(|&x| f32::from(x) * scale));
        }
        Samples::F32(channels) => {
            plane.extend_from_slice(&channels[channel.min(channels.len() - 1)][frames]);
        }
    }
}

fn pattern_events(track: &Track, bars: Range<u16>) -> Vec<SeqEvent> {
    let end = u32::from(bars.end - bars.start) * 16;
    let channel = track.channel.unwrap_or(0);
    let unsequenced = |bar: &u16| {
        !(track.sequences.iter()).any(|sequence| {
            (sequence.first_bar()..sequence.first_bar() + sequence.bars()).contains(bar)
        })
    };
    (bars.clone().filter(unsequenced))
        .filter_map(|bar| Some((bar, track.pattern_notes(usize::from(bar))?.1)))
        .flat_map(|(bar, notes)| {
            let start = u32::from(bar - bars.start) * 16;
            notes.into_iter().map(move |note| {
                let tick = start + u32::from(note.step);
                SeqEvent {
                    tick,
                    kind: SeqKind::Note {
                        channel,
                        key: note.key,
                        velocity: note.velocity,
                        length: u32::from(note.length).min(end - tick),
                    },
                }
            })
        })
        .collect()
}

fn track_mut(song: &mut Song, uid: NodeId) -> Option<&mut Track> {
    song.tracks.iter_mut().find(|track| track.uid == uid)
}

/// A learned CC's value into the song as the engine took it; whether the song changed.
fn move_control(song: &mut Song, strip: StripId, control: Control, value: u8) -> bool {
    let track = |song| match strip {
        StripId::Master => None,
        StripId::Node(uid) => track_mut(song, uid),
    };
    match control {
        Control::Param(index) => {
            let Some(track) = track(song) else {
                return false;
            };
            let index = usize::from(index);
            let value = track.module.module_type().params[index].from_midi(value);
            track.module.set_param(index, value);
        }
        Control::Send(slot) => {
            let Some(send) = track(song).and_then(|track| track.sends[slot].as_mut()) else {
                return false;
            };
            send.level = value;
        }
        _ => {
            let settings = match strip {
                StripId::Master => &mut song.master.strip,
                StripId::Node(uid) => match track_mut(song, uid) {
                    Some(track) => &mut track.strip,
                    None => return false,
                },
            };
            match control {
                Control::Volume => settings.volume = value,
                Control::Pan => settings.pan = value,
                Control::Band(band) if settings.equaliser => settings.bands[band as usize] = value,
                Control::MediumFrequency if settings.equaliser => {
                    settings.medium_frequency = value;
                }
                _ => return false,
            }
        }
    }
    true
}

/// One track's bars inside one MIDI sequence: the sequence over them.
fn one_sequence(track: &Track, bars: Range<usize>) -> Option<Sequence> {
    let bars = bars.start as u16..bars.end as u16;
    let sequence = track.sequences.iter().find(|sequence| {
        (sequence.first_bar() <= bars.start) && (bars.end <= sequence.first_bar() + sequence.bars())
    })?;
    clipboard::cut(sequence, bars)
}

/// Writes each lane's entries from the sixteenth `start`, a lane left without entries removed.
fn write_lanes(
    remote: &mut Remote,
    strip: StripId,
    lanes: &mut Vec<(Control, Box<Lane>)>,
    start: usize,
    written: &[(Control, Vec<Option<u8>>)],
) {
    for (control, entries) in written {
        lane_mut(lanes, *control)[start..start + entries.len()].copy_from_slice(entries);
    }
    lanes.retain(|(_, lane)| lane.iter().any(Option::is_some));
    for (control, _) in written {
        let lane = lanes.iter().find(|(held, _)| held == control);
        remote.send(Command::Lane {
            strip,
            control: *control,
            lane: lane.map(|(_, lane)| lane.clone()),
        });
    }
}

/// What the track view's bars hold, but the lanes.
/// The engine recalled the pattern's linked preset: the song takes its values and selects it,
/// not an edit, as playing is none.
fn recalled(track: &mut Track, pattern: u8) {
    let Some(id) = track.pattern_presets[usize::from(pattern)] else {
        return;
    };
    for (index, value) in track.preset_values(id) {
        track.module.set_param(index, value);
    }
    track.preset = Some(id);
}

fn send_track_bars(remote: &mut Remote, track: &Track) {
    let node = track.uid;
    remote.send(Command::PatternScore {
        node,
        score: track.pattern_score.clone(),
    });
    remote.send(Command::MuteScore {
        node,
        score: track.mute_score.clone(),
    });
    remote.send(Command::Sequences {
        node,
        sequences: track.sequences.clone().into_boxed_slice(),
    });
}

fn lanes_mut(song: &mut Song, strip: StripId) -> Option<&mut Vec<(Control, Box<Lane>)>> {
    match strip {
        StripId::Master => Some(&mut song.master.lanes),
        StripId::Node(uid) => Some(&mut track_mut(song, uid)?.lanes),
    }
}

fn lane_mut(lanes: &mut Vec<(Control, Box<Lane>)>, control: Control) -> &mut Box<Lane> {
    let i = lanes
        .iter()
        .position(|(held, _)| *held == control)
        .unwrap_or_else(|| {
            lanes.push((control, Box::new([None; BARS * 16])));
            lanes.len() - 1
        });
    &mut lanes[i].1
}

fn add_node(remote: &mut Remote, setup: &EngineSetup, song: &Song, track: &Track) {
    let ids = track.module.sample_ids();
    let module_setup = Setup {
        fs: setup.fs,
        max_block: setup.max_block,
        samples: song.samples_of(&ids),
        settings: song.settings_of(&ids),
    };
    remote.add_node(
        track.uid,
        track.module.module_type(),
        track.module.build(&module_setup),
    );
    if let Some(takes) = (track.module.resources()).and_then(|module| song.takes.get(module)) {
        remote.send(Command::Edit {
            node: track.uid,
            edit: track.module.takes_loaded(takes),
        });
    }
}

/// Everything of the track but its node and its learned controls.
fn send_track(remote: &mut Remote, song: &Song, track: &Track) {
    let node = track.uid;
    let strip = StripId::Node(node);
    send_strip(remote, strip, track.strip, song.silent(track));
    for (slot, &send) in track.sends.iter().enumerate() {
        if send.is_some() {
            remote.send(Command::Send { node, slot, send });
        }
    }
    for (channel, driver) in track.inputs.iter().enumerate() {
        if !driver.is_empty() {
            remote.send(Command::PlugInputs {
                node,
                channel,
                driver: driver.clone().into_boxed_slice(),
            });
        }
    }
    remote.send(Command::TrackMidi {
        node,
        channel: track.channel,
        armed: false,
    });
    // Else the bar-start fill records the parameters' defaults.
    for (index, &value) in track.module.params().iter().enumerate() {
        remote.send(Command::Param {
            node,
            index: index as u16,
            value,
        });
    }
    send_lanes(remote, strip, &track.lanes);
    remote.send(Command::PatternScore {
        node,
        score: track.pattern_score.clone(),
    });
    send_pattern_presets(remote, track);
    remote.send(Command::SelectPattern {
        node,
        pattern: track.pattern,
    });
    remote.send(Command::Follow {
        node,
        on: track.follow,
    });
    remote.send(Command::MuteScore {
        node,
        score: track.mute_score.clone(),
    });
    remote.send(Command::Sequences {
        node,
        sequences: track.sequences.clone().into_boxed_slice(),
    });
}

/// Each pattern's linked preset as the parameter values it recalls.
fn send_pattern_presets(remote: &mut Remote, track: &Track) {
    let presets = (track.pattern_presets.iter())
        .map(|preset| {
            let values = preset.map_or_else(Vec::new, |id| track.preset_values(id));
            (values.into_iter())
                .map(|(index, value)| (index as u16, value))
                .collect()
        })
        .collect::<Vec<_>>();
    remote.send(Command::PatternPresets {
        node: track.uid,
        presets: Box::new(presets.try_into().expect("a preset slot a pattern")),
    });
}

fn send_beatrice(remote: &mut Remote, beatrice: &crate::Beatrice) {
    remote.send(Command::BeatricePatterns(Box::new(beatrice.patterns)));
    remote.send(Command::BeatriceScore(beatrice.score.clone()));
}

fn send_strip(remote: &mut Remote, strip: StripId, settings: StripSettings, muted: bool) {
    let [bass, medium, treble] = settings.bands;
    let controls = [
        StripControl::Volume(settings.volume),
        StripControl::Pan(settings.pan),
        StripControl::Mute(muted),
        StripControl::Equaliser(settings.equaliser),
        StripControl::Band(Band::Bass, bass),
        StripControl::Band(Band::Medium, medium),
        StripControl::Band(Band::Treble, treble),
        StripControl::MediumFrequency(settings.medium_frequency),
    ];
    for control in controls {
        remote.send(Command::Strip { strip, control });
    }
}

fn send_lanes(remote: &mut Remote, strip: StripId, lanes: &[(Control, Box<Lane>)]) {
    for (control, lane) in lanes {
        remote.send(Command::Lane {
            strip,
            control: *control,
            lane: Some(lane.clone()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::load;
    use crate::resources::tests::{Folder, write_takes};
    use crate::samples::tests::data;
    use crate::writing::tests::TempDir;
    use cleo_engine::{RENDER_BLOCK, RenderProgress, SeqEvent, SeqKind, Sequence};
    use cleo_module::{Depth, Samples};
    use cleo_modules::MemoriaEntry;
    use cleo_theory::{TICKS_PER_QUARTER, tiny};
    use std::collections::BTreeMap;

    const FS: f64 = 8000.0;
    /// A bar at 120 BPM.
    const BAR: usize = 16000;
    /// The quarter note's frames in bar 1.
    const NOTE: std::ops::Range<usize> = BAR..BAR + BAR / 4;
    const PROBE: f32 = 0.5 * 64.0 / 127.0;

    /// An edit of the probe track's model, named for the failure message.
    type NamedEdit = (&'static str, fn(&mut Model, NodeId));

    fn setup() -> EngineSetup {
        EngineSetup {
            fs: FS,
            max_block: RENDER_BLOCK,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        }
    }

    /// A Probe playing a quarter note at bar 1.
    fn song(volume: u8) -> (Song, NodeId) {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("probe").unwrap(), "Probe");
        let events = tiny::parse("c4")
            .unwrap()
            .into_iter()
            .map(|note| SeqEvent {
                tick: note.start,
                kind: SeqKind::Note {
                    channel: 0,
                    key: note.key,
                    velocity: note.velocity,
                    length: note.length,
                },
            })
            .collect();
        let track = song.track_mut(uid);
        track.sequences = vec![Sequence::new(1, 1, TICKS_PER_QUARTER as u16, events)];
        track.strip.volume = volume;
        (song, uid)
    }

    fn effect_song() -> (Song, NodeId, NodeId) {
        let (mut song, instrument) = song(100);
        let effect = song.add(ModuleState::new("probe-effect").unwrap(), "Effect");
        (song, instrument, effect)
    }

    fn send_to(target: NodeId) -> SendSettings {
        SendSettings {
            target,
            pre: true,
            level: 100,
        }
    }

    /// The left channel of `strip` over bars 0 and 1.
    fn play(model: &mut Model, engine: &mut Engine, strip: StripId) -> Vec<f32> {
        let mut left = Vec::new();
        let progress = RenderProgress::default();
        let rendered = engine.render(model.remote(), 0..2, &[strip], &progress, |_, [l, _]| {
            left.extend_from_slice(l);
        });
        assert!(rendered, "nothing cancels the render");
        left
    }

    /// A device's stream calling for `frames` frames.
    fn run(model: &mut Model, engine: &mut Engine, frames: usize) {
        engine.process(&[], &mut [], frames, std::time::Instant::now());
        model.remote().flush();
    }

    fn record(model: &mut Model) {
        model.remote().send(Command::Record(true));
        model.remote().send(Command::Play);
    }

    fn played(song: Song, strip: StripId) -> Vec<f32> {
        let (mut model, mut engine) = Model::new(song, setup());
        play(&mut model, &mut engine, strip)
    }

    /// The volume law, `43 v / 128 − 40` dB.
    fn volume_gain(volume: u8) -> f32 {
        10.0_f32.powf((43.0 * f32::from(volume) / 128.0 - 40.0) / 20.0)
    }

    #[test]
    fn takes_are_asked_once_a_table_and_played_by_every_track() {
        let folder = Folder::new("model-takes");
        write_takes(
            &folder.0,
            &[("click-1-1.flac", 16384, 1.0 / 32768.0)],
            &[("click", "[1.0]")],
        );
        let mut song = Song::new(120);
        let click = SeqEvent {
            tick: 0,
            kind: SeqKind::Note {
                channel: 0,
                key: 37,
                velocity: 127,
                length: 96,
            },
        };
        let tracks = ["A", "B"].map(|name| {
            let uid = song.add(ModuleState::new("probe-drums").unwrap(), name);
            song.track_mut(uid).sequences = vec![Sequence::new(0, 1, 96, vec![click])];
            uid
        });
        let (mut model, mut engine) = Model::new(song, setup());
        assert_eq!(model.resource_jobs(), [], "no folder, no job");
        model.set_resources(folder.0.clone());
        let job = Job::Resources {
            folder: folder.0.clone(),
            module: "probe-drums",
        };
        assert_eq!(model.resource_jobs(), [job], "one a table");
        assert_eq!(model.resource_jobs(), [], "asked already");
        let mut loudness = |model: &mut Model| {
            tracks.map(|uid| {
                let left = play(model, &mut engine, StripId::Node(uid));
                left.iter().map(|x| x.abs()).sum::<f32>()
            })
        };
        let clicks = loudness(&mut model);
        model.takes_loaded("probe-drums", load(&folder.0, "probe-drums").0);
        let takes = loudness(&mut model);
        for (take, click) in takes.into_iter().zip(clicks) {
            assert!(take > 20.0 * click, "{take} against {click}");
        }
        model.add(ModuleState::new("probe-drums").unwrap(), "C");
        assert_eq!(model.resource_jobs(), [], "held");
    }

    #[test]
    fn the_built_engine_plays_the_track_at_its_bar_and_volume() {
        let (song, uid) = song(90);
        let left = played(song, StripId::Node(uid));
        let expected = PROBE * volume_gain(90) * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            left[..NOTE.start].iter().all(|&x| x == 0.0),
            "silent before bar 1"
        );
        assert!(
            left[NOTE].iter().all(|&x| (x - expected).abs() < 1e-6),
            "the note at the strip's volume, {expected}"
        );
        assert!(
            left[NOTE.end..].iter().all(|&x| x == 0.0),
            "silent after the note"
        );
    }

    #[test]
    fn a_volume_edit_after_the_build_plays_as_if_built_with_it() {
        let (song_100, uid) = song(100);
        let (mut model, mut engine) = Model::new(song_100, setup());
        model.set_strip(StripId::Node(uid), StripControl::Volume(60));
        let edited = play(&mut model, &mut engine, StripId::Master);
        assert_eq!(model.song().track(uid).strip.volume, 60);
        assert_eq!(edited, played(song(60).0, StripId::Master));
        assert_ne!(edited, played(song(100).0, StripId::Master));
    }

    #[test]
    fn a_send_edit_after_the_build_plays_as_if_built_with_it() {
        let (song, instrument, effect) = effect_song();
        let mut sent = song.clone();
        sent.set_send(instrument, 0, Some(send_to(effect))).unwrap();
        let (mut model, mut engine) = Model::new(song.clone(), setup());
        model
            .set_send(instrument, 0, Some(send_to(effect)))
            .unwrap();
        let edited = play(&mut model, &mut engine, StripId::Master);
        assert_eq!(edited, played(sent, StripId::Master));
        assert_ne!(edited, played(song, StripId::Master));
    }

    #[test]
    fn timeline_sequence_and_bar_mute_edits_after_the_build_play_as_if_built_with_them() {
        let edits: [NamedEdit; 3] = [
            ("a shorter bar 0", |model, _| {
                let mut timeline = model.song().transport.timeline.clone();
                timeline.bar_lengths[0] = 8;
                model.set_timeline(timeline);
            }),
            ("no sequence", |model, uid| {
                model.set_sequences(uid, Vec::new());
            }),
            ("bar 1 muted", |model, uid| {
                model.set_bar_mute(uid, 1..=1, true);
            }),
        ];
        for (name, edit) in edits {
            let (song, uid) = song(100);
            let (mut model, mut engine) = Model::new(song.clone(), setup());
            edit(&mut model, uid);
            let edited = play(&mut model, &mut engine, StripId::Master);
            assert_eq!(
                edited,
                played(model.song().clone(), StripId::Master),
                "{name}"
            );
            assert_ne!(edited, played(song, StripId::Master), "{name}");
        }
    }

    #[test]
    fn a_module_plays_its_sample_until_the_sample_is_deleted() {
        let (mut song, uid) = song(100);
        let id = song.create_sample("Take", data(0.25, 10));
        if let ModuleState::Probe(probe) = &mut song.track_mut(uid).module {
            probe.sample = Some(id);
        }
        let (mut model, mut engine) = Model::new(song, setup());
        let peak = |left: &[f32]| left.iter().fold(0.0_f32, |peak, &x| peak.max(x));
        let without = played(self::song(100).0, StripId::Master);
        let with = play(&mut model, &mut engine, StripId::Master);
        let ratio = peak(&with) / peak(&without);
        assert!((ratio - 0.25 / (64.0 / 127.0)).abs() < 1e-5, "{ratio}");
        model.delete_sample(id);
        assert_eq!(play(&mut model, &mut engine, StripId::Master), without);
    }

    #[test]
    fn settings_change_reaches_ruscello_at_once() {
        let sine = (0..44100)
            .map(|n| ((n as f32 * 0.05).sin() * 16000.0) as i16)
            .collect::<Vec<_>>();
        let sample = SampleData::new(
            44100.0,
            Depth::Int(16),
            Samples::I16 {
                channels: [sine.into()].into(),
                scale: 1.0 / 32768.0,
            },
        );
        let mut song = Song::new(120);
        let id = song.create_sample("Tone", sample);
        let uid = song.add(ModuleState::new("ruscello").unwrap(), "Ruscello");
        let mut pattern = cleo_modules::RuscelloPattern::default();
        let cell = cleo_modules::RuscelloCell {
            sample: id,
            length: 0,
            volume: cleo_modules::RuscelloCell::VOLUME,
            transpose: 0,
        };
        pattern.set_cell(0, 0, Some(cell));
        song.track_mut(uid)
            .module
            .set_pattern(0, Pattern::Ruscello(pattern));
        let tuned = Settings {
            fine_tune_cents: Some(50.0),
            ..Settings::default()
        };
        let mut built_tuned = song.clone();
        built_tuned.samples.get_mut(&id).unwrap().settings = tuned;
        let (mut model, mut engine) = Model::new(song.clone(), setup());
        let untuned = play(&mut model, &mut engine, StripId::Master);
        assert!(untuned.iter().any(|&x| x.abs() > 0.1), "the cell sounds");
        model.set_sample(id, "Tone", tuned);
        let edited = play(&mut model, &mut engine, StripId::Master);
        assert_eq!(edited, played(built_tuned, StripId::Master));
        assert_ne!(edited, untuned);
    }

    #[test]
    fn dropped_sample_sounds_without_a_rebuild() {
        let sine = (0..44100)
            .map(|n| (n as f32 * 0.05).sin() * 0.5)
            .collect::<Vec<_>>();
        let sample = || {
            let channels = [sine.clone().into()].into();
            SampleData::new(44100.0, Depth::Float, Samples::F32(channels))
        };
        let mut song = Song::new(120);
        let id = song.create_sample("Tone", sample());
        let other = song.create_sample("Other", sample());
        song.samples.get_mut(&id).unwrap().file_settings.tempo_bpm = Some(120.0);
        let uid = song.add(ModuleState::new("ruscello").unwrap(), "Ruscello");
        let (mut model, mut engine) = Model::new(song.clone(), setup());
        let silent = play(&mut model, &mut engine, StripId::Master);
        assert!(silent.iter().all(|&x| x == 0.0));
        model.add_cells(uid, 0, 0, 3, &[id, other]);
        let Some(Pattern::Ruscello(pattern)) = model.song().track(uid).module.pattern(0) else {
            unreachable!("the track is Ruscello's");
        };
        // A second at 120 BPM: eight sixteenths.
        let cell = pattern.cell(0, 3).expect("the first in the row");
        assert_eq!((cell.sample, cell.length, cell.volume), (id, 8, 15));
        assert_eq!(
            model.undo_name().unwrap().count,
            Some(1),
            "the next past the last row"
        );
        let mut built = song.clone();
        (built.track_mut(uid).module).set_pattern(0, Pattern::Ruscello(pattern));
        let expected = played(built, StripId::Master);
        assert!(expected.iter().any(|&x| x.abs() > 0.1), "the cell sounds");
        assert_eq!(play(&mut model, &mut engine, StripId::Master), expected);
        model.undo();
        assert!(
            play(&mut model, &mut engine, StripId::Master)
                .iter()
                .all(|&x| x == 0.0)
        );
        model.redo();
        assert_eq!(play(&mut model, &mut engine, StripId::Master), expected);
    }

    #[test]
    fn importing_a_new_file_marks_modified_and_its_reuse_does_not() {
        let dir = crate::writing::tests::TempDir::new();
        let path = dir.0.join("loop.wav");
        crate::samples::tests::write_sample(&path, 0.5, 10);
        let (mut model, _) = probe_model();
        let (id, job) = model.import_sample(&path).unwrap();
        assert!(
            matches!(job, Some(Job::Tempo(_))),
            "a WAV reads in the call: {job:?}"
        );
        assert!(model.modified());
        model.mark_saved(model.save_point());
        assert_eq!(model.import_sample(&path).unwrap(), (id, None));
        assert!(!model.modified());
    }

    #[test]
    fn an_imported_mp3s_probe_plays_its_first_value_once_the_data_is_set() {
        // A file of its own, so no other test's copy of it is in memory.
        let dir = crate::writing::tests::TempDir::new();
        let path = dir.0.join("loop.mp3");
        std::fs::copy(crate::samples::tests::mp3_path(), &path).unwrap();
        let (mut song, uid) = song(100);
        if let ModuleState::Probe(probe) = &mut song.track_mut(uid).module {
            probe.sample = Some(0);
        }
        let (mut model, mut engine) = Model::new(song, setup());
        let (id, job) = model.import_sample(&path).unwrap();
        assert_eq!(id, 0);
        assert_eq!(job, Some(Job::Decode(path.canonicalize().unwrap())));
        assert!(model.modified());
        let before = play(&mut model, &mut engine, StripId::Master);
        let file = cleo_formats::read_sample(&path).unwrap();
        let cleo_module::Samples::F32(planes) = file.data.samples() else {
            panic!("an MP3 decodes to f32");
        };
        let first = planes[0][0];
        model.set_sample_data(id, Ok(file));
        let after = play(&mut model, &mut engine, StripId::Master);
        let gain = after[NOTE.start] / before[NOTE.start];
        let expected = first / (64.0 / 127.0);
        assert!(
            (gain / expected - 1.0).abs() < 1e-3,
            "{gain}, first value {first}"
        );
    }

    #[test]
    fn a_failed_decode_makes_the_sample_broken() {
        let dir = crate::writing::tests::TempDir::new();
        let path = dir.0.join("loop.mp3");
        std::fs::copy(crate::samples::tests::mp3_path(), &path).unwrap();
        let (mut model, _) = probe_model();
        let (id, _) = model.import_sample(&path).unwrap();
        std::fs::write(&path, [0xFF, 0xFB, 0, 0]).unwrap();
        model.set_sample_data(id, cleo_formats::read_sample(&path));
        let sample = &model.song().samples[&id];
        assert!(sample.broken.is_some());
        assert_eq!(model.song().missing_samples().len(), 1);
    }

    #[test]
    fn a_removed_track_plays_nothing() {
        let (song, instrument, effect) = effect_song();
        let (mut model, mut engine) = Model::new(song, setup());
        model
            .set_send(instrument, 0, Some(send_to(effect)))
            .unwrap();
        model.remove(instrument);
        let left = play(&mut model, &mut engine, StripId::Master);
        assert!(left.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn solo_mutes_the_other_tracks_in_the_engine() {
        let (song, instrument, effect) = effect_song();
        let (mut model, mut engine) = Model::new(song, setup());
        model
            .set_send(instrument, 0, Some(send_to(effect)))
            .unwrap();
        model.set_solo(effect, true);
        let left = play(&mut model, &mut engine, StripId::Master);
        // The pre send of a muted strip is silent too.
        assert!(left.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn learned_controls_follow_the_open_inputs_by_name() {
        let mut song = Song::new(120);
        let learned = |port: Option<&str>, controller| crate::LearnedControl {
            port: port.map(str::to_owned),
            channel: None,
            controller,
            control: Control::Volume,
        };
        song.master.learned = vec![
            learned(Some("B"), 7),
            learned(Some("Closed"), 8),
            learned(None, 9),
        ];
        let (mut model, mut engine) = Model::new(song, setup());
        let (a, mut input_a) = model.remote().add_midi_input().unwrap();
        let (b, mut input_b) = model.remote().add_midi_input().unwrap();
        model.send_learned(&[(a, "A".to_owned()), (b, "B".to_owned())]);
        let mut volume_after = |input: &mut cleo_engine::MidiInput, controller, value| {
            input.push(std::time::Instant::now(), &[0xb0, controller, value]);
            for _ in 0..2 {
                engine.process(&[], &mut [], RENDER_BLOCK, std::time::Instant::now());
                model.remote().flush();
            }
            model.remote().master().settings().volume
        };
        assert_eq!(
            volume_after(&mut input_a, 7, 10),
            112,
            "B's controller on A"
        );
        assert_eq!(volume_after(&mut input_b, 7, 10), 10, "B's controller");
        assert_eq!(volume_after(&mut input_a, 8, 20), 10, "a closed input's");
        assert_eq!(volume_after(&mut input_a, 9, 30), 30, "any input's");
    }

    #[test]
    fn learned_cc_sets_the_song_and_marks_modified() {
        let (mut song, uid) = song(100);
        let learned = |controller, control| crate::LearnedControl {
            port: None,
            channel: None,
            controller,
            control,
        };
        song.track_mut(uid).learned = vec![
            learned(7, Control::Volume),
            learned(8, Control::Param(0)),
            learned(9, Control::Band(Band::Bass)),
        ];
        let (mut model, mut engine) = Model::new(song, setup());
        let (port, mut input) = model.remote().add_midi_input().unwrap();
        model.send_learned(&[(port, "A".to_owned())]);
        for (controller, value) in [(7, 30), (8, 127), (9, 5)] {
            input.push(std::time::Instant::now(), &[0xb0, controller, value]);
        }
        for _ in 0..2 {
            run(&mut model, &mut engine, RENDER_BLOCK);
        }
        model.drain_recorded();
        let track = model.song().track(uid);
        assert_eq!(track.strip.volume, 30);
        assert_eq!(track.module.params()[0], 1.0);
        assert_eq!(track.strip.bands[0], 64, "the equaliser is off");
        assert!(model.modified());
        let values = model.values(StripId::Node(uid)).unwrap();
        assert_eq!((values.settings().volume, values.param(0)), (30, 1.0));
    }

    #[test]
    fn lane_entry_leaves_the_song_value() {
        let (mut song, uid) = song(100);
        let mut lane = Box::new([None; BARS * 16]);
        lane[0] = Some(127);
        song.track_mut(uid).lanes = vec![(Control::Param(0), lane)];
        let (mut model, mut engine) = Model::new(song, setup());
        model.remote().send(Command::Play);
        run(&mut model, &mut engine, RENDER_BLOCK);
        model.drain_recorded();
        let values = model.values(StripId::Node(uid)).unwrap();
        assert_eq!(values.param(0), 1.0, "the lane plays");
        assert_eq!(model.song().track(uid).module.params()[0], 0.5);
        assert!(!model.modified());
    }

    #[test]
    fn recorded_lane_entries_land_in_the_song_and_play_next_time() {
        let (mut song, uid) = song(100);
        song.track_mut(uid).module.set_param(0, 0.2);
        let (mut model, mut engine) = Model::new(song, setup());
        record(&mut model);
        run(&mut model, &mut engine, 2 * BAR + RENDER_BLOCK);
        model.drain_recorded();
        let lanes = &model.song().track(uid).lanes;
        assert_eq!(lanes.len(), 1);
        let (control, lane) = &lanes[0];
        assert_eq!(*control, Control::Param(0));
        let filled: Vec<usize> = (0..lane.len()).filter(|&i| lane[i].is_some()).collect();
        assert_eq!(filled, [0, 16, 32], "the empty bar starts got the value");
        model.remote().send(Command::Record(false));
        model.remote().send(Command::Param {
            node: uid,
            index: 0,
            value: 0.9,
        });
        let next = play(&mut model, &mut engine, StripId::Master);
        assert_eq!(
            next,
            played(model.song().clone(), StripId::Master),
            "the lane's value, not the UI's later one",
        );
    }

    #[test]
    fn recorded_knob_move_shows_at_once() {
        const SIXTEENTH: usize = BAR / 16;
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("baiardo").unwrap(), "Drums");
        let params = song.track(uid).module.module_type().params;
        let index = (params.iter())
            .position(|desc| desc.id == "noise-3-cutoff")
            .unwrap();
        let control = Control::Param(index as u16);
        let (mut model, mut engine) = Model::new(song, setup());
        record(&mut model);
        run(&mut model, &mut engine, 5 * SIXTEENTH + SIXTEENTH / 2);
        model.touch(StripId::Node(uid), control, true);
        model.set_param(uid, index, 0.9);
        run(&mut model, &mut engine, SIXTEENTH);
        model.drain_recorded();
        let lanes = &model.song().track(uid).lanes;
        let (_, lane) = (lanes.iter())
            .find(|(held, _)| *held == control)
            .expect("the knob's lane");
        assert_eq!(lane[5], None, "before the move");
        assert_eq!(
            lane[6],
            Some(params[index].to_midi(0.9)),
            "the move's sixteenth",
        );
    }

    #[test]
    fn a_recorded_selection_lands_in_the_score_and_plays_next_time() {
        let (song, uid) = song(100);
        let (mut model, mut engine) = Model::new(song, setup());
        record(&mut model);
        run(&mut model, &mut engine, RENDER_BLOCK);
        model.remote().send(Command::SelectPattern {
            node: uid,
            pattern: 3,
        });
        run(&mut model, &mut engine, BAR);
        model.drain_recorded();
        let score = &model.song().track(uid).pattern_score;
        let entries: Vec<(usize, u8)> = (0..BARS)
            .filter_map(|bar| Some((bar, score[bar]?)))
            .collect();
        assert_eq!(entries, [(0, 0), (1, 3)]);
        model.remote().send(Command::Locate(0.0));
        run(&mut model, &mut engine, 4 * BAR + RENDER_BLOCK);
        let patterns: Vec<(u16, u8)> = model
            .remote()
            .recorded()
            .filter_map(|recorded| match recorded {
                Recorded::Pattern { bar, pattern, .. } => Some((bar, pattern)),
                _ => None,
            })
            .collect();
        assert_eq!(
            patterns,
            [(4, 3)],
            "bar 0 is held, bar 1's 3 plays on into bar 4's empty entry",
        );
    }

    #[test]
    fn beatrices_recorded_selection_lands_in_her_score_and_plays_next_time() {
        let (song, _) = song(100);
        let (mut model, mut engine) = Model::new(song, setup());
        record(&mut model);
        run(&mut model, &mut engine, RENDER_BLOCK);
        model.select_beatrice_pattern(3);
        run(&mut model, &mut engine, BAR);
        model.drain_recorded();
        let score = &model.song().beatrice.score;
        let entries: Vec<(usize, u8)> = (0..BARS)
            .filter_map(|bar| Some((bar, score[bar]?)))
            .collect();
        assert_eq!(entries, [(0, 0), (1, 3)]);
        model.remote().send(Command::Locate(0.0));
        run(&mut model, &mut engine, 4 * BAR + RENDER_BLOCK);
        let patterns: Vec<(u16, u8)> = model
            .remote()
            .recorded()
            .filter_map(|recorded| match recorded {
                Recorded::Beatrice { bar, pattern } => Some((bar, pattern)),
                _ => None,
            })
            .collect();
        assert_eq!(
            patterns,
            [(4, 3)],
            "bar 0 is held, bar 1's 3 plays on into bar 4's empty entry",
        );
    }

    /// A Rodomonte track playing a note every sixteenth from pattern 0.
    fn follower_song(follow: bool) -> (Song, NodeId) {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("rodomonte").unwrap(), "Bass");
        let mut pattern = Pattern::Rodomonte(cleo_modules::RodomontePattern::default());
        for step in 0..16 {
            pattern.notes_mut().unwrap().add(cleo_modules::PatternNote {
                step,
                key: 36,
                length: 1,
                velocity: 127,
                flags: 0,
            });
        }
        let track = song.track_mut(uid);
        track.module.set_pattern(0, pattern);
        track.follow = follow;
        (song, uid)
    }

    /// The master's left channel over `blocks` render blocks of live play from bar 0, `edit`
    /// called after the first.
    fn play_live(song: Song, blocks: usize, edit: impl FnOnce(&mut Model)) -> Vec<f32> {
        let (mut model, mut engine) = Model::new(song, setup());
        model.remote().send(Command::Play);
        let mut edit = Some(edit);
        let (mut left, mut right) = (vec![0.0; RENDER_BLOCK], vec![0.0; RENDER_BLOCK]);
        let mut played = Vec::new();
        for _ in 0..blocks {
            let now = std::time::Instant::now();
            engine.process(&[], &mut [&mut left, &mut right], RENDER_BLOCK, now);
            model.remote().flush();
            played.extend_from_slice(&left);
            if let Some(edit) = edit.take() {
                edit(&mut model);
            }
        }
        played
    }

    #[test]
    fn beatrices_start_patterns_transpose_a_follower_by_nothing() {
        let following = played(follower_song(true).0, StripId::Master);
        assert!(following.iter().any(|&sample| sample != 0.0), "it sounds");
        assert_eq!(following, played(follower_song(false).0, StripId::Master));
    }

    #[test]
    fn beatrices_step_edited_while_playing_reaches_a_follower_at_the_next_step() {
        let g_major = crate::Step {
            key: 7,
            minor: false,
            octave: false,
        };
        let blocks = BAR / RENDER_BLOCK;
        let (mut song, _) = follower_song(true);
        let unedited = play_live(song.clone(), blocks, |_| {});
        let edited = play_live(song.clone(), blocks, |model| {
            model.set_beatrice_step(0, 1, g_major);
        });
        song.beatrice.patterns[0][1] = g_major;
        assert_eq!(
            edited,
            play_live(song, blocks, |_| {}),
            "as if built with it",
        );
        let half = BAR / 2;
        assert_eq!(edited[..half], unedited[..half], "step 0 is unchanged");
        assert_ne!(edited[half..], unedited[half..], "step 1 plays G");
    }

    #[test]
    fn a_recorded_note_lands_on_the_grid_in_the_sequence_under_the_cursor() {
        let mut song = Song::new(120);
        let under = song.add(ModuleState::new("probe").unwrap(), "Under");
        let elsewhere = song.add(ModuleState::new("probe").unwrap(), "Elsewhere");
        for (uid, first_bar) in [(under, 0), (elsewhere, 1)] {
            let track = song.track_mut(uid);
            track.channel = Some(0);
            track.sequences = vec![Sequence::new(first_bar, 1, 4, Vec::new())];
        }
        let (mut model, mut engine) = Model::new(song, setup());
        let (_, mut input) = model.remote().add_midi_input().unwrap();
        record(&mut model);
        // Each acts at the start of the next call: 2.7 and 5.8 sixteenths in.
        run(&mut model, &mut engine, 2700);
        input.push(std::time::Instant::now(), &[0x90, 60, 100]);
        run(&mut model, &mut engine, 3100);
        input.push(std::time::Instant::now(), &[0x80, 60, 0]);
        run(&mut model, &mut engine, RENDER_BLOCK);
        model.drain_recorded();
        let note = SeqEvent {
            tick: 3,
            kind: SeqKind::Note {
                channel: 0,
                key: 60,
                velocity: 100,
                length: 3,
            },
        };
        let sequences = |uid| model.song().track(uid).sequences.clone();
        assert_eq!(
            sequences(under),
            [Sequence::new(0, 1, 4, vec![note])],
            "from sixteenth 3 to 6, the nearest",
        );
        assert_eq!(sequences(elsewhere), [Sequence::new(1, 1, 4, Vec::new())]);
        model.remote().send(Command::Record(false));
        let next = play(&mut model, &mut engine, StripId::Master);
        assert!(next.iter().any(|&x| x != 0.0), "the note plays");
        assert_eq!(next, played(model.song().clone(), StripId::Master));
    }

    fn probe_model() -> (Model, NodeId) {
        let (song, uid) = song(100);
        let (model, _engine) = Model::new(song, setup());
        (model, uid)
    }

    fn pattern(model: &Model, uid: NodeId, index: u8) -> Option<Pattern> {
        model.song().track(uid).module.pattern(index)
    }

    fn factory(model: &Model, uid: NodeId, index: u8) -> Option<Pattern> {
        model.song().track(uid).module.factory_pattern(index)
    }

    fn cleared(model: &Model, uid: NodeId) -> Option<Pattern> {
        model.song().track(uid).module.cleared_pattern()
    }

    #[test]
    fn new_step_clears_redo() {
        let (mut model, uid) = probe_model();
        model.reset_pattern(uid, 1);
        model.undo();
        assert_eq!(
            model.redo_name().map(|name| name.key),
            Some(undo::RESET_PATTERN)
        );
        model.reset_pattern(uid, 2);
        assert_eq!(model.redo_name(), None);
        model.redo();
        assert_eq!(
            pattern(&model, uid, 1),
            cleared(&model, uid),
            "nothing redone"
        );
        assert_eq!(pattern(&model, uid, 2), factory(&model, uid, 2));
    }

    #[test]
    fn a_selection_is_kept_in_the_song_and_plays_on_load() {
        let (song, uid) = song(100);
        let (mut model, mut engine) = Model::new(song, setup());
        model.select_pattern(uid, 70);
        assert!(model.modified());
        assert_eq!(model.undo_name(), None, "not an undo step");
        run(&mut model, &mut engine, RENDER_BLOCK);
        let playing = |model: &Model| model.values(StripId::Node(uid)).unwrap().pattern();
        assert_eq!((model.song().track(uid).pattern, playing(&model)), (63, 63));
        let (mut loaded, mut engine) = Model::new(model.song().clone(), setup());
        run(&mut loaded, &mut engine, RENDER_BLOCK);
        assert_eq!(playing(&loaded), 63);
    }

    #[test]
    fn a_preset_selection_sets_its_values_and_marks_modified() {
        let (song, uid) = song(100);
        let (mut model, mut engine) = Model::new(song, setup());
        model.select_preset(uid, PresetId::Factory(1));
        assert!(model.modified());
        assert_eq!(model.undo_name(), None, "not an undo step");
        assert_eq!(model.song().track(uid).preset, Some(PresetId::Factory(1)));
        assert_eq!(model.song().track(uid).module.params(), [1.0, 2.0]);
        run(&mut model, &mut engine, RENDER_BLOCK);
        let values = model.values(StripId::Node(uid)).unwrap();
        assert_eq!(
            (values.param(0), values.param(1)),
            (1.0, 2.0),
            "the engine has them"
        );
        model.select_preset(uid, PresetId::Factory(0));
        assert_eq!(
            model.song().track(uid).module.params(),
            [32.0 / 127.0, 2.0],
            "a value the preset lacks stays",
        );
    }

    #[test]
    fn a_user_preset_gives_every_control_and_routing_back_but_the_module_controls() {
        for module_id in ["orrilo", "casella", "francesca"] {
            let mut song = Song::new(120);
            let uid = song.add(ModuleState::new(module_id).unwrap(), module_id);
            // the circuit's oversamplers need an audio rate
            let setup = EngineSetup {
                fs: 48000.0,
                ..setup()
            };
            let (mut model, _engine) = Model::new(song, setup);
            let module = &model.song().track(uid).module;
            let (params, module_controls) = (module.module_type().params, module.module_controls());
            let set_all = |model: &mut Model, top: bool| {
                for (index, desc) in params.iter().enumerate() {
                    model.set_param(uid, index, if top { desc.max } else { desc.min });
                }
            };
            set_all(&mut model, true);
            model.save_user_preset(uid, "Ends");
            set_all(&mut model, false);
            model.select_preset(uid, PresetId::User(0));
            let values = model.song().track(uid).module.params();
            for (desc, &value) in params.iter().zip(values) {
                let expected = if module_controls.contains(&desc.id) {
                    desc.min
                } else {
                    desc.max
                };
                assert_eq!(value, expected, "{module_id}: {}", desc.id);
            }
        }
    }

    #[test]
    fn pattern_change_keeps_each_chord_as_set() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("armida").unwrap(), "Chords");
        let (mut model, _engine) = Model::new(song, setup());
        let chord = cleo_modules::ArmidaChord {
            rows: 0b1000_1001,
            mode: cleo_modules::ChordMode::Custom,
            octave: 3,
            inversion: 1,
            bass: 2,
            ..cleo_modules::ArmidaChord::default()
        };
        let pattern = Pattern::Armida(cleo_modules::ArmidaPattern {
            bars: 1,
            chords: vec![chord],
        });
        model.set_pattern(uid, 0, pattern.clone());
        model.select_pattern(uid, 1);
        model.select_pattern(uid, 0);
        assert_eq!(model.song().track(uid).module.pattern(0), Some(pattern));
    }

    #[test]
    fn a_linked_pattern_recalls_its_preset_as_it_starts() {
        let (mut song, uid) = song(100);
        let track = song.track_mut(uid);
        track.pattern = 2;
        track.pattern_presets[2] = Some(PresetId::Factory(1));
        let (mut model, mut engine) = Model::new(song, setup());
        run(&mut model, &mut engine, RENDER_BLOCK);
        model.drain_recorded();
        let track = model.song().track(uid);
        assert_eq!(track.module.params(), [1.0, 2.0]);
        assert_eq!(track.preset, Some(PresetId::Factory(1)));
        assert!(track.linked());
        assert!(!model.modified(), "playing is no edit");
        let values = model.values(StripId::Node(uid)).unwrap();
        assert_eq!((values.param(0), values.param(1)), (1.0, 2.0));

        model.set_pattern_link(uid, false);
        assert!(!model.song().track(uid).linked());
        assert!(model.modified());
        assert_eq!(model.undo_name(), None, "not an undo step");
        model.save_user_preset(uid, "A");
        model.save_user_preset(uid, "B");
        model.set_pattern_link(uid, true);
        let slot = |model: &Model| model.song().track(uid).pattern_presets[2];
        assert_eq!(slot(&model), Some(PresetId::User(1)));
        model.delete_preset(uid, 0);
        assert_eq!(slot(&model), Some(PresetId::User(0)), "follows its preset");
        model.delete_preset(uid, 0);
        assert_eq!(slot(&model), None);
    }

    #[test]
    fn listen_plays_at_the_fine_tune_and_gain() {
        let (mut model, mut engine) = Model::new(Song::new(120), setup());
        let settings = Settings {
            fine_tune_cents: Some(1200.0),
            gain_db: Some(-6.0206),
            ..Settings::default()
        };
        // A second at 44100 Hz an octave up: half a second, 4000 frames at 8000 Hz.
        model.listen(Some((Arc::new(data(0.5, 44100)), settings)));
        model.remote().flush();
        let (mut left, mut right) = (vec![0.0; 6000], vec![0.0; 6000]);
        engine.process(
            &[],
            &mut [&mut left, &mut right],
            6000,
            std::time::Instant::now(),
        );
        assert!(left[100..3900].iter().all(|&x| (x - 0.25).abs() < 2e-3));
        assert!(left[4100..].iter().all(|&x| x == 0.0));
        assert_eq!(left, right);

        model.listen(None);
        model.remote().flush();
        run(&mut model, &mut engine, 64);
        assert!(!model.remote().previewing());
    }

    #[test]
    fn sample_tempo_and_length_are_clamped() {
        let mut song = Song::new(120);
        let id = song.create_sample("Take", data(0.5, 8000));
        let (mut model, _engine) = Model::new(song, setup());
        let mut set = |tempo_bpm, steps| {
            let settings = Settings {
                tempo_bpm: Some(tempo_bpm),
                steps: Some(steps),
                ..Settings::default()
            };
            model.set_sample(id, "Loop", settings);
            model.song().samples[&id].clone()
        };
        let low = set(0.0, 0.0);
        assert_eq!(low.name, "Loop");
        assert_eq!(low.settings.tempo_bpm, Some(1.0));
        assert_eq!(low.settings.steps, Some(1.0), "one sixteenth");
        assert_eq!(
            low.settings.stretch_off, None,
            "stretching only by its switch"
        );
        assert_eq!(set(1200.0, -4.0).settings.tempo_bpm, Some(999.0));
        assert!(model.modified());
        assert_eq!(model.undo_name(), None);
    }

    #[test]
    fn rename_marks_modified_without_an_undo_step() {
        let (mut model, uid) = probe_model();
        model.rename(uid, "Lead");
        assert_eq!(model.song().track(uid).name, "Lead");
        assert!(model.modified());
        assert_eq!(model.undo_name(), None);
    }

    #[test]
    fn arming_marks_nothing_modified_and_the_channel_does() {
        let (mut model, uid) = probe_model();
        model.arm(uid, true);
        assert!(model.armed(uid));
        assert!(!model.modified());
        model.set_channel(uid, Some(3));
        assert_eq!(model.song().track(uid).channel, Some(3));
        assert!(model.armed(uid), "the channel keeps the arming");
        assert!(model.modified());
        model.arm(uid, false);
        assert!(!model.armed(uid));
    }

    #[test]
    fn user_presets_are_saved_renamed_and_deleted() {
        let (mut model, uid) = probe_model();
        let presets = |model: &Model| {
            let track = model.song().track(uid);
            let names: Vec<String> = (track.presets.iter())
                .map(|preset| preset.name.clone())
                .collect();
            (names, track.preset)
        };
        model.set_param(uid, 0, 0.75);
        model.save_user_preset(uid, "Mine");
        model.set_param(uid, 0, 0.0);
        model.save_user_preset(uid, "Silent");
        assert_eq!(
            model.song().track(uid).presets[0].values,
            BTreeMap::from([("level".to_owned(), 0.75), ("shape".to_owned(), 0.0)]),
        );
        assert_eq!(
            presets(&model),
            (
                vec!["Mine".into(), "Silent".into()],
                Some(PresetId::User(1))
            ),
        );
        model.select_preset(uid, PresetId::User(0));
        assert_eq!(model.song().track(uid).module.params()[0], 0.75);
        model.rename_preset(uid, 1, "Quiet");
        model.select_preset(uid, PresetId::User(1));
        model.delete_preset(uid, 0);
        assert_eq!(
            presets(&model),
            (vec!["Quiet".into()], Some(PresetId::User(0))),
            "the selection follows its preset",
        );
        model.delete_preset(uid, 0);
        assert_eq!(presets(&model), (Vec::new(), None));
        assert_eq!(model.undo_name(), None, "not undo steps");
    }

    #[test]
    fn a_preset_neither_holds_nor_moves_a_module_control() {
        let mut song = Song::new(120);
        song.add(cleo_modules::ModuleState::new("erminia").unwrap(), "Poly");
        let uid = song.tracks.last().unwrap().uid;
        // as a preset written by another program would hold it
        song.track_mut(uid).presets.push(crate::song::Preset {
            name: "Foreign".to_owned(),
            values: BTreeMap::from([("tune".to_owned(), 40.0)]),
            group: None,
        });
        // Erminia's oversampler wants a device's rate
        let setup = EngineSetup {
            fs: 48000.0,
            ..setup()
        };
        let (mut model, _engine) = Model::new(song, setup);
        let tune = (model.song().track(uid).module.module_type().params.iter())
            .position(|desc| desc.id == "tune")
            .unwrap();
        model.set_param(uid, tune, 30.0);
        model.save_user_preset(uid, "Mine");
        let values = &model.song().track(uid).presets[1].values;
        assert!(!values.contains_key("tune"));
        assert!(values.contains_key("vcf-freq"));
        model.set_param(uid, tune, -20.0);
        for preset in [PresetId::User(0), PresetId::User(1)] {
            model.select_preset(uid, preset);
            assert_eq!(model.song().track(uid).module.params()[tune], -20.0);
        }
    }

    #[test]
    fn a_preset_file_moves_a_preset_to_another_song() {
        let dir = crate::writing::tests::TempDir::new();
        let (mut model, uid) = probe_model();
        model.select_preset(uid, PresetId::Factory(1));
        model.save_preset_file(uid, dir.0.join("saw")).unwrap();
        let path = dir.0.join("saw.cleopreset");
        let (mut other, uid) = probe_model();
        other.load_preset_file(uid, &path).unwrap();
        let track = other.song().track(uid);
        assert_eq!(track.preset, Some(PresetId::User(0)));
        assert_eq!(track.presets[0].name, "Loud saw");
        assert_eq!(track.module.params(), [1.0, 2.0]);
    }

    #[test]
    fn load_preset_file_of_another_module_is_refused_naming_both() {
        let dir = crate::writing::tests::TempDir::new();
        let path = dir.0.join("echo.cleopreset");
        save_preset(&path, "probe-effect", "Echo", &BTreeMap::new()).unwrap();
        let (mut model, uid) = probe_model();
        let error = model.load_preset_file(uid, &path).unwrap_err();
        assert!(
            matches!(&error, Error::OtherModule { found, expected, .. }
                if (found == "probe-effect") && (expected == "probe")),
            "{error:?}",
        );
        assert_eq!(model.song().track(uid).presets, Vec::new());
        assert!(!model.modified());
    }

    /// An Atlante track and the 32 test voices' bulk.
    fn atlante_model() -> (Model, NodeId, Vec<u8>) {
        let mut song = Song::new(120);
        song.add(ModuleState::new("atlante").unwrap(), "FM");
        let uid = song.tracks.last().unwrap().uid;
        let (model, _engine) = Model::new(song, setup());
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../cleo-modules/tests/data/atlante/sysex-bulk.syx",
        );
        (model, uid, std::fs::read(path).unwrap())
    }

    #[test]
    fn a_bulk_imports_as_32_user_presets_in_its_file_s_submenu_the_first_selected() {
        let dir = crate::writing::tests::TempDir::new();
        let (mut model, uid, mut bulk) = atlante_model();
        model.save_user_preset(uid, "Mine");
        let at = bulk.len() - 2;
        bulk[at] ^= 1;
        let path = dir.0.join("rom1a.syx");
        std::fs::write(&path, &bulk).unwrap();
        let warnings = model.import_sysex(uid, &path).unwrap();
        assert!(
            matches!(warnings[..], [Warning::Checksum { .. }]),
            "{warnings:?}"
        );
        let track = model.song().track(uid);
        assert_eq!(track.presets.len(), 33);
        assert_eq!(track.presets[1].name, "ALG 01  →¥");
        assert!(
            track.presets[1..]
                .iter()
                .all(|p| p.group.as_deref() == Some("rom1a"))
        );
        assert_eq!(track.preset, Some(PresetId::User(1)));
        let algorithm = (track.module.module_type().params.iter())
            .position(|desc| desc.id == "algorithm")
            .unwrap();
        assert_eq!(track.module.params()[algorithm], 0.0, "algorithm 1 loaded");
        assert_eq!(track.presets[2].values["algorithm"], 1.0);
        assert_eq!(
            track.presets[2].values.len(),
            155,
            "the controls and the name"
        );
        let voices = atlante_sysex::read(&bulk).voices;
        assert_eq!(
            track.presets[2].values["name-1"],
            f32::from(voices[1].0[145])
        );
    }

    #[test]
    fn an_atlante_preset_s_load_turns_every_operator_on() {
        let (mut model, uid, _) = atlante_model();
        model.save_user_preset(uid, "Mine");
        let params = model.song().track(uid).module.module_type().params;
        let switches: Vec<usize> = (params.iter().enumerate())
            .filter(|(_, desc)| desc.id.ends_with("-on"))
            .map(|(index, _)| index)
            .collect();
        assert_eq!(switches.len(), 6);
        for &index in &switches {
            model.set_param(uid, index, 0.0);
        }
        model.select_preset(uid, PresetId::User(0));
        let values = model.song().track(uid).module.params();
        let on: Vec<f32> = switches.iter().map(|&index| values[index]).collect();
        assert_eq!(on, [1.0; 6]);
    }

    /// Atlante's parameter `id`'s index.
    fn atlante_index(model: &Model, uid: NodeId, id: &str) -> usize {
        (model.song().track(uid).module.module_type().params.iter())
            .position(|desc| desc.id == id)
            .unwrap()
    }

    #[test]
    fn atlante_s_copy_writes_the_envelope_and_scaling_keeps_the_rest_and_silences_every_voice() {
        const COPIED: [&str; 14] = [
            "r1",
            "r2",
            "r3",
            "r4",
            "l1",
            "l2",
            "l3",
            "l4",
            "breakpoint",
            "left-depth",
            "right-depth",
            "left-curve",
            "right-curve",
            "rate-scaling",
        ];
        const KEPT: [&str; 7] = [
            "ams",
            "key-velocity",
            "output-level",
            "mode",
            "coarse",
            "fine",
            "detune",
        ];
        let mut song = Song::new(120);
        song.add(ModuleState::new("atlante").unwrap(), "FM");
        let uid = song.tracks.last().unwrap().uid;
        let (mut model, mut engine) = Model::new(song, setup());
        for field in COPIED.iter().chain(&KEPT) {
            model.set_param(
                uid,
                atlante_index(&model, uid, &format!("op2-{field}")),
                1.0,
            );
            model.set_param(
                uid,
                atlante_index(&model, uid, &format!("op5-{field}")),
                2.0,
            );
        }
        let before = model.song().track(uid).module.params().to_vec();
        model.play_note(uid, 69, 100);
        model.remote().flush();
        let mut left = vec![0.0; 4096];
        let out = |engine: &mut Engine, left: &mut [f32]| {
            let mut right = vec![0.0; left.len()];
            let now = std::time::Instant::now();
            engine.process(&[], &mut [left, &mut right], 4096, now);
        };
        out(&mut engine, &mut left);
        assert!(
            left[2048..].iter().any(|&x| x != 0.0),
            "the held key sounds"
        );

        model.copy_envelope(uid, 2, 5);
        model.remote().flush();
        out(&mut engine, &mut left);
        assert!(
            left[2048..].iter().all(|&x| x == 0.0),
            "silenced with the key held"
        );
        let at = |field: &str, k: usize| atlante_index(&model, uid, &format!("op{k}-{field}"));
        let mut copied = before.clone();
        for field in COPIED {
            copied[at(field, 5)] = before[at(field, 2)];
        }
        assert_eq!(
            model.song().track(uid).module.params(),
            copied,
            "the target's 14 copied, nothing else changed",
        );
        assert_eq!(
            model.undo_name().map(|name| (name.key, name.operators)),
            Some((undo::ATLANTE_COPY_ENVELOPE, Some((2, 5)))),
        );
    }

    #[test]
    fn undo_and_redo_of_atlante_s_load_voice_init_and_copy_write_the_whole_voice_back() {
        let (mut model, uid, _) = atlante_model();
        let index = |model: &Model, id: &str| atlante_index(model, uid, id);
        let params = |model: &Model| model.song().track(uid).module.params().to_vec();
        for (id, value) in [("algorithm", 3.0), ("op1-r1", 20.0), ("name-1", 69.0)] {
            model.set_param(uid, index(&model, id), value);
        }
        model.save_user_preset(uid, "E.PIANO 1");
        for (id, value) in [
            ("algorithm", 6.0),
            ("op1-r1", 30.0),
            ("op2-l3", 40.0),
            ("name-1", 88.0),
            ("name-10", 33.0),
            ("op3-on", 0.0),
        ] {
            model.set_param(uid, index(&model, id), value);
        }
        let edited = params(&model);
        let check = |model: &mut Model, act: &dyn Fn(&mut Model), key: &str| {
            act(model);
            let done = params(model);
            assert_ne!(done, edited, "{key} changes the voice");
            assert_eq!(model.undo_name().map(|name| name.key), Some(key));
            model.undo();
            assert_eq!(params(model), edited, "{key} undone");
            model.redo();
            assert_eq!(params(model), done, "{key} redone");
            model.undo();
        };
        check(
            &mut model,
            &|model| model.select_preset(uid, PresetId::User(0)),
            undo::ATLANTE_LOAD,
        );
        check(
            &mut model,
            &|model| model.init_voice(uid),
            undo::ATLANTE_VOICE_INIT,
        );
        check(
            &mut model,
            &|model| model.copy_envelope(uid, 1, 2),
            undo::ATLANTE_COPY_ENVELOPE,
        );

        model.select_preset(uid, PresetId::User(0));
        assert_eq!(model.redo_name(), None, "a new step drops the redo list");
        let loaded = model.undo_name().unwrap();
        assert_eq!(loaded.preset.as_deref(), Some("E.PIANO 1"));
        model.init_voice(uid);
        let defaults: Vec<f32> = (model.song().track(uid).module.module_type().params.iter())
            .map(|desc| desc.default)
            .collect();
        assert_eq!(params(&model), defaults, "VOICE INIT is the defaults");
    }

    #[test]
    fn a_single_voice_goes_last_unnamed_by_the_file_and_its_number_a_refused_one_adds_none() {
        let dir = crate::writing::tests::TempDir::new();
        let (mut model, uid, bulk) = atlante_model();
        let mut voice = atlante_sysex::read(&bulk).voices[0].0;
        voice[145..].fill(b' ');
        let check = voice.iter().fold(0u8, |sum, &byte| sum.wrapping_sub(byte)) & 0x7F;
        let mut single = vec![0xF0, 0x43, 0x00, 0x00, 0x01, 0x1B];
        single.extend(voice);
        single.extend([check, 0xF7]);
        let path = dir.0.join("blank.syx");
        std::fs::write(&path, &single).unwrap();
        assert_eq!(model.import_sysex(uid, &path).unwrap(), []);
        let preset = &model.song().track(uid).presets[0];
        assert_eq!((preset.name.as_str(), &preset.group), ("blank 1", &None));
        std::fs::write(&path, &single[..100]).unwrap();
        let error = model.import_sysex(uid, &path).unwrap_err();
        assert!(
            matches!(&error, Error::NoVoice { warnings, .. }
                if matches!(warnings[..], [Warning::Truncated { voices: 0, .. }])),
            "{error:?}",
        );
        assert_eq!(model.song().track(uid).presets.len(), 1);
    }

    #[test]
    fn removing_a_module_clears_history() {
        let (mut model, uid) = probe_model();
        let other = model.add(ModuleState::new("probe-effect").unwrap(), "Effect");
        model.reset_pattern(uid, 1);
        model.reset_pattern(uid, 2);
        model.undo();
        assert!(model.undo_name().is_some() && model.redo_name().is_some());
        model.remove(other);
        assert_eq!((model.undo_name(), model.redo_name()), (None, None));
    }

    #[test]
    fn undo_and_redo_of_a_clear_restore_the_patterns() {
        let (mut model, uid) = probe_model();
        model.reset_pattern(uid, 3);
        assert_eq!(pattern(&model, uid, 3), factory(&model, uid, 3));
        assert_ne!(factory(&model, uid, 3), cleared(&model, uid));
        model.clear_pattern(uid, 3);
        assert_eq!(pattern(&model, uid, 3), cleared(&model, uid));
        model.undo();
        assert_eq!(pattern(&model, uid, 3), factory(&model, uid, 3));
        model.redo();
        assert_eq!(pattern(&model, uid, 3), cleared(&model, uid));
        assert_eq!(
            model.undo_name(),
            Some(&StepName {
                key: undo::CLEAR_PATTERN,
                pattern: Some(3),
                ..StepName::default()
            }),
        );

        model.reset_pattern(uid, 1);
        model.reset_pattern(uid, 2);
        model.clear_all_patterns(uid);
        assert!((0..PATTERNS).all(|index| pattern(&model, uid, index) == cleared(&model, uid)));
        model.undo();
        for index in [1, 2] {
            assert_eq!(pattern(&model, uid, index), factory(&model, uid, index));
        }
        assert_eq!(pattern(&model, uid, 3), cleared(&model, uid));
        assert_eq!(
            model.undo_name().map(|name| name.key),
            Some(undo::RESET_PATTERN)
        );
        assert_eq!(
            model.redo_name().map(|name| name.key),
            Some(undo::CLEAR_ALL_PATTERNS)
        );
    }

    #[test]
    fn static_mode_writes_values_and_patterns_into_the_target_bars() {
        let (mut model, uid) = probe_model();
        let sequence = Sequence::new(0, 8, 4, Vec::new());
        model.set_sequences(uid, vec![sequence.clone()]);
        model.set_colour(uid, 3, Some(Colour::Red));
        model.set_param(uid, 0, 0.5);
        assert!(model.undo_name().is_none(), "no step outside static mode");
        model.set_static(Some(Static {
            rows: vec![Row::Track(uid), Row::Beatrice],
            bars: 2..=3,
            colour: Some(Colour::Blue),
        }));
        model.set_param(uid, 0, 1.0);
        model.set_param(uid, 1, 2.0);
        model.select_pattern(uid, 7);
        model.select_beatrice_pattern(9);
        assert_eq!(
            model.history.undo.len(),
            3,
            "the unautomated value is no step"
        );
        let track = model.song().track(uid);
        let (_, lane) = &track.lanes[0];
        assert_eq!(lane[31], None);
        assert!(lane[32..64].iter().all(|&entry| entry == Some(127)));
        assert_eq!(lane[64], None);
        assert_eq!(track.pattern_score[1..5], [None, Some(7), Some(7), None]);
        assert_eq!(track.colours[2..4], [Some(Colour::Blue), Some(Colour::Red)]);
        assert_eq!(
            track.sequences,
            [sequence],
            "a sequence across the bars stays whole"
        );
        assert_eq!(model.song().beatrice.score[2..4], [Some(9), Some(9)]);
        model.undo();
        model.undo();
        assert!(model.song().track(uid).pattern_score[2].is_none());
        model.undo();
        let track = model.song().track(uid);
        assert!(track.lanes.is_empty(), "the lane the steps made is gone");
        assert_eq!(track.colours[2], None);
        assert_eq!(model.redo_name().map(|name| name.key), Some(undo::STATIC));
        model.set_strip(StripId::Node(uid), StripControl::Volume(100));
        model.set_strip(StripId::Master, StripControl::Volume(100));
        let (control, lane) = &model.song().track(uid).lanes[0];
        assert_eq!(
            (*control, lane[40]),
            (Control::Volume, Some(100)),
            "a mixer control"
        );
        assert!(
            model.song().master.lanes.is_empty(),
            "the master is no target row"
        );
        model.set_static(None);
        model.select_pattern(uid, 4);
        assert_eq!(model.history.undo.len(), 1, "the volume's step alone");
    }

    #[test]
    fn undo_and_redo_of_beatrices_clear_and_restore() {
        let (mut model, _) = probe_model();
        let g = BeatriceStep {
            key: 7,
            minor: false,
            octave: true,
        };
        model.set_beatrice_step(3, 0, g);
        model.clear_beatrice_pattern(3);
        assert_eq!(model.song().beatrice.patterns[3], CLEARED_CHORDS);
        model.select_beatrice_pattern(9);
        model.undo();
        assert_eq!(model.song().beatrice.patterns[3][0], g);
        assert_eq!(model.song().beatrice.pattern, 9, "the selection is no step");
        model.redo();
        assert_eq!(model.song().beatrice.patterns[3], CLEARED_CHORDS);
        model.reset_beatrice_pattern(3);
        assert_eq!(
            model.song().beatrice.patterns[3],
            [BeatriceStep::default(); 8]
        );
        assert_eq!(
            model.undo_name(),
            Some(&StepName {
                key: undo::RESET_PATTERN,
                pattern: Some(3),
                ..StepName::default()
            }),
        );
        model.undo();
        assert_eq!(model.song().beatrice.patterns[3], CLEARED_CHORDS);
        model.redo();
        assert_eq!(
            model.song().beatrice.patterns[3],
            [BeatriceStep::default(); 8]
        );
    }

    #[test]
    fn use_runner_up_rewrites_beatrices_pattern() {
        let (mut model, _) = probe_model();
        let a_minor = BeatriceStep {
            key: 9,
            minor: true,
            octave: false,
        };
        let mut imported = model.song().beatrice.clone();
        imported.patterns[2] = [a_minor; 8];
        imported.patterns[2][5].octave = true;
        model.step(undo::IMPORT_KEY, Edit::Beatrice(Box::new(imported)));
        let before = model.song().beatrice.clone();
        let c_major = BeatriceStep::default();
        model.use_runner_up(2, c_major);
        let mut expected = [c_major; 8];
        expected[5].octave = true;
        assert_eq!(model.song().beatrice.patterns[2], expected, "octaves kept");
        assert_eq!(
            model.undo_name(),
            Some(&StepName {
                key: undo::USE_KEY,
                chord: Some(c_major),
                ..StepName::default()
            }),
        );
        model.undo();
        assert_eq!(model.song().beatrice, before);
    }

    #[test]
    fn beatrices_selection_is_saved_and_loaded() {
        let (mut model, _) = probe_model();
        model.select_beatrice_pattern(70);
        assert!(model.modified());
        assert_eq!(model.undo_name(), None, "not an undo step");
        let text = crate::file::song_to_ron(model.song(), &BTreeMap::new());
        let (loaded, _) =
            crate::file::song_from_ron(Path::new("song.cleo"), &text, |_| Ok(None)).unwrap();
        assert_eq!(loaded.beatrice.pattern, 63);
    }

    #[test]
    fn beatrices_pattern_cuts_and_pastes_only_into_her() {
        let (mut model, uid) = probe_model();
        let em = BeatriceStep {
            key: 4,
            minor: true,
            octave: false,
        };
        model.set_beatrice_step(1, 2, em);
        model.set_owner(Some(Owner::Beatrice));
        assert!(model.cut(1));
        assert_eq!(model.song().beatrice.patterns[1], CLEARED_CHORDS);
        model.set_owner(Some(Owner::Module(uid)));
        assert!(!model.can_paste(), "a module takes no chords");
        model.set_owner(Some(Owner::Beatrice));
        model.paste(6);
        assert_eq!(model.song().beatrice.patterns[6][2], em);
        assert_eq!(model.undo_name().map(|name| name.key), Some(undo::PASTE));
        model.undo();
        assert_eq!(
            model.song().beatrice.patterns[6],
            [BeatriceStep::default(); 8]
        );
    }

    #[test]
    fn with_clear_new_patterns_a_new_pattern_module_clears_its_patterns_as_a_step() {
        let (mut model, _) = probe_model();
        model.set_clear_new_patterns(true);
        model.add(ModuleState::new("probe-effect").unwrap(), "Effect");
        assert_eq!(model.undo_name(), None, "an effect has no patterns");
        model.add(ModuleState::new("probe").unwrap(), "Probe");
        assert_eq!(
            model.undo_name().map(|name| name.key),
            Some(undo::CLEAR_ALL_PATTERNS)
        );
    }

    #[test]
    fn paste_goes_only_to_the_focused_owner() {
        let (mut model, uid) = probe_model();
        let effect = model.add(ModuleState::new("probe-effect").unwrap(), "Effect");
        model.reset_pattern(uid, 1);
        model.set_owner(Some(Owner::Module(uid)));
        model.copy(1);
        assert!(model.can_paste());
        model.set_owner(Some(Owner::Module(effect)));
        assert!(
            !model.can_paste(),
            "the effect does not accept a Probe pattern"
        );
        model.paste(2);
        assert_eq!(
            pattern(&model, uid, 2),
            cleared(&model, uid),
            "nothing written"
        );
        assert_eq!(
            model.undo_name().map(|name| name.key),
            Some(undo::RESET_PATTERN),
            "no step"
        );

        model.set_owner(Some(Owner::Module(uid)));
        model.remove(effect);
        assert!(
            model.can_paste(),
            "another module's removal keeps the owner"
        );
        model.remove(uid);
        assert!(!model.can_paste(), "a removed module is no owner");
    }

    #[test]
    fn pattern_paste_undo_writes_the_edited_pattern() {
        let (mut model, uid) = probe_model();
        let (a11, a12) = (0, 1);
        model.reset_pattern(uid, 5);
        model.reset_pattern(uid, a12);
        model.set_owner(Some(Owner::Module(uid)));
        model.copy(5);
        model.paste(a11);
        assert_eq!(pattern(&model, uid, a11), factory(&model, uid, 5));
        assert_eq!(model.undo_name().map(|name| name.key), Some(undo::PASTE));
        model.select_pattern(uid, a12);
        model.undo();
        assert_eq!(pattern(&model, uid, a11), cleared(&model, uid));
        assert_eq!(pattern(&model, uid, a12), factory(&model, uid, a12));
        model.redo();
        assert_eq!(pattern(&model, uid, a11), factory(&model, uid, 5));
        assert_eq!(pattern(&model, uid, a12), factory(&model, uid, a12));
    }

    #[test]
    fn cut_copies_and_clears_as_one_step() {
        let (mut model, uid) = probe_model();
        model.reset_pattern(uid, 1);
        model.set_owner(Some(Owner::Module(uid)));
        model.cut(1);
        assert_eq!(pattern(&model, uid, 1), cleared(&model, uid));
        assert_eq!(model.undo_name().map(|name| name.key), Some(undo::CUT));
        model.paste(4);
        assert_eq!(pattern(&model, uid, 4), factory(&model, uid, 1));
        model.undo();
        model.undo();
        assert_eq!(pattern(&model, uid, 1), factory(&model, uid, 1));
        assert_eq!(pattern(&model, uid, 4), cleared(&model, uid));
    }

    /// A probe track and a second one, each bar of bars 0–9 filled: a lane entry every
    /// sixteenth, a pattern, a colour, every other bar muted; bar tempos; on the first track a
    /// sequence over bars 2–3 and one over bars 5–9.
    fn bars_model() -> (Model, NodeId, NodeId) {
        let (mut song, first) = song(100);
        let second = song.add(ModuleState::new("probe").unwrap(), "Second");
        for uid in [first, second] {
            let track = song.track_mut(uid);
            let mut lane = Box::new([None; BARS * 16]);
            lane[..160]
                .iter_mut()
                .enumerate()
                .for_each(|(i, entry)| *entry = Some(i as u8));
            track.lanes = vec![(Control::Volume, lane)];
            for bar in 0..10 {
                track.pattern_score[bar] = Some(bar as u8);
                track.colours[bar] = Some(Colour::Red);
                track.mute_score[bar] = bar % 2 == 1;
            }
        }
        let note = |tick| SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel: 0,
                key: 60,
                velocity: 100,
                length: 4,
            },
        };
        song.track_mut(first).sequences = vec![
            Sequence::new(2, 2, 4, vec![note(0), note(16)]),
            Sequence::new(5, 5, 4, vec![note(0), note(32)]),
        ];
        let timeline = &mut song.transport.timeline;
        timeline.bar_tempos[..10].copy_from_slice(&[Some(90); 10]);
        timeline.bar_lengths[3] = 12;
        let (model, _engine) = Model::new(song, setup());
        (model, first, second)
    }

    #[test]
    fn copied_points_paste_rescaled_and_only_into_a_lane() {
        let (mut model, _, _) = bars_model();
        model.copy_points(vec![Some(127), None, Some(64)], 127);
        model.set_owner(Some(Owner::Notes));
        assert!(!model.can_paste());
        model.set_owner(Some(Owner::Lane));
        assert!(model.can_paste());
        assert_eq!(
            model.copied_points(16383),
            Some(vec![Some(16383), None, Some(8256)])
        );
    }

    #[test]
    fn a_lane_written_empty_is_removed() {
        let (mut model, first, _) = bars_model();
        let strip = StripId::Node(first);
        model.set_lane(strip, Control::Pan, 20, vec![Some(1), None, Some(3)]);
        let lanes = &model.song().track(first).lanes;
        assert_eq!(lanes[1].1[19..24], [None, Some(1), None, Some(3), None]);
        assert!(model.modified(), "not an undo step, but the song changed");
        assert_eq!(model.undo_name(), None);
        model.set_lane(strip, Control::Volume, 0, vec![None; 160]);
        let lanes = &model.song().track(first).lanes;
        assert_eq!(lanes.len(), 1, "Volume's entries are gone");
        assert_eq!(lanes[0].0, Control::Pan);
    }

    #[test]
    fn cut_then_undo_restores_the_bars() {
        let (mut model, first, second) = bars_model();
        let before = model.song().clone();
        model.cut_bars(&[Row::Track(first), Row::Track(second)], 1..=4);
        assert_eq!(model.undo_name().map(|name| name.key), Some(undo::CUT));
        let track = model.song().track(first);
        assert_eq!(track.lanes[0].1[15..17], [Some(15), None]);
        assert_eq!(track.lanes[0].1[79..81], [None, Some(80)]);
        assert_eq!(
            track.pattern_score[..6],
            [Some(0), None, None, None, None, Some(5)]
        );
        assert_eq!(track.colours[4..6], [None, Some(Colour::Red)]);
        assert_eq!(
            track.mute_score,
            before.track(first).mute_score,
            "mutes stay"
        );
        let kept: Vec<u16> = track.sequences.iter().map(Sequence::first_bar).collect();
        assert_eq!(kept, [5]);
        let timeline = &model.song().transport.timeline;
        assert_eq!(
            timeline.bar_tempos[..6],
            [Some(90), None, None, None, None, Some(90)]
        );
        assert_eq!(timeline.bar_lengths[3], 12, "lengths stay");
        let cut = model.song().clone();
        model.undo();
        assert_eq!(*model.song(), before);
        model.redo();
        assert_eq!(*model.song(), cut);
        model.delete_bars(&[Row::Track(second)], 0..=9);
        assert_eq!(
            model.undo_name().map(|name| name.key),
            Some(undo::DELETE_BARS)
        );
        assert!(
            model.song().track(second).lanes.is_empty(),
            "a lane without entries goes"
        );
        model.set_owner(Some(Owner::Bars));
        model.paste_bars(20, None, None);
        assert_eq!(
            model.song().track(second).pattern_score[20],
            Some(1),
            "delete kept the cut"
        );
    }

    #[test]
    fn paste_lands_on_the_tracks_copied_from() {
        let (mut model, first, second) = bars_model();
        model.copy_bars(&[Row::Track(first)], 6..=7);
        model.set_owner(Some(Owner::Bars));
        assert!(model.can_paste());
        model.set_colour(first, 6, None);
        model.copy_bars(&[Row::Track(first), Row::Beatrice], 6..=7);
        let before = model.song().clone();
        assert_eq!(
            model.paste_bars(20, Some(second), Some(Colour::Blue)),
            Some(2)
        );
        let track = model.song().track(first);
        assert_eq!(track.pattern_score[20..22], [Some(6), Some(7)]);
        assert_eq!(
            track.colours[20..22],
            [Some(Colour::Blue), Some(Colour::Red)]
        );
        assert_eq!(track.mute_score[20..22], [false, true]);
        assert_eq!(track.lanes[0].1[16 * 20], Some(96));
        let pasted = track.sequences.last().unwrap();
        assert_eq!((pasted.first_bar(), pasted.bars()), (20, 2));
        assert_eq!(
            pasted.events().len(),
            1,
            "the note of bar 7, cut to the range"
        );
        assert_eq!(model.song().track(second), before.track(second));
        assert_eq!(model.song().transport.timeline.bar_tempos[20], Some(90));
        model.undo();
        assert_eq!(*model.song(), before);
        model.remove(first);
        assert_eq!(
            model.paste_bars(398, None, None),
            Some(2),
            "a removed track is skipped"
        );
    }

    #[test]
    fn one_sequence_pastes_onto_the_selected_track() {
        let (mut model, first, second) = bars_model();
        model.copy_bars(&[Row::Track(first)], 6..=8);
        model.set_owner(Some(Owner::Bars));
        assert_eq!(model.paste_bars(30, Some(second), None), Some(3));
        let track = model.song().track(second);
        let pasted: Vec<(u16, u16)> = (track.sequences.iter())
            .map(|sequence| (sequence.first_bar(), sequence.bars()))
            .collect();
        assert_eq!(pasted, [(30, 3)]);
        assert_eq!(track.sequences[0].events()[0].tick, 16);
        assert_eq!(track.pattern_score[30], None, "only the sequence");
        let copied = &model.song().track(first).sequences[1];
        assert_eq!(copied.bars(), 5, "the copy is untouched");
    }

    fn spans(model: &Model, uid: NodeId) -> Vec<(u16, u16)> {
        (model.song().track(uid).sequences.iter())
            .map(|sequence| (sequence.first_bar(), sequence.bars()))
            .collect()
    }

    #[test]
    fn new_sequence_cuts_the_ones_sticking_out() {
        let (mut model, first, second) = bars_model();
        model.new_sequence(first, 3..=6, false, Some(Colour::Blue));
        assert_eq!(spans(&model, first), [(2, 1), (3, 4), (7, 3)]);
        let track = model.song().track(first);
        assert_eq!(track.sequences[1].events(), [], "empty");
        assert_eq!(track.sequences[1].resolution(), 4);
        model.new_sequence(second, 9..=10, false, Some(Colour::Blue));
        let colours = &model.song().track(second).colours[9..=10];
        assert_eq!(
            colours,
            [Some(Colour::Red), Some(Colour::Blue)],
            "where none"
        );
        assert_eq!(model.undo_name(), None, "no undo step");
    }

    #[test]
    fn convert_joins_the_sequences_at_the_nearest_sixteenth() {
        let (mut model, first, _) = bars_model();
        let note = |tick, length| SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel: 0,
                key: 60,
                velocity: 100,
                length,
            },
        };
        let track = model.song.track_mut(first);
        track
            .sequences
            .push(Sequence::new(12, 1, 960, vec![note(1000, 500)]));
        model.new_sequence(first, 3..=12, true, None);
        assert_eq!(spans(&model, first), [(2, 1), (3, 10)]);
        let events = model.song().track(first).sequences[1].events();
        let ticks: Vec<u32> = events.iter().map(|event| event.tick).collect();
        assert_eq!(
            ticks,
            [0, 32, 64, 9 * 16 + 4],
            "bar 3's, two from bar 5, bar 12's"
        );
        assert_eq!(events[3], note(9 * 16 + 4, 2));
    }

    #[test]
    fn convert_over_a_pattern_bar_holds_its_notes() {
        let (mut model, uid) = probe_model();
        let note = |tick, channel, key, velocity, length| SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel,
                key,
                velocity,
                length,
            },
        };
        let mut steps = [None; 16];
        steps[3] = Some(64);
        let track = model.song.track_mut(uid);
        track.module.set_pattern(2, Pattern::Probe(steps));
        track.pattern_score[4] = Some(2);
        track.channel = Some(2);
        let played = vec![note(0, 0, 60, 90, 2)];
        track.sequences.push(Sequence::new(6, 1, 4, played));
        model.new_sequence(uid, 5..=7, true, None);
        let sequences = &model.song().track(uid).sequences;
        let converted = sequences.iter().find(|sequence| sequence.first_bar() == 5);
        let events = converted.unwrap().events();
        let pattern_note = |tick| note(tick, 2, 64, 100, 1);
        assert_eq!(
            events,
            [
                pattern_note(3),
                note(16, 0, 60, 90, 2),
                pattern_note(32 + 3)
            ],
            "bar 5 and 7 from the pattern held since bar 4, bar 6 from its sequence",
        );
    }

    #[test]
    fn undo_after_save_is_modified() {
        let (mut model, uid) = probe_model();
        assert!(!model.modified(), "a new model");
        model.reset_pattern(uid, 1);
        assert!(model.modified());
        model.mark_saved(model.save_point());
        assert!(!model.modified());
        model.undo();
        assert!(model.modified(), "undone after the save");
        model.redo();
        assert!(!model.modified(), "redone to the saved place");
        model.undo();
        model.reset_pattern(uid, 2);
        assert!(model.modified(), "another step in the saved one's place");
    }

    #[test]
    fn new_and_open_start_with_no_history_clipboard_or_modification() {
        let (mut model, uid) = probe_model();
        model.reset_pattern(uid, 1);
        model.set_owner(Some(Owner::Module(uid)));
        model.copy(1);
        assert!(model.undo_name().is_some() && model.can_paste());

        model.set_clear_new_patterns(true);
        let (new, _engine) = model.renewed(Song::new(120), None);
        assert_eq!(new.undo_name(), None);
        assert!(!new.modified());
        assert_eq!(new.file(), None);
        assert!(new.clear_new_patterns, "a preference, kept");

        let path = PathBuf::from("song.cleo");
        let (mut opened, _engine) = model.renewed(model.song().clone(), Some(path.clone()));
        opened.set_owner(Some(Owner::Module(uid)));
        assert!(!opened.can_paste(), "the clipboard is empty");
        assert_eq!(opened.undo_name(), None);
        assert!(!opened.modified());
        assert_eq!(opened.file(), Some(path.as_path()));
        assert_eq!(opened.save_mode(), None);
    }

    #[test]
    fn every_edit_marks_modified() {
        let edits: [NamedEdit; 21] = [
            ("bar pattern", |model, uid| {
                model.set_bar_pattern(uid, 2, Some(3));
            }),
            ("tempo", |model, _| {
                let mut timeline = model.song().transport.timeline.clone();
                timeline.bar_tempos[4] = Some(90);
                model.set_timeline(timeline);
            }),
            ("length", |model, _| {
                let mut timeline = model.song().transport.timeline.clone();
                timeline.bar_lengths[4] = 12;
                model.set_timeline(timeline);
            }),
            ("colour", |model, uid| {
                model.set_colour(uid, 4, Some(crate::Colour::Red));
            }),
            ("bar mute", |model, uid| {
                model.set_bar_mute(uid, 4..=4, true);
            }),
            ("loop", |model, _| {
                let looping = model.song().transport.looping;
                model.set_loop(Loop {
                    on: !looping.on,
                    ..looping
                });
            }),
            ("sequence", |model, uid| {
                model.set_sequences(uid, Vec::new());
            }),
            ("module added", |model, _| {
                model.add(ModuleState::new("probe-effect").unwrap(), "Effect");
            }),
            ("removal", |model, uid| model.remove(uid)),
            ("send", |model, uid| {
                let effect = model.add(ModuleState::new("probe-effect").unwrap(), "Effect");
                model.mark_saved(model.save_point());
                model.set_send(uid, 0, Some(send_to(effect))).unwrap();
            }),
            ("mute", |model, uid| {
                model.set_strip(StripId::Node(uid), StripControl::Mute(true));
            }),
            ("solo", |model, uid| model.set_solo(uid, true)),
            ("parameter", |model, uid| model.set_param(uid, 0, 0.25)),
            ("learned", |model, uid| {
                let learned = LearnedControl {
                    port: None,
                    channel: None,
                    controller: 7,
                    control: Control::Volume,
                };
                model.set_learned(StripId::Node(uid), Control::Volume, Some(learned));
            }),
            ("info", |model, _| {
                let mut info = model.song().info.clone();
                info.author = "A".to_owned();
                model.set_info(info);
            }),
            ("Beatrice step", |model, _| {
                let step = crate::Step {
                    key: 7,
                    minor: true,
                    octave: false,
                };
                model.set_beatrice_step(0, 1, step);
            }),
            ("follow", |model, uid| model.set_follow(uid, true)),
            ("sample created", |model, _| {
                model.create_sample("Take", data(0.5, 10));
            }),
            ("sample exported", |model, _| {
                let id = model.create_sample("Take", data(0.5, 10));
                let dir = crate::writing::tests::TempDir::new();
                model.mark_saved(model.save_point());
                model.export_sample(id, &dir.0.join("Take.wav")).unwrap();
            }),
            ("sample located", |model, _| {
                let id = model.create_sample("Take", data(0.5, 10));
                let dir = crate::writing::tests::TempDir::new();
                let path = dir.0.join("Take.wav");
                crate::samples::tests::write_sample(&path, 0.25, 10);
                model.mark_saved(model.save_point());
                model.locate_sample(id, &path, cleo_formats::read_sample(&path).unwrap());
            }),
            ("sample deleted", |model, _| {
                let id = model.create_sample("Take", data(0.5, 10));
                model.mark_saved(model.save_point());
                model.delete_sample(id);
            }),
        ];
        for (name, edit) in edits {
            let (mut model, uid) = probe_model();
            edit(&mut model, uid);
            assert!(model.modified(), "{name}");
            model.mark_saved(model.save_point());
            assert!(!model.modified(), "{name} saved");
        }
    }

    #[test]
    fn a_recording_marks_modified() {
        let (song, _) = song(100);
        let (mut model, mut engine) = Model::new(song, setup());
        model.remote().send(Command::Play);
        run(&mut model, &mut engine, BAR);
        model.drain_recorded();
        assert!(!model.modified(), "played without recording");
        record(&mut model);
        run(&mut model, &mut engine, BAR);
        model.drain_recorded();
        assert!(model.modified());
    }

    #[test]
    fn recording_take_grows_by_every_block() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("memoria").unwrap(), "Memoria");
        song.track_mut(uid).inputs = [vec![0], vec![1]];
        let setup = EngineSetup {
            driver_inputs: 2,
            ..setup()
        };
        let (mut model, mut engine) = Model::new(song, setup);
        model.set_param(uid, MemoriaState::REC, 1.0);
        model.remote().send(Command::Play);
        let frames = 3 * BAR / 4;
        let left: Vec<f32> = (0..frames).map(|i| (i % 101) as f32 / 100.0).collect();
        let right: Vec<f32> = left.iter().map(|x| -x).collect();
        engine.process(&[&left, &right], &mut [], frames, std::time::Instant::now());
        let sent = frames / TAKE_BLOCK * TAKE_BLOCK;
        let waited = std::time::Instant::now();
        loop {
            model.drain_takes();
            let grown = model
                .recording(uid)
                .map_or(0, |take| take.overview.frames());
            if grown == sent {
                break;
            }
            assert!(waited.elapsed().as_secs() < 10, "every block arrives");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let take = model.recording(uid).unwrap();
        let mut whole = Overview::default();
        whole.push(&[&left[..sent], &right[..sent]], |x| x);
        assert_eq!(take.overview, whole);
        assert_eq!(take.sixteenths(), 0..9, "frame 8191 is in sixteenth 8");
        model.remote().send(Command::Stop);
        run(&mut model, &mut engine, RENDER_BLOCK);
        while model.song().samples.is_empty() {
            model.drain_takes();
            assert!(waited.elapsed().as_secs() < 10, "the take arrives");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(model.recording(uid).is_none(), "the take is a sample now");
    }

    #[test]
    fn take_is_float_and_unclipped() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("memoria").unwrap(), "Memoria");
        song.track_mut(uid).inputs = [vec![0], vec![1]];
        let setup = EngineSetup {
            driver_inputs: 2,
            ..setup()
        };
        let (mut model, mut engine) = Model::new(song, setup);
        model.set_param(uid, MemoriaState::REC, 1.0);
        model.remote().send(Command::Play);
        // 1.5 s, under the pool's 2 s, so the writer need not keep up; peaking at +6 dBFS, in
        // steps no 16-bit sample holds.
        let frames = 3 * BAR / 4;
        let left: Vec<f32> = (0..frames)
            .map(|i| (i % 1001) as f32 / 400.0 - 0.5)
            .collect();
        let right: Vec<f32> = left.iter().map(|x| -x).collect();
        let now = std::time::Instant::now();
        engine.process(&[&left, &right], &mut [], frames, now);
        model.remote().send(Command::Stop);
        run(&mut model, &mut engine, RENDER_BLOCK);
        let waited = std::time::Instant::now();
        while model.song().samples.is_empty() {
            assert!(model.drain_takes().is_empty(), "the pool holds the take");
            assert!(waited.elapsed().as_secs() < 10, "the take arrives");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let track = model.song().track(uid);
        assert_eq!(
            track.module.params()[MemoriaState::REC],
            0.0,
            "Rec goes off"
        );
        let ModuleState::Memoria(state) = &track.module else {
            unreachable!("the track is Memoria's");
        };
        let (&id, &steps) = state.takes.first_key_value().expect("one take");
        assert_eq!(steps, 12);
        assert_eq!(
            state.score[&0][11],
            Some(MemoriaEntry { take: id, step: 11 })
        );
        let sample = &model.song().samples[&id];
        assert_eq!(sample.name, "Memoria");
        let planes = Samples::F32([left.into(), right.into()].into());
        let recorded = SampleData::new(FS, Depth::Float, planes);
        assert_eq!(*sample.data, recorded);
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut model.song().clone(), SaveMode::Include).unwrap();
        let (opened, _) = crate::open_song(&path).unwrap();
        assert_eq!(
            *opened.samples[&id].data, recorded,
            "the saved WAV is float"
        );
    }

    #[test]
    fn recorded_scratch_is_kept_by_the_song() {
        let mut song = Song::new(120);
        // A ramp: the output tells where the record stands.
        let ramp: Vec<f32> = (0..8000).map(|i| i as f32 / 8000.0).collect();
        let planes = Samples::F32([ramp.into()].into());
        let id = song.create_sample("Ramp", SampleData::new(FS, Depth::Float, planes));
        let state = ron::from_str(&format!("(decks: (Some({id}), None))")).unwrap();
        let uid = song.add(ModuleState::Fortuna(state), "Fortuna");
        let (mut model, mut engine) = Model::new(song, setup());
        model.set_param(uid, FortunaState::MOTOR, 0.0);
        let edit = FortunaState::hand(0, Some(0.25));
        model.remote().send(Command::Edit { node: uid, edit });
        record(&mut model);
        run(&mut model, &mut engine, BAR);
        model.remote().send(Command::Stop);
        run(&mut model, &mut engine, RENDER_BLOCK);
        model.drain_takes();
        assert!(model.modified());
        let module = model.song().track(uid).module.clone();
        let ModuleState::Fortuna(state) = &module else {
            unreachable!("the track is Fortuna's");
        };
        let held = state.score().left[&0][0];
        assert!(held > 0.0, "the hand turned the record");
        assert_eq!(
            state.score().left[&0],
            vec![held; cleo_modules::FORTUNA_ENTRIES],
            "every entry of the bar the hand held"
        );
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut model.song().clone(), SaveMode::Include).unwrap();
        let (opened, _) = crate::open_song(&path).unwrap();
        assert_eq!(opened.track(uid).module, module);
        let left = played(opened, StripId::Node(uid));
        // By bar 0's end the record has come to the held position; the centred pan and
        // crossfader each give 1/√2.
        let expected = (held / 8000.0) as f32 * volume_gain(100) * 0.5;
        assert!(
            (left[BAR - 1] - expected).abs() < 1e-3,
            "{} against {expected}",
            left[BAR - 1]
        );
    }

    #[test]
    fn deck_without_sample_after_load_is_empty_and_silent() {
        let mut song = Song::new(120);
        let tone: Vec<f32> = (0..8000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let planes = Samples::F32([tone.into()].into());
        let id = song.create_sample("Tone", SampleData::new(FS, Depth::Float, planes));
        let uid = song.add(ModuleState::new("fortuna").unwrap(), "Fortuna");
        let (mut model, mut engine) = Model::new(song, setup());
        let strip = StripId::Node(uid);
        let silent = |left: &[f32]| left.iter().all(|&x| x == 0.0);
        model.load_deck(uid, 1, id);
        assert_eq!(model.undo_name().unwrap().key, undo::LOAD_RIGHT_DECK);
        let loaded = play(&mut model, &mut engine, strip);
        assert!(!silent(&loaded), "the loaded deck sounds without a rebuild");
        assert_eq!(loaded, played(model.song().clone(), strip));
        model.undo();
        assert!(silent(&play(&mut model, &mut engine, strip)), "undone");
        model.redo();
        assert_eq!(play(&mut model, &mut engine, strip), loaded, "redone");
        model.undo();
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut model.song().clone(), SaveMode::Include).unwrap();
        let (opened, _) = crate::open_song(&path).unwrap();
        let ModuleState::Fortuna(state) = &opened.track(uid).module else {
            unreachable!("the track is Fortuna's");
        };
        assert_eq!(state.decks(), [None, None]);
        assert!(silent(&played(opened, strip)), "the opened song's deck");
    }

    #[test]
    fn song_keeps_motors_and_crossfader() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("fortuna").unwrap(), "Fortuna");
        let (mut model, _engine) = Model::new(song, setup());
        model.set_param(uid, FortunaState::MOTOR, 0.0);
        model.set_param(uid, FortunaState::CROSSFADER, 0.3);
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut model.song().clone(), SaveMode::Include).unwrap();
        let (opened, _) = crate::open_song(&path).unwrap();
        let (mut loaded, mut engine) = Model::new(opened, setup());
        run(&mut loaded, &mut engine, RENDER_BLOCK);
        let values = loaded.values(StripId::Node(uid)).unwrap();
        for (index, value) in [
            (FortunaState::MOTOR, 0.0),
            (FortunaState::MOTOR + 1, 1.0),
            (FortunaState::CROSSFADER, 0.3),
        ] {
            assert_eq!(
                loaded.song().track(uid).module.params()[index],
                value,
                "{index}"
            );
            assert_eq!(values.param(index), value, "the engine has {index}");
        }
    }

    #[test]
    fn steps_sample_joins_the_takes_parts_and_silence() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("memoria").unwrap(), "Voice");
        let left: Vec<f32> = (0..8).map(|i| i as f32).collect();
        let right: Vec<f32> = left.iter().map(|x| -x).collect();
        let planes = Samples::F32([left.into(), right.into()].into());
        let stereo = song.create_sample("Stereo", SampleData::new(FS, Depth::Float, planes));
        let mono = Samples::I16 {
            channels: [(0..16).collect::<Vec<i16>>().into()].into(),
            scale: 0.5,
        };
        let mono = song.create_sample("Mono", SampleData::new(44100.0, Depth::Int(16), mono));
        let ModuleState::Memoria(state) = &mut song.track_mut(uid).module else {
            unreachable!("added above");
        };
        let entries = [
            Some(MemoriaEntry {
                take: stereo,
                step: 1,
            }),
            None,
            Some(MemoriaEntry {
                take: mono,
                step: 0,
            }),
        ];
        let takes = BTreeMap::from([(stereo, 4), (mono, 2)]);
        state.write_steps(16, &entries, &takes);
        let (mut model, _engine) = Model::new(song, setup());
        assert_eq!(model.steps_sample(uid, 17..18), None, "an empty step alone");
        let id = model.steps_sample(uid, 16..19).expect("a sample");
        let sample = &model.song().samples[&id];
        assert_eq!(sample.name, "Voice");
        let halves: Vec<f32> = (0..8).map(|x| x as f32 * 0.5).collect();
        let left = [&[2.0, 3.0, 0.0, 0.0][..], &halves].concat();
        let right = [&[-2.0, -3.0, 0.0, 0.0][..], &halves].concat();
        let planes = Samples::F32([left.into(), right.into()].into());
        let joined = SampleData::new(FS, Depth::Float, planes);
        assert_eq!(
            *sample.data, joined,
            "at the first take's rate, a step of silence"
        );
        assert_eq!(sample.file_settings.steps, Some(3.0));
        let tempo = 15.0 * 3.0 * FS / 12.0;
        assert_eq!(sample.file_settings.tempo_bpm, Some(tempo as f32));
    }

    #[test]
    fn redo_of_cut_after_moving_selection_restores_its_steps() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("memoria").unwrap(), "Memoria");
        let (mut model, _engine) = Model::new(song, setup());
        let ModuleState::Memoria(state) = &mut model.song.track_mut(uid).module else {
            unreachable!("added above");
        };
        state.place_take(7, 0, 8);
        let score = |model: &Model| {
            let ModuleState::Memoria(state) = &model.song().track(uid).module else {
                unreachable!("added above");
            };
            (state.steps(0..40).0, state.takes.clone())
        };
        let placed = score(&model);
        model.set_owner(Some(Owner::Takes(uid)));
        model.cut_steps(uid, 2..4);
        let cut = score(&model);
        assert_eq!(cut.0[2..4], [None, None]);
        // The selection moves before the undo and redo: they act on the steps cut.
        let pasted = model.paste_steps(uid, 30);
        assert_eq!(pasted, Some(30..32));
        let both = score(&model);
        assert_eq!(both.0[30..32], placed.0[2..4], "pasted where asked");
        model.delete_steps(uid, 0..8);
        assert_eq!(score(&model).0[..8], [None; 8]);
        assert_eq!(score(&model).1.len(), 1, "the pasted steps keep the take");
        model.delete_steps(uid, 30..32);
        assert!(
            score(&model).1.is_empty(),
            "a take no step names is forgotten"
        );
        model.undo();
        model.undo();
        assert_eq!(score(&model), both);
        model.undo();
        assert_eq!(score(&model), cut);
        model.undo();
        assert_eq!(score(&model), placed);
        model.redo();
        assert_eq!(score(&model), cut, "the cut's steps");
        model.redo();
        assert_eq!(score(&model), both, "the paste's steps");
        assert_eq!(model.undo_name().map(|name| name.key), Some(undo::PASTE));
    }
}
