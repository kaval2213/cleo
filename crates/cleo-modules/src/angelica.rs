//! Angelica: a three-voice chord synthesizer. Each voice drives two detuned band-limited
//! oscillators, each high-passed at a third of its pitch, through its own envelope; the six sum
//! through a one-pole roll-off at 10.2 kHz into Rodomonte's resonant low-pass, whose cutoff a
//! second envelope moves.

use crate::rodomonte::{
    Oscillator, SlewedFilter, attack_s, decay_tau_s, key_hz, log_curve, position,
};
use crate::{PATTERNS, Pattern, PatternNote, PatternNotes, State, exp_curve};
use cleo_dsp::{AttackDecay, AttackDecayRates, BlepTable, Response, Smoother};
use cleo_module::{Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{LN_10, TAU};
use std::ops::RangeInclusive;

const WAVE: ParamDesc = ParamDesc {
    id: "wave",
    name: "angelica-wave",
    min: 0.0,
    max: 1.0,
    default: 0.0,
    steps: Steps::Labels(&["angelica-wave-saw", "angelica-wave-pulse"]),
    unit: None,
    smoothing_ms: None,
    shown: None,
    automated: true,
};

pub(crate) static ANGELICA: ModuleType = ModuleType {
    id: "angelica",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        WAVE,
        position("width", "angelica-width", 75.0),
        position("decay", "angelica-decay", 127.0),
        position("release", "angelica-release", 0.0),
        position("cutoff", "angelica-cutoff", 58.0),
        position("resonance", "angelica-resonance", 0.0),
        position("amount", "angelica-amount", 17.0),
        position("mod-attack", "angelica-mod-attack", 0.0),
        position("mod-decay", "angelica-mod-decay", 59.0),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

pub const STEPS: usize = 16;
/// A chord's rows are scale degrees 0–7.
pub const ROWS: u8 = 8;
/// The transpose's keys: a chord's keys fold into the transpose and the octave above.
pub const TRANSPOSE: RangeInclusive<u8> = 24..=96;
/// A row's semitones above the root; the minor scale only under a minor chord of Beatrice's.
const MAJOR: [u8; ROWS as usize] = [0, 2, 4, 5, 7, 9, 11, 12];
const MINOR: [u8; ROWS as usize] = [0, 2, 3, 5, 7, 8, 10, 12];
/// A row's key before the fold, above Beatrice's root.
const ROW_KEY: u8 = 48;

/// A chord: three rows of the scale and its length in steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub rows: [u8; 3],
    pub length: u8,
}

impl Step {
    /// The step after the chord's last, the chord at step `index`; no chord passes the pattern's
    /// end.
    pub fn end(self, index: usize) -> usize {
        index + usize::from(self.length).clamp(1, STEPS - index)
    }
}

/// The edge rule: a value out of range read from a file is clamped where it is used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AngelicaPattern {
    /// A chord at its start step; chords do not overlap.
    pub steps: [Option<Step>; STEPS],
    /// The lowest key a chord's keys fold into.
    pub transpose: u8,
}

impl Default for AngelicaPattern {
    fn default() -> Self {
        Self {
            steps: [None; STEPS],
            transpose: 60,
        }
    }
}

impl AngelicaPattern {
    fn lowest(&self) -> u8 {
        self.transpose.clamp(*TRANSPOSE.start(), *TRANSPOSE.end())
    }

    /// The chord's keys over `root` (0–23) in its scale, folded by octaves into the transpose
    /// and the octave above.
    fn chord_keys(&self, step: Step, root: u8, minor: bool) -> [u8; 3] {
        let scale = if minor { MINOR } else { MAJOR };
        let lowest = self.lowest();
        step.rows.map(|row| {
            let mut key = ROW_KEY + root + scale[usize::from(row.min(ROWS - 1))];
            while key < lowest {
                key += 12;
            }
            while key > lowest + 12 {
                key -= 12;
            }
            key
        })
    }
}

/// The chords' keys in the major scale over C, as they play without Beatrice; read-only, since the
/// pattern holds chords (Angelica's chord steps edit them).
impl PatternNotes for AngelicaPattern {
    fn notes(&self) -> Vec<PatternNote> {
        (self.steps.iter().enumerate())
            .filter_map(|(index, held)| held.map(|held| (index, held)))
            .flat_map(|(index, held)| {
                self.chord_keys(held, 0, false).map(|key| PatternNote {
                    step: index as u16,
                    key,
                    length: (held.end(index) - index) as u16,
                    velocity: 127,
                    flags: 0,
                })
            })
            .collect()
    }

    fn steps(&self) -> u16 {
        STEPS as u16
    }

    fn keys(&self) -> RangeInclusive<u8> {
        self.lowest()..=self.lowest() + 12
    }

    fn lengths(&self) -> bool {
        true
    }

