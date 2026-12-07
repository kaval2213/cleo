//! `song.ron`: the song as text, the same text for the same song, read leniently.
//!
//! The file's types mirror `Song` field by field. `ron::Value` keeps no enum variant's name, so
//! the reader, which parses to a `Value` first, finds enums written as names (`"volume"`).

use crate::Error;
use crate::samples::{Sample, Settings, Stored};
use crate::song::{
    Beatrice, Colour, Info, LearnedControl, Loop, Master, Preset, PresetId, Routing, Song, Step,
    Track, Transport,
};
use cleo_engine::{
    BARS, Band, Control, Lane, NodeId, SendSettings, SeqEvent, SeqKind, Sequence, StripId,
    StripSettings, TEMPO, Timeline,
};
use cleo_module::{Midi, ModuleType};
use cleo_modules::{MemoriaState, ModuleState, PATTERNS};
use ron::Value;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::path::Path;

const FORMAT: &str = "cleo-song";
/// The version this build writes and the newest it reads.
const VERSION: u32 = 1;
const SIXTEENTHS: usize = 16;
/// A lane's sixteenth without an entry.
const EMPTY: i16 = -1;
const PARAM: &str = "param:";
const FACTORY: &str = "factory:";
const USER: &str = "user:";
const STRIP_CONTROLS: [(Control, &str); 9] = [
    (Control::Volume, "volume"),
    (Control::Pan, "pan"),
    (Control::Send(0), "send-1"),
    (Control::Send(1), "send-2"),
    (Control::Send(2), "send-3"),
    (Control::Band(Band::Bass), "bass"),
    (Control::Band(Band::Medium), "medium"),
    (Control::Band(Band::Treble), "treble"),
    (Control::MediumFrequency, "medium-frequency"),
];
const COLOURS: [(Colour, &str); 5] = [
    (Colour::Blue, "blue"),
    (Colour::Red, "red"),
    (Colour::Green, "green"),
    (Colour::Yellow, "yellow"),
    (Colour::Purple, "purple"),
];

/// `S` is a track's module state: `StateOut` written, `StateIn` read.
#[derive(Serialize, Deserialize)]
#[serde(default, bound(deserialize = "S: Deserialize<'de> + Default"))]
struct SongFile<S> {
    format: String,
    version: u32,
    info: InfoFile,
    transport: TransportFile,
    bars: BTreeMap<u16, BarFile>,
    tracks: Vec<TrackFile<S>>,
    beatrice: BeatriceFile,
    master: MasterFile,
    samples: BTreeMap<u32, SampleFile>,
    routing: RoutingFile,
}

