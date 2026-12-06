//! Fortuna: two turntables and a crossfader. Each deck's record turns under a motor at the
//! song's tempo, is held by the hand or a controller, and follows them through the platter's
//! inertia; the sample is read where the record stands, so its speed is its pitch.

use crate::State;
use crate::memoria::stereo;
use cleo_dsp::{Interpolator, Kernel, Smoother, fixed_point};
use cleo_module::{
    Block, EventKind, IndicatorDesc, Kind, Module, ModuleType, ParamDesc, SampleData,
    SampleSettings, Samples, Setup, Steps, Transport, Unit,
};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Deserializer, Serialize};
use std::any::Any;
use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

const DECKS: usize = 2;
/// The song's bars, each 16 sixteenths whatever its length.
const BARS: u16 = 400;
const SIXTEENTHS: u16 = 16;
/// Scratch score entries a bar: 16 a sixteenth.
pub const ENTRIES: usize = 256;
/// A turn of the record in seconds of the source.
const TURN_S: f64 = 88100.0 / 44100.0;
/// Source seconds a controller step moves the record.
const CC_STEP_S: f64 = 600.0 / 44100.0;
const CC_HOLD_S: f64 = 0.5;
/// The restart's fade and the crossfader's ramp.
const FADE_S: f64 = 0.001;
/// The pitch slider's range each way, as a factor.
const PITCH_RANGE: f64 = 1.25;
/// The follower `ẍ = STIFFNESS (p − x) + DAMPING (u − ẋ)` in source seconds.
const STIFFNESS: f64 = 800.0;
const DAMPING: f64 = 60.0;
/// The follower's fast pole: a record let go of at speed `ẋ` comes to rest `ẋ / REST` ahead.
const REST: f64 = 40.0;
/// The read's kernel stretches with the record's speed up to this many source frames a sample.
const MAX_STRETCH: f64 = 4.0;
const MAX_TAPS: usize = 128;
/// Recorded entries on their way to the song: 51 s at 300 BPM.
const SCRATCH_QUEUE: usize = 16384;

/// `t` 0–1 of the pitch slider as the factor of the record's speed.
pub fn pitch(t: f32) -> f64 {
    ((2.0 * f64::from(t) - 1.0) * PITCH_RANGE.ln()).exp()
}

fn pitch_semitones(t: f32) -> f32 {
    (12.0 * pitch(t).log2()) as f32
}

const LEFT_PITCH: ParamDesc = ParamDesc {
    id: "left-pitch",
    name: "fortuna-left-pitch",
    min: 0.0,
    max: 1.0,
    default: 0.5,
    steps: Steps::Continuous,
    unit: Some(Unit::Semitones),
    smoothing_ms: None,
    shown: Some(pitch_semitones),
    automated: false,
};

const RIGHT_PITCH: ParamDesc = ParamDesc {
    id: "right-pitch",
    name: "fortuna-right-pitch",
    ..LEFT_PITCH
};

const LEFT_MOTOR: ParamDesc = ParamDesc {
    id: "left-motor",
    name: "fortuna-left-motor",
    min: 0.0,
    max: 1.0,
    default: 1.0,
    steps: Steps::Count(2),
    unit: None,
    smoothing_ms: None,
    shown: None,
    automated: false,
};

const RIGHT_MOTOR: ParamDesc = ParamDesc {
    id: "right-motor",
    name: "fortuna-right-motor",
    ..LEFT_MOTOR
};

const LEFT_LOOP_BARS: ParamDesc = ParamDesc {
    id: "left-loop-bars",
    name: "fortuna-left-loop-bars",
    max: 16.0,
    default: 0.0,
    steps: Steps::Count(17),
    unit: Some(Unit::Bars),
    ..LEFT_MOTOR
};

const RIGHT_LOOP_BARS: ParamDesc = ParamDesc {
    id: "right-loop-bars",
    name: "fortuna-right-loop-bars",
    ..LEFT_LOOP_BARS
};

const CROSSFADER: ParamDesc = ParamDesc {
    id: "crossfader",
    name: "fortuna-crossfader",
    min: 0.0,
    max: 1.0,
    default: 0.5,
    steps: Steps::Continuous,
    unit: None,
    smoothing_ms: Some(1.0),
    shown: None,
    automated: true,
};

const LEFT_TURNTABLE: ParamDesc = ParamDesc {
    id: "left-turntable",
    name: "fortuna-left-turntable",
    min: 0.0,
    max: 127.0,
    default: 64.0,
    steps: Steps::Count(128),
    unit: None,
    smoothing_ms: None,
    shown: None,
    automated: true,
};

const RIGHT_TURNTABLE: ParamDesc = ParamDesc {
    id: "right-turntable",
    name: "fortuna-right-turntable",
    ..LEFT_TURNTABLE
};

const PARAMS: [ParamDesc; 9] = [
    LEFT_PITCH,
    RIGHT_PITCH,
    LEFT_MOTOR,
    RIGHT_MOTOR,
    LEFT_LOOP_BARS,
    RIGHT_LOOP_BARS,
    CROSSFADER,
    LEFT_TURNTABLE,
    RIGHT_TURNTABLE,
];

pub(crate) static FORTUNA: ModuleType = ModuleType {
    id: "fortuna",
    kind: Kind::Instrument,
    inputs: 0,
    params: &PARAMS,
    indicators: &[
        IndicatorDesc { id: "left-turn" },
        IndicatorDesc { id: "right-turn" },
        IndicatorDesc {
            id: "left-position",
        },
        IndicatorDesc {
            id: "right-position",
        },
    ],
    uses_patterns: false,
    follows: false,
    sequences: false,
    presets: &[],
};

/// A bar of a scratch score lane: 256 values, −1 empty.
type Lane = BTreeMap<u16, Vec<f64>>;

/// The scratch score: per entry the left and right decks' positions in their samples' frames
/// and the crossfader's position, each flagged by being there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScratchScore {
    #[serde(deserialize_with = "lane")]
    pub left: Lane,
    #[serde(deserialize_with = "lane")]
    pub right: Lane,
    #[serde(deserialize_with = "lane")]
    pub crossfader: Lane,
}

