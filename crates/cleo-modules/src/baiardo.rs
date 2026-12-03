//! Baiardo: a drum machine of eight synthesised lines, four of white noise through a resonant
//! band-pass and four sines whose pitch an envelope raises, each with an attack-decay envelope,
//! a level and a sine-law pan, summed unclipped.

use crate::drum_line::{Hits, Kit, STEPS, line_names, line_states, plays};
use crate::{Line, LineState, PATTERNS, Pattern, State, exp_curve};
use cleo_dsp::{AttackDecay, AttackDecayRates, Noise, Response, Smoother, Svf};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub(crate) static BAIARDO: ModuleType = ModuleType {
    id: "baiardo",
    kind: Kind::Instrument,
    inputs: 0,
    params: &PARAMS,
    indicators: &[],
    uses_patterns: true,
    follows: false,
    sequences: true,
    presets: &[],
};

/// The step of the original's curves: a chunk of 44 frames at 44100 Hz.
const CHUNK_S: f64 = 44.0 / 44100.0;
const NOISE_LINES: usize = 4;
/// The gliding knobs' ramp.
const GLIDE_S: f64 = 0.02;
const NOISE_SEED: u32 = 0x2545_F491;
/// The osc lines' attack: 0.05 of the way to 1 a chunk.
const OSC_ATTACK: f64 = 0.05;

/// A line's control, its position 0–127.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Knob {
    Level,
    Pan,
    Attack,
    Decay,
    Cutoff,
    Resonance,
    ModAttack,
    ModDecay,
    Amount,
    Pitch,
}

pub(crate) const NOISE_KNOBS: [Knob; 6] = [
    Knob::Level,
    Knob::Pan,
    Knob::Attack,
    Knob::Decay,
    Knob::Cutoff,
    Knob::Resonance,
];
pub(crate) const OSC_KNOBS: [Knob; 7] = [
    Knob::Level,
    Knob::Pan,
    Knob::ModAttack,
    Knob::ModDecay,
    Knob::Amount,
    Knob::Decay,
    Knob::Pitch,
];
/// Every line's knobs, the noise lines' then the osc lines', each in its kind's order.
pub(crate) const KNOBS: usize = NOISE_LINES * NOISE_KNOBS.len() + NOISE_LINES * OSC_KNOBS.len();

/// Noise 1–4 on keys 48, 47, 45, 43, Osc 1–4 on 41, 40, 38, 36.
const LINES: [Line; 8] = [
    Line {
        id: "noise-1",
        name: "baiardo-noise-1",
        key: 48,
    },
    Line {
        id: "noise-2",
        name: "baiardo-noise-2",
        key: 47,
    },
    Line {
        id: "noise-3",
        name: "baiardo-noise-3",
        key: 45,
    },
    Line {
        id: "noise-4",
        name: "baiardo-noise-4",
        key: 43,
    },
    Line {
        id: "osc-1",
        name: "baiardo-osc-1",
        key: 41,
    },
    Line {
        id: "osc-2",
        name: "baiardo-osc-2",
        key: 40,
    },
    Line {
        id: "osc-3",
        name: "baiardo-osc-3",
        key: 38,
    },
    Line {
        id: "osc-4",
        name: "baiardo-osc-4",
        key: 36,
    },
];

/// A step's peak gain at levels 1–4.
const STEP_VELOCITIES: [f32; 4] = [0.125, 0.25, 0.5, 1.0];
/// A MIDI hit's peak gain is its velocity over this.
const MIDI_VELOCITY: f32 = 120.0;

/// A knob's position, 0–127.
const KNOB: ParamDesc = ParamDesc {
    id: "",
    name: "",
    min: 0.0,
    max: 127.0,
    default: 64.0,
    steps: Steps::Count(128),
    unit: None,
    smoothing_ms: None,
    shown: None,
    automated: true,
};

/// The line's knob's parameter: id `<line>-<knob>`, name `baiardo-<knob>`, its value text in
/// `unit` from the position by `shown`.
macro_rules! knob {
    ($line:literal, $knob:literal, $unit:ident, $shown:expr) => {
        ParamDesc {
            id: concat!($line, "-", $knob),
            name: concat!("baiardo-", $knob),
            unit: Some(Unit::$unit),
            shown: Some($shown),
            ..KNOB
        }
    };
}

/// Every knob in the `KNOBS`' order: each noise line's in `NOISE_KNOBS`' order, then each osc
/// line's in `OSC_KNOBS`'.
macro_rules! params {
    ($($noise:literal),*; $($osc:literal),*) => {
        [
            $(
                knob!($noise, "level", Db, |p| decibels(level_gain(p, false))),
                knob!($noise, "pan", Pan, pan_share),
                knob!($noise, "attack", Ms, |p| (1000.0 * noise_attack_s(p)) as f32),
                knob!($noise, "decay", Ms, |p| (1000.0 * decay_tau_s(p, false)) as f32),
                knob!($noise, "cutoff", Hz, |p| cutoff_hz(p) as f32),
                knob!($noise, "resonance", Q, |p| resonance_q(p) as f32),
            )*
            $(
                knob!($osc, "level", Db, |p| decibels(level_gain(p, true))),
                knob!($osc, "pan", Pan, pan_share),
                knob!($osc, "mod-attack", Ms, |p| (1000.0 * modulation_s(p)) as f32),
                knob!($osc, "mod-decay", Ms, |p| (1000.0 * modulation_s(p)) as f32),
                knob!($osc, "amount", Hz, |p| amount_hz(p) as f32),
                knob!($osc, "decay", Ms, |p| (1000.0 * decay_tau_s(p, true)) as f32),
                knob!($osc, "pitch", Hz, |p| pitch_hz(p) as f32),
            )*
        ]
    };
}

fn decibels(gain: f64) -> f32 {
    (20.0 * gain.log10()) as f32
}

/// −100 fully left to +100 fully right.
fn pan_share(position: f32) -> f32 {
    (200.0 * unit(position) - 100.0) as f32
}

