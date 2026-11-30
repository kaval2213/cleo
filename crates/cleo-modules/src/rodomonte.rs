//! Rodomonte: a monophonic bass line synthesizer, one band-limited oscillator through an
//! amplitude envelope and a resonant low-pass whose cutoff a second envelope moves.

use crate::{Lane, PATTERNS, Pattern, PatternNote, PatternNotes, State};
use cleo_dsp::{
    AttackDecay, AttackDecayRates, Blep, BlepTable, END_LEVEL, Glide, Response, Smoother, Svf,
    Wave, time,
};
use cleo_module::{Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::PI;
use std::ops::RangeInclusive;

/// A knob of positions 0–127, which the module maps by its curve.
const fn position(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 127.0,
        default,
        steps: Steps::Count(128),
        unit: None,
        smoothing_ms: None,
        automated: true,
    }
}

const WAVE: ParamDesc = ParamDesc {
    id: "wave",
    name: "rodomonte-wave",
    min: 0.0,
    max: 1.0,
    default: 0.0,
    steps: Steps::Labels(&["rodomonte-wave-saw", "rodomonte-wave-pulse"]),
    unit: None,
    smoothing_ms: None,
    automated: true,
};

pub(crate) static RODOMONTE: ModuleType = ModuleType {
    id: "rodomonte",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        WAVE,
        position("width", "rodomonte-width", 0.0),
        position("attack", "rodomonte-attack", 0.0),
        position("decay", "rodomonte-decay", 90.0),
        position("cutoff", "rodomonte-cutoff", 35.0),
        position("resonance", "rodomonte-resonance", 63.0),
        position("amount", "rodomonte-amount", 37.0),
        position("mod-attack", "rodomonte-mod-attack", 8.0),
        position("mod-decay", "rodomonte-mod-decay", 42.0),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

pub const STEPS: usize = 16;
/// A pattern's notes span three octaves from its lowest.
const NOTES: u8 = 36;
const OCTAVES: u8 = 3;
const LEVELS: u8 = 4;

/// A step's note: semitones above the pattern's lowest key, its level 1–4, and whether it
/// glides from the note before it with the gate held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub note: u8,
    pub level: u8,
    pub slide: bool,
}

/// The edge rule: a value out of range read from a file is clamped where it is used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RodomontePattern {
    pub steps: [Option<Step>; STEPS],
    /// 0–3; 1 plays a step's note 0 at key 24.
    pub octave: u8,
}

impl Default for RodomontePattern {
    fn default() -> Self {
        Self {
            steps: [None; STEPS],
            octave: 1,
        }
    }
}

/// A level's velocity, its share of 127.
fn velocity(level: u8) -> u8 {
    (127.0 * f32::from(level.clamp(1, LEVELS)) / f32::from(LEVELS)).round() as u8
}

/// The level nearest the velocity's share of 127.
fn level(velocity: u8) -> u8 {
    ((f32::from(velocity) * f32::from(LEVELS) / 127.0).round() as u8).clamp(1, LEVELS)
}

impl RodomontePattern {
    fn lowest(&self) -> u8 {
        12 + 12 * self.octave.min(OCTAVES)
    }

    fn step_mut(&mut self, (step, key): (u16, u8)) -> Option<&mut Step> {
        let lowest = self.lowest();
        (self.steps.get_mut(usize::from(step))?.as_mut())
            .filter(|held| lowest + held.note.min(NOTES) == key)
    }
}

/// A note is one step long; a step holds one note.
impl PatternNotes for RodomontePattern {
    fn notes(&self) -> Vec<PatternNote> {
        let lowest = self.lowest();
        (self.steps.iter().enumerate())
            .filter_map(|(step, held)| {
                held.map(|held| PatternNote {
                    step: step as u16,
                    key: lowest + held.note.min(NOTES),
                    length: 1,
                    velocity: velocity(held.level),
                    flags: if held.slide { PatternNote::SLIDE } else { 0 },
                })
            })
            .collect()
    }

    fn steps(&self) -> u16 {
        STEPS as u16
    }

    fn keys(&self) -> RangeInclusive<u8> {
        let lowest = self.lowest();
        lowest..=lowest + NOTES
    }

    fn slides(&self) -> bool {
        true
    }

    fn set_slide(&mut self, at: (u16, u8), on: bool) {
        if let Some(held) = self.step_mut(at) {
            held.slide = on;
        }
    }