/// The edge rule: bars past the song's are dropped, a bar of another length is cut or filled
/// with empty entries, a negative value or a NaN is empty, an empty bar is not kept.
fn lane<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Lane, D::Error> {
    let mut lane = Lane::deserialize(deserializer)?;
    lane.retain(|&bar, values| {
        values.resize(ENTRIES, -1.0);
        for value in values.iter_mut() {
            if value.is_nan() || (*value < 0.0) {
                *value = -1.0;
            }
        }
        (bar < BARS) && values.iter().any(|&value| value >= 0.0)
    });
    Ok(lane)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FortunaState {
    #[serde(skip)]
    params: [f32; PARAMS.len()],
    /// Each deck's song sample.
    decks: [Option<u32>; DECKS],
    score: ScratchScore,
}

impl Default for FortunaState {
    fn default() -> Self {
        Self {
            params: PARAMS.map(|desc| desc.default),
            decks: [None; DECKS],
            score: ScratchScore::default(),
        }
    }
}

impl FortunaState {
    /// The left deck's parameters; the right deck's follows each.
    pub const PITCH: usize = 0;
    pub const MOTOR: usize = 2;
    pub const LOOP_BARS: usize = 4;
    pub const CROSSFADER: usize = 6;
    pub const TURNTABLE: usize = 7;

    /// The module's edit for the hand on deck `deck`: `Some` holds the record that many turns
    /// from where the hand grabbed it, `None` lets go.
    pub fn hand(deck: usize, turns: Option<f64>) -> Box<dyn Any + Send> {
        Box::new(Hand { deck, turns })
    }

    /// Each deck's song sample.
    pub fn decks(&self) -> [Option<u32>; DECKS] {
        self.decks
    }

    /// Puts the song sample `id` on deck `deck`, or none; gives the one it had.
    pub fn set_deck(&mut self, deck: usize, id: Option<u32>) -> Option<u32> {
        std::mem::replace(&mut self.decks[deck], id)
    }

    /// The module's edit putting a sample with its data and settings on deck `deck`, or none,
    /// built off the audio thread: the record starts at rest at the sample's beginning.
    pub fn deck_edit(
        deck: usize,
        sample: Option<(u32, Arc<SampleData>, SampleSettings)>,
    ) -> Box<dyn Any + Send> {
        let (id, data, settings) = match sample {
            Some((id, data, settings)) => (Some(id), Some(data), settings),
            None => (None, None, SampleSettings::default()),
        };
        Box::new(DeckEdit {
            deck,
            id,
            data,
            settings,
        })
    }

    pub fn score(&self) -> &ScratchScore {
        &self.score
    }

    pub fn set_score(&mut self, score: ScratchScore) {
        self.score = score;
    }

    /// The module's edit carrying the queue its recorded entries leave by, and the model's end
    /// of it; every slot written once, so the audio thread does not map fresh pages.
    pub fn scratch_queue() -> (Box<dyn Any + Send>, Consumer<ScratchEntry>) {
        let (mut entries, mut queue) = RingBuffer::new(SCRATCH_QUEUE);
        let any = ScratchEntry {
            entry: 0,
            values: [f64::NAN; 3],
        };
        while entries.push(any).is_ok() {}
        while queue.pop().is_ok() {}
        (Box::new(Some(entries)), queue)
    }

    /// Writes an entry the module recorded.
    pub fn record(&mut self, recorded: ScratchEntry) {
        let bar = (recorded.entry / ENTRIES as u32) as u16;
        let index = recorded.entry as usize % ENTRIES;
        let lanes = [
            &mut self.score.left,
            &mut self.score.right,
            &mut self.score.crossfader,
        ];
        for (lane, value) in lanes.into_iter().zip(recorded.values) {
            if !value.is_nan() {
                lane.entry(bar).or_insert_with(|| vec![-1.0; ENTRIES])[index] = value;
            }
        }
    }

    fn flat_score(&self) -> Vec<[f64; 3]> {
        let mut flat = vec![[f64::NAN; 3]; usize::from(BARS) * ENTRIES];
        let lanes = [&self.score.left, &self.score.right, &self.score.crossfader];
        for (index, lane) in lanes.into_iter().enumerate() {
            for (&bar, values) in lane {
                let start = usize::from(bar) * ENTRIES;
                for (entry, &value) in flat[start..start + ENTRIES].iter_mut().zip(values) {
                    if value >= 0.0 {
                        entry[index] = value;
                    }
                }
            }
        }
        flat
    }
}

impl State for FortunaState {
    fn module_type(&self) -> &'static ModuleType {
        &FORTUNA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Fortuna::new(self, setup))
    }

    fn sample_ids(&self) -> Vec<u32> {
        self.decks.iter().flatten().copied().collect()
    }

    fn drop_sample(&mut self, id: u32) -> Option<Box<dyn Any + Send>> {
        let mut used = false;
        for deck in &mut self.decks {
            if *deck == Some(id) {
                *deck = None;
                used = true;
            }
        }
        used.then(|| {
            Box::new(SampleEdit {
                id,
                data: [None, None],
            }) as Box<dyn Any + Send>
        })
    }

    fn sample_loaded(&self, id: u32, data: Arc<SampleData>) -> Option<Box<dyn Any + Send>> {
        let data = self
            .decks
            .map(|deck| (deck == Some(id)).then(|| Arc::clone(&data)));
        data.iter()
            .any(Option::is_some)
            .then(|| Box::new(SampleEdit { id, data }) as Box<dyn Any + Send>)
    }

    fn sample_settings(&self, id: u32, settings: SampleSettings) -> Option<Box<dyn Any + Send>> {
        self.decks
            .contains(&Some(id))
            .then(|| Box::new(SettingsEdit { id, settings }) as Box<dyn Any + Send>)
    }
}

/// A recorded entry of the scratch score: the left and right positions in frames and the
/// crossfader, NaN where empty.
#[derive(Clone, Copy, Debug)]
pub struct ScratchEntry {
    entry: u32,
    values: [f64; 3],
}

/// A sample's data in for each deck playing it, the old data back out in the same box.
struct SampleEdit {
    id: u32,
    data: [Option<Arc<SampleData>>; DECKS],
}

struct SettingsEdit {
    id: u32,
    settings: SampleSettings,
}

/// A deck's sample in, the old one back out in the same box.
struct DeckEdit {
    deck: usize,
    id: Option<u32>,
    data: Option<Arc<SampleData>>,
    settings: SampleSettings,
}

struct Hand {
    deck: usize,
    turns: Option<f64>,
}