static PARAMS: [ParamDesc; KNOBS] = params!(
    "noise-1", "noise-2", "noise-3", "noise-4";
    "osc-1", "osc-2", "osc-3", "osc-4"
);

/// The index into the `KNOBS` of the line's first knob.
fn first_knob(line: usize) -> usize {
    if line < NOISE_LINES {
        line * NOISE_KNOBS.len()
    } else {
        NOISE_LINES * NOISE_KNOBS.len() + (line - NOISE_LINES) * OSC_KNOBS.len()
    }
}

/// The line and its knob at an index into the `KNOBS`, and the knob's slot in its line.
fn knob_at(index: usize) -> (usize, usize, Knob) {
    let noise = NOISE_LINES * NOISE_KNOBS.len();
    if index < noise {
        let slot = index % NOISE_KNOBS.len();
        (index / NOISE_KNOBS.len(), slot, NOISE_KNOBS[slot])
    } else {
        let slot = (index - noise) % OSC_KNOBS.len();
        let line = NOISE_LINES + (index - noise) / OSC_KNOBS.len();
        (line, slot, OSC_KNOBS[slot])
    }
}

fn knobs(osc: bool) -> &'static [Knob] {
    if osc { &OSC_KNOBS } else { &NOISE_KNOBS }
}

fn unit(position: f32) -> f64 {
    f64::from(position.clamp(0.0, 127.0)) / 127.0
}

/// `ln(1 + c t) / ln(1 + c)`, the original's logarithmic knobs.
fn log_curve(position: f32, c: f64) -> f64 {
    (c * unit(position)).ln_1p() / c.ln_1p()
}

/// The band-pass's centre as heard: the original's unwarped bilinear design at `ω` rad/s peaks
/// at `(44100 / π) atan(ω / 88200)`.
fn cutoff_hz(position: f32) -> f64 {
    let omega = 628.0 + 554176.94 * 0.1 * exp_curve(unit(position), 4.5);
    (44100.0 / PI) * (omega / 88200.0).atan()
}

fn resonance_q(position: f32) -> f64 {
    1.0 + 19.0 * log_curve(position, 10.0)
}

/// The time from 0 to 0.9 of an attack rising by `a` of the way to 1 a chunk.
fn attack_s(a: f64) -> f64 {
    CHUNK_S * 0.1_f64.ln() / (1.0 - a).ln()
}

fn noise_attack_s(position: f32) -> f64 {
    attack_s(0.4 - 0.399 * log_curve(position, 11.40728))
}

fn decay_tau_s(position: f32, osc: bool) -> f64 {
    let c = if osc { 66052.6 } else { 28.90089 };
    -CHUNK_S / (0.9 + 0.099 * log_curve(position, c)).ln()
}

fn level_gain(position: f32, osc: bool) -> f64 {
    if osc {
        4.0 * exp_curve(unit(position), 5.06689)
    } else {
        5.0 * exp_curve(unit(position), 2.14057)
    }
}

fn pitch_hz(position: f32) -> f64 {
    20.0 + 1980.0 * exp_curve(unit(position), 3.91693)
}

fn amount_hz(position: f32) -> f64 {
    2000.0 * exp_curve(unit(position), 2.80364)
}

/// The modulation's rise or fall: 1 ms at 0 to 2 s at 127.
fn modulation_s(position: f32) -> f64 {
    CHUNK_S / (1.0 - 0.9995 * log_curve(position, 2147483497.5))
}

fn band_pass(cutoff: f32, resonance: f32, fs: f64) -> Svf {
    Svf::new(
        Response::BandPass,
        cutoff_hz(cutoff),
        resonance_q(resonance),
        fs,
    )
}

enum Source {
    Noise {
        filter: Svf,
        cutoff: Smoother,
        resonance: Smoother,
    },
    Osc {
        /// In periods, 0 at each hit.
        phase: f64,
        pitch: Smoother,
        amount: Smoother,
        pitch_hz: f64,
        amount_hz: f64,
        /// The pitch envelope `m`, rising from 0 at the hit to 1, then falling to 0.
        modulation: f64,
        rising: bool,
        /// `m`'s steps a sample.
        rise: f64,
        fall: f64,
    },
}

impl Source {
    /// The next sample from the shared `noise` sample.
    fn tick(&mut self, noise: f32, fs: f64) -> f32 {
        match self {
            Self::Noise {
                filter,
                cutoff,
                resonance,
            } => {
                if cutoff.is_moving() || resonance.is_moving() {
                    let (cutoff, resonance) = (cutoff.tick(), resonance.tick());
                    filter.set(
                        Response::BandPass,
                        cutoff_hz(cutoff),
                        resonance_q(resonance),
                        fs,
                    );
                }
                filter.tick(f64::from(noise)) as f32
            }
            Self::Osc {
                phase,
                pitch,
                amount,
                pitch_hz: pitch_now,
                amount_hz: amount_now,
                modulation,
                rising,
                rise,
                fall,
            } => {
                if pitch.is_moving() || amount.is_moving() {
                    *pitch_now = pitch_hz(pitch.tick());
                    *amount_now = amount_hz(amount.tick());
                }
                let out = (TAU * *phase).sin() as f32;
                *phase += (*pitch_now + *amount_now * *modulation) / fs;
                *phase -= phase.floor();
                if *rising {
                    *modulation += *rise;
                    if *modulation >= 1.0 {
                        *modulation = 1.0;
                        *rising = false;
                    }
                } else {
                    *modulation = (*modulation - *fall).max(0.0);
                }
                out
            }
        }
    }
}

struct Voice {
    osc: bool,
    /// Each knob's latest position, in its kind's order.
    targets: [f32; OSC_KNOBS.len()],
    level: Smoother,
    pan: Smoother,
    /// The level times the pan's gains, left and right.
    mix: [f32; 2],
    envelope: AttackDecay,
    rates: AttackDecayRates,
    /// The last hit's peak gain, the envelope's unit.
    velocity: f32,
    source: Source,
}

