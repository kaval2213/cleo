//! Ferrau: a monophonic plucked-string bass. A Karplus–Strong string (Karplus and Strong 1983)
//! whose loop filter is two equal one-pole low-passes, `H(z) = (1 − b)² / (1 − b z⁻¹)²`, tuned
//! by its phase delay and a first-order Thiran all-pass (Jaffe and Smith 1983), plucked by
//! logistic map noise (May 1976) through the same two-pole low-pass and a peak normaliser.

use crate::{Lane, PATTERNS, Pattern, PatternNote, PatternNotes, State, exp_curve};
use cleo_dsp::{END_LEVEL, Glide, Smoother, time, written_buffer};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{PI, TAU};
use std::ops::RangeInclusive;

/// A knob of positions 0–127, which the module maps by its curve; `shown` its value in Hz.
const fn position(
    id: &'static str,
    name: &'static str,
    default: f32,
    shown: Option<fn(f32) -> f32>,
) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 127.0,
        default,
        steps: Steps::Count(128),
        unit: if shown.is_some() {
            Some(Unit::Hz)
        } else {
            None
        },
        smoothing_ms: None,
        shown,
        automated: true,
    }
}

pub(crate) static FERRAU: ModuleType = ModuleType {
    id: "ferrau",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        position(
            "attack-filter",
            "ferrau-attack-filter",
            82.0,
            Some(attack_corner_hz),
        ),
        position("release-filter", "ferrau-release-filter", 58.0, None),
        position(
            "vibrato-rate",
            "ferrau-vibrato-rate",
            63.0,
            Some(vibrato_rate_hz),
        ),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

pub const STEPS: usize = 16;
/// A pattern's notes span three octaves from key 24.
const NOTES: u8 = 36;
const LOWEST: u8 = 24;

/// A step's note: semitones above key 24, its length in steps, its velocity 1–127 and vibrato
/// depth 0–127, and whether it glides from the note before it without a pluck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub note: u8,
    pub length: u8,
    pub velocity: u8,
    pub vibrato: u8,
    pub slide: bool,
}

impl Step {
    fn key(self) -> u8 {
        LOWEST + self.note.min(NOTES)
    }

    fn velocity(self) -> u8 {
        self.velocity.clamp(1, 127)
    }

    fn vibrato(self) -> u8 {
        self.vibrato.min(127)
    }

    /// The step after the note's last, the note at step `index`; no note passes the pattern's end.
    fn end(self, index: usize) -> usize {
        index + usize::from(self.length).clamp(1, STEPS - index)
    }
}

/// The edge rule: a value out of range read from a file is clamped where it is used.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FerrauPattern {
    pub steps: [Option<Step>; STEPS],
}

impl FerrauPattern {
    /// The step holding the note at `(step, key)`.
    fn index(&self, (step, key): (u16, u8)) -> Option<usize> {
        let index = usize::from(step);
        (self.steps.get(index)?.as_ref())
            .filter(|held| held.key() == key)
            .map(|_| index)
    }

    /// An earlier note reaching into the new one ends before it; a note starting inside it is
    /// removed.
    fn put(&mut self, index: usize, mut step: Step) {
        step.length = (step.end(index) - index) as u8;
        for (earlier, held) in self.steps[..index].iter_mut().enumerate() {
            if let Some(held) = held
                && (held.end(earlier) > index)
            {
                held.length = (index - earlier) as u8;
            }
        }
        self.steps[index + 1..step.end(index)].fill(None);
        self.steps[index] = Some(step);
    }
}

impl PatternNotes for FerrauPattern {
    fn notes(&self) -> Vec<PatternNote> {
        (self.steps.iter().enumerate())
            .filter_map(|(index, held)| {
                held.map(|held| PatternNote {
                    step: index as u16,
                    key: held.key(),
                    length: (held.end(index) - index) as u16,
                    velocity: held.velocity(),
                    flags: if held.slide { PatternNote::SLIDE } else { 0 },
                })
            })
            .collect()
    }

    fn steps(&self) -> u16 {
        STEPS as u16
    }

    fn keys(&self) -> RangeInclusive<u8> {
        LOWEST..=LOWEST + NOTES
    }

    fn lengths(&self) -> bool {
        true
    }

    fn slides(&self) -> bool {
        true
    }

    fn set_slide(&mut self, at: (u16, u8), on: bool) {
        if let Some(index) = self.index(at)
            && let Some(held) = &mut self.steps[index]
        {
            held.slide = on;
        }
    }