/// One turntable. Positions are in source seconds, unwrapped: the read wraps them into the
/// sample.
struct Deck {
    id: Option<u32>,
    data: Option<Arc<SampleData>>,
    settings: SampleSettings,
    /// The pitch slider's `t`.
    pitch: Smoother,
    motor: bool,
    loop_bars: u8,
    /// The record's position and speed, and where the motor, hand or score puts it.
    x: f64,
    v: f64,
    p: f64,
    turning: bool,
    /// Where the hand grabbed the record, while it holds it.
    hand: Option<f64>,
    /// Where a controller grabbed the record and its value then, while it holds it, and the
    /// samples left until it lets go.
    cc: Option<(f64, f32)>,
    cc_left: u32,
    /// The score holds the record at its current entry.
    scored: bool,
    /// The restart's fade: samples left until silence.
    fade: Option<u32>,
}

impl Deck {
    fn held(&self) -> bool {
        self.hand.is_some() || self.cc.is_some() || self.scored
    }

    /// The source's rate and length in frames, `None` without a sample to read.
    fn source(&self) -> Option<(f64, f64)> {
        let data = self.data.as_deref()?;
        (data.frames() > 0).then(|| (data.fs(), data.frames() as f64))
    }

    /// The motor's speed in source seconds a second: a loop plays at the song's tempo.
    fn motor_speed(&self, pitch: f64, tempo: f64) -> f64 {
        let sample_tempo = self.settings.tempo_bpm.filter(|&bpm| bpm > 0.0);
        pitch * sample_tempo.map_or(1.0, |bpm| tempo / f64::from(bpm))
    }

    /// Where the score's position `value`, in frames, lies the shorter way round the loop from
    /// `near`; at half the length ahead.
    fn nearest(value: f64, near: f64, frames: f64) -> f64 {
        let mut ahead = (value - near).rem_euclid(frames);
        if ahead > frames / 2.0 {
            ahead -= frames;
        }
        near + ahead
    }

    /// One sample of the record, read before it moves on.
    fn tick(&mut self, fs: f64, playing: bool, tempo: f64, fade_len: u32) -> (f32, f32) {
        let pitch = pitch(self.pitch.tick());
        let was_turning = self.turning;
        self.turning = playing && self.motor && !self.held();
        if was_turning && !self.turning && !self.held() {
            self.p = self.x + self.v / REST;
        }
        if !self.turning {
            self.fade = None;
        }
        let u = if self.turning {
            self.motor_speed(pitch, tempo)
        } else {
            0.0
        };
        let out = self.read(fs, fade_len);
        self.v += (STIFFNESS * (self.p - self.x) + DAMPING * (u - self.v)) / fs;
        self.x += self.v / fs;
        if self.turning {
            self.p += u / fs;
        }
        if self.cc.is_some() {
            self.cc_left = self.cc_left.saturating_sub(1);
            if self.cc_left == 0 {
                self.cc = None;
            }
        }
        out
    }

    fn read(&mut self, fs: f64, fade_len: u32) -> (f32, f32) {
        let (Some(data), Some((source_fs, frames))) = (self.data.as_deref(), self.source()) else {
            return (0.0, 0.0);
        };
        let at = (self.x * source_fs).rem_euclid(frames);
        let stretch = (self.v * source_fs / fs).abs().min(MAX_STRETCH);
        let kernel = Interpolator::shared().kernel(stretch);
        let (left, right) = match data.samples() {
            Samples::I16 { channels, scale } => {
                let (left, right) = stereo(channels);
                (
                    read_wrapped(kernel, left, at) * scale,
                    read_wrapped(kernel, right, at) * scale,
                )
            }
            Samples::F32(channels) => {
                let (left, right) = stereo(channels);
                (
                    read_wrapped(kernel, left, at),
                    read_wrapped(kernel, right, at),
                )
            }
        };
        let fade = match &mut self.fade {
            None => 1.0,
            Some(left) => {
                *left = left.saturating_sub(1);
                *left as f32 / fade_len as f32
            }
        };
        let gain = fade * 10_f32.powf(self.settings.gain_db / 20.0);
        (gain * left, gain * right)
    }
}

/// The signal at frame `at` of `0..signal.len()`, the kernel wrapping round the signal's end.
fn read_wrapped<S: Copy + Into<f32>>(kernel: &Kernel, signal: &[S], at: f64) -> f32 {
    let frame = at.floor();
    let start = frame as usize;
    let taps = kernel.taps();
    let reach_back = taps / 2 - 1;
    let len = signal.len();
    if (start >= reach_back) && (start + taps / 2 < len) {
        return kernel.read(signal, fixed_point(at));
    }
    // Stepping back `reach_back` frames round the loop is stepping on this many.
    let back = len - reach_back % len;
    let mut window = [0.0_f32; MAX_TAPS];
    for (i, sample) in window[..taps].iter_mut().enumerate() {
        *sample = signal[(start + i + back) % len].into();
    }
    kernel.read(&window[..taps], fixed_point(reach_back as f64 + at - frame))
}

struct Fortuna {
    fs: f64,
    fade_len: u32,
    cc_hold: u32,
    decks: [Deck; DECKS],
    /// The crossfader's angle, its target and the ramp's step and samples left.
    angle: f32,
    angle_target: f32,
    angle_step: f32,
    angle_left: u32,
    /// The crossfader moved since the last entry: recording writes it.
    crossfader_moved: bool,
    /// Per entry the left and right positions in frames and the crossfader, NaN where empty.
    score: Vec<[f64; 3]>,
    /// The song position in unshuffled sixteenths while playing.
    position: Option<f64>,
    /// The song sixteenth of the last step.
    last: Option<u32>,
    /// The current entry.
    entry: Option<usize>,
    /// Where recorded entries leave for the song.
    recorded: Option<Producer<ScratchEntry>>,
}