impl Voice {
    fn new(osc: bool, positions: &[f32], fs: f64) -> Self {
        let glide = |position: f32| Smoother::new(position, GLIDE_S, fs);
        let mut targets = [0.0; OSC_KNOBS.len()];
        targets[..positions.len()].copy_from_slice(positions);
        let at = |knob: Knob| targets[knobs(osc).iter().position(|&k| k == knob).unwrap()];
        let source = if osc {
            Source::Osc {
                phase: 0.0,
                pitch: glide(at(Knob::Pitch)),
                amount: glide(at(Knob::Amount)),
                pitch_hz: pitch_hz(at(Knob::Pitch)),
                amount_hz: amount_hz(at(Knob::Amount)),
                modulation: 0.0,
                rising: false,
                rise: 1.0 / (modulation_s(at(Knob::ModAttack)) * fs),
                fall: 1.0 / (modulation_s(at(Knob::ModDecay)) * fs),
            }
        } else {
            Source::Noise {
                filter: band_pass(at(Knob::Cutoff), at(Knob::Resonance), fs),
                cutoff: glide(at(Knob::Cutoff)),
                resonance: glide(at(Knob::Resonance)),
            }
        };
        let mut line = Self {
            osc,
            targets,
            level: glide(at(Knob::Level)),
            pan: glide(at(Knob::Pan)),
            mix: [0.0; 2],
            envelope: AttackDecay::default(),
            rates: AttackDecayRates::from_times(1.0, 1.0, 1.0, 0.0, fs),
            velocity: 1.0,
            source,
        };
        line.set_rates(fs);
        line.set_mix();
        line
    }

    fn at(&self, knob: Knob) -> f32 {
        self.targets[knobs(self.osc).iter().position(|&k| k == knob).unwrap()]
    }

    fn set_rates(&mut self, fs: f64) {
        let attack = if self.osc {
            attack_s(OSC_ATTACK)
        } else {
            noise_attack_s(self.at(Knob::Attack))
        };
        let tau = decay_tau_s(self.at(Knob::Decay), self.osc);
        // ungated, the decay falls by the release's factor
        self.rates = AttackDecayRates::from_times(attack, tau, tau, 0.0, fs);
    }

    fn set_mix(&mut self) {
        let level = level_gain(self.level.value(), self.osc);
        let (right, left) = (FRAC_PI_2 * unit(self.pan.value())).sin_cos();
        self.mix = [(level * left) as f32, (level * right) as f32];
    }

    /// Takes every gliding knob's position at once, as a silent line does.
    fn jump(&mut self, fs: f64) {
        self.level.jump(self.at(Knob::Level));
        self.pan.jump(self.at(Knob::Pan));
        self.set_mix();
        if self.osc {
            let (pitch_at, amount_at) = (self.at(Knob::Pitch), self.at(Knob::Amount));
            if let Source::Osc {
                pitch,
                amount,
                pitch_hz: pitch_now,
                amount_hz: amount_now,
                ..
            } = &mut self.source
            {
                pitch.jump(pitch_at);
                amount.jump(amount_at);
                (*pitch_now, *amount_now) = (pitch_hz(pitch_at), amount_hz(amount_at));
            }
        } else {
            let (cutoff_at, resonance_at) = (self.at(Knob::Cutoff), self.at(Knob::Resonance));
            if let Source::Noise {
                filter,
                cutoff,
                resonance,
            } = &mut self.source
            {
                cutoff.jump(cutoff_at);
                resonance.jump(resonance_at);
                let (cutoff, q) = (cutoff_hz(cutoff_at), resonance_q(resonance_at));
                filter.set(Response::BandPass, cutoff, q, fs);
            }
        }
    }

    fn set_knob(&mut self, slot: usize, knob: Knob, position: f32, fs: f64) {
        self.targets[slot] = position;
        let silent = self.envelope.is_idle();
        let glide = |smoother: &mut Smoother| {
            if silent {
                smoother.jump(position);
            } else {
                smoother.set_target(position);
            }
        };
        match (knob, &mut self.source) {
            (Knob::Level, _) => glide(&mut self.level),
            (Knob::Pan, _) => glide(&mut self.pan),
            (Knob::Attack | Knob::Decay, _) => self.set_rates(fs),
            (Knob::Cutoff, Source::Noise { cutoff, .. }) => glide(cutoff),
            (Knob::Resonance, Source::Noise { resonance, .. }) => glide(resonance),
            (Knob::Pitch, Source::Osc { pitch, .. }) => glide(pitch),
            (Knob::Amount, Source::Osc { amount, .. }) => glide(amount),
            (Knob::ModAttack, Source::Osc { rise, .. }) => {
                *rise = 1.0 / (modulation_s(position) * fs);
            }
            (Knob::ModDecay, Source::Osc { fall, .. }) => {
                *fall = 1.0 / (modulation_s(position) * fs);
            }
            _ => unreachable!("{knob:?} is not a knob of this line"),
        }
        if silent {
            self.jump(fs);
        }
    }

    /// The attack rises from the current gain towards the new peak `velocity`.
    fn hit(&mut self, velocity: f32, fs: f64) {
        if self.envelope.is_idle() {
            self.jump(fs);
        }
        self.envelope
            .retrigger(f64::from(self.velocity) / f64::from(velocity));
        self.velocity = velocity;
        if let Source::Osc {
            phase,
            modulation,
            rising,
            ..
        } = &mut self.source
        {
            (*phase, *modulation, *rising) = (0.0, 0.0, true);
        }
    }

    /// The line's gains this sample, left and right.
    fn tick_gains(&mut self) -> (f32, f32) {
        let envelope = self.envelope.tick(&self.rates, false);
        if self.level.is_moving() || self.pan.is_moving() {
            self.level.tick();
            self.pan.tick();
            self.set_mix();
        }
        let gain = envelope * self.velocity;
        (gain * self.mix[0], gain * self.mix[1])
    }
}

/// Baiardo's eight lines, Noise 1–4 then Osc 1–4.
pub(crate) struct Voices {
    fs: f64,
    noise: Noise,
    lines: Vec<Voice>,
}