    fn lanes(&self) -> &'static [Lane] {
        &[Lane::VELOCITY, Lane::VIBRATO]
    }

    fn value(&self, at: (u16, u8), lane: usize) -> u8 {
        (self.index(at).and_then(|index| self.steps[index])).map_or(0, |held| {
            if lane == 0 {
                held.velocity()
            } else {
                held.vibrato()
            }
        })
    }

    fn set_value(&mut self, at: (u16, u8), lane: usize, value: u8) {
        if let Some(index) = self.index(at)
            && let Some(held) = &mut self.steps[index]
        {
            if lane == 0 {
                held.velocity = value.clamp(1, 127);
            } else {
                held.vibrato = value.min(127);
            }
        }
    }

    /// A new note has no vibrato.
    fn add(&mut self, note: PatternNote) {
        let index = usize::from(note.step);
        if (index < STEPS) && self.keys().contains(&note.key) {
            self.put(
                index,
                Step {
                    note: note.key - LOWEST,
                    length: note.length.min(STEPS as u16) as u8,
                    velocity: note.velocity.clamp(1, 127),
                    vibrato: 0,
                    slide: (note.flags & PatternNote::SLIDE) != 0,
                },
            );
        }
    }

    fn move_note(&mut self, from: (u16, u8), (step, key): (u16, u8)) {
        let Some(held) = self.index(from).and_then(|index| self.steps[index].take()) else {
            return;
        };
        if (usize::from(step) < STEPS) && self.keys().contains(&key) {
            let note = key - LOWEST;
            self.put(usize::from(step), Step { note, ..held });
        }
    }

    fn resize(&mut self, at: (u16, u8), length: u16) {
        if let Some(index) = self.index(at)
            && let Some(held) = self.steps[index]
        {
            let length = length.min(STEPS as u16) as u8;
            self.put(index, Step { length, ..held });
        }
    }

    fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
        self.set_value(at, 0, velocity);
    }

    fn delete(&mut self, at: (u16, u8)) {
        if let Some(index) = self.index(at) {
            self.steps[index] = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FerrauState {
    #[serde(skip)]
    params: [f32; 3],
    #[serde(with = "crate::patterns")]
    patterns: Vec<FerrauPattern>,
}

impl Default for FerrauState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| FERRAU.params[i].default),
            patterns: vec![FerrauPattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for FerrauState {
    fn module_type(&self) -> &'static ModuleType {
        &FERRAU
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Ferrau::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Ferrau(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Ferrau(FerrauPattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Ferrau(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const ATTACK_FILTER: usize = 0;
const RELEASE_FILTER: usize = 1;
const VIBRATO_RATE: usize = 2;

/// The original's rate, at which the knobs' poles are given.
const ORIGINAL_FS: f64 = 44100.0;
/// A glide, in sixteenths.
const GLIDE_SIXTEENTHS: f64 = 0.25;
/// The sounding note's fade before a pluck, and the pluck's fades at each end of its halves.
const FADE_S: f64 = 0.001;
/// A released string's pole, and how fast it gets there.
const RELEASED_POLE: f64 = 0.98;
const RELEASE_TAU_S: f64 = 0.00947;
const CHAOS: f64 = 3.996;
const PEAK_HALVING_S: f64 = 0.02;
const PEAK_FLOOR: f32 = 1.0 / 32.0;
/// The vibrato's bend at depth 127, a share of the pitch.
const VIBRATO_BEND: f64 = 0.05;
/// The output's DC blocker: the loop passes DC without loss, and each step of the ring's
/// integer delay under a glide, the vibrato or the release adds some.
const DC_CORNER_HZ: f64 = 2.0;
/// Key 0's pitch, the lowest a string holds under the vibrato's −5 %.
const LOWEST_HZ: f64 = 8.176;

/// The pluck filter's pole at 44100 Hz, 0.999 to 0.5.
fn attack_pole(position: f32) -> f64 {
    0.999 + (0.5 - 0.999) * exp_curve(f64::from(position) / 127.0, 8.56659)
}

/// The string's pole while held at 44100 Hz, 0.99 to 0.
fn release_pole(position: f32) -> f64 {
    0.99 - 0.99 * exp_curve(f64::from(position) / 127.0, 2.13238)
}

/// The corner of each of the pluck filter's one-poles at velocity 0, 7.02 Hz to 4.87 kHz.
fn attack_corner_hz(position: f32) -> f32 {
    (-ORIGINAL_FS / TAU * attack_pole(position).ln()) as f32
}

fn vibrato_hz(position: f32) -> f64 {
    2.0 + 8.0 * exp_curve(f64::from(position) / 127.0, 1.56755)
}

fn vibrato_rate_hz(position: f32) -> f32 {
    vibrato_hz(position) as f32
}

/// The pluck filter's pole at `fs`: the velocity raises the pole at 44100 Hz to a power from 1
/// to 8, so its corners rise as many times; matched in time, so they keep their Hz.
fn pluck_pole(position: f32, velocity: u8, fs: f64) -> f64 {
    let power = 1.0 + 7.0 * f64::from(velocity) / 127.0;
    attack_pole(position).powf(power * ORIGINAL_FS / fs)
}

/// The loop's magnitude at the fundamental, its loss per period, at 44100 Hz.
fn loss_per_period(b: f64, hz: f64) -> f64 {
    let cos = (TAU * hz / ORIGINAL_FS).cos();
    (1.0 - b) * (1.0 - b) / (1.0 - 2.0 * b * cos + b * b)
}

/// The loop filter's pole at `fs` that gives the fundamental the loss per period the pole `b`
/// gives it at 44100 Hz, so each note's T60 is the same at every rate.
fn loop_pole(b: f64, hz: f64, fs: f64) -> f64 {
    let g = loss_per_period(b, hz);
    if g >= 1.0 {
        return 0.0;
    }
    let m = 1.0 - g * (TAU * hz / fs).cos();
    (m - (m * m - (1.0 - g) * (1.0 - g)).sqrt()) / (1.0 - g)
}

/// The phase delay in samples of the loop filter at `omega`.
fn loop_filter_delay(pole: f64, omega: f64) -> f64 {
    2.0 * (pole * omega.sin()).atan2(1.0 - pole * omega.cos()) / omega
}

/// The ring's integer delay and the all-pass's coefficient that make the loop's phase delay at
/// the fundamental one period.
fn tuning(hz: f64, pole: f64, fs: f64) -> (usize, f64) {
    let omega = TAU * hz / fs;
    let rest = fs / hz - loop_filter_delay(pole, omega);
    let delay = (rest - 0.5).floor();
    let fraction = rest - delay;
    let a = ((1.0 - fraction) * omega / 2.0).sin() / ((1.0 + fraction) * omega / 2.0).sin();
    (delay as usize, a)
}

fn key_hz(key: f64) -> f64 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

/// A raised cosine from near 0 to near 1 over `len` samples, never exactly 0.
fn fade_in(k: usize, len: usize) -> f32 {
    if k >= len {
        return 1.0;
    }
    (0.5 - 0.5 * (PI * (k as f64 + 0.5) / len as f64).cos()) as f32
}

#[derive(Clone, Copy, Debug)]
struct Note {
    key: u8,
    velocity: u8,
    vibrato: u8,
}

struct Ferrau {
    fs: f64,
    patterns: Vec<FerrauPattern>,
    playing: u8,
    /// Beatrice's last chord, in keys.
    transpose: u8,
    attack: Smoother,
    release: Smoother,
    rate: Smoother,
    release_factor: f64,
    tempo_bpm: f64,
    /// One bit a MIDI key held, and the key whose note off releases.
    held: u128,
    gate_key: Option<u8>,
    /// Steps until the pattern's note is released, 0 for none.
    steps_left: usize,
    glide: Glide,
    /// The vibrato's bend, a share of the pitch, and its phase.
    bend: f64,
    lfo_phase: f64,
    hz: f64,
    sounding: bool,
    released: bool,
    /// The string's pole at 44100 Hz.
    brightness: f64,
    /// A pluck waiting for the sounding note's fade, and how far the fade has gone.
    pending: Option<Note>,
    fade_at: usize,
    fade_len: usize,
    noise: f64,
    pluck_lows: [f32; 2],
    peak: f32,
    peak_decay: f32,
    ring: Vec<f32>,
    write: usize,
    tuned_for: (f64, f64),
    delay: usize,
    allpass: f64,
    pole: f64,
    allpass_y: f64,
    loop_y: [f64; 2],
    dc_pole: f64,
    /// The blocker's last input and output.
    dc: [f64; 2],
    period_peak: f32,
    period_count: usize,
}

impl Ferrau {
    fn new(state: &FerrauState, fs: f64) -> Self {
        let params = state.params;
        let smoother =
            |index: usize| Smoother::new(params[index], FERRAU.params[index].smoothing_s(), fs);
        let ring = ((1.06 * fs / LOWEST_HZ).ceil() as usize + 2).next_power_of_two();
        Self {
            fs,
            patterns: state.patterns.clone(),
            playing: 0,
            transpose: 0,
            attack: smoother(ATTACK_FILTER),
            release: smoother(RELEASE_FILTER),
            rate: smoother(VIBRATO_RATE),
            release_factor: time::one_pole_factor(RELEASE_TAU_S, fs),
            tempo_bpm: 120.0,
            held: 0,
            gate_key: None,
            steps_left: 0,
            glide: Glide::new(60.0),
            bend: 0.0,
            lfo_phase: 0.0,
            hz: key_hz(60.0),
            sounding: false,
            released: false,
            brightness: release_pole(params[RELEASE_FILTER]),
            pending: None,
            fade_at: 0,
            fade_len: time::samples(FADE_S, fs) as usize,
            noise: 0.5,
            pluck_lows: [0.0; 2],
            peak: PEAK_FLOOR,
            peak_decay: 0.5_f64.powf(1.0 / (PEAK_HALVING_S * fs)) as f32,
            ring: written_buffer(ring),
            write: 0,
            tuned_for: (0.0, -1.0),
            delay: 1,
            allpass: 0.0,
            pole: 0.0,
            allpass_y: 0.0,
            loop_y: [0.0; 2],
            dc_pole: (-TAU * DC_CORNER_HZ / fs).exp(),
            dc: [0.0; 2],
            period_peak: 0.0,
            period_count: 0,
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            ATTACK_FILTER => self.attack.set_target(value),
            RELEASE_FILTER => self.release.set_target(value),
            VIBRATO_RATE => self.rate.set_target(value),
            _ => {}
        }
    }

    /// A glide moves the pitch of the sounding string, or of the pluck waiting for its fade; a
    /// pluck waits for the sounding note's fade, or sounds at once over silence.
    fn start(&mut self, note: Note, glide: bool) {
        if glide {
            self.bend = VIBRATO_BEND * f64::from(note.vibrato) / 127.0;
            let time_s = time::sixteenths_s(GLIDE_SIXTEENTHS, self.tempo_bpm);
            self.glide.glide_to(f64::from(note.key), time_s, self.fs);
            if let Some(pending) = &mut self.pending {
                *pending = Note {
                    velocity: pending.velocity,
                    ..note
                };
            }
        } else if self.sounding {
            if self.pending.is_none() {
                self.fade_at = 0;
            }
            self.pending = Some(note);
        } else {
            self.pluck(note);
        }
    }

    /// The pluck's noise through its filter and normaliser into the string, half the ring's
    /// delay of it and its negation mirrored behind it, so the period carries no mean.
    fn pluck(&mut self, note: Note) {
        self.glide.jump_to(f64::from(note.key));
        self.bend = VIBRATO_BEND * f64::from(note.vibrato) / 127.0;
        self.released = false;
        self.brightness = release_pole(self.release.value());
        self.retune(f64::from(note.key));
        self.ring.fill(0.0);
        self.allpass_y = 0.0;
        self.loop_y = [0.0; 2];
        self.dc = [0.0; 2];
        let p = pluck_pole(self.attack.value(), note.velocity, self.fs) as f32;
        let gain = 4.0 * f32::from(note.velocity) / 127.0;
        let half = self.delay.div_ceil(2);
        let mask = self.ring.len() - 1;
        let start = self.write.wrapping_sub(2 * half);
        for k in 0..half {
            self.noise = CHAOS * self.noise * (1.0 - self.noise);
            let x = (2.0 * self.noise - 1.0) as f32;
            self.pluck_lows[0] += (1.0 - p) * (x - self.pluck_lows[0]);
            self.pluck_lows[1] += (1.0 - p) * (self.pluck_lows[0] - self.pluck_lows[1]);
            let y = self.pluck_lows[1];
            self.peak = (self.peak * self.peak_decay).max(PEAK_FLOOR).max(y.abs());
            let faded = y / self.peak
                * gain
                * fade_in(k, self.fade_len)
                * fade_in(half - 1 - k, self.fade_len);
            self.ring[start.wrapping_add(k) & mask] = faded;
            self.ring[start.wrapping_add(2 * half - 1 - k) & mask] = -faded;
        }
        self.sounding = true;
        self.period_peak = 0.0;
        self.period_count = 0;
    }

    fn release_note(&mut self) {
        self.released = true;
    }

    /// The pitch with its vibrato at `key`, then the ring's delay, the all-pass and the loop
    /// filter for it, when the pitch or the brightness moved.
    fn retune(&mut self, key: f64) {
        self.hz = (key_hz(key) * (1.0 + self.bend * self.lfo_phase.sin())).min(0.4 * self.fs);
        if self.tuned_for != (self.hz, self.brightness) {
            self.tuned_for = (self.hz, self.brightness);
            self.pole = loop_pole(self.brightness, self.hz, self.fs);
            (self.delay, self.allpass) = tuning(self.hz, self.pole, self.fs);
        }
    }

    /// A pattern step: the sounding note's length ends at a step without a note; a note plays
    /// unless moved past key 127.
    fn play_step(&mut self, index: usize) {
        let ends = (self.steps_left > 0) && {
            self.steps_left -= 1;
            self.steps_left == 0
        };
        let step = self.patterns[usize::from(self.playing)].steps[index];
        let key = step.map(|step| u16::from(step.note) + u16::from(LOWEST + self.transpose));
        match (step, key) {
            (Some(step), Some(key)) if key <= 127 => {
                self.steps_left = step.end(index) - index;
                let note = Note {
                    key: key as u8,
                    velocity: step.velocity(),
                    vibrato: step.vibrato(),
                };
                self.start(note, step.slide);
            }
            _ if ends => self.release_note(),
            _ => {}
        }
    }

    /// A note on while a key is held glides; the last key's note off releases.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, velocity, .. } => {
                let glide = self.held != 0;
                self.held |= 1 << key;
                self.gate_key = Some(key);
                let note = Note {
                    key,
                    velocity,
                    vibrato: 0,
                };
                self.start(note, glide);
            }
            Midi::NoteOff { key, .. } => {
                self.held &= !(1 << key);
                if self.gate_key == Some(key) {
                    self.gate_key = None;
                    self.release_note();
                }
            }
            _ => {}
        }
    }

    /// One sample of the string: read the delay back through the all-pass, then the loop filter,
    /// written back.
    fn string(&mut self) -> f64 {
        let mask = self.ring.len() - 1;
        let read = self.write.wrapping_sub(self.delay);
        let now = f64::from(self.ring[read & mask]);
        let before = f64::from(self.ring[read.wrapping_sub(1) & mask]);
        self.allpass_y = self.allpass * (now - self.allpass_y) + before;
        let gain = 1.0 - self.pole;
        self.loop_y[0] += gain * (self.allpass_y - self.loop_y[0]);
        self.loop_y[1] += gain * (self.loop_y[0] - self.loop_y[1]);
        let y = self.loop_y[1];
        self.ring[self.write & mask] = y as f32;
        self.write = self.write.wrapping_add(1);
        y
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        for i in frames {
            self.attack.tick();
            let held_pole = release_pole(self.release.tick());
            self.lfo_phase += TAU * vibrato_hz(self.rate.tick()) / self.fs;
            if self.lfo_phase >= TAU {
                self.lfo_phase -= TAU;
            }
            let key = self.glide.tick();
            if !self.sounding {
                outputs[0][i] = 0.0;
                outputs[1][i] = 0.0;
                continue;
            }
            if self.released {
                self.brightness += (RELEASED_POLE - self.brightness) * self.release_factor;
            } else {
                self.brightness = held_pole;
            }
            self.retune(key);
            let string = self.string();
            let blocked = string - self.dc[0] + self.dc_pole * self.dc[1];
            self.dc = [string, blocked];
            let mut y = blocked as f32;
            if let Some(note) = self.pending {
                y *= fade_in(self.fade_len - 1 - self.fade_at, self.fade_len);
                self.fade_at += 1;
                if self.fade_at == self.fade_len {
                    self.pending = None;
                    self.pluck(note);
                }
            } else if self.released {
                self.period_peak = self.period_peak.max(y.abs());
                self.period_count += 1;
                if self.period_count > self.delay {
                    self.sounding = self.period_peak >= END_LEVEL;
                    self.period_peak = 0.0;
                    self.period_count = 0;
                }
            }
            outputs[0][i] = y;
            outputs[1][i] = y;
        }
    }
}

impl Module for Ferrau {
    fn process(&mut self, block: &mut Block<'_>) {
        self.tempo_bpm = block.transport.tempo_bpm;
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            match event.kind {
                EventKind::Midi(midi) => self.midi(midi),
                EventKind::Param { index, value } => self.set_param(usize::from(index), value),
                EventKind::Step {
                    sixteenth,
                    sequence: false,
                    ..
                } => self.play_step(usize::from(sixteenth) % STEPS),
                EventKind::Pattern { index, .. } => self.playing = index,
                EventKind::Chord(chord) => {
                    let chord = chord.unwrap_or_default();
                    self.transpose = chord.key.min(11) + if chord.octave { 12 } else { 0 };
                }
                EventKind::Play | EventKind::Stop => {
                    self.steps_left = 0;
                    self.release_note();
                }
                EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, FerrauPattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.held = 0;
        self.gate_key = None;
        self.steps_left = 0;
        self.release_note();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::{BLOCK, note, note_off, process, step};
    use cleo_dsp::test_util::{RATES, silent_from};
    use cleo_module::Chord;

    fn state(params: &[(usize, f32)]) -> FerrauState {
        let mut state = FerrauState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn render(state: &FerrauState, fs: f64, len: usize, events: &[(usize, EventKind)]) -> Vec<f32> {
        process(&mut Ferrau::new(state, fs), len, BLOCK, events)
    }

    /// The string before the DC blocker and the pitch at each of `len` samples.
    fn run(module: &mut Ferrau, len: usize) -> (Vec<f32>, Vec<f64>) {
        let mut outputs = [&mut [0.0][..], &mut [0.0][..]];
        (0..len)
            .map(|_| {
                module.render(&mut outputs, 0..1);
                (module.dc[0] as f32, module.hz)
            })
            .unzip()
    }

    fn pitches(module: &mut Ferrau, len: usize) -> Vec<f64> {
        run(module, len).1
    }

    fn step_note(note: u8, length: u8, vibrato: u8, slide: bool) -> Step {
        Step {
            note,
            length,
            velocity: 100,
            vibrato,
            slide,
        }
    }

    /// The fundamental's complex amplitude in a Hann window of `len` samples from `from`.
    fn fundamental(y: &[f32], hz: f64, fs: f64, from: usize, len: usize) -> (f64, f64) {
        let omega = TAU * hz / fs;
        (0..len).fold((0.0, 0.0), |(re, im), n| {
            let window = 0.5 - 0.5 * (TAU * n as f64 / len as f64).cos();
            let x = window * f64::from(y[from + n]);
            let phase = omega * n as f64;
            (re + x * phase.cos(), im - x * phase.sin())
        })
    }

    /// The string's fundamental's T60 in s and its pitch's error in cents, from two windows `apart`
    /// samples apart (0: a third of the stated T60, at most 1 s), of a note held at the release
    /// position.
    fn measure(key: u8, release: f32, fs: f64, apart: usize) -> (f64, f64) {
        let hz = key_hz(f64::from(key));
        let apart = if apart == 0 {
            ((t60_s(release_pole(release), hz) / 3.0).min(1.0) * fs) as usize
        } else {
            apart
        };
        let period = fs / hz;
        let (from, len) = ((4.0 * period) as usize, (16.0 * period) as usize);
        let mut module = Ferrau::new(&state(&[(RELEASE_FILTER, release)]), fs);
        module.midi(Midi::NoteOn {
            channel: 0,
            key,
            velocity: 127,
        });
        let (y, _) = run(&mut module, from + apart + len);
        let (re1, im1) = fundamental(&y, hz, fs, from, len);
        let (re2, im2) = fundamental(&y, hz, fs, from + apart, len);
        let decay_db = 10.0 * ((re1 * re1 + im1 * im1) / (re2 * re2 + im2 * im2)).log10();
        let t60_s = 60.0 * apart as f64 / fs / decay_db;
        let turned = (im2 * re1 - re2 * im1).atan2(re2 * re1 + im2 * im1);
        let expected = TAU * hz * apart as f64 / fs;
        let error = (turned - expected + PI).rem_euclid(TAU) - PI;
        let cents = 1200.0 * (1.0 + error / (TAU * hz * apart as f64 / fs)).log2();
        (t60_s, cents)
    }

    fn t60_s(b: f64, hz: f64) -> f64 {
        3.0 / (hz * -loss_per_period(b, hz).log10())
    }

    #[test]
    fn loop_delay_tunes_every_key() {
        for fs in RATES {
            for key in 0..=127 {
                let hz = key_hz(f64::from(key)).min(0.4 * fs);
                let omega = TAU * hz / fs;
                for release in 0..=127_u8 {
                    let pole = loop_pole(release_pole(f32::from(release)), hz, fs);
                    let (delay, a) = tuning(hz, pole, fs);
                    let allpass = ((omega.sin()).atan2(a + omega.cos())
                        - (a * omega.sin()).atan2(1.0 + a * omega.cos()))
                        / omega;
                    let filter = 2.0 * (pole * omega.sin()).atan2(1.0 - pole * omega.cos()) / omega;
                    let error = delay as f64 + allpass + filter - fs / hz;
                    let at = format!("key {key} release {release} at {fs} Hz");
                    assert!(error.abs() < 1e-6, "{at}: {error} samples");
                    assert!((delay >= 1) && (a.abs() < 1.0), "{at}: {delay}, {a}");
                }
            }
        }
    }

    /// Where a period loses much (release 0: 7 % and 14 % short at keys 40 and 52), the mode
    /// decays faster than the loss per period says: there the T60 is held to 44100 Hz's.
    #[test]
    fn t60_follows_the_loop_loss() {
        for key in [40, 52] {
            let hz = key_hz(f64::from(key));
            for release in [0.0, 32.0, 64.0, 96.0] {
                let stated = t60_s(release_pole(release), hz);
                let at_44100 = measure(key, release, ORIGINAL_FS, 0).0;
                for fs in RATES {
                    let measured = measure(key, release, fs, 0).0;
                    let goal = if release > 0.0 { stated } else { at_44100 };
                    assert!(
                        (measured / goal - 1.0).abs() < 0.01,
                        "key {key} release {release} at {fs} Hz: {measured} s for {goal}",
                    );
                }
            }
        }
    }

    #[test]
    fn held_notes_sound_at_their_pitch() {
        for fs in RATES {
            for key in (28..=112).step_by(12) {
                let hz = key_hz(f64::from(key));
                for release in [0.0, 32.0, 64.0, 96.0, 127.0] {
                    // A T60 over 50 periods: less than 60 dB lost in 50.
                    if loss_per_period(release_pole(release), hz).powi(50) <= 1e-3 {
                        continue;
                    }
                    let (_, cents) = measure(key, release, fs, (10.0 * fs / hz) as usize);
                    assert!(
                        cents.abs() < 1.0,
                        "key {key} release {release} at {fs} Hz: {cents} cents"
                    );
                }
            }
        }
    }

    /// The T60 at 0.98 is 2 % under its loss per period's, as release 0's: it is held to
    /// 44100 Hz's.
    #[test]
    fn release_darkens_the_string_then_rings_at_its_t60() {
        let key = 40;
        let hz = key_hz(f64::from(key));
        let mut at_44100 = None;
        for fs in [ORIGINAL_FS].into_iter().chain(RATES) {
            let mut module = Ferrau::new(&FerrauState::default(), fs);
            module.midi(Midi::NoteOn {
                channel: 0,
                key,
                velocity: 127,
            });
            pitches(&mut module, (0.05 * fs) as usize);
            let held = module.brightness;
            module.midi(Midi::NoteOff {
                channel: 0,
                key,
                velocity: 64,
            });
            pitches(&mut module, time::samples(RELEASE_TAU_S, fs) as usize);
            let rest = (module.brightness - RELEASED_POLE) / (held - RELEASED_POLE);
            assert!(
                (rest / (-1.0_f64).exp() - 1.0).abs() < 0.01,
                "{fs} Hz: {rest}"
            );
            let (from, apart, len) = (
                (0.1 * fs) as usize,
                (0.1 * fs) as usize,
                (16.0 * fs / hz) as usize,
            );
            let (y, _) = run(&mut module, from + apart + len);
            let (re1, im1) = fundamental(&y, hz, fs, from, len);
            let (re2, im2) = fundamental(&y, hz, fs, from + apart, len);
            let decay_db = 10.0 * ((re1 * re1 + im1 * im1) / (re2 * re2 + im2 * im2)).log10();
            let measured = 60.0 * apart as f64 / fs / decay_db;
            let stated = *at_44100.get_or_insert(measured);
            assert!(
                (measured / stated - 1.0).abs() < 0.01,
                "{fs} Hz: {measured} s for {stated}"
            );
        }
    }

    #[test]
    fn pluck_pole_follows_velocity_continuously() {
        for fs in RATES {
            for position in [0.0, 32.0, 64.0, 96.0, 127.0] {
                for velocity in [8, 64, 127] {
                    let at_44100 = pluck_pole(position, velocity, fs).powf(fs / ORIGINAL_FS);
                    let stated =
                        attack_pole(position).powf(1.0 + 7.0 * f64::from(velocity) / 127.0);
                    assert!(
                        (at_44100 / stated - 1.0).abs() < 1e-6,
                        "attack {position} velocity {velocity} at {fs} Hz"
                    );
                }
            }
        }
        let loudest = pluck_pole(0.0, 127, ORIGINAL_FS);
        assert!(
            (loudest - attack_pole(0.0).powi(8)).abs() < 1e-12,
            "the original's top"
        );
        assert!(
            pluck_pole(0.0, 8, ORIGINAL_FS) < attack_pole(0.0),
            "8 is above 0"
        );
    }

    #[test]
    fn excitation_carries_no_mean() {
        for fs in RATES {
            for key in [0, 28, 64, 127] {
                let mut module = Ferrau::new(&FerrauState::default(), fs);
                module.pluck(Note {
                    key,
                    velocity: 100,
                    vibrato: 0,
                });
                let sum: f64 = module.ring.iter().map(|&x| f64::from(x)).sum();
                let peak = module
                    .ring
                    .iter()
                    .fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                assert!(peak > 0.0, "key {key} at {fs} Hz");
                assert!(
                    sum.abs() < 1e-6 * f64::from(peak),
                    "key {key} at {fs} Hz: {sum}"
                );
            }
        }
    }

    #[test]
    fn note_sounds_at_its_event_sample() {
        let at = 100;
        for fs in RATES {
            for key in 0..=127 {
                let y = render(&FerrauState::default(), fs, at + 2, &[(at, note(key, 100))]);
                assert!(y[..at].iter().all(|&x| x == 0.0), "key {key} at {fs} Hz");
                assert!(y[at] != 0.0, "key {key} at {fs} Hz");
            }
            let fade = time::samples(FADE_S, fs) as usize;
            let over = (0.2 * fs) as usize;
            let len = over + fade + 2;
            let state = FerrauState::default();
            let released = [(0, note(40, 100)), (over, note_off(40))];
            let alone = render(&state, fs, len, &released);
            let plucked = render(
                &state,
                fs,
                len,
                &[released[0], released[1], (over, note(52, 100))],
            );
            assert_eq!(alone[..over], plucked[..over], "{fs} Hz");
            for k in 0..fade {
                let faded = alone[over + k] * fade_in(fade - 1 - k, fade);
                assert!(
                    (plucked[over + k] - faded).abs() < 1e-6,
                    "{fs} Hz, {k} into the fade"
                );
            }
            assert!(
                plucked[over + fade - 1].abs()
                    < 1e-3 * alone[..over].iter().fold(0.0_f32, |p, &x| p.max(x.abs()))
            );
            assert!(
                plucked[over + fade] != 0.0,
                "{fs} Hz: the new note 1 ms later"
            );
        }
    }

    #[test]
    fn note_moved_past_127_is_silent() {
        // Every offset is upwards, so only a step's note out of range from a file passes 127.
        let fs = 48000.0;
        let chord = EventKind::Chord(Some(Chord {
            key: 11,
            minor: false,
            octave: true,
        }));
        for (note, sounds) in [(NOTES, true), (104, false), (255, false)] {
            let mut state = FerrauState::default();
            state.patterns[0].steps[0] = Some(step_note(note, 1, 0, false));
            let events = [
                (0, EventKind::Pattern { index: 0, since: 0 }),
                (0, chord),
                (0, step(0)),
            ];
            let y = render(&state, fs, 1000, &events);
            assert_eq!(y.iter().any(|&x| x != 0.0), sounds, "note {note}");
        }
    }

    #[test]
    fn new_note_shortens_the_long_note_before_it() {
        let note = |step, key, length| PatternNote {
            step,
            key,
            length,
            velocity: 100,
            flags: 0,
        };
        let mut pattern = FerrauPattern::default();
        pattern.add(note(2, 30, 6));
        pattern.add(note(9, 40, 1));
        pattern.add(note(4, 35, 1));
        assert_eq!(
            pattern.notes(),
            [note(2, 30, 2), note(4, 35, 1), note(9, 40, 1)],
        );
        pattern.add(note(3, 33, 8));
        assert_eq!(pattern.notes(), [note(2, 30, 1), note(3, 33, 8)]);
        pattern.resize((3, 33), 20);
        assert_eq!(pattern.notes(), [note(2, 30, 1), note(3, 33, 13)]);
        pattern.move_note((2, 30), (14, 60));
        assert_eq!(pattern.notes(), [note(3, 33, 11), note(14, 60, 1)]);
    }

    #[test]
    fn lanes_are_velocity_and_vibrato() {
        let mut pattern = FerrauPattern::default();
        pattern.steps[5] = Some(step_note(7, 2, 30, false));
        assert_eq!(pattern.value((5, 31), 0), 100);
        assert_eq!(pattern.value((5, 31), 1), 30);
        pattern.set_value((5, 31), 1, 200);
        pattern.set_value((5, 31), 0, 0);
        assert_eq!(
            (pattern.value((5, 31), 0), pattern.value((5, 31), 1)),
            (1, 127)
        );
        assert_eq!(pattern.value((5, 32), 1), 0, "no note at that key");
    }

    #[test]
    fn glide_takes_a_quarter_sixteenth_linear_in_semitones() {
        for fs in RATES {
            for tempo_bpm in [60.0, 120.0, 180.0] {
                let mut module = Ferrau::new(&FerrauState::default(), fs);
                module.tempo_bpm = tempo_bpm;
                for key in [45, 57] {
                    module.midi(Midi::NoteOn {
                        channel: 0,
                        key,
                        velocity: 100,
                    });
                }
                let keys: Vec<f64> = (pitches(&mut module, (0.1 * fs) as usize).into_iter())
                    .map(|hz| 69.0 + 12.0 * (hz / 440.0).log2())
                    .collect();
                let arrived = keys
                    .iter()
                    .position(|&key| (key - 57.0).abs() < 1e-9)
                    .unwrap();
                let stated_s = 3.75 / tempo_bpm;
                let error_percent = 100.0 * ((arrived + 1) as f64 / fs / stated_s - 1.0);
                assert!(error_percent.abs() < 1.0, "{fs} Hz, {tempo_bpm} BPM");
                let midpoint_cents = 100.0 * (keys[arrived.div_ceil(2) - 1] - 51.0);
                assert!(
                    midpoint_cents.abs() < 1.0,
                    "{fs} Hz, {tempo_bpm} BPM: {midpoint_cents}"
                );
                assert!(module.pending.is_none(), "a legato note does not pluck");
            }
        }
    }

    #[test]
    fn vibrato_bends_by_its_depth_at_its_rate() {
        let stated_hz = [2.0, 4.5366, 10.0];
        for fs in RATES {
            for (position, stated_hz) in [0.0, 64.0, 127.0].into_iter().zip(stated_hz) {
                for depth in [64, 127] {
                    let mut state = state(&[(VIBRATO_RATE, position)]);
                    state.patterns[0].steps[0] = Some(step_note(16, 16, depth, false));
                    let mut module = Ferrau::new(&state, fs);
                    process(
                        &mut module,
                        1,
                        1,
                        &[(0, EventKind::Pattern { index: 0, since: 0 }), (0, step(0))],
                    );
                    let hz = key_hz(40.0);
                    let bends: Vec<f64> = (pitches(&mut module, (1.5 * fs) as usize).into_iter())
                        .map(|pitch| pitch / hz - 1.0)
                        .collect();
                    let widest = bends.iter().fold(0.0_f64, |widest, &b| widest.max(b.abs()));
                    let stated = VIBRATO_BEND * f64::from(depth) / 127.0;
                    let at = format!("rate {position} depth {depth} at {fs} Hz");
                    assert!((widest - stated).abs() < 1e-4, "{at}: {widest}");
                    let rises: Vec<usize> = (bends.windows(2).enumerate())
                        .filter(|(_, pair)| (pair[0] < 0.0) && (pair[1] >= 0.0))
                        .map(|(i, _)| i)
                        .collect();
                    let rate =
                        (rises.len() - 1) as f64 * fs / (rises[rises.len() - 1] - rises[0]) as f64;
                    assert!((rate / stated_hz - 1.0).abs() < 0.01, "{at}: {rate} Hz");
                }
            }
        }
    }

    #[test]
    fn pattern_note_releases_after_its_length_and_a_link_glides() {
        let fs = 48000.0;
        let mut module = Ferrau::new(&FerrauState::default(), fs);
        let mut pattern = FerrauPattern::default();
        pattern.steps[0] = Some(step_note(0, 1, 0, false));
        pattern.steps[1] = Some(step_note(12, 2, 0, true));
        let replaced = module.edit(Box::new((3_u8, pattern))).unwrap();
        assert_eq!(
            replaced.downcast::<(u8, FerrauPattern)>().unwrap().1,
            FerrauPattern::default(),
        );
        let chord = EventKind::Chord(Some(Chord {
            key: 2,
            minor: false,
            octave: true,
        }));
        let sixteenth = time::samples(0.125, fs) as usize;
        process(
            &mut module,
            sixteenth,
            BLOCK,
            &[
                (0, EventKind::Pattern { index: 3, since: 0 }),
                (0, chord),
                (0, step(0)),
            ],
        );
        assert_eq!(module.glide.tick(), 38.0, "key 24 moved by Beatrice's 14");
        process(&mut module, sixteenth, BLOCK, &[(0, step(1))]);
        assert_eq!(module.glide.tick(), 50.0, "glided");
        assert!(
            !module.released && module.pending.is_none(),
            "no pluck, the length ending"
        );
        process(&mut module, sixteenth, BLOCK, &[(0, step(2))]);
        assert!(!module.released, "two steps long");
        process(&mut module, 1, BLOCK, &[(0, step(3))]);
        assert!(module.released);
    }

    #[test]
    fn silent_without_a_note_and_after_a_released_one() {
        for fs in RATES {
            let len = (3.0 * fs) as usize;
            let y = render(&FerrauState::default(), fs, len, &[]);
            assert!(y.iter().all(|&x| x == 0.0));
            for (key, release) in [(28, 58.0), (52, 127.0), (88, 0.0)] {
                let state = state(&[(RELEASE_FILTER, release)]);
                let off = (0.5 * fs) as usize;
                // The glide steps the ring's delay, as the vibrato does.
                let events = [
                    (0, note(key - 12, 100)),
                    ((0.2 * fs) as usize, note(key, 100)),
                    (off, note_off(key - 12)),
                    (off, note_off(key)),
                ];
                let y = render(&state, fs, (2.0 * fs) as usize + len, &events);
                assert!(y[..off].iter().any(|&x| x != 0.0), "key {key} sounds");
                let t60_s = t60_s(RELEASED_POLE, key_hz(f64::from(key)));
                let silent = silent_from(&y).expect("the note ends");
                let bound = off as f64 + (2.0 * t60_s + 1.0) * fs;
                assert!((silent as f64) <= bound, "key {key} at {fs} Hz: {silent}");
            }
        }
    }

    #[test]
    fn control_extremes_stay_finite_and_under_24_dbfs() {
        let ceiling = 10.0_f32.powf(24.0 / 20.0);
        for fs in RATES {
            let at = |s: f64| (s * fs) as usize;
            for corner in 0..8 {
                let value = |bit: usize| if (corner >> bit) & 1 == 0 { 0.0 } else { 127.0 };
                let state = state(&[(0, value(0)), (1, value(1)), (2, value(2))]);
                for key in [0, 28, 127] {
                    let events = [
                        (0, note(key, 127)),
                        (at(0.1), note_off(key)),
                        (at(0.12), note(key, 8)),
                        (at(0.13), note(key.saturating_sub(12), 127)),
                        (at(0.16), note_off(key)),
                    ];
                    let y = render(&state, fs, at(0.3), &events);
                    let peak = y.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                    assert!(
                        y.iter().all(|x| x.is_finite()),
                        "corner {corner} key {key} at {fs} Hz"
                    );
                    assert!(
                        peak < ceiling,
                        "corner {corner} key {key} at {fs} Hz: {peak}"
                    );
                }
            }
        }
    }
}