    fn add(&mut self, _note: PatternNote) {}

    fn move_note(&mut self, _from: (u16, u8), _to: (u16, u8)) {}

    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, _at: (u16, u8), _velocity: u8) {}

    fn delete(&mut self, _at: (u16, u8)) {}
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AngelicaState {
    #[serde(skip)]
    params: [f32; 9],
    #[serde(with = "crate::patterns")]
    patterns: Vec<AngelicaPattern>,
}

impl Default for AngelicaState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| ANGELICA.params[i].default),
            patterns: vec![AngelicaPattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for AngelicaState {
    fn module_type(&self) -> &'static ModuleType {
        &ANGELICA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Angelica::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Angelica(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Angelica(AngelicaPattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Angelica(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

/// One oscillator of the original's polysaw bank: on one phase the pulse, 1 for `width` of the
/// period and 0 for the rest, and the saw, which falls at `1 / ((1 − width) T)` from +0.5 and
/// steps up by `width / (1 − width)` at `width` of the period and by 1 at its end; blended by a
/// shape from 0 (the saw) to 1 (the pulse), then high-passed at `f ln 10 / 2π` by a leak whose
/// pole is `10^(−f / fs)`, so it carries no mean under an envelope.
pub(crate) struct BankOscillator {
    waves: Oscillator,
    /// The leak's last input and output.
    leak: [f32; 2],
}

impl BankOscillator {
    pub(crate) const fn at_phase(phase: f64) -> Self {
        Self {
            waves: Oscillator::at_phase(phase),
            leak: [0.0; 2],
        }
    }

    /// `sync` restarts its period, as [`Blep::tick`]'s.
    pub(crate) fn tick(
        &mut self,
        table: &BlepTable,
        increment: f64,
        width: f64,
        shape: f32,
        sync: Option<f64>,
    ) -> f32 {
        let width = bank_width(width, shape);
        let (high, saw) = self.waves.tick(table, increment, width, sync);
        // Rodomonte's waves fall by `2 + 4 width` and swing ±1; the bank's fall by
        // `1 / (1 − width)` and swing 1.
        let saw = saw / ((1.0 - width) * (2.0 + 4.0 * width)) as f32;
        let x = (1.0 - shape) * saw + shape * 0.5 * high;
        let pole = (-increment * LN_10).exp() as f32;
        let y = x - self.leak[0] + pole * self.leak[1];
        self.leak = [x, y];
        y
    }

    pub(crate) fn wrap(&self) -> Option<f64> {
        self.waves.wrap()
    }
}

/// Oscillators at the original's phases: `−x / 2` on its ramp from +0.5 down to −0.5, one step of
/// the logistic map an oscillator in order.
pub(crate) fn bank_oscillators<const N: usize>() -> [BankOscillator; N] {
    let mut x = 0.5;
    std::array::from_fn(|_| {
        x = CHAOS * x * (1.0 - x);
        BankOscillator::at_phase(0.5 + 0.5 * x)
    })
}

/// The width the bank plays at a Width position, of the pulse or of the saw.
pub fn width(position: f32, pulse: bool) -> f64 {
    bank_width(f64::from(position) / 254.0, if pulse { 1.0 } else { 0.0 })
}

/// The bank's clamps on the width: 0.05 to 0.5 where any pulse sounds, 0 to 0.5 for the saw.
fn bank_width(width: f64, shape: f32) -> f64 {
    let floor = if shape > 0.0 { 0.05 } else { 0.0 };
    width.clamp(floor, 0.5)
}

/// The original band-limited step's one-pole roll-off at 10.2 kHz, matched to the analog
/// `1 / √(1 + (f / 10200)²)`: its pole by the impulse invariance, its zero so the gain is 1 at DC
/// and the analog's at Nyquist.
pub(crate) struct RollOff {
    b0: f32,
    b1: f32,
    pole: f32,
    /// The last input and output.
    last: [f32; 2],
}

const ROLL_OFF_HZ: f64 = 10200.0;

impl RollOff {
    pub(crate) fn new(fs: f64) -> Self {
        let pole = (-TAU * ROLL_OFF_HZ / fs).exp();
        let sum = 1.0 - pole;
        let difference = (1.0 + pole) / (1.0 + (fs / (2.0 * ROLL_OFF_HZ)).powi(2)).sqrt();
        Self {
            b0: f64::midpoint(sum, difference) as f32,
            b1: (0.5 * (sum - difference)) as f32,
            pole: pole as f32,
            last: [0.0; 2],
        }
    }

    pub(crate) fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.last[0] + self.pole * self.last[1];
        self.last = [x, y];
        y
    }
}

const WAVE_PARAM: usize = 0;
const WIDTH: usize = 1;
const DECAY: usize = 2;
const RELEASE: usize = 3;
const CUTOFF: usize = 4;
const RESONANCE: usize = 5;
const AMOUNT: usize = 6;
const MOD_ATTACK: usize = 7;
const MOD_DECAY: usize = 8;

/// Each voice's two oscillators' factors on its pitch.
const DETUNES: [[f64; 2]; 3] = [[0.999, 1.001], [0.998, 1.001], [1.0, 0.999]];
/// The voices' attack has no knob: 0.2 a chunk of the original.
const VOICE_ATTACK: f64 = 0.2;
/// A velocity change glides this long, so a voice taken while sounding does not click.
const VELOCITY_RAMP_S: f64 = 0.001;
/// The logistic map that places the oscillators' phases.
const CHAOS: f64 = 3.996;

fn voice_rates(decay: f32, release: f32, fs: f64) -> AttackDecayRates {
    let (decay, release) = (f64::from(decay) / 127.0, f64::from(release) / 127.0);
    let decay_s = decay_tau_s(log_curve(decay, 0.9, 0.999, 2274.91));
    let release_s = decay_tau_s(log_curve(release, 0.9, 0.999, 1597.21));
    AttackDecayRates::from_times(attack_s(VOICE_ATTACK), decay_s, release_s, 0.0, fs)
}

/// Its gate is never held, so it decays by its release.
fn mod_rates(attack: f32, decay: f32, fs: f64) -> AttackDecayRates {
    let (attack, decay) = (f64::from(attack) / 127.0, f64::from(decay) / 127.0);
    let a = log_curve(attack, 0.2, 0.001, 23930.1);
    let tau_s = decay_tau_s(log_curve(decay, 0.9, 0.999, 8210.32));
    AttackDecayRates::from_times(attack_s(a), tau_s, tau_s, 0.0, fs)
}

fn cutoff(position: f32) -> f64 {
    exp_curve(f64::from(position) / 127.0, 7.12585)
}

fn amount(position: f32) -> f64 {
    exp_curve(f64::from(position) / 127.0, 2.59080)
}

fn q(position: f32) -> f64 {
    1.0 + 7.0 * exp_curve(f64::from(position) / 127.0, 4.95656)
}

struct Voice {
    oscillators: [BankOscillator; 2],
    detunes: [f64; 2],
    increments: [f64; 2],
    /// The MIDI key that holds it; a chord holds it without one.
    key: Option<u8>,
    gate: bool,
    /// When it started, counted in starts.
    started: u64,
    velocity: Smoother,
    envelope: AttackDecay,
}

struct Angelica {
    fs: f64,
    table: BlepTable,
    patterns: Vec<AngelicaPattern>,
    playing: u8,
    /// Beatrice's last chord: its root in keys and whether it is minor.
    root: u8,
    minor: bool,
    params: [f32; 9],
    width: Smoother,
    cutoff: Smoother,
    resonance: Smoother,
    amount: Smoother,
    voice_rates: AttackDecayRates,
    mod_rates: AttackDecayRates,
    voices: [Voice; 3],
    starts: u64,
    /// Steps until the pattern's chord is released, 0 for none.
    steps_left: usize,
    modulation: AttackDecay,
    roll_off: RollOff,
    filter: SlewedFilter,
}

impl Angelica {
    fn new(state: &AngelicaState, fs: f64) -> Self {
        let params = state.params;
        let smoother =
            |index: usize| Smoother::new(params[index], ANGELICA.params[index].smoothing_s(), fs);
        let mut oscillators = bank_oscillators::<6>().into_iter();
        let mut oscillator = || oscillators.next().expect("two a voice");
        let voices = DETUNES.map(|detunes| Voice {
            oscillators: [oscillator(), oscillator()],
            detunes,
            increments: detunes.map(|detune| key_hz(60.0) * detune / fs),
            key: None,
            gate: false,
            started: 0,
            velocity: Smoother::new(0.0, VELOCITY_RAMP_S, fs),
            envelope: AttackDecay::default(),
        });
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            playing: 0,
            root: 0,
            minor: false,
            params,
            width: smoother(WIDTH),
            cutoff: smoother(CUTOFF),
            resonance: smoother(RESONANCE),
            amount: smoother(AMOUNT),
            voice_rates: voice_rates(params[DECAY], params[RELEASE], fs),
            mod_rates: mod_rates(params[MOD_ATTACK], params[MOD_DECAY], fs),
            voices,
            starts: 0,
            steps_left: 0,
            modulation: AttackDecay::default(),
            roll_off: RollOff::new(fs),
            filter: SlewedFilter::new(
                Response::LowPass,
                cutoff(params[CUTOFF]),
                q(params[RESONANCE]),
                fs,
            ),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        match index {
            WIDTH => self.width.set_target(value),
            CUTOFF => self.cutoff.set_target(value),
            RESONANCE => self.resonance.set_target(value),
            AMOUNT => self.amount.set_target(value),
            DECAY | RELEASE => {
                self.voice_rates = voice_rates(self.params[DECAY], self.params[RELEASE], self.fs);
            }
            MOD_ATTACK | MOD_DECAY => {
                self.mod_rates =
                    mod_rates(self.params[MOD_ATTACK], self.params[MOD_DECAY], self.fs);
            }
            _ => {}
        }
    }

    /// The voice takes the key at once and restarts its attack from its current level.
    fn start(&mut self, index: usize, key: u8, velocity: f32, held_by: Option<u8>) {
        self.starts += 1;
        let fs = self.fs;
        let voice = &mut self.voices[index];
        if voice.envelope.is_idle() {
            voice.velocity.jump(velocity);
        } else {
            voice.velocity.set_target(velocity);
        }
        voice.increments = voice
            .detunes
            .map(|detune| key_hz(f64::from(key)) * detune / fs);
        voice.key = held_by;
        voice.gate = true;
        voice.started = self.starts;
        voice.envelope.trigger();
    }

    /// The chord's voices are released when its length ends; a chord starts all three voices at
    /// full level and the filter envelope.
    fn play_step(&mut self, index: usize) {
        let ends = (self.steps_left > 0) && {
            self.steps_left -= 1;
            self.steps_left == 0
        };
        if ends {
            for voice in self.voices.iter_mut().filter(|voice| voice.key.is_none()) {
                voice.gate = false;
            }
        }
        let pattern = &self.patterns[usize::from(self.playing)];
        let Some(step) = pattern.steps[index] else {
            return;
        };
        self.steps_left = step.end(index) - index;
        let keys = pattern.chord_keys(step, self.root, self.minor);
        for (voice, key) in keys.into_iter().enumerate() {
            self.start(voice, key, 1.0, None);
        }
        self.modulation.trigger();
    }

    /// A note on takes the first voice without a key, else the oldest; the first key held
    /// restarts the filter envelope, a legato one leaves it running.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, velocity, .. } => {
                let first = self.voices.iter().all(|voice| voice.key.is_none());
                // A voice without a key sorts as started never; the first of equals wins.
                let index = (0..self.voices.len())
                    .min_by_key(|&index| {
                        let voice = &self.voices[index];
                        voice.key.map_or(0, |_| voice.started)
                    })
                    .expect("three voices");
                self.start(index, key, f32::from(velocity) / 127.0, Some(key));
                if first {
                    self.modulation.trigger();
                }
            }
            Midi::NoteOff { key, .. } => {
                for voice in self
                    .voices
                    .iter_mut()
                    .filter(|voice| voice.key == Some(key))
                {
                    voice.key = None;
                    voice.gate = false;
                }
            }
            _ => {}
        }
    }

    fn release_all(&mut self) {
        self.steps_left = 0;
        for voice in &mut self.voices {
            voice.gate = false;
        }
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let shape = if self.params[WAVE_PARAM] >= 0.5 {
            1.0
        } else {
            0.0
        };
        for i in frames {
            let width = f64::from(self.width.tick()) / 254.0;
            let mut sum = 0.0;
            let mut idle = true;
            for voice in &mut self.voices {
                let level = voice.envelope.tick(&self.voice_rates, voice.gate);
                let level = level * voice.velocity.tick();
                idle &= voice.envelope.is_idle();
                for (oscillator, &increment) in voice.oscillators.iter_mut().zip(&voice.increments)
                {
                    sum += level * oscillator.tick(&self.table, increment, width, shape, None);
                }
            }
            let x = self.roll_off.tick(sum);
            let modulation = f64::from(self.modulation.tick(&self.mod_rates, false));
            let cutoff = cutoff(self.cutoff.tick()) + amount(self.amount.tick()) * modulation;
            let q_moved = self.resonance.is_moving();
            let q = q(self.resonance.tick());
            let y = self.filter.tick(f64::from(x), cutoff, q, q_moved, self.fs) as f32;
            if idle {
                self.filter.settle();
            }
            outputs[0][i] = y;
            outputs[1][i] = y;
        }
    }
}

impl Module for Angelica {
    fn process(&mut self, block: &mut Block<'_>) {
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
                    self.root = chord.key.min(11) + if chord.octave { 12 } else { 0 };
                    self.minor = chord.minor;
                }
                EventKind::Play | EventKind::Stop => self.release_all(),
                EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, AngelicaPattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.release_all();
        for voice in &mut self.voices {
            voice.key = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rodomonte::heard_hz;
    use crate::test_events::{BLOCK, attack_ms, note, note_off, process, step, tau_ms};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, response, rms_db, silent_from};
    use cleo_dsp::{Blep, LATENCY, Wave};
    use cleo_module::Chord;

    fn state(params: &[(usize, f32)]) -> AngelicaState {
        let mut state = AngelicaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn render(
        state: &AngelicaState,
        fs: f64,
        len: usize,
        events: &[(usize, EventKind)],
    ) -> Vec<f32> {
        process(&mut Angelica::new(state, fs), len, BLOCK, events)
    }

    fn oscillator(fs: f64, hz: f64, width: f64, shape: f32, skip: usize, len: usize) -> Vec<f32> {
        let table = BlepTable::new();
        let mut oscillator = BankOscillator::at_phase(0.0);
        (0..skip + len)
            .map(|_| oscillator.tick(&table, hz / fs, width, shape, None))
            .skip(skip)
            .collect()
    }

    /// A chord of rows 0, 2, 4 (1-3-5) at step 0 of pattern 0, `length` steps long.
    fn triad_state(params: &[(usize, f32)], length: u8) -> AngelicaState {
        let mut state = state(params);
        state.patterns[0].steps[0] = Some(Step {
            rows: [0, 2, 4],
            length,
        });
        state
    }

    /// The keys the voices sound, from their first oscillators' increments.
    fn sounding_keys(module: &Angelica) -> [f64; 3] {
        module.voices.each_ref().map(|voice| {
            let hz = voice.increments[0] * module.fs / voice.detunes[0];
            69.0 + 12.0 * (hz / 440.0).log2()
        })
    }

    #[test]
    fn every_oscillator_sounds_at_its_pitch() {
        for fs in RATES {
            let mut module = Angelica::new(&AngelicaState::default(), fs);
            for key in 0..=127 {
                for voice in 0..3 {
                    module.start(voice, key, 1.0, None);
                    for (i, &increment) in module.voices[voice].increments.iter().enumerate() {
                        let hz = increment * fs;
                        let len = ((8.0 * fs / hz) as usize).max(4096);
                        let y = oscillator(fs, hz, 0.5, 1.0, 64, len);
                        let measured = period_frequency(&y, fs).unwrap();
                        let stated = key_hz(f64::from(key)) * DETUNES[voice][i];
                        let cents = 1200.0 * (measured / stated).log2();
                        assert!(
                            cents.abs() < 1.0,
                            "key {key} voice {voice} oscillator {i} at {fs} Hz: {cents} cents",
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn key_after_a_high_key_sounds_at_its_pitch() {
        let state = state(&[
            (WAVE_PARAM, 1.0),
            (WIDTH, 127.0),
            (CUTOFF, 127.0),
            (AMOUNT, 0.0),
        ]);
        for fs in RATES {
            let at = |s: f64| (s * fs) as usize;
            let events = [
                (0, note(127, 127)),
                (at(0.1), note_off(127)),
                (at(0.1), note(57, 127)),
            ];
            let y = render(&state, fs, at(0.8), &events);
            // Half a second of a square at 220 Hz, whose 16th harmonic is 0.
            let heard = &y[at(0.3)..at(0.8)];
            let (own, _) = response(heard, 220.0, fs);
            let (stuck, _) = response(heard, 3520.0, fs);
            let db = 20.0 * (stuck / own).log10();
            assert!(db < -40.0, "{fs} Hz: 3520 Hz {db:.1} dB under 220 Hz");
        }
    }

    #[test]
    fn pulse_duty_follows_the_width_above_its_floor() {
        let table = BlepTable::new();
        let stated = [0.0500, 0.1260, 0.2520, 0.3780, 0.5000];
        for fs in RATES {
            let hz = key_hz(45.0);
            for (position, duty) in [0.0, 32.0, 64.0, 96.0, 127.0].into_iter().zip(stated) {
                // A band-limited pulse keeps the naive one's mean, `2 duty − 1`.
                let len = (1000.0 * fs / hz) as usize;
                let mut pulse = Blep::new();
                let wave = Wave::Pulse(bank_width(position / 254.0, 1.0));
                let sum: f64 = (0..LATENCY + len)
                    .map(|_| f64::from(pulse.tick(&table, hz / fs, wave, None)))
                    .skip(LATENCY)
                    .sum();
                let measured = f64::midpoint(1.0, sum / len as f64);
                let error_percent = 100.0 * (measured / duty - 1.0);
                assert!(
                    error_percent.abs() < 1.0,
                    "width {position} at {fs} Hz: {measured} for {duty}",
                );
            }
        }
        assert_eq!(bank_width(0.0, 0.0), 0.0, "the saw has no floor");
    }

    #[test]
    fn leak_follows_the_pitch_and_leaves_no_mean() {
        for fs in RATES {
            for key in [0.0, 45.0, 93.0, 127.0] {
                let hz = key_hz(key);
                let pole = (-hz / fs * LN_10).exp();
                let corner_hz = -fs * pole.ln() / TAU;
                let stated = hz * LN_10 / TAU;
                assert!(
                    (corner_hz / stated - 1.0).abs() < 0.01,
                    "key {key} at {fs} Hz"
                );
            }
            // 100 samples a period, so whole periods are whole samples; the leak settles in 10.
            let hz = fs / 100.0;
            for width in [0.0, 0.25, 0.5] {
                for shape in [0.0, 1.0] {
                    let y = oscillator(fs, hz, width, shape, 1000 + LATENCY, 100 * 400);
                    let mean = y.iter().map(|&x| f64::from(x)).sum::<f64>() / y.len() as f64;
                    assert!(
                        mean.abs() < 1e-6,
                        "shape {shape} width {width} at {fs} Hz: {mean}"
                    );
                }
            }
        }
    }

    #[test]
    fn roll_off_follows_the_analog_one_pole() {
        for fs in RATES {
            let mut roll_off = RollOff::new(fs);
            let impulse: Vec<f32> = (0..1024)
                .map(|n| roll_off.tick(if n == 0 { 1.0 } else { 0.0 }))
                .collect();
            for hz in (0..=16).map(|k| (1000 * k).max(100)) {
                let hz = f64::from(hz);
                let (magnitude, _) = response(&impulse, hz, fs);
                let analog = 1.0 / (1.0 + (hz / ROLL_OFF_HZ).powi(2)).sqrt();
                let db = 20.0 * (magnitude / analog).log10();
                assert!(db.abs() < 1.0, "{hz} Hz at {fs} Hz: {db:.2} dB");
            }
        }
    }

    #[test]
    fn envelope_times_follow_their_curves() {
        let positions = [0.0, 32.0, 64.0, 96.0, 127.0];
        let decay = [9.470, 53.034, 101.610, 217.247, 997.23];
        let release = [9.470, 50.731, 97.423, 209.420, 997.23];
        let mod_attack = [10.30, 80.30, 157.02, 351.06, 2296.21];
        let mod_decay = [9.470, 61.330, 116.524, 244.447, 997.23];
        let close = |measured: f64, stated: f64| (measured / stated - 1.0).abs() < 0.01;
        for fs in RATES {
            for (i, &position) in positions.iter().enumerate() {
                let voice = voice_rates(position, position, fs);
                let modulation = mod_rates(position, position, fs);
                let at = format!("position {position} at {fs} Hz");
                assert!(close(attack_ms(&voice, fs), 10.30), "attack, {at}");
                assert!(close(tau_ms(voice.decay, fs), decay[i]), "decay, {at}");
                assert!(
                    close(tau_ms(voice.release, fs), release[i]),
                    "release, {at}"
                );
                let measured = attack_ms(&modulation, fs);
                assert!(close(measured, mod_attack[i]), "mod attack, {at}");
                let measured = tau_ms(modulation.release, fs);
                assert!(close(measured, mod_decay[i]), "mod decay, {at}");
                assert_eq!((voice.sustain, modulation.sustain), (0.0, 0.0));
            }
        }
    }

    #[test]
    fn modulation_envelope_falls_past_half_with_the_key_held() {
        for fs in RATES {
            let mut module = Angelica::new(&state(&[(MOD_DECAY, 64.0)]), fs);
            process(
                &mut module,
                (2.0 * fs) as usize,
                BLOCK,
                &[(0, note(45, 127))],
            );
            assert_eq!(module.voices[0].key, Some(45));
            assert!(module.modulation.is_idle(), "{fs} Hz");
        }
    }

    #[test]
    fn fourth_key_takes_the_oldest_voice() {
        let mut module = Angelica::new(&AngelicaState::default(), 48000.0);
        let events = [45, 52, 57, 64].map(|key| (0, note(key, 127)));
        process(&mut module, BLOCK, BLOCK, &events);
        let keys = module.voices.each_ref().map(|voice| voice.key);
        assert_eq!(keys, [Some(64), Some(52), Some(57)]);
        process(
            &mut module,
            BLOCK,
            BLOCK,
            &[(0, note_off(52)), (0, note(69, 127))],
        );
        let keys = module.voices.each_ref().map(|voice| voice.key);
        assert_eq!(
            keys,
            [Some(64), Some(69), Some(57)],
            "a voice without a key first"
        );
    }

    #[test]
    fn modulation_envelope_restarts_on_chord_not_legato() {
        let fs = 48000.0;
        let quiet = (0.3 * fs) as usize;
        let mut module = Angelica::new(&triad_state(&[(MOD_DECAY, 0.0)], 1), fs);
        let mut play = |events: &[(usize, EventKind)]| {
            process(&mut module, BLOCK, BLOCK, events);
            let restarted = !module.modulation.is_idle();
            process(&mut module, quiet, BLOCK, &[]);
            assert!(module.modulation.is_idle(), "the envelope has ended");
            restarted
        };
        assert!(play(&[(0, note(45, 127))]), "the first key");
        assert!(!play(&[(0, note(52, 127))]), "a legato key");
        assert!(
            play(&[(0, note_off(45)), (0, note_off(52)), (0, note(57, 127))]),
            "a key after every key's release",
        );
        assert!(
            play(&[(0, EventKind::Pattern { index: 0, since: 0 }), (0, step(0))]),
            "a chord"
        );
    }

    #[test]
    fn midi_velocity_scales_its_voice() {
        let state = triad_state(&[(AMOUNT, 0.0), (CUTOFF, 127.0)], 1);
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
            let mut module = Angelica::new(&state, fs);
            let events = [(0, EventKind::Pattern { index: 0, since: 0 }), (0, step(0))];
            process(&mut module, BLOCK, BLOCK, &events);
            for voice in &module.voices {
                assert_eq!(voice.velocity.value(), 1.0, "a chord plays at full level");
            }
        }
    }

    #[test]
    fn minor_scale_only_under_a_minor_chord() {
        let chord = |key, minor| {
            EventKind::Chord(Some(Chord {
                key,
                minor,
                octave: false,
            }))
        };
        let cases = [
            (None, [60.0, 64.0, 67.0]),
            (Some(chord(0, false)), [60.0, 64.0, 67.0]),
            (Some(chord(0, true)), [60.0, 63.0, 67.0]),
            (Some(chord(2, true)), [62.0, 65.0, 69.0]),
        ];
        for (beatrice, keys) in cases {
            let mut module = Angelica::new(&triad_state(&[], 1), 48000.0);
            let events: Vec<_> = (beatrice.into_iter())
                .chain([EventKind::Pattern { index: 0, since: 0 }, step(0)])
                .map(|kind| (0, kind))
                .collect();
            process(&mut module, BLOCK, BLOCK, &events);
            let sounding = sounding_keys(&module).map(|key| (key * 1e6).round() / 1e6);
            assert_eq!(sounding, keys, "{beatrice:?}");
        }
    }

    #[test]
    fn chord_keys_fold_into_the_transpose_and_the_octave_above() {
        let mut pattern = AngelicaPattern {
            transpose: 24,
            ..AngelicaPattern::default()
        };
        let top = Step {
            rows: [7, 0, 15],
            length: 1,
        };
        assert_eq!(pattern.chord_keys(top, 0, false), [36, 36, 36]);
        pattern.transpose = 96;
        assert_eq!(pattern.chord_keys(top, 23, false), [107, 107, 107]);
        pattern.transpose = 200;
        assert_eq!(
            pattern.keys(),
            96..=108,
            "a transpose past its range is clamped"
        );
    }

    #[test]
    fn notes_show_the_chords_keys_and_ignore_edits() {
        let mut pattern = AngelicaPattern::default();
        pattern.steps[3] = Some(Step {
            rows: [0, 2, 4],
            length: 2,
        });
        pattern.steps[14] = Some(Step {
            rows: [0, 0, 0],
            length: 5,
        });
        let notes = |pattern: &AngelicaPattern| -> Vec<(u16, u8, u16)> {
            (pattern.notes().iter())
                .map(|note| (note.step, note.key, note.length))
                .collect()
        };
        let shown = notes(&pattern);
        assert_eq!(
            shown,
            [
                (3, 60, 2),
                (3, 64, 2),
                (3, 67, 2),
                (14, 60, 2),
                (14, 60, 2),
                (14, 60, 2),
            ],
        );
        assert_eq!(pattern.keys(), 60..=72);
        pattern.delete((3, 60));
        pattern.move_note((3, 64), (5, 65));
        assert_eq!(notes(&pattern), shown);
    }

    #[test]
    fn amplifier_lanes_are_decay_and_release() {
        let catalogue = include_str!("../../cleo-ui/i18n/en/main.ftl");
        for (index, id, english) in [(DECAY, "decay", "Decay"), (RELEASE, "release", "Release")] {
            let desc = &ANGELICA.params[index];
            assert_eq!(desc.id, id);
            let line = format!("{} = {english}", desc.name);
            assert!(catalogue.lines().any(|l| l == line), "{line}");
        }
    }

    #[test]
    fn cutoff_is_heard_at_its_curves_hz() {
        let stated = [
            99.9, 203.1, 456.3, 1075.8, 2573.9, 5960.2, 11733.9, 17091.6, 19836.9,
        ];
        for (i, stated) in stated.into_iter().enumerate() {
            let position = (16 * i).min(127) as f32;
            let omega =
                SlewedFilter::new(Response::LowPass, cutoff(position), 1.0, 44100.0).omega();
            let hz = heard_hz(omega);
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
            let mut module = Angelica::new(&state, fs);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 45,
                velocity: 127,
            });
            let mut outputs = [&mut vec![0.0; 1][..], &mut vec![0.0; 1][..]];
            let mut steepest: f64 = 0.0;
            for _ in 0..(0.2 * fs) as usize {
                let before = module.filter.omega();
                module.render(&mut outputs, 0..1);
                steepest = steepest.max((module.filter.omega() - before) * fs);
            }
            let error_percent = 100.0 * (steepest / 5.5544e6 - 1.0);
            assert!(error_percent.abs() < 1.0, "{fs} Hz: {steepest} rad/s²");
        }
    }

    /// Each oscillator alone: the detuned partials of a voice's pair leave `alias_db`'s harmonic
    /// bins, so the sum cannot be measured against one fundamental.
    #[test]
    fn waves_stay_band_limited_to_c8() {
        let fs = 44100.0;
        for shape in [0.0, 1.0] {
            for width in [0.0, 0.25, 0.5] {
                for key in (36..=108).step_by(12) {
                    let hz = key_hz(f64::from(key));
                    let y = oscillator(fs, hz, width, shape, 64, 1 << 16);
                    let alias = alias_db(&y, hz, fs);
                    assert!(
                        alias < -80.0,
                        "shape {shape} width {width} key {key}: {alias:.1} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn silent_without_a_note_and_after_a_released_chord() {
        for fs in RATES {
            assert!(
                render(&AngelicaState::default(), fs, (3.0 * fs) as usize, &[])
                    .iter()
                    .all(|&x| x == 0.0)
            );
            for params in [
                &[][..],
                &[(RELEASE, 64.0), (CUTOFF, 0.0), (RESONANCE, 127.0)],
            ] {
                let state = triad_state(params, 1);
                let released = cleo_dsp::time::samples(0.125, fs) as usize;
                let events = [
                    (0, EventKind::Pattern { index: 0, since: 0 }),
                    (0, step(0)),
                    (released, step(1)),
                ];
                let rates = voice_rates(state.params[DECAY], state.params[RELEASE], fs);
                let t60_s = tau_ms(rates.release, fs) / 1000.0 * 1000.0_f64.ln();
                let bound = released + ((2.0 * t60_s + 1.0) * fs) as usize;
                let y = render(&state, fs, bound + 1, &events);
                let silent = silent_from(&y).expect("the chord ends");
                assert!(silent <= bound, "{params:?} at {fs} Hz: {silent}");
                assert!(y[..silent].iter().any(|&x| x != 0.0));
            }
        }
    }

    #[test]
    fn control_extremes_stay_finite_and_under_24_dbfs() {
        let ceiling = 10.0_f32.powf(24.0 / 20.0);
        let values = |index: usize| {
            if index == WAVE_PARAM {
                vec![0.0, 1.0]
            } else {
                vec![0.0, 64.0, 127.0]
            }
        };
        for fs in RATES {
            let at = |s: f64| (s * fs) as usize;
            let chord = |when: usize, keys: [u8; 3]| keys.map(|key| (when, note(key, 127)));
            let off = |when: usize, keys: [u8; 3]| keys.map(|key| (when, note_off(key)));
            let events: Vec<_> = [
                chord(0, [0, 4, 7]),
                off(at(0.05), [0, 4, 7]),
                chord(at(0.05), [48, 52, 55]),
                off(at(0.1), [48, 52, 55]),
                chord(at(0.1), [120, 124, 127]),
                off(at(0.15), [120, 124, 127]),
            ]
            .concat();
            for i in 0..9 {
                for j in i + 1..9 {
                    for a in values(i) {
                        for b in values(j) {
                            let state = state(&[(i, a), (j, b)]);
                            let y = render(&state, fs, at(0.2), &events);
                            let peak = y.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                            assert!(peak < ceiling, "{i} at {a}, {j} at {b}, {fs} Hz: {peak}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn edited_pattern_plays_and_goes_back() {
        let mut module = Angelica::new(&AngelicaState::default(), 48000.0);
        let pattern = triad_state(&[], 2).patterns[0].clone();
        let replaced = module.edit(Box::new((5_u8, pattern))).unwrap();
        assert_eq!(
            replaced.downcast::<(u8, AngelicaPattern)>().unwrap().1,
            AngelicaPattern::default(),
        );
        process(
            &mut module,
            BLOCK,
            BLOCK,
            &[(0, EventKind::Pattern { index: 5, since: 0 }), (0, step(0))],
        );
        assert!(module.voices.iter().all(|voice| voice.gate));
        process(&mut module, BLOCK, BLOCK, &[(0, step(1))]);
        assert!(
            module.voices.iter().all(|voice| voice.gate),
            "two steps long"
        );
        process(&mut module, BLOCK, BLOCK, &[(0, step(2))]);
        assert!(
            module.voices.iter().all(|voice| !voice.gate),
            "released after its length"
        );
    }
}