impl Fortuna {
    fn new(state: &FortunaState, setup: &Setup) -> Self {
        let fs = setup.fs;
        Interpolator::shared();
        let mut samples = setup.samples.iter().zip(&setup.settings);
        let decks = std::array::from_fn(|deck| {
            let id = state.decks[deck];
            let (data, settings) = match id.and_then(|_| samples.next()) {
                Some((data, &settings)) => (Some(Arc::clone(data)), settings),
                None => (None, SampleSettings::default()),
            };
            Deck {
                id,
                data,
                settings,
                pitch: Smoother::new(state.params[FortunaState::PITCH + deck], 0.020, fs),
                motor: state.params[FortunaState::MOTOR + deck] >= 0.5,
                loop_bars: state.params[FortunaState::LOOP_BARS + deck] as u8,
                x: 0.0,
                v: 0.0,
                p: 0.0,
                turning: false,
                hand: None,
                cc: None,
                cc_left: 0,
                scored: false,
                fade: None,
            }
        });
        let angle = crossfader_angle(state.params[FortunaState::CROSSFADER]);
        Self {
            fs,
            fade_len: (FADE_S * fs).round() as u32,
            cc_hold: (CC_HOLD_S * fs).round() as u32,
            decks,
            angle,
            angle_target: angle,
            angle_step: 0.0,
            angle_left: 0,
            crossfader_moved: false,
            score: state.flat_score(),
            position: None,
            last: None,
            entry: None,
            recorded: None,
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 | 1 => self.decks[index].pitch.set_target(value.clamp(0.0, 1.0)),
            2 | 3 => self.decks[index - 2].motor = value >= 0.5,
            4 | 5 => self.decks[index - 4].loop_bars = value.clamp(0.0, 16.0) as u8,
            6 => {
                self.set_crossfader(value);
                self.crossfader_moved = true;
            }
            7 | 8 => self.turn_by_controller(index - 7, value),
            _ => {}
        }
    }

    fn set_crossfader(&mut self, position: f32) {
        self.angle_target = crossfader_angle(position);
        self.angle_left = self.fade_len.max(1);
        self.angle_step = (self.angle_target - self.angle) / self.angle_left as f32;
    }

    fn turn_by_controller(&mut self, deck: usize, value: f32) {
        let hold = self.cc_hold;
        let deck = &mut self.decks[deck];
        if deck.hand.is_some() {
            return;
        }
        let (grabbed, from) = *deck.cc.get_or_insert((deck.p, value));
        deck.p = grabbed + f64::from(value - from) * CC_STEP_S;
        deck.cc_left = hold;
    }