impl Voices {
    /// `knobs` holds every knob's position, as `KNOBS` orders them.
    pub(crate) fn new(knobs: &[f32], fs: f64) -> Self {
        assert_eq!(knobs.len(), KNOBS, "every knob's position");
        let (noise_knobs, osc_knobs) = knobs.split_at(NOISE_LINES * NOISE_KNOBS.len());
        let lines = (noise_knobs.chunks(NOISE_KNOBS.len()))
            .map(|positions| Voice::new(false, positions, fs))
            .chain(
                (osc_knobs.chunks(OSC_KNOBS.len()))
                    .map(|positions| Voice::new(true, positions, fs)),
            )
            .collect();
        Self {
            fs,
            noise: Noise::new(NOISE_SEED),
            lines,
        }
    }

    /// Sets the knob at `index` into the `KNOBS`, which acts on a sounding hit from the next
    /// sample: gliding over 20 ms but for the attack, decay and the modulation's times.
    pub(crate) fn set_knob(&mut self, index: usize, position: f32) {
        let (line, slot, knob) = knob_at(index);
        self.lines[line].set_knob(slot, knob, position, self.fs);
    }

    /// Hits `line` at the peak gain `velocity`, more than 0.
    pub(crate) fn hit(&mut self, line: usize, velocity: f32) {
        self.lines[line].hit(velocity, self.fs);
    }

    /// Every line at its end.
    pub(crate) fn silence(&mut self) {
        for line in &mut self.lines {
            line.envelope = AttackDecay::default();
        }
    }

    /// Writes the lines' sum into `frames` of both outputs; a line at its end computes nothing.
    pub(crate) fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let [left, right] = outputs;
        let (left, right) = (&mut left[frames.clone()], &mut right[frames]);
        left.fill(0.0);
        right.fill(0.0);
        let noise = self.noise.clone();
        for line in &mut self.lines {
            let mut noise = noise.clone();
            for (left, right) in left.iter_mut().zip(right.iter_mut()) {
                if line.envelope.is_idle() {
                    break;
                }
                let (left_gain, right_gain) = line.tick_gains();
                let x = line.source.tick(noise.next().unwrap_or_default(), self.fs);
                *left += left_gain * x;
                *right += right_gain * x;
            }
        }
        for _ in 0..left.len() {
            self.noise.next();
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BaiardoKit;

impl Kit for BaiardoKit {
    const LINES: &'static [Line] = &LINES;
    const NAMES: &'static [&'static str] = &line_names(&LINES);
    type Values = [Option<u8>; OSC_KNOBS.len()];

    /// Every knob of the line.
    fn values(line: usize) -> &'static [ParamDesc] {
        let first = first_knob(line);
        &PARAMS[first..first + knobs(line >= NOISE_LINES).len()]
    }
}

/// Baiardo playing its patterns' hits and recorded knob positions and MIDI notes on `Voices`.
struct Baiardo {
    patterns: Vec<Hits<BaiardoKit>>,
    /// One a line.
    states: Vec<LineState>,
    playing: u8,
    voices: Voices,
}

impl Baiardo {
    /// A step's recorded values set their knobs, hit or not, before its hits sound.
    fn play_step(&mut self, sixteenth: u8) {
        let step = u16::from(sixteenth) % STEPS;
        let pattern = &self.patterns[usize::from(self.playing)];
        for (line, level, values) in pattern.step_cells(step) {
            let first = first_knob(line);
            for (index, desc) in BaiardoKit::values(line).iter().enumerate() {
                if let Some(value) = values[index] {
                    self.voices.set_knob(first + index, desc.from_midi(value));
                }
            }
            if (level > 0) && plays(&self.states, line) {
                self.voices
                    .hit(line, STEP_VELOCITIES[usize::from(level - 1)]);
            }
        }
    }

    fn note_on(&mut self, key: u8, velocity: u8) {
        let Some(line) = LINES.iter().position(|line| line.key == key) else {
            return;
        };
        if plays(&self.states, line) {
            self.voices.hit(line, f32::from(velocity) / MIDI_VELOCITY);
        }
    }
}