    fn lanes(&self) -> &'static [Lane] {
        &[Lane::VELOCITY]
    }

    fn value(&self, at: (u16, u8), _lane: usize) -> u8 {
        (self.notes().into_iter())
            .find(|note| (note.step, note.key) == at)
            .map_or(0, |note| note.velocity)
    }

    fn set_value(&mut self, at: (u16, u8), _lane: usize, value: u8) {
        self.set_velocity(at, value);
    }

    /// The note's length is dropped, its velocity rounded to a level.
    fn add(&mut self, note: PatternNote) {
        let keys = self.keys();
        if let Some(step) = self.steps.get_mut(usize::from(note.step))
            && keys.contains(&note.key)
        {
            *step = Some(Step {
                note: note.key - keys.start(),
                level: level(note.velocity),
                slide: (note.flags & PatternNote::SLIDE) != 0,
            });
        }
    }

    fn move_note(&mut self, from: (u16, u8), to: (u16, u8)) {
        let Some(held) = self.step_mut(from).copied() else {
            return;
        };
        self.delete(from);
        self.add(PatternNote {
            step: to.0,
            key: to.1,
            length: 1,
            velocity: velocity(held.level),
            flags: if held.slide { PatternNote::SLIDE } else { 0 },
        });
    }

    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
        if let Some(held) = self.step_mut(at) {
            held.level = level(velocity);
        }
    }

    fn delete(&mut self, at: (u16, u8)) {
        if self.step_mut(at).is_some() {
            self.steps[usize::from(at.0)] = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RodomonteState {
    #[serde(skip)]
    params: [f32; 9],
    #[serde(with = "crate::patterns")]
    patterns: Vec<RodomontePattern>,
}

impl Default for RodomonteState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| RODOMONTE.params[i].default),
            patterns: vec![RodomontePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for RodomonteState {
    fn module_type(&self) -> &'static ModuleType {
        &RODOMONTE
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Rodomonte::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Rodomonte(
            self.patterns[usize::from(index)].clone(),
        ))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Rodomonte(RodomontePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let pattern = match pattern {
            Pattern::Rodomonte(pattern) => pattern,
            #[cfg(any(test, feature = "test-module"))]
            Pattern::Probe(_) => unreachable!("ModuleState::set_pattern checks the type"),
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

/// The original's envelopes and filter slew ran per chunk of 44 frames at 44100 Hz.
const CHUNK_S: f64 = 44.0 / 44100.0;
const SUSTAIN: f32 = 0.5;
/// The original's shortest pulse: 5 samples at 44100 Hz.
const MIN_PULSE_S: f64 = 5.0 / 44100.0;
/// The filter's analog ω at cutoff 0, its range, and its fastest move: 5541.77 rad/s a chunk.
const OMEGA_MIN: f64 = 628.0;
const OMEGA_RANGE: f64 = 554176.94;
const OMEGA_SLEW: f64 = 5541.77 / CHUNK_S;
/// A velocity change glides this long, so a retrigger or a linked step does not click.
const VELOCITY_RAMP_S: f64 = 0.001;
/// A pattern step's glide, in sixteenths.
const GLIDE_SIXTEENTHS: f64 = 0.5;

const WAVE_PARAM: usize = 0;
const WIDTH: usize = 1;
const ATTACK: usize = 2;
const DECAY: usize = 3;
const CUTOFF: usize = 4;
const RESONANCE: usize = 5;
const AMOUNT: usize = 6;
const MOD_ATTACK: usize = 7;
const MOD_DECAY: usize = 8;

fn log_curve(t: f64, from: f64, to: f64, k: f64) -> f64 {
    from + (to - from) * (k * t).ln_1p() / k.ln_1p()
}

fn exp_curve(t: f64, k: f64) -> f64 {
    (k * t).exp_m1() / k.exp_m1()
}

/// The time from 0 to the attack's end of a factor `a` a chunk.
fn attack_s(a: f64) -> f64 {
    CHUNK_S * 0.1_f64.ln() / (-a).ln_1p()
}

/// The time constant of a multiplier `d` a chunk.
fn decay_tau_s(d: f64) -> f64 {
    -CHUNK_S / d.ln()
}

fn amp_rates(attack: f32, decay: f32, fs: f64) -> AttackDecayRates {
    let (attack, decay) = (f64::from(attack) / 127.0, f64::from(decay) / 127.0);
    let a = log_curve(attack, 0.2, 0.001, 3000.0);
    let tau_s = decay_tau_s(log_curve(decay, 0.9, 0.9999, 300.881));
    AttackDecayRates::from_times(attack_s(a), tau_s, tau_s, SUSTAIN, fs)
}

fn mod_rates(attack: f32, decay: f32, fs: f64) -> AttackDecayRates {
    let (attack, decay) = (f64::from(attack) / 127.0, f64::from(decay) / 127.0);
    let a = log_curve(attack, 0.5, 0.001, 4.29e8);
    let tau_s = decay_tau_s(log_curve(decay, 0.9, 0.999, 3111.42));
    AttackDecayRates::from_times(attack_s(a), tau_s, tau_s, SUSTAIN, fs)
}

/// The cutoff and the modulation amount, 0 to 1, of a position.
fn cutoff(position: f32) -> f64 {
    exp_curve(f64::from(position) / 127.0, 7.37143)
}

fn amount(position: f32) -> f64 {
    exp_curve(f64::from(position) / 127.0, 6.40548)
}

fn q(position: f32) -> f64 {
    1.0 + 19.0 * exp_curve(f64::from(position) / 127.0, 0.83081)
}

/// The Hz heard of the filter's analog ω, which the original took through the bilinear transform
/// at 44100 Hz without prewarping.
fn heard_hz(omega: f64) -> f64 {
    44100.0 / PI * (omega / 88200.0).atan()
}

/// The pulse's share of the period at a Width position: at least the original's shortest pulse,
/// at most half.
pub fn width(position: f32, hz: f64) -> f64 {
    (f64::from(position) / 254.0).max(MIN_PULSE_S * hz).min(0.5)
}

fn key_hz(key: f64) -> f64 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

/// The two waves on one phase: the pulse, high for `width` of the period, and the saw, which
/// falls by `2 + 4 width` over the period from +1 and steps back up to +1 at `width` of it and
/// at its end. Neither carries a mean.
#[derive(Default)]
struct Oscillator {
    saw: Blep,
    pulse: Blep,
}

impl Oscillator {
    /// `width` lies in 0 to 0.5.
    fn tick(&mut self, table: &BlepTable, increment: f64, width: f64, pulse: bool) -> f32 {
        let saw = self.saw.tick(table, increment, Wave::Saw, None);
        let high = self.pulse.tick(table, increment, Wave::Pulse(width), None);
        let high = high - (2.0 * width - 1.0) as f32;
        if pulse {
            high
        } else {
            // The rising saw and the pulse at its width, both of mean 0, sum to the two ramps.
            -(1.0 + 2.0 * width as f32) * (saw + width as f32 * high)
        }
    }
}

struct Rodomonte {
    fs: f64,
    table: BlepTable,
    patterns: Vec<RodomontePattern>,
    playing: u8,
    /// Beatrice's last chord, in keys.
    transpose: u8,
    params: [f32; 9],
    width: Smoother,
    cutoff: Smoother,
    resonance: Smoother,
    amount: Smoother,
    amp_rates: AttackDecayRates,
    mod_rates: AttackDecayRates,
    amp: AttackDecay,
    modulation: AttackDecay,
    gate: bool,
    /// One bit a MIDI key held, and the key that holds the gate.
    held: u128,
    gate_key: Option<u8>,
    velocity: Smoother,
    tempo_bpm: f64,
    glide: Glide,
    key: f64,
    oscillator: Oscillator,
    omega: f64,
    filter: Svf,
}

impl Rodomonte {
    fn new(state: &RodomonteState, fs: f64) -> Self {
        let params = state.params;
        let smoother =
            |index: usize| Smoother::new(params[index], RODOMONTE.params[index].smoothing_s(), fs);
        let omega = OMEGA_MIN + OMEGA_RANGE * cutoff(params[CUTOFF]);
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            playing: 0,
            transpose: 0,
            params,
            width: smoother(WIDTH),
            cutoff: smoother(CUTOFF),
            resonance: smoother(RESONANCE),
            amount: smoother(AMOUNT),
            amp_rates: amp_rates(params[ATTACK], params[DECAY], fs),
            mod_rates: mod_rates(params[MOD_ATTACK], params[MOD_DECAY], fs),
            amp: AttackDecay::default(),
            modulation: AttackDecay::default(),
            gate: false,
            held: 0,
            gate_key: None,
            velocity: Smoother::new(0.0, VELOCITY_RAMP_S, fs),
            tempo_bpm: 120.0,
            glide: Glide::new(60.0),
            key: 60.0,
            oscillator: Oscillator::default(),
            omega,
            filter: Svf::new(Response::LowPass, heard_hz(omega), q(params[RESONANCE]), fs),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        match index {
            WIDTH => self.width.set_target(value),
            CUTOFF => self.cutoff.set_target(value),
            RESONANCE => self.resonance.set_target(value),
            AMOUNT => self.amount.set_target(value),
            ATTACK | DECAY => {
                self.amp_rates = amp_rates(self.params[ATTACK], self.params[DECAY], self.fs);
            }
            MOD_ATTACK | MOD_DECAY => {
                self.mod_rates =
                    mod_rates(self.params[MOD_ATTACK], self.params[MOD_DECAY], self.fs);
            }
            _ => {}
        }
    }

    /// A note glides from the sounding pitch, else it jumps and restarts both envelopes.
    fn start(&mut self, key: u8, velocity: f32, glide: bool) {
        if self.amp.is_idle() {
            self.velocity.jump(velocity);
        } else {
            self.velocity.set_target(velocity);
        }
        if glide {
            let time_s = time::sixteenths_s(GLIDE_SIXTEENTHS, self.tempo_bpm);
            self.glide.glide_to(f64::from(key), time_s, self.fs);
        } else {
            self.glide.jump_to(f64::from(key));
            self.amp.trigger();
            self.modulation.trigger();
        }
    }

    /// The gate stays held while the pattern's next note is linked to this one.
    // shortcut: the next note is looked for in the playing pattern, wrapping to its start, not in
    // the next bar's pattern; read that one if a link across a pattern change should hold.
    fn play_step(&mut self, index: usize) {
        let pattern = &self.patterns[usize::from(self.playing)];
        let Some(step) = pattern.steps[index] else {
            return;
        };
        let key = pattern.lowest() + step.note.min(NOTES) + self.transpose;
        self.gate = (1..=STEPS)
            .find_map(|ahead| pattern.steps[(index + ahead) % STEPS])
            .is_some_and(|next| next.slide);
        let velocity = f32::from(step.level.clamp(1, LEVELS)) / f32::from(LEVELS);
        self.start(key, velocity, step.slide);
    }

    /// A note on while a key is held glides; the gate is held until the last key's note off.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, velocity, .. } => {
                let glide = self.held != 0;
                self.held |= 1 << key;
                self.gate_key = Some(key);
                self.gate = true;
                self.start(key, f32::from(velocity) / 127.0, glide);
            }
            Midi::NoteOff { key, .. } => {
                self.held &= !(1 << key);
                if self.gate_key == Some(key) {
                    self.gate_key = None;
                    self.gate = false;
                }
            }
            _ => {}
        }
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let pulse = self.params[WAVE_PARAM] >= 0.5;
        let slew = OMEGA_SLEW / self.fs;
        for i in frames {
            self.key = self.glide.tick();
            let hz = key_hz(self.key);
            let width = width(self.width.tick(), hz);
            let wave = self
                .oscillator
                .tick(&self.table, hz / self.fs, width, pulse);
            let velocity = self.velocity.tick();
            let amp = self.amp.tick(&self.amp_rates, self.gate);
            let modulation = f64::from(self.modulation.tick(&self.mod_rates, self.gate));
            let sweep = amount(self.amount.tick()) * modulation * f64::from(velocity);
            let target =
                OMEGA_MIN + OMEGA_RANGE * (cutoff(self.cutoff.tick()) + sweep).clamp(0.0, 1.0);
            let step = (target - self.omega).clamp(-slew, slew);
            self.omega += step;
            let resonance_moves = self.resonance.is_moving();
            let q = q(self.resonance.tick());
            if resonance_moves || (step.abs() > 0.0) {
                self.filter
                    .set(Response::LowPass, heard_hz(self.omega), q, self.fs);
            }
            let y = self.filter.tick(f64::from(wave * amp * velocity)) as f32;
            if self.amp.is_idle() {
                self.filter.settle(f64::from(END_LEVEL));
            }
            outputs[0][i] = y;
            outputs[1][i] = y;
        }
    }
}

impl Module for Rodomonte {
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
                EventKind::Pattern(index) => self.playing = index,
                EventKind::Chord(chord) => {
                    self.transpose = chord.key.min(11) + if chord.octave { 12 } else { 0 };
                }
                EventKind::Play | EventKind::Stop => self.gate = false,
                EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, RodomontePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.gate = false;
        self.held = 0;
        self.gate_key = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, rms_db, silent_from};
    use cleo_module::{Chord, Event, Transport};

    const BLOCK: usize = 256;

    fn state(params: &[(usize, f32)]) -> RodomonteState {
        let mut state = RodomonteState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn note(key: u8, velocity: u8) -> EventKind {
        EventKind::Midi(Midi::NoteOn {
            channel: 0,
            key,
            velocity,
        })
    }

    fn note_off(key: u8) -> EventKind {
        EventKind::Midi(Midi::NoteOff {
            channel: 0,
            key,
            velocity: 64,
        })
    }

    fn step(sixteenth: u8) -> EventKind {
        EventKind::Step {
            bar: 0,
            sixteenth,
            sequence: false,
        }
    }

    /// `len` frames from blocks of `frames`, each event at its frame from the start.
    fn process(
        module: &mut Rodomonte,
        len: usize,
        frames: usize,
        events: &[(usize, EventKind)],
    ) -> Vec<f32> {
        let transport = Transport {
            tempo_bpm: 120.0,
            playing: true,
            ..Transport::default()
        };
        let mut out = Vec::with_capacity(len);
        for start in (0..len).step_by(frames) {
            let end = (start + frames).min(len);
            let mut block_events: Vec<Event> = (events.iter())
                .filter(|(frame, _)| (start..end).contains(frame))
                .map(|&(frame, kind)| Event {
                    frame: frame - start,
                    kind,
                })
                .collect();
            let (mut left, mut right) = (vec![0.0; end - start], vec![0.0; end - start]);
            module.process(&mut Block::new(
                &[],
                [&mut left, &mut right],
                transport,
                &mut block_events,
                &mut [None; 9],
                &mut [],
            ));
            assert_eq!(left, right, "mono on both channels");
            out.extend(left);
        }
        out
    }

    fn render(
        state: &RodomonteState,
        fs: f64,
        len: usize,
        events: &[(usize, EventKind)],
    ) -> Vec<f32> {
        process(&mut Rodomonte::new(state, fs), len, BLOCK, events)
    }

    fn oscillator(fs: f64, hz: f64, position: f32, pulse: bool, len: usize) -> Vec<f32> {
        let table = BlepTable::new();
        let mut oscillator = Oscillator::default();
        let width = width(position, hz);
        (0..len + 64)
            .map(|_| oscillator.tick(&table, hz / fs, width, pulse))
            .skip(64)
            .collect()
    }

    #[test]
    fn every_key_sounds_at_its_pitch() {
        // The pulse at its widest is a square at every key, its rising edges one a period.
        let state = state(&[
            (WAVE_PARAM, 1.0),
            (WIDTH, 127.0),
            (DECAY, 0.0),
            (CUTOFF, 127.0),
            (RESONANCE, 0.0),
            (AMOUNT, 0.0),
        ]);
        for fs in RATES {
            let settle = (0.2 * fs) as usize;
            for key in 21..=127 {
                let y = render(&state, fs, settle + (1 << 14), &[(0, note(key, 127))]);
                let hz = period_frequency(&y[settle..], fs).unwrap();
                let cents = 1200.0 * (hz / key_hz(f64::from(key))).log2();
                assert!(cents.abs() < 1.0, "key {key} at {fs} Hz: {cents} cents");
            }
        }
    }

    #[test]
    fn pulse_duty_follows_the_width_above_its_floor() {
        let table = BlepTable::new();
        let stated = [0.0125, 0.1260, 0.2520, 0.3780, 0.5000];
        for fs in RATES {
            let cases = ([0.0, 32.0, 64.0, 96.0, 127.0].into_iter().zip(stated))
                .map(|(position, duty)| (45, position, duty))
                .chain([(93, 0.0, 5.0 * key_hz(93.0) / 44100.0)]);
            for (key, position, duty) in cases {
                let hz = key_hz(f64::from(key));
                // A band-limited pulse keeps the naive one's mean, `2 duty − 1`: over 1000
                // periods after the oscillator's latency.
                let len = (1000.0 * fs / hz) as usize;
                let mut pulse = Blep::new();
                let wave = Wave::Pulse(width(position, hz));
                let sum: f64 = (0..64 + len)
                    .map(|_| f64::from(pulse.tick(&table, hz / fs, wave, None)))
                    .skip(64)
                    .sum();
                let measured = f64::midpoint(1.0, sum / len as f64);
                let error_percent = 100.0 * (measured / duty - 1.0);
                assert!(
                    error_percent.abs() < 1.0,
                    "key {key} width {position} at {fs} Hz: {measured} for {duty}",
                );
            }
        }
    }

    #[test]
    fn waves_carry_no_mean() {
        for fs in RATES {
            // 100 samples a period, so whole periods are whole samples.
            let hz = fs / 100.0;
            for width in [0.0, 0.25, 0.5] {
                for pulse in [false, true] {
                    let y = oscillator(fs, hz, 254.0 * width, pulse, 100 * 400);
                    let mean = y.iter().map(|&x| f64::from(x)).sum::<f64>() / y.len() as f64;
                    assert!(
                        mean.abs() < 1e-6,
                        "pulse {pulse} width {width} at {fs} Hz: {mean}"
                    );
                }
            }
        }
    }

    #[test]
    fn waves_stay_band_limited_to_c8() {
        let fs = 44100.0;
        for pulse in [false, true] {
            for width in [0.0, 0.25, 0.5] {
                for key in (36..=108).step_by(12) {
                    let hz = key_hz(f64::from(key));
                    let y = oscillator(fs, hz, 254.0 * width, pulse, 1 << 16);
                    let alias = alias_db(&y, hz, fs);
                    assert!(
                        alias < -80.0,
                        "pulse {pulse} width {width} key {key}: {alias:.1} dB"
                    );
                }
            }
        }
    }

    /// The time an envelope takes from 0 to the attack's end, between samples linearly.
    fn attack_ms(rates: &AttackDecayRates, fs: f64) -> f64 {
        let mut envelope = AttackDecay::default();
        envelope.trigger();
        let mut before = 0.0;
        for n in 1.. {
            let level = envelope.tick(rates, true);
            if level >= cleo_dsp::ATTACK_END {
                let fraction = (cleo_dsp::ATTACK_END - before) / (level - before);
                return 1000.0 * (f64::from(n - 1) + f64::from(fraction)) / fs;
            }
            before = level;
        }
        unreachable!()
    }

    fn tau_ms(multiplier: f64, fs: f64) -> f64 {
        -1000.0 / (fs * multiplier.ln())
    }

    #[test]
    fn envelope_times_follow_their_curves() {
        let positions = [0.0, 32.0, 64.0, 96.0, 127.0];
        let amp_attack = [10.30, 64.04, 126.31, 287.74, 2296.21];
        let amp_decay = [9.470, 40.993, 82.418, 199.960, 9976.8];
        let mod_attack = [3.31, 63.37, 125.05, 285.12, 2296.21];
        let mod_decay = [9.470, 55.068, 105.290, 224.056, 997.23];
        let close = |measured: f64, stated: f64| (measured / stated - 1.0).abs() < 0.01;
        for fs in RATES {
            for (i, &position) in positions.iter().enumerate() {
                let amp = amp_rates(position, position, fs);
                let modulation = mod_rates(position, position, fs);
                let at = format!("position {position} at {fs} Hz");
                assert!(close(attack_ms(&amp, fs), amp_attack[i]), "attack, {at}");
                assert!(close(tau_ms(amp.decay, fs), amp_decay[i]), "decay, {at}");
                assert!(
                    close(tau_ms(amp.release, fs), amp_decay[i]),
                    "release, {at}"
                );
                let measured = attack_ms(&modulation, fs);
                assert!(close(measured, mod_attack[i]), "mod attack, {at}");
                let measured = tau_ms(modulation.decay, fs);
                assert!(close(measured, mod_decay[i]), "mod decay, {at}");
                let measured = tau_ms(modulation.release, fs);
                assert!(close(measured, mod_decay[i]), "mod release, {at}");
                assert_eq!((amp.sustain, modulation.sustain), (0.5, 0.5));
            }
        }
    }

    #[test]
    fn glide_takes_half_a_sixteenth_linear_in_semitones() {
        for fs in RATES {
            for tempo_bpm in [60.0, 120.0, 180.0] {
                let mut module = Rodomonte::new(&RodomonteState::default(), fs);
                module.tempo_bpm = tempo_bpm;
                module.midi(Midi::NoteOn {
                    channel: 0,
                    key: 45,
                    velocity: 100,
                });
                module.midi(Midi::NoteOn {
                    channel: 0,
                    key: 57,
                    velocity: 100,
                });
                let n = time::samples(7.5 / tempo_bpm, fs) as usize;
                let mut outputs = [&mut vec![0.0; n][..], &mut vec![0.0; n][..]];
                module.render(&mut outputs, 0..n / 2);
                let midpoint_cents = 100.0 * (module.key - 51.0);
                assert!(midpoint_cents.abs() < 1.0, "{fs} Hz, {tempo_bpm} BPM");
                module.render(&mut outputs, n / 2..n - 1);
                assert!(module.key < 57.0, "{fs} Hz, {tempo_bpm} BPM");
                module.render(&mut outputs, n - 1..n);
                assert_eq!(module.key, 57.0, "{fs} Hz, {tempo_bpm} BPM");
                assert!(module.gate, "a legato note holds the gate");
            }
        }
    }

    /// The cutoff modulation off, so the level alone follows the velocity.
    fn level_state() -> RodomonteState {
        state(&[(AMOUNT, 0.0), (CUTOFF, 127.0)])
    }

    #[test]
    fn velocity_is_one_linear_scale() {
        let state = level_state();
        for fs in RATES {
            let len = (0.3 * fs) as usize;
            let midi_db = |velocity| rms_db(&render(&state, fs, len, &[(0, note(60, velocity))]));
            for velocity in [32, 64, 127] {
                let db = midi_db(velocity) - midi_db(127);
                let expected = 20.0 * (f64::from(velocity) / 127.0).log10();
                assert!(
                    (db - expected).abs() < 0.1,
                    "MIDI {velocity} at {fs} Hz: {db} dB"
                );
            }
            let level_db = |level| {
                let mut state = state.clone();
                state.patterns[0].steps[0] = Some(Step {
                    note: 0,
                    level,
                    slide: false,
                });
                rms_db(&render(
                    &state,
                    fs,
                    len,
                    &[(0, EventKind::Pattern(0)), (0, step(0))],
                ))
            };
            for level in 1..=4 {
                let db = level_db(level) - level_db(4);
                let expected = 20.0 * (f64::from(level) / 4.0).log10();
                assert!(
                    (db - expected).abs() < 0.1,
                    "level {level} at {fs} Hz: {db} dB"
                );
            }
        }
    }

    #[test]
    fn velocity_scales_the_amplitude() {
        let state = level_state();
        for fs in RATES {
            let len = (0.3 * fs) as usize;
            let soft = rms_db(&render(&state, fs, len, &[(0, note(60, 40))]));
            let loud = rms_db(&render(&state, fs, len, &[(0, note(60, 120))]));
            assert!(soft < loud - 6.0, "{fs} Hz: {soft} and {loud} dB");
        }
    }

    #[test]
    fn cutoff_is_heard_at_its_curves_hz() {
        let stated = [
            99.9, 184.9, 400.0, 943.2, 2302.1, 5510.2, 11321.2, 16959.2, 19836.9,
        ];
        for (i, stated) in stated.into_iter().enumerate() {
            let position = (16 * i).min(127) as f32;
            let hz = heard_hz(OMEGA_MIN + OMEGA_RANGE * cutoff(position));
            assert!(
                (hz / stated - 1.0).abs() < 0.01,
                "position {position}: {hz} Hz"
            );
        }
    }

    #[test]
    fn cutoff_rises_at_most_its_slew() {
        let state = state(&[(CUTOFF, 0.0), (AMOUNT, 127.0), (MOD_ATTACK, 0.0)]);
        for fs in RATES {
            let mut module = Rodomonte::new(&state, fs);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 45,
                velocity: 127,
            });
            let mut outputs = [&mut vec![0.0; 1][..], &mut vec![0.0; 1][..]];
            let mut steepest: f64 = 0.0;
            for _ in 0..(0.2 * fs) as usize {
                let before = module.omega;
                module.render(&mut outputs, 0..1);
                steepest = steepest.max((module.omega - before) * fs);
            }
            let error_percent = 100.0 * (steepest / 5.5544e6 - 1.0);
            assert!(error_percent.abs() < 1.0, "{fs} Hz: {steepest} rad/s²");
        }
    }

    #[test]
    fn silent_without_a_note_and_after_a_released_one() {
        for fs in RATES {
            let len = (3.0 * fs) as usize;
            assert!(
                render(&RodomonteState::default(), fs, len, &[])
                    .iter()
                    .all(|&x| x == 0.0)
            );
            for params in [&[][..], &[(DECAY, 0.0), (CUTOFF, 0.0), (RESONANCE, 127.0)]] {
                let state = state(params);
                let events = [(0, note(36, 127)), ((0.1 * fs) as usize, note_off(36))];
                let y = render(&state, fs, len, &events);
                let rates = amp_rates(state.params[ATTACK], state.params[DECAY], fs);
                let t60_s = tau_ms(rates.release, fs) / 1000.0 * 1000.0_f64.ln();
                let silent = silent_from(&y).expect("the note ends");
                let bound = 0.1 * fs + (2.0 * t60_s + 1.0) * fs;
                assert!((silent as f64) <= bound, "{params:?} at {fs} Hz: {silent}");
                assert!(y[..silent].iter().any(|&x| x != 0.0));
            }
        }
    }

    #[test]
    fn control_extremes_stay_finite_and_under_30_dbfs() {
        let ceiling = 10.0_f32.powf(30.0 / 20.0);
        let values = |index: usize| {
            if index == WAVE_PARAM {
                vec![0.0, 1.0]
            } else {
                vec![0.0, 64.0, 127.0]
            }
        };
        for fs in RATES {
            let at = |s: f64| (s * fs) as usize;
            let events = [
                (0, note(24, 127)),
                (at(0.05), note(96, 127)),
                (at(0.1), note_off(96)),
                (at(0.1), note_off(24)),
                (at(0.12), note(127, 8)),
                (at(0.16), note_off(127)),
            ];
            for i in 0..9 {
                for j in i + 1..9 {
                    for a in values(i) {
                        for b in values(j) {
                            let state = state(&[(i, a), (j, b)]);
                            let peak = render(&state, fs, at(0.2), &events)
                                .iter()
                                .fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                            assert!(peak < ceiling, "{i} at {a}, {j} at {b}, {fs} Hz: {peak}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn linked_step_glides_with_the_gate_held() {
        let fs = 48000.0;
        let mut module = Rodomonte::new(&RodomonteState::default(), fs);
        let mut pattern = RodomontePattern::default();
        pattern.steps[0] = Some(Step {
            note: 0,
            level: 4,
            slide: false,
        });
        pattern.steps[1] = Some(Step {
            note: 12,
            level: 4,
            slide: true,
        });
        let replaced = module.edit(Box::new((3_u8, pattern))).unwrap();
        assert_eq!(
            replaced.downcast::<(u8, RodomontePattern)>().unwrap().1,
            RodomontePattern::default(),
        );
        let chord = EventKind::Chord(Chord {
            key: 2,
            minor: false,
            octave: true,
        });
        let sixteenth = time::samples(0.125, fs) as usize;
        let events = [(0, EventKind::Pattern(3)), (0, chord), (0, step(0))];
        process(&mut module, sixteenth, BLOCK, &events);
        assert_eq!(module.key, 38.0, "key 24 moved by Beatrice's 14");
        assert!(module.gate, "held into the linked step");
        process(&mut module, sixteenth, BLOCK, &[(0, step(1))]);
        assert_eq!(module.key, 50.0);
        assert!(!module.gate, "the next note is not linked");
        assert!(!module.amp.is_idle());
    }

    #[test]
    fn levels_and_velocities_map_back_and_forth() {
        let velocities: Vec<u8> = (1..=4).map(velocity).collect();
        assert_eq!(velocities, [32, 64, 95, 127]);
        let levels: Vec<u8> = velocities.iter().map(|&v| level(v)).collect();
        assert_eq!(levels, [1, 2, 3, 4]);
        assert_eq!(level(96), 3, "a step editor's new note");
        assert_eq!(level(1), 1);
    }

    #[test]
    fn notes_follow_the_octave_and_stay_in_range() {
        let mut pattern = RodomontePattern::default();
        assert_eq!(pattern.keys(), 24..=60);
        let note = |step, key| PatternNote {
            step,
            key,
            length: 3,
            velocity: 127,
            flags: 0,
        };
        pattern.add(note(0, 24));
        pattern.add(note(1, 61));
        pattern.add(note(16, 30));
        assert_eq!(
            pattern.notes(),
            [PatternNote {
                length: 1,
                ..note(0, 24)
            }]
        );
        pattern.octave = 3;
        assert_eq!(pattern.keys(), 48..=84);
        assert_eq!(pattern.notes()[0].key, 48);
        pattern.move_note((0, 48), (5, 84));
        assert_eq!(
            pattern.notes(),
            [PatternNote {
                step: 5,
                key: 84,
                length: 1,
                ..note(0, 0)
            }]
        );
    }
}