    fn step(&mut self, frame: usize, bar: u16, sixteenth: u8, transport: &Transport) {
        let index = u32::from(bar) * u32::from(SIXTEENTHS) + u32::from(sixteenth);
        if self.last == Some(index) {
            return;
        }
        match self.position {
            None => {
                // After Play the first step comes at frame 0 whatever its tick.
                let into =
                    if (frame == 0) && (transport.bar == bar) && (transport.sixteenth == sixteenth)
                    {
                        ((transport.position - f64::from(bar)) * 16.0 - f64::from(sixteenth))
                            .clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                self.position = Some(f64::from(index) + into);
            }
            // Shuffle moves odd sixteenths only: an even one's step, or a jump, is the
            // unshuffled time too.
            Some(_)
                if sixteenth.is_multiple_of(2)
                    || (self.last.map(|last| last + 1) != Some(index)) =>
            {
                self.position = Some(f64::from(index));
            }
            Some(_) => {}
        }
        self.last = Some(index);
        for deck in &mut self.decks {
            let restarts = (sixteenth == 0)
                && (deck.loop_bars > 0)
                && bar.is_multiple_of(u16::from(deck.loop_bars))
                && deck.motor
                && !deck.held();
            if restarts {
                deck.x = 0.0;
                deck.p = 0.0;
            }
            deck.fade = None;
        }
    }

    /// The score's entry `entry` begins: its crossfader plays, or recording writes the held
    /// decks and a moved crossfader.
    fn enter(&mut self, entry: usize, recording: bool) {
        let Some(values) = self.score.get_mut(entry) else {
            return;
        };
        if recording {
            let mut written = self.crossfader_moved;
            for (deck, value) in self.decks.iter().zip(values.iter_mut()) {
                if (deck.hand.is_some() || deck.cc.is_some())
                    && let Some((source_fs, frames)) = deck.source()
                {
                    *value = (deck.p * source_fs).rem_euclid(frames);
                    written = true;
                }
            }
            if self.crossfader_moved {
                values[2] = f64::from(self.angle_target / FRAC_PI_2);
            }
            if written && let Some(recorded) = &mut self.recorded {
                // shortcut: a full queue (the UI stalled for its length) loses the entries from
                // the song, the module still replaying them; tell the user if it happens.
                let _ = recorded.push(ScratchEntry {
                    entry: entry as u32,
                    values: *values,
                });
            }
        }
        self.crossfader_moved = false;
        let crossfader = values[2];
        if !crossfader.is_nan() {
            self.set_crossfader(crossfader as f32);
        }
    }

    /// A deck neither hand nor controller holds goes where the score's entry and the next put
    /// it, `into` the entry.
    fn follow_score(&mut self, entry: usize, into: f64) {
        for (index, deck) in self.decks.iter_mut().enumerate() {
            let here = self
                .score
                .get(entry)
                .map_or(f64::NAN, |values| values[index]);
            deck.scored = !here.is_nan() && (deck.hand.is_none()) && (deck.cc.is_none());
            let Some((source_fs, frames)) = deck.source().filter(|_| deck.scored) else {
                deck.scored = false;
                continue;
            };
            let from = Deck::nearest(here, deck.x * source_fs, frames);
            let next = self
                .score
                .get(entry + 1)
                .map_or(f64::NAN, |values| values[index]);
            let to = if next.is_nan() {
                from
            } else {
                Deck::nearest(next, from, frames)
            };
            deck.p = (from + (to - from) * into) / source_fs;
        }
    }

    /// The deck fades out over the 1 ms before a bar where it restarts.
    fn fade_before_restart(&mut self, speed: f64) {
        let Some(position) = self.position else {
            return;
        };
        let next_bar = (position / f64::from(SIXTEENTHS)).floor() + 1.0;
        let samples_left = (next_bar * f64::from(SIXTEENTHS) - position) / speed;
        if samples_left > f64::from(self.fade_len) + 1.0 {
            return;
        }
        for deck in &mut self.decks {
            let restarts = (deck.loop_bars > 0)
                && (next_bar as u16).is_multiple_of(u16::from(deck.loop_bars))
                && deck.turning;
            if restarts && deck.fade.is_none() {
                deck.fade = Some(self.fade_len);
            }
        }
    }

    fn crossfader_gains(&mut self) -> (f32, f32) {
        if self.angle_left > 0 {
            self.angle_left -= 1;
            self.angle = if self.angle_left == 0 {
                self.angle_target
            } else {
                self.angle + self.angle_step
            };
        }
        ((FRAC_PI_2 - self.angle).sin(), self.angle.sin())
    }

    fn tick(&mut self, speed: f64, tempo: f64, recording: bool) -> (f32, f32) {
        if let Some(position) = self.position {
            let entry = (position * 16.0).floor() as usize;
            if self.entry != Some(entry) {
                self.entry = Some(entry);
                self.enter(entry, recording);
            }
            self.follow_score(entry, position * 16.0 - entry as f64);
            self.fade_before_restart(speed);
        }
        let playing = self.position.is_some();
        let (fs, fade_len) = (self.fs, self.fade_len);
        let [left, right] = &mut self.decks;
        let left = left.tick(fs, playing, tempo, fade_len);
        let right = right.tick(fs, playing, tempo, fade_len);
        let (left_gain, right_gain) = self.crossfader_gains();
        if let Some(position) = &mut self.position {
            *position += speed;
        }
        (
            left_gain * left.0 + right_gain * right.0,
            left_gain * left.1 + right_gain * right.1,
        )
    }
}

/// The edge rule: a position outside 0–1 is its end.
fn crossfader_angle(position: f32) -> f32 {
    FRAC_PI_2 * position.clamp(0.0, 1.0)
}

impl Module for Fortuna {
    fn process(&mut self, block: &mut Block<'_>) {
        let transport = block.transport;
        // shortcut: a bar tempo met inside the block moves the position from the next block,
        // up to a block late until the next even step; take the tempo from a step if it is heard.
        let speed = transport.tempo_bpm * 4.0 / 60.0 / self.fs;
        let mut next_event = 0;
        for frame in 0..block.frames() {
            while let Some(&event) = block.events().get(next_event)
                && (event.frame == frame)
            {
                match event.kind {
                    EventKind::Param { index, value } => self.set_param(usize::from(index), value),
                    EventKind::Step { bar, sixteenth, .. } => {
                        self.step(frame, bar, sixteenth, &transport);
                    }
                    EventKind::Stop => self.stop(),
                    _ => {}
                }
                next_event += 1;
            }
            let (left, right) = self.tick(speed, transport.tempo_bpm, transport.recording);
            block.outputs[0][frame] = left;
            block.outputs[1][frame] = right;
        }
        for (index, deck) in self.decks.iter().enumerate() {
            block.indicators[index] = (deck.x / TURN_S).rem_euclid(1.0) as f32;
            block.indicators[DECKS + index] =
                (deck.source()).map_or(0.0, |(fs, frames)| deck.x.rem_euclid(frames / fs) as f32);
        }
    }

    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some(SampleEdit { id, data }) = edit.downcast_mut() {
            for (deck, data) in self.decks.iter_mut().zip(data) {
                if deck.id == Some(*id) {
                    std::mem::swap(data, &mut deck.data);
                }
            }
        } else if let Some(SettingsEdit { id, settings }) = edit.downcast_ref() {
            for deck in &mut self.decks {
                if deck.id == Some(*id) {
                    deck.settings = *settings;
                }
            }
        } else if let Some(DeckEdit {
            deck,
            id,
            data,
            settings,
        }) = edit.downcast_mut()
            && let Some(deck) = self.decks.get_mut(*deck)
        {
            std::mem::swap(id, &mut deck.id);
            std::mem::swap(data, &mut deck.data);
            std::mem::swap(settings, &mut deck.settings);
            deck.hand = deck.hand.map(|grabbed| grabbed - deck.p);
            deck.x = 0.0;
            deck.v = 0.0;
            deck.p = 0.0;
            deck.cc = None;
            deck.scored = false;
            deck.fade = None;
        } else if let Some(recorded) = edit.downcast_mut::<Option<Producer<ScratchEntry>>>() {
            std::mem::swap(recorded, &mut self.recorded);
        } else if let Some(&Hand { deck, turns }) = edit.downcast_ref()
            && let Some(deck) = self.decks.get_mut(deck)
        {
            match turns {
                Some(turns) => {
                    let grabbed = *deck.hand.get_or_insert(deck.p);
                    deck.p = grabbed + turns * TURN_S;
                    deck.cc = None;
                    deck.scored = false;
                }
                None => deck.hand = None,
            }
        }
        Some(edit)
    }