impl Module for Baiardo {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.voices.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            match event.kind {
                EventKind::Step {
                    sixteenth,
                    sequence: false,
                    ..
                } => self.play_step(sixteenth),
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => self.note_on(key, velocity),
                EventKind::Param { index, value } => {
                    self.voices.set_knob(usize::from(index), value);
                }
                EventKind::Pattern { index, .. } => self.playing = index,
                _ => {}
            }
        }
        let frames = block.frames();
        self.voices.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)` or its line states' `Vec`, which goes back
    /// holding what it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, Hits<BaiardoKit>)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        } else if let Some(states) = edit.downcast_mut::<Vec<LineState>>() {
            std::mem::swap(states, &mut self.states);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.voices.silence();
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BaiardoState {
    #[serde(skip)]
    params: Vec<f32>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<Hits<BaiardoKit>>,
    #[serde(deserialize_with = "line_states::<BaiardoKit, _>")]
    lines: Vec<LineState>,
}

impl Default for BaiardoState {
    fn default() -> Self {
        Self {
            params: PARAMS.iter().map(|desc| desc.default).collect(),
            patterns: vec![Hits::default(); usize::from(PATTERNS)],
            lines: vec![LineState::Normal; LINES.len()],
        }
    }
}

impl State for BaiardoState {
    fn module_type(&self) -> &'static ModuleType {
        &BAIARDO
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Baiardo {
            patterns: self.patterns.clone(),
            states: self.lines.clone(),
            playing: 0,
            voices: Voices::new(&self.params, setup.fs),
        })
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Baiardo(self.patterns[usize::from(index)].clone()))
    }

    fn lines(&self) -> &'static [Line] {
        &LINES
    }

    /// A noise line has six knobs, an osc line seven.
    fn param_line(&self, index: usize) -> Option<usize> {
        (index < KNOBS).then(|| knob_at(index).0)
    }

    fn line_states(&self) -> &[LineState] {
        &self.lines
    }

    fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        self.lines.copy_from_slice(states);
        Box::new(self.lines.clone())
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Baiardo(hits) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = hits.clone();
        Box::new((index, hits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PatternHits;
    use crate::test_events::{BLOCK, note, process_stereo, step};
    use cleo_dsp::test_util::{RATES, period_frequency, response, rms_db, silent_from};
    use cleo_dsp::{ATTACK_END, time};

    const POSITIONS: [f32; 5] = [0.0, 32.0, 64.0, 96.0, 127.0];
    const NOISE: usize = 0;
    const OSC: usize = 4;

    /// The index of `line`'s `knob` into the `KNOBS`.
    fn index(line: usize, knob: Knob) -> usize {
        (0..KNOBS)
            .find(|&index| {
                let (at, _, own) = knob_at(index);
                (at == line) && (own == knob)
            })
            .expect("a knob of the line")
    }

    /// Every knob at 64 but those given.
    fn voices(fs: f64, knobs: &[(usize, Knob, f32)]) -> Voices {
        let mut positions = [64.0; KNOBS];
        for &(line, knob, position) in knobs {
            positions[index(line, knob)] = position;
        }
        Voices::new(&positions, fs)
    }

    fn run(voices: &mut Voices, len: usize) -> [Vec<f32>; 2] {
        let (mut left, mut right) = (vec![0.0; len], vec![0.0; len]);
        voices.render(&mut [&mut left, &mut right], 0..len);
        [left, right]
    }

    fn gains(line: &mut Voice, len: usize) -> Vec<f32> {
        (0..len).map(|_| line.tick_gains().0).collect()
    }

    /// The time where `levels`, sample 0 at time 0, first reaches `level`, between samples.
    fn crossing_s(levels: &[f32], level: f32, fs: f64) -> f64 {
        let i = levels.iter().position(|&v| v >= level).expect("reached");
        let fraction = (level - levels[i - 1]) / (levels[i] - levels[i - 1]);
        (i as f64 - 1.0 + f64::from(fraction)) / fs
    }

    fn within(value: f64, stated: f64, tolerance: f64) -> bool {
        (value / stated - 1.0).abs() < tolerance
    }

    const NORMAL: [LineState; 8] = [LineState::Normal; 8];

    fn baiardo(hits: Hits<BaiardoKit>, states: &[LineState]) -> Baiardo {
        let state = BaiardoState::default();
        Baiardo {
            patterns: vec![hits],
            states: states.to_vec(),
            playing: 0,
            voices: Voices::new(&state.params, 44100.0),
        }
    }

    /// The lines sounding, each with its peak gain.
    fn sounding(machine: &Baiardo) -> Vec<(usize, f32)> {
        (machine.voices.lines.iter().enumerate())
            .filter(|(_, voice)| !voice.envelope.is_idle())
            .map(|(line, voice)| (line, voice.velocity))
            .collect()
    }

    #[test]
    fn param_ids_name_their_line_and_knob() {
        let id = |knob: Knob| match knob {
            Knob::Level => "level",
            Knob::Pan => "pan",
            Knob::Attack => "attack",
            Knob::Decay => "decay",
            Knob::Cutoff => "cutoff",
            Knob::Resonance => "resonance",
            Knob::ModAttack => "mod-attack",
            Knob::ModDecay => "mod-decay",
            Knob::Amount => "amount",
            Knob::Pitch => "pitch",
        };
        for (index, desc) in PARAMS.iter().enumerate() {
            let (line, slot, knob) = knob_at(index);
            assert_eq!(desc.id, format!("{}-{}", LINES[line].id, id(knob)));
            assert_eq!(desc.name, format!("baiardo-{}", id(knob)));
            assert_eq!(BaiardoKit::values(line)[slot].id, desc.id);
        }
    }

    #[test]
    fn each_key_hits_its_line_and_a_muted_one_is_silent() {
        for (index, line) in LINES.iter().enumerate() {
            let mut machine = baiardo(Hits::default(), &NORMAL);
            process_stereo(&mut machine, 10, BLOCK, &[(0, note(line.key, 127))]);
            assert_eq!(sounding(&machine), [(index, 127.0 / 120.0)], "{}", line.id);
            let mut muted = NORMAL;
            muted[index] = LineState::Muted;
            let mut machine = baiardo(Hits::default(), &muted);
            process_stereo(&mut machine, 10, BLOCK, &[(0, note(line.key, 127))]);
            assert_eq!(sounding(&machine), [], "{} muted", line.id);
        }
        let mut machine = baiardo(Hits::default(), &NORMAL);
        process_stereo(&mut machine, 10, BLOCK, &[(0, note(60, 127))]);
        assert_eq!(sounding(&machine), [], "a key of no line");
    }

    #[test]
    fn steps_hit_at_their_levels_velocities() {
        let mut hits = Hits::<BaiardoKit>::default();
        for level in 1..=4 {
            hits.set_level(0, usize::from(level), level);
        }
        let sequence = EventKind::Step {
            bar: 0,
            sixteenth: 0,
            sequence: true,
        };
        let mut machine = baiardo(hits.clone(), &NORMAL);
        process_stereo(&mut machine, 10, BLOCK, &[(0, sequence)]);
        assert_eq!(sounding(&machine), [], "a sequence bar plays no hit");
        let mut machine = baiardo(hits, &NORMAL);
        process_stereo(&mut machine, 10, BLOCK, &[(0, step(0))]);
        assert_eq!(
            sounding(&machine),
            [(1, 0.125), (2, 0.25), (3, 0.5), (4, 1.0)]
        );
    }

    #[test]
    fn a_steps_value_reaches_a_sounding_hits_knob_and_stays() {
        const PITCH: usize = 6;
        let pitch = index(OSC, Knob::Pitch);
        let mut hits = Hits::<BaiardoKit>::default();
        hits.set_level(0, OSC, 4);
        PatternHits::set_value(&mut hits, 1, OSC, PITCH, 127);
        let mut machine = baiardo(hits, &NORMAL);
        process_stereo(&mut machine, 100, BLOCK, &[(0, step(0)), (50, step(1))]);
        let voice = &machine.voices.lines[OSC];
        assert_eq!(voice.at(Knob::Pitch), 127.0);
        assert!(
            matches!(&voice.source, Source::Osc { pitch, .. } if pitch.is_moving()),
            "gliding on the sounding hit"
        );
        process_stereo(&mut machine, 10, BLOCK, &[(0, step(2))]);
        assert_eq!(machine.voices.lines[OSC].at(Knob::Pitch), 127.0, "kept");
        let param = EventKind::Param {
            index: pitch as u16,
            value: 3.0,
        };
        process_stereo(&mut machine, 10, BLOCK, &[(0, param)]);
        assert_eq!(
            machine.voices.lines[OSC].at(Knob::Pitch),
            3.0,
            "a Param event"
        );
        process_stereo(&mut machine, 10, BLOCK, &[(0, step(1))]);
        assert_eq!(
            machine.voices.lines[OSC].at(Knob::Pitch),
            127.0,
            "recorded again"
        );
    }

    #[test]
    fn knob_indices_cover_every_line_once() {
        assert_eq!(KNOBS, 52);
        assert_eq!(knob_at(0), (0, 0, Knob::Level));
        assert_eq!(knob_at(23), (3, 5, Knob::Resonance));
        assert_eq!(knob_at(24), (4, 0, Knob::Level));
        assert_eq!(knob_at(51), (7, 6, Knob::Pitch));
    }

    #[test]
    fn band_pass_peaks_at_the_heard_cutoff_with_gain_1() {
        let heard = [99.9, 308.7, 956.3, 2931.1, 7946.2];
        for fs in RATES {
            for (position, stated) in POSITIONS.into_iter().zip(heard) {
                let f = cutoff_hz(position);
                assert!(within(f, stated, 1e-3), "{position}: {f} Hz");
                for resonance in [0.0, 127.0] {
                    let mut filter = band_pass(position, resonance, fs);
                    let ir: Vec<f32> = (0..fs as usize)
                        .map(|n| filter.tick(if n == 0 { 1.0 } else { 0.0 }) as f32)
                        .collect();
                    let gain_db = 20.0 * response(&ir, f, fs).0.log10();
                    assert!(gain_db.abs() < 0.1, "{position}, {resonance} at {fs} Hz");
                    if resonance > 0.0 {
                        let peak = (-50..=50)
                            .map(|k| f * (1.0 + 0.0005 * f64::from(k)))
                            .max_by(|&a, &b| {
                                (response(&ir, a, fs).0).total_cmp(&response(&ir, b, fs).0)
                            })
                            .unwrap();
                        assert!(within(peak, f, 0.01), "{position} at {fs} Hz: {peak}");
                    }
                }
            }
        }
    }

    #[test]
    fn q_follows_the_resonance_curve() {
        let stated = [1.0, 10.971, 15.249, 18.012, 20.0];
        for fs in RATES {
            let f = cutoff_hz(64.0);
            for (position, stated) in POSITIONS.into_iter().zip(stated) {
                let mut filter = band_pass(64.0, position, fs);
                let ir: Vec<f32> = (0..(fs / 4.0) as usize)
                    .map(|n| filter.tick(if n == 0 { 1.0 } else { 0.0 }) as f32)
                    .collect();
                // the −3 dB edge between `inside` and `outside`
                let edge = |mut inside: f64, mut outside: f64| {
                    for _ in 0..40 {
                        let middle = (inside * outside).sqrt();
                        if response(&ir, middle, fs).0 > 0.5_f64.sqrt() {
                            inside = middle;
                        } else {
                            outside = middle;
                        }
                    }
                    (PI * inside / fs).tan()
                };
                let (low, high) = (edge(f, 10.0), edge(f, 0.45 * fs));
                // the bilinear band-pass's edges lie Ω₀ / Q apart in the warped frequency
                let q = (low * high).sqrt() / (high - low);
                assert!(within(q, stated, 0.01), "{position} at {fs} Hz: Q {q}");
                assert!(within(resonance_q(position), stated, 1e-4));
            }
        }
    }

    #[test]
    fn attacks_reach_09_in_their_time() {
        let noise_ms = [4.50, 11.20, 22.40, 54.51, 2296.2];
        for fs in RATES {
            for (position, stated) in POSITIONS.into_iter().zip(noise_ms) {
                let mut voices = voices(fs, &[(NOISE, Knob::Attack, position)]);
                let line = &mut voices.lines[NOISE];
                line.hit(1.0, fs);
                let len = (stated / 1000.0 * fs * 1.1) as usize;
                let levels: Vec<f32> = std::iter::once(0.0)
                    .chain((0..len).map(|_| line.envelope.tick(&line.rates, false)))
                    .collect();
                let ms = 1000.0 * crossing_s(&levels, ATTACK_END, fs);
                assert!(within(ms, stated, 0.01), "{position} at {fs} Hz: {ms} ms");
            }
            let mut voices = voices(fs, &[]);
            let line = &mut voices.lines[OSC];
            line.hit(1.0, fs);
            let levels: Vec<f32> = std::iter::once(0.0)
                .chain((0..(0.05 * fs) as usize).map(|_| line.envelope.tick(&line.rates, false)))
                .collect();
            let ms = 1000.0 * crossing_s(&levels, ATTACK_END, fs);
            assert!(within(ms, 44.79, 0.01), "osc at {fs} Hz: {ms} ms");
        }
    }

    #[test]
    fn decays_fall_by_their_time_constants() {
        let noise_ms = [9.470, 25.478, 49.329, 112.362, 997.233];
        let osc_ms = [9.470, 74.541, 139.769, 284.876, 997.233];
        for fs in RATES {
            for (line, stated_ms) in [(NOISE, noise_ms), (OSC, osc_ms)] {
                for (position, stated) in POSITIONS.into_iter().zip(stated_ms) {
                    let knobs = [(line, Knob::Decay, position), (line, Knob::Attack, 0.0)];
                    let mut voices = voices(fs, if line == NOISE { &knobs } else { &knobs[..1] });
                    let line = &mut voices.lines[line];
                    line.hit(1.0, fs);
                    while line.envelope.is_attacking() {
                        line.envelope.tick(&line.rates, false);
                    }
                    let span = (stated / 1000.0 * fs) as usize;
                    let levels: Vec<f32> = (0..=span)
                        .map(|_| line.envelope.tick(&line.rates, false))
                        .collect();
                    let ms = 1000.0 * span as f64 / (fs * f64::from(levels[0] / levels[span]).ln());
                    assert!(within(ms, stated, 0.01), "{position} at {fs} Hz: {ms} ms");
                }
            }
        }
    }

    /// A line's left gains: a hit at `first`, one at `second` at half the decay.
    fn retriggered(line: usize, first: f32, second: f32, fs: f64) -> Vec<f32> {
        let mut voices = voices(fs, &[(line, Knob::Pan, 0.0)]);
        let line = &mut voices.lines[line];
        line.hit(first, fs);
        let mut heard = Vec::new();
        while line.envelope.is_attacking() {
            heard.push(line.tick_gains().0);
        }
        let half = decay_tau_s(64.0, line.osc) * 2.0_f64.ln();
        heard.extend(gains(line, time::samples(half, fs) as usize));
        line.hit(second, fs);
        heard.extend(gains(line, (0.2 * fs) as usize));
        heard
    }

    #[test]
    fn retrigger_rises_from_the_current_gain() {
        let largest_step = |gains: &[f32]| {
            (gains.windows(2)).fold(0.0_f32, |step, pair| step.max((pair[1] - pair[0]).abs()))
        };
        for fs in RATES {
            for line in [NOISE, OSC] {
                let mut voices = voices(fs, &[(line, Knob::Pan, 0.0)]);
                voices.lines[line].hit(1.0, fs);
                let lone = gains(&mut voices.lines[line], 100);
                // the first step, from silence, is the attack's largest
                let attack_step = lone[0];
                for (first, second) in [(0.125, 1.0), (1.0, 0.125), (1.0, 1.0), (0.125, 0.125)] {
                    let heard = retriggered(line, first, second, fs);
                    let step = largest_step(&heard);
                    assert!(
                        step <= attack_step,
                        "line {line}, {first} then {second} at {fs} Hz: {step} over {attack_step}"
                    );
                }
            }
        }
    }

    #[test]
    fn osc_phase_is_zero_at_each_hit() {
        for fs in RATES {
            let mut voices = voices(
                fs,
                &[
                    (OSC, Knob::Decay, 0.0),
                    (OSC, Knob::Amount, 100.0),
                    (OSC, Knob::Pitch, 40.0),
                ],
            );
            let gap = (0.3 * fs) as usize;
            let len = (0.01 * fs) as usize;
            voices.hit(OSC, 1.0);
            let first = run(&mut voices, gap);
            voices.hit(OSC, 1.0);
            let second = run(&mut voices, len);
            let difference: Vec<f32> = (first[0][..len].iter().zip(&second[0]))
                .map(|(a, b)| a - b)
                .collect();
            let below_db = rms_db(&difference) - rms_db(&first[0][..len]);
            assert!(below_db < -120.0, "at {fs} Hz: {below_db} dB");
        }
    }

    #[test]
    fn osc_pitch_follows_its_curve() {
        let stated = [20.00, 87.67, 269.22, 756.34, 2000.00];
        for fs in RATES {
            for (position, stated) in POSITIONS.into_iter().zip(stated) {
                let knobs = [
                    (OSC, Knob::Pitch, position),
                    (OSC, Knob::Amount, 0.0),
                    (OSC, Knob::Decay, 127.0),
                ];
                let mut voices = voices(fs, &knobs);
                voices.hit(OSC, 1.0);
                let heard = run(&mut voices, fs as usize);
                let frequency = period_frequency(&heard[0][(0.1 * fs) as usize..], fs).unwrap();
                let cents = 1200.0 * (frequency / stated).log2();
                assert!(cents.abs() < 1.0, "{position} at {fs} Hz: {frequency} Hz");
            }
        }
    }

    /// The osc line's frequency each sample from its hit: its phase's steps.
    fn frequencies(line: &mut Voice, fs: f64, len: usize) -> Vec<f64> {
        let mut last = 0.0;
        (0..len)
            .map(|_| {
                line.source.tick(0.0, fs);
                let Source::Osc { phase, .. } = line.source else {
                    unreachable!("an osc line")
                };
                let step = (phase - last).rem_euclid(1.0);
                last = phase;
                step * fs
            })
            .collect()
    }

    #[test]
    fn osc_frequency_rises_and_falls_by_the_modulation() {
        let cents = |a: f64, b: f64| (1200.0 * (a / b).log2()).abs();
        for fs in RATES {
            for (rise, fall) in [
                (0.0, 127.0),
                (32.0, 64.0),
                (64.0, 32.0),
                (96.0, 0.0),
                (127.0, 96.0),
            ] {
                let knobs = [
                    (OSC, Knob::Pitch, 20.0),
                    (OSC, Knob::Amount, 90.0),
                    (OSC, Knob::ModAttack, rise),
                    (OSC, Knob::ModDecay, fall),
                ];
                let mut voices = voices(fs, &knobs);
                let line = &mut voices.lines[OSC];
                line.hit(1.0, fs);
                let (rise_s, fall_s) = (modulation_s(rise), modulation_s(fall));
                let len = ((rise_s + fall_s) * fs) as usize + 10;
                let heard = frequencies(line, fs, len);
                let (pitch, top) = (pitch_hz(20.0), pitch_hz(20.0) + amount_hz(90.0));
                // m holds 1 for one sample, and is exactly 0 again after its fall
                let highest = heard.iter().copied().fold(0.0, f64::max);
                let topped = heard.iter().position(|&f| highest - f < 1e-6).unwrap();
                let fallen = topped
                    + heard[topped..]
                        .iter()
                        .position(|&f| (f - heard[0]).abs() < 1e-6)
                        .unwrap();
                assert!(cents(highest, top) < 1.0, "the top");
                assert!(cents(heard[0], pitch) < 1.0, "the start");
                assert!(cents(heard[len - 1], pitch) < 1.0, "after the fall");
                let topped_s = topped as f64 / fs;
                assert!(
                    within(topped_s, rise_s, 0.01),
                    "{rise} at {fs} Hz: {topped_s} s"
                );
                let fall_heard = (fallen - topped) as f64 / fs;
                assert!(
                    within(fall_heard, fall_s, 0.01),
                    "{fall} at {fs} Hz: {fall_heard} s"
                );
            }
        }
        let chunks = [
            (0.0, 1.0),
            (1.0, 5.0),
            (16.0, 11.0),
            (64.0, 31.0),
            (127.0, 2000.0),
        ];
        // the original's whole chunks are `⌈1 / a⌉`; 1 / a is 2000 at 127 but for rounding
        for (position, measured) in chunks {
            let chunks = modulation_s(position) / CHUNK_S;
            assert!(
                (chunks > measured - 1.0) && (chunks <= measured + 1e-9),
                "{position}: {chunks}"
            );
        }
    }

    #[test]
    fn levels_and_pan_follow_their_laws() {
        let fs = 44100.0;
        for line in [NOISE, OSC] {
            for level in POSITIONS {
                for pan in POSITIONS {
                    let mut voices =
                        voices(fs, &[(line, Knob::Level, level), (line, Knob::Pan, pan)]);
                    let line = &mut voices.lines[line];
                    line.hit(0.5, fs);
                    let mut envelope = AttackDecay::default();
                    envelope.trigger();
                    let rates = line.rates;
                    for _ in 0..1000 {
                        let (left, right) = line.tick_gains();
                        let gain = f64::from(envelope.tick(&rates, false))
                            * 0.5
                            * level_gain(level, line.osc);
                        let (sin, cos) = (FRAC_PI_2 * f64::from(pan) / 127.0).sin_cos();
                        assert!(
                            (f64::from(left) - gain * cos).abs() < 1e-6,
                            "{level}, {pan}"
                        );
                        assert!(
                            (f64::from(right) - gain * sin).abs() < 1e-6,
                            "{level}, {pan}"
                        );
                    }
                }
            }
        }
        assert_eq!(level_gain(127.0, false), 5.0);
        assert_eq!(level_gain(127.0, true), 4.0);
        assert_eq!(level_gain(0.0, true), 0.0);
    }

    #[test]
    fn knobs_act_on_a_sounding_hit() {
        let fs = 48000.0;
        let mut voices = voices(fs, &[(NOISE, Knob::Level, 0.0)]);
        voices.hit(NOISE, 1.0);
        run(&mut voices, 100);
        voices.set_knob(index(NOISE, Knob::Level), 127.0);
        voices.set_knob(index(NOISE, Knob::Decay), 0.0);
        let line = &mut voices.lines[NOISE];
        let decay = line.rates.release;
        assert_eq!(
            decay,
            time::decay_multiplier(decay_tau_s(0.0, false), fs),
            "at once"
        );
        line.tick_gains();
        assert!(line.level.is_moving(), "a glide");
        gains(line, time::samples(GLIDE_S, fs) as usize);
        assert_eq!(line.level.value(), 127.0, "over 20 ms");
    }

    #[test]
    fn a_line_reaches_zero_within_twice_its_decay_to_minus_60_db_plus_1_s() {
        for fs in RATES {
            for line in [NOISE, OSC] {
                for decay in POSITIONS {
                    let knobs = [(line, Knob::Decay, decay), (line, Knob::Attack, 0.0)];
                    let mut voices = voices(fs, if line == NOISE { &knobs } else { &knobs[..1] });
                    voices.hit(line, 1.0);
                    let tau = decay_tau_s(decay, line >= OSC);
                    let len = ((2.0 * tau * 1000.0_f64.ln() + 1.0) * fs) as usize;
                    let heard = run(&mut voices, len);
                    assert!(
                        silent_from(&heard[0]).is_some(),
                        "line {line}, {decay} at {fs} Hz"
                    );
                    assert!(voices.lines[line].envelope.is_idle());
                }
            }
        }
    }

    #[test]
    fn every_control_extreme_stays_within_the_bound() {
        let (line_bound, sum_bound) = (10.0_f32.powf(24.0 / 20.0), 10.0_f32.powf(36.0 / 20.0));
        for fs in RATES {
            for extremes in 0..1_u32 << OSC_KNOBS.len() {
                let position = |bit: usize| {
                    if extremes & (1 << bit) == 0 {
                        0.0
                    } else {
                        127.0
                    }
                };
                let mut positions = [0.0; KNOBS];
                for (index, position_of) in positions.iter_mut().enumerate() {
                    *position_of = position(knob_at(index).1);
                }
                let len = (2.5 * fs) as usize;
                let peak =
                    |signal: &[f32]| signal.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                // the lines share one noise, so their sum is the eight hit together
                let mut sum = [vec![0.0; len], vec![0.0; len]];
                for line in 0..LINES.len() {
                    let mut alone = Voices::new(&positions, fs);
                    alone.hit(line, 127.0 / 120.0);
                    for (side, total) in run(&mut alone, len).iter().zip(&mut sum) {
                        assert!(
                            side.iter().all(|x| x.is_finite()) && (peak(side) <= line_bound),
                            "line {line}, {extremes:b} at {fs} Hz: {}",
                            peak(side)
                        );
                        total
                            .iter_mut()
                            .zip(side)
                            .for_each(|(total, x)| *total += x);
                    }
                }
                for side in &sum {
                    assert!(
                        peak(side) <= sum_bound,
                        "{extremes:b} at {fs} Hz: {}",
                        peak(side)
                    );
                }
            }
        }
    }
}