impl<S> Default for SongFile<S> {
    fn default() -> Self {
        Self {
            format: String::new(),
            version: VERSION,
            info: InfoFile::default(),
            transport: TransportFile::default(),
            bars: BTreeMap::new(),
            tracks: Vec::new(),
            beatrice: BeatriceFile::default(),
            master: MasterFile::default(),
            samples: BTreeMap::new(),
            routing: RoutingFile::default(),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct InfoFile {
    name: String,
    comment: String,
    style: String,
    author: String,
    author_info: String,
    email: String,
    website: String,
    year: String,
    /// The picture's entry in the song's archive.
    picture: Option<String>,
}

/// One of `entry` (audio in the song) and `path` (the user's file); neither for a broken
/// sample whose audio the song lacked.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SampleFile {
    name: String,
    settings: Settings,
    /// The song keeps them for audio in the song, which carries no `acid` chunk.
    file_settings: Settings,
    entry: Option<String>,
    path: Option<String>,
    relative: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct TransportFile {
    tempo: u16,
    shuffle: u8,
    looping: LoopFile,
}

impl Default for TransportFile {
    fn default() -> Self {
        Self::from(&Song::new(Timeline::default().tempo).transport)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LoopFile {
    on: bool,
    start: u16,
    end: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct BarFile {
    length: u8,
    tempo: Option<u16>,
}

impl Default for BarFile {
    fn default() -> Self {
        Self {
            length: Timeline::default().bar_lengths[0],
            tempo: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default, bound(deserialize = "S: Deserialize<'de> + Default"))]
struct TrackFile<S> {
    uid: u32,
    name: String,
    module: String,
    strip: StripFile<TrackStrip>,
    solo: bool,
    sends: Vec<Option<SendFile>>,
    channel: Option<u8>,
    inputs: [Vec<usize>; 2],
    learned: Vec<LearnedFile>,
    colours: BTreeMap<u16, String>,
    /// The muted bars.
    mute_score: BTreeSet<u16>,
    lanes: Lanes,
    pattern_score: BTreeMap<u16, u8>,
    pattern: u8,
    sequences: Vec<SequenceFile>,
    presets: Vec<PresetFile>,
    /// `factory:` or `user:` and its index.
    preset: Option<String>,
    /// Per pattern its linked preset, named as `preset`.
    pattern_presets: BTreeMap<u8, String>,
    follow: bool,
    state: S,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct PresetFile {
    name: String,
    values: BTreeMap<String, f32>,
    group: Option<String>,
}

/// `Song::add`'s track, of no module.
impl<S: Default> Default for TrackFile<S> {
    fn default() -> Self {
        Self {
            uid: 0,
            name: String::new(),
            module: String::new(),
            strip: StripFile::default(),
            solo: false,
            sends: Vec::new(),
            channel: None,
            inputs: [Vec::new(), Vec::new()],
            learned: Vec::new(),
            colours: BTreeMap::new(),
            mute_score: BTreeSet::new(),
            lanes: Lanes::new(),
            pattern_score: BTreeMap::new(),
            pattern: 0,
            sequences: Vec::new(),
            presets: Vec::new(),
            preset: None,
            pattern_presets: BTreeMap::new(),
            follow: false,
            state: S::default(),
        }
    }
}

/// By control name, then by bar: 16 values a bar, `EMPTY` without an entry.
type Lanes = BTreeMap<String, BTreeMap<u16, Vec<i16>>>;

/// A track's or the master's strip, each with its own defaults.
#[derive(Serialize, Deserialize)]
#[serde(default, bound = "K: StripDefaults")]
struct StripFile<K> {
    volume: u8,
    pan: u8,
    muted: bool,
    equaliser: bool,
    bands: [u8; 3],
    medium_frequency: u8,
    #[serde(skip)]
    defaults: PhantomData<K>,
}

trait StripDefaults {
    fn settings() -> StripSettings;
}

struct TrackStrip;
struct MasterStrip;

impl StripDefaults for TrackStrip {
    fn settings() -> StripSettings {
        StripSettings::default()
    }
}

impl StripDefaults for MasterStrip {
    fn settings() -> StripSettings {
        Song::new(Timeline::default().tempo).master.strip
    }
}

impl<K: StripDefaults> Default for StripFile<K> {
    fn default() -> Self {
        Self::from(K::settings())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SendFile {
    effect: u32,
    pre: bool,
    level: u8,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LearnedFile {
    /// The MIDI input's name, `None` for any.
    port: Option<String>,
    channel: Option<u8>,
    controller: u8,
    control: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct SequenceFile {
    first_bar: u16,
    bars: u16,
    /// Ticks a quarter.
    resolution: u16,
    /// Tick, length, key, velocity, channel.
    notes: Vec<(u32, u32, u8, u8, u8)>,
    /// Tick and the message's bytes.
    messages: Vec<(u32, Vec<u8>)>,
}

impl Default for SequenceFile {
    fn default() -> Self {
        Self {
            first_bar: 0,
            bars: 1,
            resolution: 96,
            notes: Vec::new(),
            messages: Vec::new(),
        }
    }
}

/// A module's parameters by `ParamDesc` id and its own data.
#[derive(Serialize)]
struct StateOut<'a> {
    params: BTreeMap<&'static str, f32>,
    data: &'a ModuleState,
}

#[derive(Deserialize)]
#[serde(default)]
struct StateIn {
    params: BTreeMap<String, f32>,
    data: Value,
}

impl Default for StateIn {
    fn default() -> Self {
        Self {
            params: BTreeMap::new(),
            data: Value::Unit,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct BeatriceFile {
    /// The patterns that differ from C major's, eight steps of key, minor and octave.
    patterns: BTreeMap<u8, Vec<(u8, bool, bool)>>,
    score: BTreeMap<u16, u8>,
    pattern: u8,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct MasterFile {
    strip: StripFile<MasterStrip>,
    lanes: Lanes,
    learned: Vec<LearnedFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct RoutingFile {
    outputs: BTreeMap<usize, OutputFile>,
    input_gains: BTreeMap<usize, f32>,
}

impl Default for RoutingFile {
    fn default() -> Self {
        Self::from(&Song::new(Timeline::default().tempo).routing)
    }
}

/// A driver output's source: a track's strip or, `None`, the master's, and its channel.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct OutputFile {
    track: Option<u32>,
    channel: usize,
}

/// `picture.<png|jpg|gif>` by the picture's content.
pub(crate) fn picture_entry(picture: &[u8]) -> String {
    let extension = if picture.starts_with(b"\x89PNG") {
        "png"
    } else if picture.starts_with(b"GIF8") {
        "gif"
    } else {
        // The UI sets only PNG, JPEG or GIF pictures.
        "jpg"
    };
    format!("picture.{extension}")
}

/// The song's `song.ron` with its samples where `stored` says, ending in a new line.
pub(crate) fn song_to_ron(song: &Song, stored: &BTreeMap<u32, Stored>) -> String {
    let timeline = &song.transport.timeline;
    let bars = (0..BARS)
        .filter(|&bar| {
            (timeline.bar_lengths[bar] != BarFile::default().length)
                || timeline.bar_tempos[bar].is_some()
        })
        .map(|bar| {
            let file = BarFile {
                length: timeline.bar_lengths[bar],
                tempo: timeline.bar_tempos[bar],
            };
            (bar as u16, file)
        })
        .collect();
    let file = SongFile {
        format: FORMAT.to_owned(),
        version: VERSION,
        info: InfoFile::from(&song.info),
        transport: TransportFile::from(&song.transport),
        bars,
        tracks: song.tracks.iter().map(track_file).collect(),
        beatrice: BeatriceFile::from(&song.beatrice),
        master: MasterFile {
            strip: StripFile::from(song.master.strip),
            lanes: lanes_file(&song.master.lanes, None),
            learned: (song.master.learned.iter())
                .map(|learned| learned_file(learned, None))
                .collect(),
        },
        samples: (song.samples.iter())
            .map(|(id, sample)| {
                let (entry, path, relative) = match &stored[id] {
                    Stored::Entry(entry) => (Some(entry.clone()), None, None),
                    Stored::File { path, relative } => (None, Some(path.clone()), relative.clone()),
                    Stored::Nothing => (None, None, None),
                };
                let file = SampleFile {
                    name: sample.name.clone(),
                    settings: sample.settings,
                    file_settings: sample.file_settings,
                    entry,
                    path,
                    relative,
                };
                (*id, file)
            })
            .collect(),
        routing: RoutingFile::from(&song.routing),
    };
    to_ron(&file)
}

/// The pretty form every Cleo RON file is written in, ending in a new line.
pub(crate) fn to_ron(file: &impl Serialize) -> String {
    let config = ron::ser::PrettyConfig::new()
        .compact_arrays(true)
        .new_line("\n");
    let mut text =
        ron::ser::to_string_pretty(file, config).expect("Cleo's file types serialise to RON");
    text.push('\n');
    text
}

/// `text` parsed as a Cleo RON file of `format` and its version, which is at most `newest`
/// (a missing one reads as `newest`); `other_format` is the error for any other file.
pub(crate) fn parse(
    path: &Path,
    text: &str,
    format: &str,
    newest: u32,
    other_format: impl FnOnce() -> Error,
) -> Result<(Value, u32), Error> {
    let damaged = |reason: String| Error::Damaged {
        path: path.to_owned(),
        reason,
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: Value = ron::from_str(text).map_err(|error| damaged(error.to_string()))?;
    let field = |name: &str| match &value {
        Value::Map(map) => map.get(&Value::String(name.to_owned())),
        _ => None,
    };
    if field("format") != Some(&Value::String(format.to_owned())) {
        return Err(other_format());
    }
    let version = match field("version") {
        Some(version) => {
            u32::deserialize(version.clone()).map_err(|error| damaged(error.to_string()))?
        }
        None => newest,
    };
    if version > newest {
        return Err(Error::NewerVersion {
            path: path.to_owned(),
            found: version,
            supported: newest,
        });
    }
    Ok((value, version))
}

/// The song in `text` and the ids of the modules it skipped, which this build does not know.
/// `path` names the file in the errors; `entry` reads an entry of the song's archive by name,
/// `None` when there is none.
pub(crate) fn song_from_ron(
    path: &Path,
    text: &str,
    mut entry: impl FnMut(&str) -> Result<Option<Vec<u8>>, Error>,
) -> Result<(Song, Vec<String>), Error> {
    let damaged = |reason: String| Error::Damaged {
        path: path.to_owned(),
        reason,
    };
    let (value, version) = parse(path, text, FORMAT, VERSION, || Error::NotASong {
        path: path.to_owned(),
    })?;
    let mut file = SongFile::<StateIn>::deserialize(migrate(value, version))
        .map_err(|error| damaged(error.to_string()))?;
    let picture = file.info.picture.clone();
    let samples = std::mem::take(&mut file.samples);
    let (mut song, unknown) = song(file).map_err(|error| damaged(error.to_string()))?;
    if let Some(picture) = picture {
        song.info.picture = entry(&picture)?;
    }
    song.samples = (samples.into_iter())
        .map(|(id, file)| {
            let stored = match (file.entry, file.path) {
                (Some(entry), _) => Stored::Entry(entry),
                (None, Some(path)) => Stored::File {
                    path,
                    relative: file.relative,
                },
                (None, None) => Stored::Nothing,
            };
            let sample = Sample::open(
                path,
                file.name,
                file.settings.clamped(),
                file.file_settings.clamped(),
                stored,
                &mut entry,
            );
            (id, sample)
        })
        .collect();
    Ok((song, unknown))
}

/// A song of an older version brought to `VERSION`, one version at a time.
// shortcut: no older version exists; the first change that raises `VERSION` adds its arm here,
// with a fixture song of the old version in `tests/data/`.
fn migrate(value: Value, _from: u32) -> Value {
    value
}

fn song(file: SongFile<StateIn>) -> Result<(Song, Vec<String>), ron::Error> {
    let mut song = Song::new(file.transport.tempo.clamp(*TEMPO.start(), *TEMPO.end()));
    song.info = Info::from(file.info);
    song.transport.shuffle = file.transport.shuffle.min(100);
    song.transport.looping = Loop {
        on: file.transport.looping.on,
        start: file.transport.looping.start.min(BARS as u16),
        end: file.transport.looping.end.min(BARS as u16),
    };
    let timeline = &mut song.transport.timeline;
    for (bar, values) in file.bars.range(..BARS as u16) {
        timeline.bar_lengths[usize::from(*bar)] = values.length.clamp(1, 16);
        timeline.bar_tempos[usize::from(*bar)] = values
            .tempo
            .map(|tempo| tempo.clamp(*TEMPO.start(), *TEMPO.end()));
    }
    let mut unknown = Vec::new();
    let mut read = Vec::new();
    for mut track in file.tracks {
        let data = match std::mem::replace(&mut track.state.data, Value::Unit) {
            // A state without fields is written `()`, which parses as a unit, not a struct.
            Value::Unit => Value::Map(ron::Map::new()),
            data => data,
        };
        let Some(mut module) = ModuleState::read(&track.module, data)? else {
            unknown.push(track.module);
            continue;
        };
        for (index, desc) in module.module_type().params.iter().enumerate() {
            if let Some(&value) = track.state.params.get(desc.id) {
                module.set_param(index, value);
            }
        }
        // A song never opens armed: a recorder comes only with Rec turned on.
        if let ModuleState::Memoria(_) = module {
            module.set_param(MemoriaState::REC, 0.0);
        }
        let uid = song.add(module, &track.name);
        let wanted = NodeId(track.uid);
        let uid = if song.tracks.iter().any(|other| other.uid == wanted) {
            uid
        } else {
            song.track_mut(uid).uid = wanted;
            wanted
        };
        fill_track(song.track_mut(uid), &track);
        read.push((uid, track.sends));
    }
    // After every module, so that a send may name an effect read after it.
    for (uid, sends) in read {
        for (slot, send) in sends.into_iter().take(3).enumerate() {
            let Some(send) = send else { continue };
            let target = NodeId(send.effect);
            let is_effect = (song.tracks.iter()).any(|track| {
                (track.uid == target)
                    && (track.module.module_type().kind == cleo_module::Kind::Effect)
            });
            if is_effect {
                let send = SendSettings {
                    target,
                    pre: send.pre,
                    level: send.level.min(127),
                };
                // A send closing a loop is dropped.
                let _ = song.set_send(uid, slot, Some(send));
            }
        }
    }
    song.beatrice = Beatrice::from(&file.beatrice);
    song.master = Master {
        strip: StripSettings::from(&file.master.strip),
        lanes: lanes(&file.master.lanes, None),
        learned: learned(&file.master.learned, None),
    };
    song.routing = Routing {
        outputs: (file.routing.outputs.iter())
            .filter_map(|(&output, source)| {
                let strip = match source.track {
                    None => StripId::Master,
                    Some(uid) => {
                        let uid = NodeId(uid);
                        song.tracks.iter().find(|track| track.uid == uid)?;
                        StripId::Node(uid)
                    }
                };
                Some((output, (strip, source.channel.min(1))))
            })
            .collect(),
        input_gains: (file.routing.input_gains.iter())
            .map(|(&input, &gain)| (input, if gain.is_nan() { 1.0 } else { gain.max(0.0) }))
            .collect(),
    };
    Ok((song, unknown))
}

fn fill_track(track: &mut Track, file: &TrackFile<StateIn>) {
    let module = track.module.module_type();
    track.strip = StripSettings::from(&file.strip);
    track.solo = file.solo;
    track.channel = file.channel.map(|channel| channel.min(15));
    track.inputs.clone_from(&file.inputs);
    track.learned = learned(&file.learned, Some(module));
    for (bar, name) in file.colours.range(..BARS as u16) {
        track.colours[usize::from(*bar)] = COLOURS
            .iter()
            .find(|(_, known)| known == name)
            .map(|&(colour, _)| colour);
    }
    for bar in file.mute_score.range(..BARS as u16) {
        track.mute_score[usize::from(*bar)] = true;
    }
    track.lanes = lanes(&file.lanes, Some(module));
    for (bar, pattern) in file.pattern_score.range(..BARS as u16) {
        track.pattern_score[usize::from(*bar)] = Some((*pattern).min(PATTERNS - 1));
    }
    track.pattern = file.pattern.min(PATTERNS - 1);
    track.sequences = file.sequences.iter().map(sequence).collect();
    track.presets = (file.presets.iter())
        .map(|preset| Preset {
            name: preset.name.clone(),
            values: preset.values.clone(),
            group: preset.group.clone(),
        })
        .collect();
    let preset = |name: &str| preset_id(name, module.presets.len(), track.presets.len());
    track.preset = file.preset.as_deref().and_then(preset);
    for (pattern, name) in file.pattern_presets.range(..PATTERNS) {
        track.pattern_presets[usize::from(*pattern)] = preset(name);
    }
    track.follow = file.follow;
}

/// The preset `factory:` or `user:` and an index names, `None` for an index past the presets.
fn preset_id(name: &str, factory: usize, user: usize) -> Option<PresetId> {
    let (index, count, id): (_, _, fn(usize) -> PresetId) =
        if let Some(index) = name.strip_prefix(FACTORY) {
            (index, factory, PresetId::Factory)
        } else {
            (name.strip_prefix(USER)?, user, PresetId::User)
        };
    index.parse().ok().filter(|&index| index < count).map(id)
}

fn preset_name(preset: PresetId) -> String {
    match preset {
        PresetId::Factory(index) => format!("{FACTORY}{index}"),
        PresetId::User(index) => format!("{USER}{index}"),
    }
}

fn track_file(track: &Track) -> TrackFile<StateOut<'_>> {
    let module = track.module.module_type();
    let bars = |values: &[bool]| -> BTreeSet<u16> {
        (0..BARS)
            .filter(|&bar| values[bar])
            .map(|bar| bar as u16)
            .collect()
    };
    TrackFile {
        uid: track.uid.0,
        name: track.name.clone(),
        module: module.id.to_owned(),
        strip: StripFile::from(track.strip),
        solo: track.solo,
        sends: (track.sends.iter())
            .map(|send| {
                send.map(|send| SendFile {
                    effect: send.target.0,
                    pre: send.pre,
                    level: send.level,
                })
            })
            .collect(),
        channel: track.channel,
        inputs: track.inputs.clone(),
        learned: (track.learned.iter())
            .map(|learned| learned_file(learned, Some(module)))
            .collect(),
        colours: (track.colours.iter().enumerate())
            .filter_map(|(bar, colour)| Some((bar as u16, colour_name(*colour)?.to_owned())))
            .collect(),
        mute_score: bars(&track.mute_score[..]),
        lanes: lanes_file(&track.lanes, Some(module)),
        pattern_score: (track.pattern_score.iter().enumerate())
            .filter_map(|(bar, pattern)| Some((bar as u16, (*pattern)?)))
            .collect(),
        pattern: track.pattern,
        sequences: track.sequences.iter().map(sequence_file).collect(),
        presets: (track.presets.iter())
            .map(|preset| PresetFile {
                name: preset.name.clone(),
                values: preset.values.clone(),
                group: preset.group.clone(),
            })
            .collect(),
        preset: track.preset.map(preset_name),
        pattern_presets: (0..PATTERNS)
            .zip(track.pattern_presets.iter())
            .filter_map(|(pattern, preset)| Some((pattern, preset_name((*preset)?))))
            .collect(),
        follow: track.follow,
        state: StateOut {
            params: (module.params.iter())
                .map(|desc| desc.id)
                .zip(track.module.params().iter().copied())
                .collect(),
            data: &track.module,
        },
    }
}

fn colour_name(colour: Option<Colour>) -> Option<&'static str> {
    let colour = colour?;
    COLOURS
        .iter()
        .find(|&&(known, _)| known == colour)
        .map(|&(_, name)| name)
}

/// A strip control by its name, a parameter of `module` as `param:` and its id.
fn control_name(control: Control, module: Option<&ModuleType>) -> String {
    if let Control::Param(index) = control {
        let module = module.expect("only a module's lanes and controls name its parameters");
        return format!("{PARAM}{}", module.params[usize::from(index)].id);
    }
    let (_, name) = STRIP_CONTROLS
        .iter()
        .find(|&&(known, _)| known == control)
        .expect("every strip control has a name");
    (*name).to_owned()
}

/// `None` for a name no control of the strip or of `module` has.
fn control(name: &str, module: Option<&ModuleType>) -> Option<Control> {
    if let Some(id) = name.strip_prefix(PARAM) {
        let index = module?.params.iter().position(|desc| desc.id == id)?;
        return Some(Control::Param(index as u16));
    }
    STRIP_CONTROLS
        .iter()
        .find(|&&(_, known)| known == name)
        .map(|&(control, _)| control)
}

fn lanes_file(lanes: &[(Control, Box<Lane>)], module: Option<&ModuleType>) -> Lanes {
    lanes
        .iter()
        .filter_map(|(control, lane)| {
            let bars: BTreeMap<u16, Vec<i16>> = lane
                .chunks(SIXTEENTHS)
                .enumerate()
                .filter(|(_, bar)| bar.iter().any(Option::is_some))
                .map(|(bar, values)| {
                    let values = values.iter().map(|value| value.map_or(EMPTY, i16::from));
                    (bar as u16, values.collect())
                })
                .collect();
            (!bars.is_empty()).then(|| (control_name(*control, module), bars))
        })
        .collect()
}

/// A lane of an unknown control, and one without entries, is dropped.
fn lanes(file: &Lanes, module: Option<&ModuleType>) -> Vec<(Control, Box<Lane>)> {
    file.iter()
        .filter_map(|(name, bars)| {
            let control = control(name, module)?;
            let mut lane = Box::new([None; BARS * SIXTEENTHS]);
            for (bar, values) in bars.range(..BARS as u16) {
                let start = usize::from(*bar) * SIXTEENTHS;
                for (entry, &value) in lane[start..start + SIXTEENTHS].iter_mut().zip(values) {
                    *entry = u8::try_from(value).ok().map(|value| value.min(127));
                }
            }
            lane.iter().any(Option::is_some).then_some((control, lane))
        })
        .collect()
}

fn learned_file(learned: &LearnedControl, module: Option<&ModuleType>) -> LearnedFile {
    LearnedFile {
        port: learned.port.clone(),
        channel: learned.channel,
        controller: learned.controller,
        control: control_name(learned.control, module),
    }
}

/// One of an unknown control is dropped.
fn learned(file: &[LearnedFile], module: Option<&ModuleType>) -> Vec<LearnedControl> {
    file.iter()
        .filter_map(|learned| {
            Some(LearnedControl {
                port: learned.port.clone(),
                channel: learned.channel.map(|channel| channel.min(15)),
                controller: learned.controller.min(127),
                control: control(&learned.control, module)?,
            })
        })
        .collect()
}

fn sequence_file(sequence: &Sequence) -> SequenceFile {
    let mut file = SequenceFile {
        first_bar: sequence.first_bar(),
        bars: sequence.bars(),
        resolution: sequence.resolution(),
        notes: Vec::new(),
        messages: Vec::new(),
    };
    for event in sequence.events() {
        match event.kind {
            SeqKind::Note {
                channel,
                key,
                velocity,
                length,
            } => file
                .notes
                .push((event.tick, length, key, velocity, channel)),
            SeqKind::Midi(midi) => file.messages.push((event.tick, midi.bytes().to_vec())),
        }
    }
    file
}

/// A message that is not a channel message is dropped.
fn sequence(file: &SequenceFile) -> Sequence {
    let notes = file
        .notes
        .iter()
        .map(|&(tick, length, key, velocity, channel)| SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel: channel.min(15),
                key: key.min(127),
                velocity: velocity.min(127),
                length,
            },
        });
    let messages = file.messages.iter().filter_map(|(tick, bytes)| {
        Some(SeqEvent {
            tick: *tick,
            kind: SeqKind::Midi(Midi::decode(bytes)?),
        })
    });
    Sequence::new(
        file.first_bar.min(BARS as u16 - 1),
        file.bars,
        file.resolution,
        notes.chain(messages).collect(),
    )
}

impl From<&Info> for InfoFile {
    fn from(info: &Info) -> Self {
        Self {
            name: info.name.clone(),
            comment: info.comment.clone(),
            style: info.style.clone(),
            author: info.author.clone(),
            author_info: info.author_info.clone(),
            email: info.email.clone(),
            website: info.website.clone(),
            year: info.year.clone(),
            picture: info.picture.as_deref().map(picture_entry),
        }
    }
}

impl From<InfoFile> for Info {
    fn from(file: InfoFile) -> Self {
        Self {
            name: file.name,
            comment: file.comment,
            style: file.style,
            author: file.author,
            author_info: file.author_info,
            email: file.email,
            website: file.website,
            year: file.year,
            picture: None,
        }
    }
}

impl From<&Transport> for TransportFile {
    fn from(transport: &Transport) -> Self {
        Self {
            tempo: transport.timeline.tempo,
            shuffle: transport.shuffle,
            looping: LoopFile {
                on: transport.looping.on,
                start: transport.looping.start,
                end: transport.looping.end,
            },
        }
    }
}

impl<K> From<StripSettings> for StripFile<K> {
    fn from(strip: StripSettings) -> Self {
        Self {
            volume: strip.volume,
            pan: strip.pan,
            muted: strip.muted,
            equaliser: strip.equaliser,
            bands: strip.bands,
            medium_frequency: strip.medium_frequency,
            defaults: PhantomData,
        }
    }
}

impl<K> From<&StripFile<K>> for StripSettings {
    fn from(file: &StripFile<K>) -> Self {
        Self {
            volume: file.volume.min(127),
            pan: file.pan.min(127),
            muted: file.muted,
            equaliser: file.equaliser,
            bands: file.bands.map(|band| band.min(127)),
            medium_frequency: file.medium_frequency.min(127),
        }
    }
}

impl From<&Beatrice> for BeatriceFile {
    fn from(beatrice: &Beatrice) -> Self {
        Self {
            patterns: (beatrice.patterns.iter().enumerate())
                .filter(|(_, steps)| **steps != [Step::default(); 8])
                .map(|(index, steps)| {
                    let steps = steps.iter().map(|step| (step.key, step.minor, step.octave));
                    (index as u8, steps.collect())
                })
                .collect(),
            score: (beatrice.score.iter().enumerate())
                .filter_map(|(bar, pattern)| Some((bar as u16, (*pattern)?)))
                .collect(),
            pattern: beatrice.pattern,
        }
    }
}

impl From<&BeatriceFile> for Beatrice {
    fn from(file: &BeatriceFile) -> Self {
        let mut beatrice = Song::new(Timeline::default().tempo).beatrice;
        for (&index, steps) in file.patterns.range(..PATTERNS) {
            let pattern = &mut beatrice.patterns[usize::from(index)];
            for (step, &(key, minor, octave)) in pattern.iter_mut().zip(steps) {
                *step = Step {
                    key: key.min(11),
                    minor,
                    octave,
                };
            }
        }
        for (bar, pattern) in file.score.range(..BARS as u16) {
            beatrice.score[usize::from(*bar)] = Some((*pattern).min(PATTERNS - 1));
        }
        beatrice.pattern = file.pattern.min(PATTERNS - 1);
        beatrice
    }
}

impl From<&Routing> for RoutingFile {
    fn from(routing: &Routing) -> Self {
        Self {
            outputs: (routing.outputs.iter())
                .map(|(&output, &(strip, channel))| {
                    let track = match strip {
                        StripId::Master => None,
                        StripId::Node(uid) => Some(uid.0),
                    };
                    (output, OutputFile { track, channel })
                })
                .collect(),
            input_gains: routing.input_gains.clone(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cleo_modules::{ArmidaChord, ArmidaPattern, ChordMode, LineState, Pattern, ProbeState};

    fn path() -> &'static Path {
        Path::new("test.cleo")
    }

    fn read(text: &str) -> (Song, Vec<String>) {
        song_from_ron(path(), text, |_| Ok(None)).unwrap()
    }

    fn fill_bass(track: &mut Track) {
        track.strip = StripSettings {
            volume: 1,
            pan: 2,
            muted: true,
            equaliser: true,
            bands: [3, 4, 5],
            medium_frequency: 6,
        };
        track.solo = true;
        track.channel = Some(9);
        track.inputs = [vec![0], vec![1, 3]];
        track.learned = vec![
            LearnedControl {
                port: Some("Keystep".to_owned()),
                channel: None,
                controller: 74,
                control: Control::Param(0),
            },
            LearnedControl {
                port: None,
                channel: Some(2),
                controller: 7,
                control: Control::Send(2),
            },
        ];
        track.colours[0] = Some(Colour::Purple);
        track.colours[17] = Some(Colour::Green);
        track.mute_score[4] = true;
        let mut lane = Box::new([None; BARS * SIXTEENTHS]);
        lane[16 * 2 + 5] = Some(127);
        lane[16 * 399 + 15] = Some(0);
        // In the file's order, by name.
        track.lanes = vec![(Control::Pan, lane.clone()), (Control::Param(0), lane)];
        track.pattern_score[1] = Some(5);
        track.pattern_score[2] = Some(0);
        track.pattern = 7;
        track.presets = vec![
            Preset {
                name: "Soft \"pad\"".to_owned(),
                values: BTreeMap::from([("level".to_owned(), 0.2)]),
                group: None,
            },
            Preset {
                name: "Full".to_owned(),
                values: BTreeMap::from([("level".to_owned(), 1.0), ("shape".to_owned(), 1.0)]),
                group: None,
            },
        ];
        track.preset = Some(PresetId::User(1));
        let note = |tick, channel| SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel,
                key: 60,
                velocity: 100,
                length: 48,
            },
        };
        let bend = SeqEvent {
            tick: 10,
            kind: SeqKind::Midi(Midi::PitchBend {
                channel: 3,
                value: 1234,
            }),
        };
        track.sequences = vec![
            Sequence::new(2, 4, 480, vec![note(0, 0), bend, note(96, 9)]),
            Sequence::new(8, 1, 96, Vec::new()),
        ];
    }

    /// Every field of the song off its default.
    pub(crate) fn full_song() -> Song {
        let mut song = Song::new(133);
        song.info = Info {
            name: "Night \"drive\"".to_owned(),
            comment: "two\nlines".to_owned(),
            style: "Acid".to_owned(),
            author: "Ada".to_owned(),
            author_info: "Café".to_owned(),
            email: "ada@example.org".to_owned(),
            website: "https://example.org".to_owned(),
            year: "2026".to_owned(),
            picture: None,
        };
        song.transport.shuffle = 33;
        song.transport.looping = Loop {
            on: true,
            start: 2,
            end: 6,
        };
        song.transport.timeline.bar_tempos[3] = Some(90);
        song.transport.timeline.bar_lengths[3] = 12;
        song.transport.timeline.bar_lengths[399] = 1;
        let effect = song.add(ModuleState::new("probe-effect").unwrap(), "Echo");
        let mut probe = ModuleState::new("probe").unwrap();
        probe.set_param(0, 0.1);
        let Some(Pattern::Probe(mut steps)) = probe.pattern(5) else {
            unreachable!()
        };
        steps[3] = Some(7);
        probe.set_pattern(5, Pattern::Probe(steps));
        let instrument = song.add(probe, "Bass");
        song.track_mut(effect).module.set_param(0, 1.0);
        song.set_send(
            instrument,
            1,
            Some(SendSettings {
                target: effect,
                pre: true,
                level: 90,
            }),
        )
        .unwrap();
        fill_bass(song.track_mut(instrument));
        let mut lane = Box::new([None; BARS * SIXTEENTHS]);
        lane[0] = Some(64);
        song.master.strip.volume = 99;
        song.master.lanes = vec![(Control::MediumFrequency, lane)];
        song.master.learned = vec![LearnedControl {
            port: None,
            channel: None,
            controller: 1,
            control: Control::Volume,
        }];
        song.beatrice.patterns[63][7] = Step {
            key: 9,
            minor: true,
            octave: true,
        };
        song.beatrice.score[0] = Some(63);
        song.beatrice.pattern = 5;
        song.routing.outputs.insert(2, (StripId::Node(effect), 1));
        song.routing.input_gains.insert(1, 0.25);
        song
    }

    #[test]
    fn song_round_trip_gives_the_same_ron() {
        let mut song = full_song();
        // Not in `full_song`: the version 1 fixture has neither.
        song.tracks[1].follow = true;
        song.tracks[1].pattern_presets[7] = Some(PresetId::User(0));
        song.tracks[1].pattern_presets[63] = Some(PresetId::Factory(1));
        let text = song_to_ron(&song, &BTreeMap::new());
        let (read, unknown) = read(&text);
        assert_eq!(unknown, Vec::<String>::new());
        assert_eq!(song_to_ron(&read, &BTreeMap::new()), text);
        assert_eq!(read, song);
        assert!(!text.contains('\r'));
        assert!(text.ends_with(")\n"));
    }

    #[test]
    fn song_recalls_the_selected_preset_unlinked() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("armida").unwrap(), "Chords");
        let track = song.track_mut(uid);
        let chords = ArmidaPattern {
            bars: 2,
            chords: vec![ArmidaChord {
                start: 17,
                length: 3,
                rows: 0b100_1001_0001,
                mode: ChordMode::Custom,
                octave: 3,
                inversion: 1,
                bass: 2,
            }],
        };
        let _ = track.module.set_pattern(0, Pattern::Armida(chords));
        track.module.set_param(0, 0.75);
        let values = BTreeMap::from([(track.module.module_type().params[0].id.to_owned(), 0.75)]);
        track.presets.push(Preset {
            name: "Low".to_owned(),
            values,
            group: Some("bank".to_owned()),
        });
        track.preset = Some(PresetId::User(0));
        assert!(!track.linked());
        let text = song_to_ron(&song, &BTreeMap::new());
        let read = read(&text).0;
        assert_eq!(read, song, "{text}");
        let track = read.track(uid);
        assert_eq!(track.module.params()[0], 0.75);
        assert_eq!(track.preset, Some(PresetId::User(0)));
        assert!(text.contains("rows: [0, 4, 7, 10]"), "{text}");
    }

    #[test]
    fn song_saved_with_rec_on_opens_with_rec_off() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("memoria").unwrap(), "Voice");
        song.track_mut(uid).module.set_param(MemoriaState::REC, 1.0);
        let read = read(&song_to_ron(&song, &BTreeMap::new())).0;
        assert_eq!(read.track(uid).module.params()[MemoriaState::REC], 0.0);
    }

    #[test]
    fn a_song_names_a_factory_preset_by_its_index() {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("astolfo").unwrap(), "Lead");
        let track = song.track_mut(uid);
        for (index, value) in track.preset_values(PresetId::Factory(5)) {
            track.module.set_param(index, value);
        }
        track.preset = Some(PresetId::Factory(5));
        let text = song_to_ron(&song, &BTreeMap::new());
        assert!(text.contains("preset: Some(\"factory:5\")"), "{text}");
        let read = read(&text).0;
        assert_eq!(read, song, "{text}");
        let track = read.track(uid);
        assert_eq!(track.preset_of(PresetId::Factory(5)).name, "Sync lead");
        assert_eq!(track.preset_values(PresetId::Factory(5)).len(), 30);
    }

    #[test]
    fn drum_patterns_and_line_states_are_saved() {
        let mut song = Song::new(120);
        let mut drums = ModuleState::new("probe-drums").unwrap();
        let mut states = [LineState::Normal; 7];
        (states[0], states[2]) = (LineState::Muted, LineState::Solo);
        drums.set_line_states(&states);
        let mut pattern = drums.pattern(3).unwrap();
        let hits = pattern.hits_mut().unwrap();
        hits.set_level(5, 2, 3);
        hits.set_value(5, 2, 1, 100);
        hits.set_value(7, 6, 0, 0);
        drums.set_pattern(3, pattern);
        drums.set_param(13, 3.0);
        song.add(drums, "Drums");
        let text = song_to_ron(&song, &BTreeMap::new());
        assert_eq!(read(&text).0, song);
        assert!(text.contains("\"open-decay\": 3.0"), "{text}");
        let unknown = text.replacen("lines: (1, 0, 2,", "lines: (1, 0, 9,", 1);
        assert_ne!(unknown, text, "{text}");
        states[2] = LineState::Normal;
        assert_eq!(read(&unknown).0.tracks[0].module.line_states(), states);
    }

    #[test]
    fn a_new_song_writes_only_what_it_has() {
        let text = song_to_ron(&Song::new(125), &BTreeMap::new());
        assert_eq!(read(&text).0, Song::new(125));
        assert!(text.contains("bars: {}"), "{text}");
    }

    #[test]
    fn unknown_module_is_skipped_and_listed() {
        let mut song = full_song();
        let effect = song.tracks[0].uid;
        let mut text = song_to_ron(&song, &BTreeMap::new());
        text = text.replacen("module: \"probe-effect\"", "module: \"from-the-future\"", 1);
        let (read, unknown) = self::read(&text);
        assert_eq!(unknown, ["from-the-future"]);
        song.remove(effect);
        assert_eq!(read, song);
    }

    #[test]
    fn newer_version_is_refused_naming_both() {
        let text = song_to_ron(&Song::new(125), &BTreeMap::new()).replacen(
            "version: 1,",
            "version: 7,",
            1,
        );
        let error = song_from_ron(path(), &text, |_| Ok(None)).unwrap_err();
        assert!(matches!(
            error,
            Error::NewerVersion {
                found: 7,
                supported: 1,
                ..
            },
        ));
        let message = error.to_string();
        assert!(message.contains('7') && message.contains('1'), "{message}");
    }

    #[test]
    fn not_a_song_is_refused() {
        for text in ["(format: \"cleo-preset\")", "[1, 2]", "(version: 1)"] {
            assert!(
                matches!(
                    song_from_ron(path(), text, |_| Ok(None)),
                    Err(Error::NotASong { .. })
                ),
                "{text}",
            );
        }
        assert!(matches!(
            song_from_ron(path(), "(format: \"cleo-song\", tracks: 3)", |_| Ok(None)),
            Err(Error::Damaged { .. }),
        ));
    }

    #[test]
    fn missing_field_takes_the_default() {
        let text = r#"(
            format: "cleo-song",
            transport: (tempo: 2000),
            bars: { 5: (tempo: Some(1)), 9999: (length: 3) },
            tracks: [(
                uid: 4,
                module: "probe",
                strip: (volume: 200),
                sends: [Some((effect: 4))],
                lanes: { "pan": { 0: [200, -5] }, "no-such": { 0: [1] } },
                pattern: 70,
                preset: Some("factory:9"),
                state: (params: { "level": NaN, "unknown": 1.0 }, data: (sample: Some(3))),
            ), (
                uid: 4,
                name: "Delay",
                module: "probe-effect",
                preset: Some("user:0"),
                state: (params: { "level": 7.5 }),
            )],
            master: (strip: (pan: 0)),
            beatrice: (patterns: { 1: [(30, true, false)] }, pattern: 64),
        )"#;
        let (song, unknown) = read(text);
        assert_eq!(unknown, Vec::<String>::new());
        let mut expected = Song::new(400);
        expected.transport.timeline.bar_tempos[5] = Some(10);
        let mut probe = ProbeState::default();
        probe.sample = Some(3);
        let instrument = expected.add(ModuleState::Probe(probe), "");
        expected.track_mut(instrument).uid = NodeId(4);
        expected.track_mut(NodeId(4)).strip.volume = 127;
        let mut lane = Box::new([None; BARS * SIXTEENTHS]);
        lane[0] = Some(127);
        expected.track_mut(NodeId(4)).lanes = vec![(Control::Pan, lane)];
        expected.track_mut(NodeId(4)).pattern = 63;
        // A repeated uid gets `add`'s.
        let mut effect = ModuleState::new("probe-effect").unwrap();
        effect.set_param(0, 1.0);
        assert_eq!(expected.add(effect, "Delay"), NodeId(1));
        expected.master.strip.pan = 0;
        expected.beatrice.patterns[1][0] = Step {
            key: 11,
            minor: true,
            octave: false,
        };
        expected.beatrice.pattern = 63;
        assert_eq!(song, expected);
    }

    #[test]
    fn bom_and_crlf_are_read() {
        let song = full_song();
        let text = format!(
            "\u{feff}{}",
            song_to_ron(&song, &BTreeMap::new()).replace('\n', "\r\n")
        );
        assert_eq!(read(&text).0, song);
    }

    #[test]
    fn a_sequence_keeps_its_non_note_messages() {
        let mut song = Song::new(125);
        let uid = song.add(ModuleState::new("probe").unwrap(), "Piano");
        let messages = [
            Midi::Control {
                channel: 1,
                controller: 64,
                value: 127,
            },
            Midi::Program {
                channel: 1,
                program: 5,
            },
            Midi::ChannelPressure {
                channel: 2,
                pressure: 9,
            },
            Midi::KeyPressure {
                channel: 0,
                key: 60,
                pressure: 3,
            },
            Midi::NoteOn {
                channel: 0,
                key: 61,
                velocity: 1,
            },
            Midi::NoteOff {
                channel: 0,
                key: 61,
                velocity: 0,
            },
        ];
        let events = (messages.iter().enumerate())
            .map(|(tick, &midi)| SeqEvent {
                tick: tick as u32,
                kind: SeqKind::Midi(midi),
            })
            .collect();
        song.track_mut(uid).sequences = vec![Sequence::new(0, 2, 960, events)];
        assert_eq!(read(&song_to_ron(&song, &BTreeMap::new())).0, song);
    }
}