    /// The motors stop turning the records, which come to rest.
    fn stop(&mut self) {
        self.position = None;
        self.last = None;
        self.entry = None;
        for deck in &mut self.decks {
            deck.scored = false;
            deck.fade = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleState;
    use cleo_dsp::test_util::{LEFT_SEED, RATES, RIGHT_SEED, noise, period_frequency, sine};
    use cleo_module::{Depth, Event};

    const TEMPO: f64 = 120.0;
    const BLOCK: usize = 64;

    fn mono(fs: f64, channel: Vec<f32>) -> Arc<SampleData> {
        Arc::new(SampleData::new(
            fs,
            Depth::Float,
            Samples::F32(vec![channel.into()].into()),
        ))
    }

    /// Both decks loaded with the samples given, ids 1 and 2.
    fn fortuna(
        fs: f64,
        params: &[(usize, f32)],
        samples: [Option<(Arc<SampleData>, SampleSettings)>; 2],
    ) -> Fortuna {
        let mut state = FortunaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        let mut setup = Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
            settings: Vec::new(),
        };
        for (deck, sample) in samples.into_iter().enumerate() {
            if let Some((data, settings)) = sample {
                state.decks[deck] = Some(deck as u32 + 1);
                setup.samples.push(data);
                setup.settings.push(settings);
            }
        }
        Fortuna::new(&state, &setup)
    }

    fn plain(data: Arc<SampleData>) -> (Arc<SampleData>, SampleSettings) {
        (data, SampleSettings::default())
    }

    /// The transport playing from bar 0 with a step at each sixteenth, or stopped.
    struct Play {
        fs: f64,
        tempo: f64,
        playing: bool,
        recording: bool,
        block: usize,
        /// Frames rendered so far.
        at: usize,
    }

    impl Play {
        fn new(fs: f64, playing: bool) -> Self {
            Self {
                fs,
                tempo: TEMPO,
                playing,
                recording: false,
                block: BLOCK,
                at: 0,
            }
        }

        fn sixteenth(&self) -> f64 {
            self.fs * 60.0 / self.tempo / 4.0
        }

        fn step_frame(&self, index: usize) -> usize {
            (index as f64 * self.sixteenth()).round() as usize
        }

        /// `len` more frames with `events` at their absolute frames, calling `each` after each
        /// block.
        fn render(
            &mut self,
            module: &mut Fortuna,
            len: usize,
            events: &[(usize, EventKind)],
            mut each: impl FnMut(&mut Fortuna, usize),
        ) -> [Vec<f32>; 2] {
            let mut out = [Vec::with_capacity(len), Vec::with_capacity(len)];
            let end = self.at + len;
            while self.at < end {
                let start = self.at;
                let stop = (start + self.block).min(end);
                let mut block_events: Vec<Event> = Vec::new();
                if self.playing {
                    for index in 0.. {
                        let frame = self.step_frame(index);
                        if frame >= stop {
                            break;
                        }
                        if frame >= start {
                            block_events.push(Event {
                                frame: frame - start,
                                kind: EventKind::Step {
                                    bar: (index / 16) as u16,
                                    sixteenth: (index % 16) as u8,
                                    sequence: false,
                                },
                            });
                        }
                    }
                }
                block_events.extend(
                    (events.iter())
                        .filter(|(frame, _)| (start..stop).contains(frame))
                        .map(|&(frame, kind)| Event {
                            frame: frame - start,
                            kind,
                        }),
                );
                let position = start as f64 / self.sixteenth();
                let index = position.floor() as usize;
                let transport = Transport {
                    tempo_bpm: self.tempo,
                    playing: self.playing,
                    recording: self.recording,
                    bar: (index / 16) as u16,
                    sixteenth: (index % 16) as u8,
                    position: position / 16.0,
                    ..Transport::default()
                };
                let (mut left, mut right) = (vec![0.0; stop - start], vec![0.0; stop - start]);
                module.process(&mut Block::new(
                    &[],
                    [&mut left, &mut right],
                    transport,
                    &mut block_events,
                    &mut [],
                    &mut [0.0; FORTUNA.indicators.len()],
                ));
                out[0].extend(left);
                out[1].extend(right);
                self.at = stop;
                each(module, stop);
            }
            out
        }
    }

    fn param(index: usize, value: f32) -> EventKind {
        EventKind::Param {
            index: index as u16,
            value,
        }
    }

    fn peak(signal: &[f32]) -> f32 {
        signal.iter().fold(0.0, |peak, &x| peak.max(x.abs()))
    }

    /// The pitch slider's position for the factor `p`.
    fn slider(p: f64) -> f32 {
        f64::midpoint(p.ln() / PITCH_RANGE.ln(), 1.0) as f32
    }

    #[test]
    fn deck_plays_any_rate_at_its_pitch() {
        for fs in RATES {
            for source_fs in [22050.0, 44100.0, 96000.0] {
                // A second of a whole number of cycles loops without a seam.
                let tone = mono(source_fs, sine(1000.0, source_fs, source_fs as usize, 0.5));
                for p in [0.8, 1.0, 1.25] {
                    for sample_tempo in [None, Some(100.0)] {
                        let settings = SampleSettings {
                            tempo_bpm: sample_tempo,
                            ..SampleSettings::default()
                        };
                        let mut module = fortuna(
                            fs,
                            &[
                                (FortunaState::PITCH, slider(p)),
                                (FortunaState::CROSSFADER, 0.0),
                            ],
                            [Some((Arc::clone(&tone), settings)), None],
                        );
                        let out = Play::new(fs, true).render(
                            &mut module,
                            (0.8 * fs) as usize,
                            &[],
                            |_, _| {},
                        );
                        let frequency =
                            period_frequency(&out[0][(0.5 * fs) as usize..], fs).expect("a tone");
                        let expected =
                            1000.0 * p * sample_tempo.map_or(1.0, |bpm| TEMPO / f64::from(bpm));
                        let cents = 1200.0 * (frequency / expected).log2();
                        assert!(
                            cents.abs() < 1.0,
                            "{fs} Hz, a {source_fs} Hz sample at {p}, {sample_tempo:?}: {cents:.3}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn pitch_middle_is_exactly_one_on_both_decks() {
        assert_eq!(pitch(0.5), 1.0);
        for deck in 0..DECKS {
            let desc = &FORTUNA.params[FortunaState::PITCH + deck];
            assert_eq!(pitch(desc.default), 1.0, "a new module and the reset");
            assert_eq!(
                FortunaState::default().params[FortunaState::PITCH + deck],
                0.5
            );
        }
        assert!((pitch(0.0) - 0.8).abs() < 1e-12);
        assert!((pitch(1.0) - 1.25).abs() < 1e-12);
    }

    #[test]
    fn deck_reads_at_unity() {
        let fs = 48000.0;
        for (gain_db, expected) in [(0.0, 0.5), (-6.0, 0.5 * 10_f32.powf(-0.3))] {
            let settings = SampleSettings {
                gain_db,
                ..SampleSettings::default()
            };
            let mut module = fortuna(
                fs,
                &[(FortunaState::CROSSFADER, 0.0)],
                [Some((mono(fs, vec![0.5; 48000]), settings)), None],
            );
            let out = Play::new(fs, true).render(&mut module, 4800, &[], |_, _| {});
            assert!((out[0][4000] - expected).abs() < 1e-4, "{gain_db} dB");
            assert_eq!(out[0], out[1], "a mono sample feeds both channels");
        }
    }

    /// The left deck turning at unity from rest, `seconds` played.
    fn turning(fs: f64, seconds: f64) -> (Fortuna, Play) {
        let mut module = fortuna(
            fs,
            &[(FortunaState::CROSSFADER, 0.0)],
            [
                Some(plain(mono(fs, noise(LEFT_SEED, fs as usize, 0.5)))),
                None,
            ],
        );
        let mut play = Play::new(fs, true);
        play.render(&mut module, (seconds * fs) as usize, &[], |_, _| {});
        (module, play)
    }

    #[test]
    fn running_motor_reads_where_the_motor_is() {
        for fs in RATES {
            // The start's lag decays as e^(−20 t); then the rounding of the sums is left.
            let (module, _) = turning(fs, 2.0);
            let deck = &module.decks[0];
            let behind = (deck.p - deck.x) * fs;
            assert!(behind.abs() < 1e-7, "{fs} Hz: {behind:e} frames");
            let off = deck.v - 1.0;
            assert!(
                off.abs() < 1e-9,
                "{fs} Hz: {off:e} frames a frame off the motor's speed"
            );
        }
    }

    #[test]
    fn stopped_record_slows_and_stays() {
        for fs in RATES {
            let (mut module, mut play) = turning(fs, 1.0);
            let (x0, v0) = (module.decks[0].x, module.decks[0].v);
            let rest = (x0 + v0 / REST) * fs;
            let stop = play.at;
            let mut last = x0;
            let mut xs = Vec::new();
            play.playing = false;
            play.render(
                &mut module,
                (0.5 * fs) as usize,
                &[(stop, EventKind::Stop)],
                |module, _| xs.push(module.decks[0].x),
            );
            for x in xs {
                assert!(x >= last, "{fs} Hz: the record runs back");
                last = x;
            }
            let off = last * fs - rest;
            assert!(
                off.abs() < 1e-3,
                "{fs} Hz: {off:e} frames from the rest point"
            );
        }
    }

    #[test]
    fn hand_jump_follows_the_platters_inertia() {
        for fs in RATES {
            let mut module = fortuna(fs, &[], [Some(plain(mono(fs, vec![0.25; 4800]))), None]);
            module.edit(FortunaState::hand(0, Some(1.0)));
            let mut worst: f64 = 0.0;
            let mut times = Vec::new();
            let mut play = Play::new(fs, false);
            play.render(&mut module, fs as usize, &[], |module, at| {
                let t = at as f64 / fs;
                let expected = 1.0 - 2.0 * (-20.0 * t).exp() + (-40.0 * t).exp();
                let reached = module.decks[0].x / TURN_S;
                worst = worst.max((reached - expected).abs());
                for (k, level) in [0.5, 0.9].into_iter().enumerate() {
                    if (times.len() == k) && (reached >= level) {
                        times.push(t);
                    }
                }
            });
            assert!(worst < 1e-3, "{fs} Hz: {worst:e} of the jump");
            assert!(
                (times[0] - 0.0614).abs() < 0.0015,
                "{fs} Hz: 50 % at {}",
                times[0]
            );
            assert!(
                (times[1] - 0.1485).abs() < 0.0015,
                "{fs} Hz: 90 % at {}",
                times[1]
            );
        }
    }

    #[test]
    fn controller_moves_the_record_from_where_it_grabbed_and_lets_go() {
        let fs = 44100.0;
        let mut module = fortuna(fs, &[], [None, Some(plain(mono(fs, vec![0.25; 4800])))]);
        let turntable = FortunaState::TURNTABLE + 1;
        let mut play = Play::new(fs, false);
        let events = [(0, param(turntable, 30.0)), (100, param(turntable, 40.0))];
        play.render(&mut module, 200, &events, |_, _| {});
        let deck = &module.decks[1];
        assert!(
            ((deck.p - 10.0 * CC_STEP_S) * fs).abs() < 1e-6,
            "600 frames a step"
        );
        assert!(deck.cc.is_some());
        play.render(&mut module, (0.5 * fs) as usize, &[], |_, _| {});
        assert!(module.decks[1].cc.is_none(), "let go 0.5 s after the last");
    }

    #[test]
    fn restart_lands_on_the_bars_sample() {
        for fs in RATES {
            let len = 3 * fs as usize;
            // Noise where the record plays, 0.5 round the loop's seam.
            let mut sample = noise(LEFT_SEED, len, 0.5);
            sample[..200].fill(0.5);
            sample[len - 200..].fill(0.5);
            let mut module = fortuna(
                fs,
                &[
                    (FortunaState::CROSSFADER, 0.0),
                    (FortunaState::LOOP_BARS, 1.0),
                ],
                [Some(plain(mono(fs, sample))), None],
            );
            let mut play = Play::new(fs, true);
            let bar = play.step_frame(16);
            let out = play.render(&mut module, bar + 100, &[], |_, _| {});
            assert_eq!(out[0][bar - 1], 0.0, "{fs} Hz: silent before the bar");
            assert!((out[0][bar] - 0.5).abs() < 1e-3, "{fs} Hz: {}", out[0][bar]);
            let n = (FADE_S * fs).round() as usize;
            assert!(
                peak(&out[0][bar - 3 * n..bar - 2 * n]) > 0.1,
                "{fs} Hz: sounding"
            );
        }
    }

    #[test]
    fn crossfader_gains_keep_the_power_and_close_exactly() {
        let mut module = fortuna(48000.0, &[], [None, None]);
        for c in 0..=100 {
            module.angle = crossfader_angle(c as f32 / 100.0);
            let (left, right) = module.crossfader_gains();
            assert!((left * left + right * right - 1.0).abs() < 1e-6, "{c}");
        }
        for (c, gains) in [(0.0, (1.0, 0.0)), (1.0, (0.0, 1.0))] {
            module.angle = crossfader_angle(c);
            assert_eq!(module.crossfader_gains(), gains);
        }
    }

    #[test]
    fn crossfader_moves_in_a_ms() {
        for fs in RATES {
            let mut module = fortuna(fs, &[], [Some(plain(mono(fs, vec![0.5; 48000]))), None]);
            let n = (FADE_S * fs).round() as usize;
            let events = [(1000, param(FortunaState::CROSSFADER, 1.0))];
            let out = Play::new(fs, true).render(&mut module, 2000, &events, |_, _| {});
            assert!(out[0][1000 + n / 2] > 0.0, "{fs} Hz: on its way");
            assert_eq!(out[0][1000 + n - 1], 0.0, "{fs} Hz: closed");
        }
    }

    #[test]
    fn crossfader_is_clamped() {
        let fs = 48000.0;
        let mut module = fortuna(fs, &[], [None, None]);
        for (value, gains) in [(-1.0, (1.0, 0.0)), (2.0, (0.0, 1.0))] {
            module.set_param(FortunaState::CROSSFADER, value);
            for _ in 0..1000 {
                module.crossfader_gains();
            }
            assert_eq!(module.crossfader_gains(), gains, "{value}");
        }
        let mut state = FortunaState::default();
        state.score.crossfader.insert(0, vec![2.0; ENTRIES]);
        let mut module = Fortuna::new(
            &state,
            &Setup {
                fs,
                max_block: BLOCK,
                samples: Vec::new(),
                settings: Vec::new(),
            },
        );
        Play::new(fs, true).render(&mut module, 1000, &[], |_, _| {});
        assert_eq!(module.crossfader_gains(), (0.0, 1.0), "a score's value too");
    }

    #[test]
    fn scratch_score_holds_sixteen_entries_a_sixteenth() {
        let fs = 44100.0;
        let mut module = fortuna(
            fs,
            &[(FortunaState::MOTOR, 0.0)],
            [
                Some(plain(mono(fs, noise(LEFT_SEED, 10 * fs as usize, 0.5)))),
                None,
            ],
        );
        let hand = |at: usize| 0.05 * (2.0 * std::f64::consts::PI * 10.0 * at as f64 / fs).sin();
        let len = fs as usize;
        let mut play = Play::new(fs, true);
        play.recording = true;
        // The hand moves every sample, so the score's resolution is all the test measures.
        play.block = 1;
        let mut performed = Vec::new();
        play.render(&mut module, len, &[], |module, at| {
            performed.push(module.decks[0].x);
            module.edit(FortunaState::hand(0, Some(hand(at))));
        });
        module.edit(FortunaState::hand(0, None));
        module.stop();
        let deck = &mut module.decks[0];
        (deck.x, deck.v, deck.p) = (0.0, 0.0, 0.0);
        let mut replayed = Vec::new();
        let mut play = Play::new(fs, true);
        play.block = 1;
        play.render(&mut module, len, &[], |module, _| {
            replayed.push(module.decks[0].x);
        });
        let settled = performed.len() / 2;
        let swing = (performed[settled..].iter()).fold(0.0_f64, |swing, x| swing.max(x.abs()));
        let worst = (performed[settled..].iter())
            .zip(&replayed[settled..])
            .fold(0.0_f64, |worst, (a, b)| worst.max((a - b).abs()));
        assert!(swing > 0.01, "the hand moved the record");
        assert!(worst < 0.025 * swing, "{:.4} of the swing", worst / swing);
    }

    #[test]
    fn silence_and_empty_decks_give_exact_zeros() {
        for fs in RATES {
            let mut module = fortuna(fs, &[], [None, None]);
            let out = Play::new(fs, true).render(&mut module, 10000, &[], |_, _| {});
            assert!(out.iter().flatten().all(|&x| x == 0.0), "{fs} Hz");
            let silent = || Some(plain(mono(fs, vec![0.0; 4800])));
            let mut module = fortuna(fs, &[], [silent(), silent()]);
            module.edit(FortunaState::hand(1, Some(0.3)));
            let out = Play::new(fs, true).render(&mut module, 10000, &[], |_, _| {});
            assert!(
                out.iter().flatten().all(|&x| x == 0.0),
                "{fs} Hz: silent samples"
            );
        }
    }

    #[test]
    fn deck_edit_loads_and_empties_a_deck() {
        let fs = 44100.0;
        let sample = || plain(mono(fs, noise(LEFT_SEED, 30000, 0.5)));
        let built = Play::new(fs, true).render(
            &mut fortuna(fs, &[], [Some(sample()), None]),
            10000,
            &[],
            |_, _| {},
        );
        let mut module = fortuna(fs, &[], [None, None]);
        let (data, settings) = sample();
        module.edit(FortunaState::deck_edit(0, Some((1, data, settings))));
        let loaded = Play::new(fs, true).render(&mut module, 10000, &[], |_, _| {});
        assert_eq!(loaded, built, "as if built with it");
        module.edit(FortunaState::deck_edit(0, None));
        let out = Play::new(fs, true).render(&mut module, 10000, &[], |_, _| {});
        assert!(out.iter().flatten().all(|&x| x == 0.0), "emptied");
    }

    #[test]
    fn every_speed_and_crossfader_extreme_stays_bounded() {
        let fs = 44100.0;
        let left = noise(LEFT_SEED, 30000, 0.5);
        let right = noise(RIGHT_SEED, 20000, 0.5);
        let bound = peak(&left) + peak(&right);
        for speed in [-20.0, -4.0, -1.0, 0.0, 1.0, 4.0, 20.0] {
            for crossfader in [-1.0, 0.0, 0.5, 1.0, 2.0] {
                let mut module = fortuna(
                    fs,
                    &[(FortunaState::MOTOR, 0.0), (FortunaState::MOTOR + 1, 0.0)],
                    [
                        Some(plain(mono(fs, left.clone()))),
                        Some(plain(mono(fs, right.clone()))),
                    ],
                );
                module.set_param(FortunaState::CROSSFADER, crossfader);
                for deck in &mut module.decks {
                    deck.v = speed;
                    deck.p = speed / REST;
                }
                let out = Play::new(fs, false).render(&mut module, 4000, &[], |_, _| {});
                for &y in out.iter().flatten() {
                    assert!(
                        y.is_finite() && (y.abs() <= bound),
                        "{speed} {crossfader}: {y}"
                    );
                }
            }
        }
    }

    #[test]
    fn state_saves_decks_and_score_and_reads_leniently() {
        let mut state = FortunaState {
            decks: [Some(4), None],
            ..FortunaState::default()
        };
        let mut bar = vec![-1.0; ENTRIES];
        bar[3] = 1234.5;
        state.score.left.insert(7, bar);
        let text = ron::to_string(&state).unwrap();
        let read: FortunaState = ron::from_str(&text).unwrap();
        assert_eq!(read, state);
        assert_eq!(state.sample_ids(), [4]);
        let read: FortunaState =
            ron::from_str("(score: (right: {2: [5.0, -3.0], 400: [1.0], 3: [-1.0]}))").unwrap();
        let mut bar = vec![-1.0; ENTRIES];
        bar[0] = 5.0;
        assert_eq!(read.score.right, Lane::from([(2, bar)]));
        assert!(state.drop_sample(4).is_some());
        assert_eq!(state.sample_ids(), Vec::<u32>::new());
    }

    #[test]
    fn new_module_has_its_defaults() {
        let state = ModuleState::new("fortuna").unwrap();
        assert_eq!(state.params()[FortunaState::MOTOR], 1.0);
        assert_eq!(state.params()[FortunaState::CROSSFADER], 0.5);
        assert_eq!(state.sample_ids(), Vec::<u32>::new());
    }
}
