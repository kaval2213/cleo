//! Brunello: a monophonic synthesizer whose voice is a circuit model: one CEM3340's saw and
//! pulse, a sub square from flip-flops on the saw's resets and a dark noise, mixed as currents
//! by resistors into the filter's input node, a discrete ADSR on one capacitor, an LFO of four
//! waveforms, an OTA VCA and an RC portamento in keys. The cited pages are the service notes'
//! (first edition, 1 November 1982) and the owner's manual's.

use crate::circuit::{high_pass, taper_a};
use crate::rodomonte::{NOTES, RodomontePattern, STEPS};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::nodal::VT;
use cleo_dsp::{BlepEdges, BlepTable, Cem3340, END_LEVEL, Noise, time};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;

/// A panel position 0–1.
const fn position(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default,
        steps: Steps::Continuous,
        unit: Some(Unit::Position),
        smoothing_ms: None,
        shown: None,
        automated: true,
    }
}

/// A switch of the labelled positions.
const fn switch(
    id: &'static str,
    name: &'static str,
    labels: &'static [&'static str],
    default: f32,
) -> ParamDesc {
    ParamDesc {
        max: (labels.len() - 1) as f32,
        steps: Steps::Labels(labels),
        unit: None,
        ..position(id, name, default)
    }
}

/// A position shown as the value its formula gives in `unit`.
const fn shown(
    id: &'static str,
    name: &'static str,
    default: f32,
    unit: Unit,
    shown: fn(f32) -> f32,
) -> ParamDesc {
    ParamDesc {
        unit: Some(unit),
        shown: Some(shown),
        ..position(id, name, default)
    }
}

pub(crate) static BRUNELLO: ModuleType = ModuleType {
    id: "brunello",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        switch(
            "range",
            "brunello-range",
            &[
                "brunello-range-16",
                "brunello-range-8",
                "brunello-range-4",
                "brunello-range-2",
            ],
            1.0,
        ),
        position("vco-mod", "brunello-vco-mod", 0.0),
        position("pulse-width", "brunello-pulse-width", 0.0),
        switch(
            "pwm-mode",
            "brunello-pwm-mode",
            &[
                "brunello-pwm-mode-lfo",
                "brunello-pwm-mode-man",
                "brunello-pwm-mode-env",
            ],
            1.0,
        ),
        shown("lfo-rate", "brunello-lfo-rate", 0.5, Unit::Hz, |p| {
            lfo_hz(p) as f32
        }),
        switch(
            "lfo-waveform",
            "brunello-lfo-waveform",
            &[
                "brunello-lfo-waveform-triangle",
                "brunello-lfo-waveform-square",
                "brunello-lfo-waveform-random",
                "brunello-lfo-waveform-noise",
            ],
            0.0,
        ),
        position("pulse", "brunello-pulse", 0.0),
        position("saw", "brunello-saw", 1.0),
        position("sub", "brunello-sub", 0.0),
        position("noise", "brunello-noise", 0.0),
        switch(
            "sub-mode",
            "brunello-sub-mode",
            &[
                "brunello-sub-mode-1-oct",
                "brunello-sub-mode-2-oct",
                "brunello-sub-mode-pulse",
            ],
            0.0,
        ),
        position("vcf-freq", "brunello-vcf-freq", 1.0),
        position("vcf-env", "brunello-vcf-env", 0.0),
        position("vcf-mod", "brunello-vcf-mod", 0.0),
        position("vcf-kybd", "brunello-vcf-kybd", 0.0),
        position("vcf-res", "brunello-vcf-res", 0.0),
        switch(
            "vca-mode",
            "brunello-vca-mode",
            &["brunello-vca-mode-env", "brunello-vca-mode-gate"],
            0.0,
        ),
        shown("attack", "brunello-attack", 0.0, Unit::Ms, |p| {
            (1000.0 * envelope_tau_s(p, R_ATTACK)) as f32
        }),
        shown("decay", "brunello-decay", 0.5, Unit::Ms, |p| {
            (1000.0 * envelope_tau_s(p, R_DECAY)) as f32
        }),
        position("sustain", "brunello-sustain", 0.6),
        shown("release", "brunello-release", 0.3, Unit::Ms, |p| {
            (1000.0 * envelope_tau_s(p, R_RELEASE)) as f32
        }),
        switch(
            "trigger",
            "brunello-trigger",
            &[
                "brunello-trigger-gate-trig",
                "brunello-trigger-gate",
                "brunello-trigger-lfo",
            ],
            0.0,
        ),
        shown("portamento", "brunello-portamento", 0.5, Unit::Ms, |p| {
            (1000.0 * portamento_tau_s(p)) as f32
        }),
        switch(
            "portamento-mode",
            "brunello-portamento-mode",
            &[
                "brunello-portamento-mode-on",
                "brunello-portamento-mode-auto",
                "brunello-portamento-mode-off",
            ],
            2.0,
        ),
        switch(
            "transpose",
            "brunello-transpose",
            &[
                "brunello-transpose-l",
                "brunello-transpose-m",
                "brunello-transpose-h",
            ],
            1.0,
        ),
        ParamDesc {
            min: -1.0,
            ..position("bender", "brunello-bender", 0.0)
        },
        position("bend-vco", "brunello-bend-vco", 1.0),
        position("bend-vcf", "brunello-bend-vcf", 0.0),
        position("lfo-mod", "brunello-lfo-mod", 0.0),
        ParamDesc {
            steps: Steps::Count(2),
            unit: None,
            ..position("mod-lever", "brunello-mod-lever", 0.0)
        },
        ParamDesc {
            min: -50.0,
            max: 50.0,
            unit: Some(Unit::Cents),
            ..position("tune", "brunello-tune", 0.0)
        },
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const RANGE: usize = 0;
const PULSE_WIDTH: usize = 2;
const PWM_MODE: usize = 3;
const LFO_RATE: usize = 4;
const LFO_WAVEFORM: usize = 5;
const PULSE: usize = 6;
const SAW: usize = 7;
const SUB: usize = 8;
const NOISE: usize = 9;
const SUB_MODE: usize = 10;
const VCA_MODE: usize = 16;
const ATTACK: usize = 17;
const DECAY: usize = 18;
const SUSTAIN: usize = 19;
const RELEASE: usize = 20;
const TRIGGER: usize = 21;
const PORTAMENTO: usize = 22;
const PORTAMENTO_MODE: usize = 23;
const TRANSPOSE: usize = 24;
const TUNE: usize = 30;
const PARAMS: usize = 31;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrunelloState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<RodomontePattern>,
}

impl Default for BrunelloState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| BRUNELLO.params[i].default),
            patterns: vec![RodomontePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for BrunelloState {
    fn module_type(&self) -> &'static ModuleType {
        &BRUNELLO
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Brunello::new(self, setup.fs))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &["tune"]
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Brunello(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Brunello(RodomontePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Brunello(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

/// A4 at TUNE's middle (the notes trim it to 442 Hz, p. 4).
const A4_HZ: f64 = 440.0;
/// The RANGE data, 1–4 V at 16', 8', 4', 2' (p. 3), at 1 V an octave.
const RANGE_OCTAVES: [f64; 4] = [-1.0, 0.0, 1.0, 2.0];
/// TR24's pulse and IC17's sub swing to the supply (p. 7, "check").
const PULSE_V: f64 = 15.0;
const SUB_V: f64 = 15.0;
const SAW_PP: f64 = 10.0;
/// The mixer's resistors (R110, R111, R112, R109; paired with the sliders by the sources'
/// swings, "check") into the filter's input node through C45 10 µF.
const R_PULSE: f64 = 680e3;
const R_SAW: f64 = 470e3;
const R_SUB: f64 = 820e3;
const R_NOISE: f64 = 150e3;
const C45_TAU_S: f64 = 10e-6 / (1.0 / R_PULSE + 1.0 / R_SAW + 1.0 / R_SUB + 1.0 / R_NOISE);
/// TR22's collector (R83 47k, R87 47k) into C31 0.01 µF, and `IC12a`'s R86 220k with C32 240 pF.
const NOISE_TAUS_S: [f64; 2] = [47e3 * 47e3 / 94e3 * 0.01e-6, 220e3 * 240e-12];
/// `IC12a`'s output: the junction's level is not in the notes, so full NOISE is as loud as the
/// full saw at the mixer.
const NOISE_RMS_V: f64 = SAW_PP / 3.464_101_615_137_754_6 * R_NOISE / R_SAW;
const NOISE_SEED: u32 = 2463534242;
/// The CPU's random values.
const RANDOM_SEED: u32 = 88675123;
/// C58 10 µF charged through ATTACK, DECAY and RELEASE (VR22, VR23, VR25, 1M A rheostats) in
/// series with R164, R148 and R141.
const C58: f64 = 10e-6;
const ENVELOPE_POT: f64 = 1e6;
const R_ATTACK: f64 = 150.0;
const R_DECAY: f64 = 220.0;
const R_RELEASE: f64 = 270.0;
/// The attack charges toward this times the peak, `1 / (1 − e^−0.4)`, so it reaches the peak
/// in 0.4 τ: 4 s at ATTACK full (the specification, p. 1).
const ATTACK_TARGET: f64 = 3.033_244_781_719_736_8;
/// RATE (VR10, 100k A): the specification's 0.1–30 Hz, exponential ("check").
const LFO_HZ: [f64; 2] = [0.1, 30.0];
/// The triangle's rms, which the NOISE waveform takes.
const TRIANGLE_RMS: f64 = 0.577_350_269_189_625_8;
/// PORTAMENTO (VR2, 2M A, a rheostat) into C10 0.33 µF (".33", hand-written, "check").
const PORTAMENTO_OHMS: f64 = 2e6;
const C10: f64 = 0.33e-6;
/// The gate is high for half a step, as the sequencer's.
const GATE_SIXTEENTHS: f64 = 0.5;
/// The output with the filter open: pin 15 at `+68 kΩ` times the mixer's current, through R130
/// 150k onto the VCA's R139 1k, the OTA's small-signal gain `1 / 2 V_T` in its full scale.
// shortcut: the filter passes through and the VCA is linear; the VCF's step puts its block and
// the VCA's tanh here.
const OUT_PER_AMP: f64 = 68e3 * (1e3 / 152e3) / (2.0 * VT);

fn lfo_hz(p: f32) -> f64 {
    LFO_HZ[0] * (LFO_HZ[1] / LFO_HZ[0]).powf(f64::from(p))
}

/// An envelope segment's time constant: its rheostat's A taper in series with `r_series`.
fn envelope_tau_s(p: f32, r_series: f64) -> f64 {
    (r_series + ENVELOPE_POT * taper_a(f64::from(p))) * C58
}

fn portamento_tau_s(p: f32) -> f64 {
    PORTAMENTO_OHMS * taper_a(f64::from(p)) * C10
}

/// The CEM3340 at 1 V an octave: the key in keys (glided), RANGE's octave, TUNE's cents.
fn vco_hz(key: f64, range: usize, cents: f64) -> f64 {
    A4_HZ * ((key - 69.0) / 12.0 + RANGE_OCTAVES[range] + cents / 1200.0).exp2()
}

/// The pulse's high share from the saw's reset: 50 % at no modulation, none at full.
fn pulse_share(x: f64) -> f64 {
    0.5 * (1.0 - x.clamp(0.0, 1.0))
}

/// IC17's two flip-flops after `resets` of the saw: a square an octave down, two octaves down,
/// or both through D38 and D39's AND for the 2 OCT pulse.
fn sub_level(resets: u32, mode: usize) -> f64 {
    let (one, two) = (resets & 1, (resets >> 1) & 1);
    f64::from(match mode {
        0 => one,
        1 => two,
        _ => one & two,
    })
}

/// What holds the gate up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Down,
    /// A step's note: the samples until it falls, none while it holds into a linked step.
    Step(Option<u64>),
    /// MIDI keys, until the last is released.
    Keys,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trigger {
    GateTrig,
    Gate,
    Lfo,
}

impl Trigger {
    fn of(position: f32) -> Self {
        match position as usize {
            0 => Self::GateTrig,
            1 => Self::Gate,
            _ => Self::Lfo,
        }
    }
}

/// The envelope's factors a sample.
struct Rates {
    attack: f64,
    decay: f64,
    release: f64,
    sustain: f64,
}

impl Rates {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let factor = |p: f32, r: f64| time::one_pole_factor(envelope_tau_s(p, r), fs);
        Self {
            attack: factor(params[ATTACK], R_ATTACK),
            decay: factor(params[DECAY], R_DECAY),
            release: factor(params[RELEASE], R_RELEASE),
            sustain: f64::from(params[SUSTAIN]),
        }
    }
}

/// The ENV GEN block on C58, 0 … 1 of the peak: `IC16a` ends the attack at the peak, the decay
/// falls toward SUSTAIN (`IC16b`'s buffer), the release toward 0. A trigger restarts the attack
/// from where it stands.
#[derive(Default)]
struct Envelope {
    level: f64,
    attacking: bool,
}

impl Envelope {
    fn tick(&mut self, rates: &Rates, gate: bool, trigger: bool) -> f64 {
        self.attacking |= trigger;
        if gate && self.attacking {
            self.level += (ATTACK_TARGET - self.level) * rates.attack;
            if self.level >= 1.0 {
                self.level = 1.0;
                self.attacking = false;
            }
        } else if gate {
            self.level += (rates.sustain - self.level) * rates.decay;
        } else {
            self.attacking = false;
            self.level -= self.level * rates.release;
            if self.level < f64::from(END_LEVEL) {
                self.level = 0.0;
            }
        }
        self.level
    }
}

/// IC3's triangle and square on one phase, the CPU's random value (new at each rise of the
/// clock, held on C30), or the noise generator at the triangle's rms; −1 … 1.
struct Lfo {
    phase: f64,
    random: f64,
    randoms: Noise,
}

impl Lfo {
    fn new() -> Self {
        let mut randoms = Noise::new(RANDOM_SEED);
        Self {
            phase: 0.0,
            random: f64::from(randoms.next().expect("endless")),
            randoms,
        }
    }

    /// CLK RST: TR4 empties C9, so the triangle starts at its rising zero.
    fn restart(&mut self) {
        self.phase = 0.0;
    }

    /// The waveform's value and whether the square rose within the sample.
    fn tick(&mut self, hz: f64, fs: f64, waveform: usize, noise_v: f64) -> (f64, bool) {
        self.phase += hz / fs;
        let rose = self.phase >= 1.0;
        if rose {
            self.phase = self.phase.fract();
            self.random = f64::from(self.randoms.next().expect("endless"));
        }
        let value = match waveform {
            0 => 1.0 - 4.0 * ((self.phase + 0.25).fract() - 0.5).abs(),
            1 => {
                if self.phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            2 => self.random,
            _ => noise_v / NOISE_RMS_V * TRIANGLE_RMS,
        };
        (value, rose)
    }
}

/// TR23's junction noise (white) through TR22's collector pole and `IC12a`'s, in volts at
/// `IC12a`'s output.
struct NoiseSource {
    white: Noise,
    factors: [f64; 2],
    poles: [f64; 2],
    gain: f64,
}

impl NoiseSource {
    fn new(fs: f64) -> Self {
        let factors = NOISE_TAUS_S.map(|tau| time::one_pole_factor(tau, fs));
        // white noise's power through the two one poles in series: the sum of their impulse
        // response's squares, `k1 k2 (r1^(n+1) − r2^(n+1)) / (r1 − r2)`
        let [r1, r2] = factors.map(|k| 1.0 - k);
        let sum =
            r1 * r1 / (1.0 - r1 * r1) - 2.0 * r1 * r2 / (1.0 - r1 * r2) + r2 * r2 / (1.0 - r2 * r2);
        let power = (factors[0] * factors[1] / (r1 - r2)).powi(2) * sum;
        // the uniform white's variance is 1/3
        Self {
            white: Noise::new(NOISE_SEED),
            factors,
            poles: [0.0; 2],
            gain: NOISE_RMS_V / (power / 3.0).sqrt(),
        }
    }

    fn tick(&mut self) -> f64 {
        let x = f64::from(self.white.next().expect("endless"));
        self.poles[0] += (x - self.poles[0]) * self.factors[0];
        self.poles[1] += (self.poles[0] - self.poles[1]) * self.factors[1];
        self.poles[1] * self.gain
    }
}

/// The saw, pulse and sub and the noise into the filter's node, in amperes after C45.
struct Sources {
    vco: Cem3340,
    sub: BlepEdges,
    resets: u32,
    noise: NoiseSource,
    c45: (f64, f64),
    c45_pole: f64,
}

impl Sources {
    fn new(fs: f64) -> Self {
        Self {
            vco: Cem3340::new(),
            sub: BlepEdges::new(),
            resets: 0,
            noise: NoiseSource::new(fs),
            c45: (0.0, 0.0),
            c45_pole: time::decay_multiplier(C45_TAU_S, fs),
        }
    }

    /// The pulse high for `pulse_share` of the period from the saw's reset; the sliders as
    /// `params` hold them. `noise_v` is this sample's noise.
    fn tick(
        &mut self,
        table: &BlepTable,
        increment: f64,
        pulse_share: f64,
        params: &[f32; PARAMS],
        noise_v: f64,
    ) -> f64 {
        // TR24 inverts pin 4, which is high for the last 1 − share of the period
        let out = self.vco.tick(table, increment.min(0.5), 1.0 - pulse_share);
        let mode = params[SUB_MODE] as usize;
        if let Some(before) = self.vco.wrap() {
            let was = sub_level(self.resets, mode);
            self.resets = self.resets.wrapping_add(1);
            let jump = SUB_V * (sub_level(self.resets, mode) - was);
            self.sub.add(table, before, jump as f32, 0.0);
        }
        let sub = f64::from(self.sub.push((SUB_V * sub_level(self.resets, mode)) as f32));
        let slider = |index: usize| f64::from(params[index]);
        let current = slider(SAW) * f64::from(out.saw) / R_SAW
            + slider(PULSE) * PULSE_V * f64::from(1.0 - out.pulse) / R_PULSE
            + slider(SUB) * sub / R_SUB
            + slider(NOISE) * noise_v / R_NOISE;
        high_pass(&mut self.c45, self.c45_pole, current)
    }
}

struct Brunello {
    fs: f64,
    table: BlepTable,
    patterns: Vec<RodomontePattern>,
    playing: u8,
    /// Beatrice's last chord, in keys.
    chord: u8,
    params: [f32; PARAMS],
    rates: Rates,
    tempo_bpm: f64,
    /// The sounding key, before TRANSPOSE.
    key: u8,
    gate: Gate,
    /// Whether the sounding note came legato, for AUTO's glide.
    linked: bool,
    /// An attack to start at the next sample.
    trigger: bool,
    /// Each MIDI key's press count while held, 0 when up, for the key priority.
    pressed: [u64; 128],
    presses: u64,
    /// The portamento's key: C10's voltage in keys.
    cv: f64,
    portamento_pole: f64,
    sources: Sources,
    lfo: Lfo,
    envelope: Envelope,
}

impl Brunello {
    fn new(state: &BrunelloState, fs: f64) -> Self {
        let params = state.params;
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            playing: 0,
            chord: 0,
            params,
            rates: Rates::new(&params, fs),
            tempo_bpm: 120.0,
            key: 48,
            gate: Gate::Down,
            linked: false,
            trigger: false,
            pressed: [0; 128],
            presses: 0,
            cv: 48.0,
            portamento_pole: time::decay_multiplier(portamento_tau_s(params[PORTAMENTO]), fs),
            sources: Sources::new(fs),
            lfo: Lfo::new(),
            envelope: Envelope::default(),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        self.rates = Rates::new(&self.params, self.fs);
        if index == PORTAMENTO {
            self.portamento_pole = time::decay_multiplier(portamento_tau_s(value), self.fs);
        }
    }

    fn trigger_mode(&self) -> Trigger {
        Trigger::of(self.params[TRIGGER])
    }

    /// A note sounds: legato while the gate is up, a tie when it is the sounding key. A new note
    /// starts the attack unless GATE holds it legato; in LFO, it restarts the clock.
    fn sound(&mut self, key: u8, gate: Gate) {
        let legato = self.gate != Gate::Down;
        self.gate = gate;
        if legato && (key == self.key) {
            return;
        }
        self.key = key;
        self.linked = legato;
        let mode = self.trigger_mode();
        self.trigger |= (mode != Trigger::Gate) || (!legato);
        if mode == Trigger::Lfo {
            self.lfo.restart();
        }
    }

    /// A step's note raises the gate for half the step, or holds it into the next step when
    /// that one is linked; a rest leaves the gate as it is, which has fallen.
    // shortcut: the next step is read in the playing pattern, wrapping to its start, not in the
    // next bar's pattern; read that one if a link across a pattern change should hold.
    fn play_step(&mut self, index: usize) {
        let pattern = &self.patterns[usize::from(self.playing)];
        let Some(step) = pattern.steps[index] else {
            return;
        };
        let key = pattern.lowest() + step.note.min(NOTES) + self.chord;
        let linked_on = pattern.steps[(index + 1) % STEPS].is_some_and(|next| next.slide);
        let left = (!linked_on)
            .then(|| time::samples(time::sixteenths_s(GATE_SIXTEENTHS, self.tempo_bpm), self.fs));
        self.sound(key, Gate::Step(left));
    }

    /// The held key that sounds: the last pressed in GATE+TRIG, the lowest otherwise.
    fn priority(&self) -> Option<u8> {
        let held = (0..128u8).filter(|&key| self.pressed[usize::from(key)] > 0);
        if self.trigger_mode() == Trigger::GateTrig {
            held.max_by_key(|&key| self.pressed[usize::from(key)])
        } else {
            held.min()
        }
    }

    /// A key raises the gate or plays legato; releasing the sounding key falls back to the held
    /// key the priority picks, the last key's release drops the gate.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, .. } => {
                self.presses += 1;
                self.pressed[usize::from(key)] = self.presses;
                if let Some(key) = self.priority() {
                    self.sound(key, Gate::Keys);
                }
            }
            Midi::NoteOff { key, .. } => {
                self.pressed[usize::from(key)] = 0;
                if self.gate != Gate::Keys {
                    return;
                }
                match self.priority() {
                    Some(key) => self.sound(key, Gate::Keys),
                    None => self.gate = Gate::Down,
                }
            }
            _ => {}
        }
    }

    fn sample(&mut self) -> f32 {
        match &mut self.gate {
            Gate::Step(Some(0)) => self.gate = Gate::Down,
            Gate::Step(Some(left)) => *left -= 1,
            _ => {}
        }
        let gate = self.gate != Gate::Down;
        let params = &self.params;
        let noise_v = self.sources.noise.tick();
        let waveform = params[LFO_WAVEFORM] as usize;
        let (l, rose) = self
            .lfo
            .tick(lfo_hz(params[LFO_RATE]), self.fs, waveform, noise_v);
        let mode = Trigger::of(params[TRIGGER]);
        let trigger = self.trigger || (rose && gate && (mode == Trigger::Lfo));
        self.trigger = false;
        let e = self.envelope.tick(&self.rates, gate, trigger);
        // the CPU adds TRANSPOSE's volt to the KCV before C10
        let key = f64::from(self.key) + 12.0 * f64::from(params[TRANSPOSE] - 1.0);
        let glides = match params[PORTAMENTO_MODE] as usize {
            0 => true,
            1 => self.linked,
            _ => false,
        };
        self.cv = if glides {
            key + (self.cv - key) * self.portamento_pole
        } else {
            key
        };
        let hz = vco_hz(self.cv, params[RANGE] as usize, f64::from(params[TUNE]));
        let p = f64::from(params[PULSE_WIDTH]);
        let x = match params[PWM_MODE] as usize {
            0 => p * (1.0 + l) / 2.0,
            1 => p,
            _ => p * e,
        };
        let current = self
            .sources
            .tick(&self.table, hz / self.fs, pulse_share(x), params, noise_v);
        let level = if params[VCA_MODE] >= 0.5 {
            f64::from(u8::from(gate))
        } else {
            e
        };
        (OUT_PER_AMP * current * level) as f32
    }
}

impl Module for Brunello {
    fn process(&mut self, block: &mut Block<'_>) {
        self.tempo_bpm = block.transport.tempo_bpm;
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            for frame in start..event.frame {
                let y = self.sample();
                block.outputs[0][frame] = y;
                block.outputs[1][frame] = y;
            }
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
                    self.chord = chord.key.min(11) + if chord.octave { 12 } else { 0 };
                }
                EventKind::Play | EventKind::Stop => self.gate = Gate::Down,
                EventKind::Step { .. } => {}
            }
        }
        for frame in start..block.frames() {
            let y = self.sample();
            block.outputs[0][frame] = y;
            block.outputs[1][frame] = y;
        }
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, RodomontePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.gate = Gate::Down;
        self.pressed = [0; 128];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rodomonte::Step;
    use crate::test_events::{BLOCK, note, note_off, process, step};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};

    fn module(params: &[(usize, f32)], fs: f64) -> Brunello {
        let mut state = BrunelloState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        Brunello::new(&state, fs)
    }

    /// The output over `seconds` with the key held from the start, the VCA in GATE mode.
    fn held(params: &[(usize, f32)], key: u8, seconds: f64, fs: f64) -> Vec<f32> {
        let mut params = params.to_vec();
        params.push((VCA_MODE, 1.0));
        let len = (seconds * fs) as usize;
        process(&mut module(&params, fs), len, BLOCK, &[(0, note(key, 100))])
    }

    /// From `from_s` on: C45's high pass settles with a time constant of 0.87 s.
    fn steady(signal: &[f32], from_s: f64, fs: f64) -> &[f32] {
        &signal[(from_s * fs) as usize..]
    }

    fn key_hz(key: f64) -> f64 {
        440.0 * ((key - 69.0) / 12.0).exp2()
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    /// The saw's pitch from its falls, where C45's settling moves a crossing least.
    fn saw_hz(signal: &[f32], fs: f64) -> f64 {
        let inverted: Vec<f32> = signal.iter().map(|&x| -x).collect();
        period_frequency(&inverted, fs).unwrap()
    }

    /// The rising crossings of the middle between the signal's extremes, between samples
    /// linearly.
    fn crossings(signal: &[f32]) -> Vec<f64> {
        let top = signal.iter().fold(f32::MIN, |a, &b| a.max(b));
        let bottom = signal.iter().fold(f32::MAX, |a, &b| a.min(b));
        let mean = f64::from(top + bottom) / 2.0;
        (signal.windows(2).enumerate())
            .filter_map(|(i, pair)| {
                let (a, b) = (f64::from(pair[0]) - mean, f64::from(pair[1]) - mean);
                ((a < 0.0) && (b >= 0.0)).then(|| i as f64 + a / (a - b))
            })
            .collect()
    }

    /// RANGE, TRANSPOSE and the MIDI key of the keyboard's ends, and the pitch's key.
    const CORNERS: [(f32, f32, u8, f64); 2] = [(0.0, 0.0, 53, 29.0), (3.0, 2.0, 84, 120.0)];

    #[test]
    fn every_key_from_f1_to_c9_sounds_at_one_volt_an_octave() {
        for fs in RATES {
            let mut cases: Vec<(f32, f32, u8, f64)> = (29..=120)
                .map(|key| (1.0, 1.0, key, f64::from(key)))
                .collect();
            cases.extend(CORNERS);
            for (range, transpose, key, pitch) in cases {
                let y = held(&[(RANGE, range), (TRANSPOSE, transpose)], key, 2.5, fs);
                let off = cents(saw_hz(steady(&y, 1.5, fs), fs), key_hz(pitch));
                assert!(
                    off.abs() < 0.01,
                    "{fs} Hz, key {key} at {range}, {transpose}: {off}"
                );
            }
        }
    }

    #[test]
    fn tune_moves_the_pitch_50_cents_each_way() {
        for fs in RATES {
            for tune in [-50.0, 50.0] {
                let y = held(&[(TUNE, tune)], 69, 2.5, fs);
                let off = cents(saw_hz(steady(&y, 1.5, fs), fs), 440.0) - f64::from(tune);
                assert!(off.abs() < 0.1, "{fs} Hz, {tune}: {off}");
            }
        }
    }

    #[test]
    fn saw_pulse_and_subs_alias_at_most_80_db_down_to_c9() {
        // the sources' fundamentals over the VCO's, and their sliders
        let waves: [(f64, &[(usize, f32)]); 6] = [
            (1.0, &[]),
            (1.0, &[(SAW, 0.0), (PULSE, 1.0)]),
            (1.0, &[(SAW, 0.0), (PULSE, 1.0), (PULSE_WIDTH, 0.8)]),
            (2.0, &[(SAW, 0.0), (SUB, 1.0)]),
            (4.0, &[(SAW, 0.0), (SUB, 1.0), (SUB_MODE, 1.0)]),
            (4.0, &[(SAW, 0.0), (SUB, 1.0), (SUB_MODE, 2.0)]),
        ];
        let keys = [
            (0.0, 1.0, 53),
            (1.0, 1.0, 60),
            (1.0, 1.0, 69),
            (1.0, 1.0, 96),
        ];
        for fs in RATES {
            for (range, transpose, key) in keys.into_iter().chain([(3.0, 1.0, 84), (3.0, 2.0, 84)])
            {
                let pitch = f64::from(key) + 12.0 * f64::from(range + transpose - 2.0);
                for (wave, &(divisor, params)) in waves.iter().enumerate() {
                    let fundamental = key_hz(pitch) / divisor;
                    let mut params = params.to_vec();
                    params.extend([(RANGE, range), (TRANSPOSE, transpose)]);
                    // alias_db parts harmonics 32 bins apart; C45's settling stays under 20 Hz
                    let len = (40.0 * fs / fundamental).log2().ceil().exp2().max(65536.0);
                    let y = held(&params, key, 1.01 + len / fs, fs);
                    let alias = alias_db(steady(&y, 1.0, fs), fundamental, fs);
                    assert!(
                        alias <= -80.0,
                        "{fs} Hz, key {key} at {range} wave {wave}: {alias}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pulse_is_high_for_half_to_none_of_the_period() {
        for fs in RATES {
            for (width, expected) in [(0.0, 0.5), (0.5, 0.25), (0.9, 0.05), (1.0, 0.0)] {
                let params = [(SAW, 0.0), (PULSE, 1.0), (PULSE_WIDTH, width)];
                let y = held(&params, 57, 1.6, fs);
                let y = steady(&y, 1.5, fs);
                if expected == 0.0 {
                    let swing = y.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
                    assert!(swing < 1e-3, "{fs} Hz: {swing}");
                    continue;
                }
                let rises = crossings(y);
                let falls = crossings(&y.iter().map(|&x| -x).collect::<Vec<_>>());
                let period = (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f64;
                let first_fall = falls.iter().find(|&&fall| fall > rises[0]).unwrap();
                let high = (first_fall - rises[0]) / period;
                assert!((high - expected).abs() < 0.001, "{fs} Hz, {width}: {high}");
            }
        }
    }

    #[test]
    fn each_source_alone_hands_the_filter_its_current() {
        // settled rms at A3, in µA: the saw's 10 V ramp through 470k, the 15 V square through
        // 680k and 820k, the 2 OCT pulse high a quarter of the time, the noise as loud as the saw
        let saw = 10.0 / 12f64.sqrt() / 0.47;
        let sources: [(&[(usize, f32)], f64); 6] = [
            (&[], saw),
            (&[(SAW, 0.0), (PULSE, 1.0)], 7.5 / 0.68),
            (&[(SAW, 0.0), (SUB, 1.0)], 7.5 / 0.82),
            (&[(SAW, 0.0), (SUB, 1.0), (SUB_MODE, 1.0)], 7.5 / 0.82),
            (
                &[(SAW, 0.0), (SUB, 1.0), (SUB_MODE, 2.0)],
                15.0 * 0.1875f64.sqrt() / 0.82,
            ),
            (&[(SAW, 0.0), (NOISE, 1.0)], saw),
        ];
        for fs in RATES {
            for (params, expected) in sources {
                let mut module = module(params, fs);
                let Brunello {
                    table,
                    params,
                    sources,
                    ..
                } = &mut module;
                let increment = key_hz(57.0) / fs;
                // 16 s, where the noise's rms is within 0.3 %
                let current: Vec<f64> = (0..(22.0 * fs) as usize)
                    .map(|_| {
                        let noise_v = sources.noise.tick();
                        sources.tick(table, increment, 0.5, params, noise_v)
                    })
                    .skip((6.0 * fs) as usize)
                    .collect();
                let rms =
                    (current.iter().map(|i| i * i).sum::<f64>() / current.len() as f64).sqrt();
                let micro = 1e6 * rms;
                assert!(
                    (micro / expected - 1.0).abs() < 0.01,
                    "{fs} Hz, {params:?}: {micro}"
                );
            }
        }
    }

    #[test]
    fn the_noise_falls_3_db_at_634_hz() {
        for fs in RATES {
            let noise = NoiseSource::new(fs);
            // the two one poles' power gain at `hz`: `|k / (1 − (1 − k) e^(−iω))|²` each
            let gain = |hz: f64| {
                let omega = std::f64::consts::TAU * hz / fs;
                (noise.factors.iter())
                    .map(|&k| {
                        let r = 1.0 - k;
                        k * k / (1.0 - 2.0 * r * omega.cos() + r * r)
                    })
                    .product::<f64>()
            };
            let (mut low, mut high) = (100.0, 3000.0);
            while high - low > 0.01 {
                let middle = f64::midpoint(low, high);
                if gain(middle) > 0.5 {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            assert!((low / 634.0 - 1.0).abs() < 0.05, "{fs} Hz: {low}");
        }
    }

    /// Seconds from the first level to the envelope's crossing of `level`, from the sample before
    /// it on the exponential through that one and its predecessor toward `asymptote`.
    fn envelope_time(levels: &[f64], level: f64, asymptote: f64, fs: f64) -> f64 {
        let n = (levels.iter())
            .position(|&x| (x - level) * (levels[0] - level) <= 0.0)
            .unwrap();
        let ratio = (asymptote - levels[n - 1]) / (asymptote - levels[n - 2]);
        let rest = ((asymptote - level) / (asymptote - levels[n - 1])).ln() / ratio.ln();
        ((n - 1) as f64 + rest) / fs
    }

    #[test]
    fn the_envelope_runs_on_its_time_constants_and_attacks_in_04_tau() {
        for fs in RATES {
            for (p, attack_s, decay_s, release_s) in [
                (0.0, 1.5e-3, 2.2e-3, 2.7e-3),
                (0.5, 1.5015, 1.5022, 1.5027),
                (1.0, 10.000_15, 10.000_22, 10.000_27),
            ] {
                let params = [(ATTACK, p), (DECAY, p), (RELEASE, p), (SUSTAIN, 0.0)];
                let rates = Rates::new(&module(&params, fs).params, fs);
                let mut envelope = Envelope::default();
                let mut attack = vec![0.0, envelope.tick(&rates, true, true)];
                while attack[attack.len() - 1] < 1.0 {
                    attack.push(envelope.tick(&rates, true, false));
                }
                let peak_s = envelope_time(&attack, 1.0, ATTACK_TARGET, fs);
                let len = (12.0 * decay_s * fs) as usize + 2;
                let mut decay = vec![1.0];
                decay.extend((0..len).map(|_| envelope.tick(&rates, true, false)));
                let mut envelope = Envelope::default();
                envelope.tick(&rates, true, true);
                while envelope.tick(&rates, true, false) < 1.0 {}
                let mut release = vec![1.0];
                release.extend((0..len).map(|_| envelope.tick(&rates, false, false)));
                let tau = |levels: &[f64]| envelope_time(levels, (-1.0f64).exp(), 0.0, fs);
                for (name, got, expected) in [
                    ("peak", peak_s, 0.4 * attack_s),
                    ("decay", tau(&decay), decay_s),
                    ("release", tau(&release), release_s),
                ] {
                    assert!(
                        (got / expected - 1.0).abs() < 0.01,
                        "{fs} Hz, {p} {name}: {got}"
                    );
                }
            }
            let rates = Rates::new(&module(&[(ATTACK, 1.0)], fs).params, fs);
            let mut envelope = Envelope::default();
            let mut attack = vec![0.0, envelope.tick(&rates, true, true)];
            while attack[attack.len() - 1] < 1.0 {
                attack.push(envelope.tick(&rates, true, false));
            }
            let peak_s = envelope_time(&attack, 1.0, ATTACK_TARGET, fs);
            assert!((peak_s - 4.0).abs() < 0.01, "{fs} Hz: {peak_s}");
        }
    }

    /// The envelope's level each sample over `seconds`.
    fn levels(module: &mut Brunello, seconds: f64) -> Vec<f64> {
        (0..(seconds * module.fs) as usize)
            .map(|_| {
                module.sample();
                module.envelope.level
            })
            .collect()
    }

    #[test]
    fn a_legato_note_restarts_the_attack_in_gate_trig_and_not_in_gate() {
        let fs = 48000.0;
        for (trigger, restarts) in [(0.0, true), (1.0, false)] {
            let mut module = module(&[(TRIGGER, trigger), (DECAY, 0.0), (SUSTAIN, 0.2)], fs);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            });
            let first = levels(&mut module, 0.5);
            assert!(first[first.len() - 1] < 0.5, "{trigger}: in the decay");
            // a lower key sounds in either mode's priority
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 55,
                velocity: 100,
            });
            assert_eq!(module.key, 55);
            let peak = levels(&mut module, 0.05).into_iter().fold(0.0, f64::max);
            assert_eq!(peak >= 1.0, restarts, "{trigger}: {peak}");
        }
    }

    #[test]
    fn the_lfo_trigger_mode_restarts_the_attack_at_each_rise_of_the_square() {
        for fs in RATES {
            let params = [
                (TRIGGER, 2.0),
                (LFO_RATE, 1.0),
                (DECAY, 0.3),
                (SUSTAIN, 0.2),
            ];
            let mut module = module(&params, fs);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            });
            // 29.7 cycles, no rise near the end
            let len = (0.99 * fs) as usize;
            let mut began = Vec::new();
            let mut was = false;
            for n in 0..len {
                module.sample();
                let attacking = module.envelope.attacking;
                if attacking && (!was) {
                    began.push(n);
                }
                was = attacking;
            }
            // the key's attack, then one at each rise of the square, 1/30 s apart from the key
            // (CLK RST): the sample whose phase passes the cycle
            let expected: Vec<usize> = (0..30)
                .map(|cycle| ((f64::from(cycle) * fs / 30.0).ceil() as usize).max(1) - 1)
                .take_while(|&n| n < len)
                .collect();
            assert_eq!(began.len(), expected.len(), "{fs} Hz: {began:?}");
            for (got, expected) in began.iter().zip(&expected) {
                assert!(got.abs_diff(*expected) <= 1, "{fs} Hz: {began:?}");
            }
        }
    }

    #[test]
    fn the_lfo_runs_from_01_to_30_hz() {
        for fs in RATES {
            for (rate, expected) in [(0.0, 0.1), (0.5, 1.732), (1.0, 30.0)] {
                let mut lfo = Lfo::new();
                let hz = lfo_hz(rate);
                let seconds = 25.0 / expected;
                let triangle: Vec<f32> = (0..(seconds * fs) as usize)
                    .map(|_| lfo.tick(hz, fs, 0, 0.0).0 as f32)
                    .collect();
                let got = period_frequency(&triangle, fs).unwrap();
                assert!(
                    (got / expected - 1.0).abs() < 0.001,
                    "{fs} Hz, {rate}: {got}"
                );
            }
        }
    }

    #[test]
    fn a_new_key_in_the_lfo_mode_starts_the_triangle_at_its_rising_zero() {
        let fs = 48000.0;
        for (trigger, resets) in [(2.0, true), (0.0, false), (1.0, false)] {
            let mut module = module(&[(TRIGGER, trigger)], fs);
            levels(&mut module, 0.3);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            });
            module.sample();
            let increment = lfo_hz(0.5) / fs;
            assert_eq!(
                (module.lfo.phase - increment).abs() < 1e-12,
                resets,
                "{trigger}: {}",
                module.lfo.phase
            );
        }
    }

    #[test]
    fn random_takes_a_new_value_once_a_cycle() {
        let fs = 48000.0;
        let mut lfo = Lfo::new();
        let hz = lfo_hz(0.5);
        let mut last = lfo.tick(hz, fs, 2, 0.0).0;
        let (mut new_values, mut wraps) = (0, 0);
        for _ in 0..(10.0 * fs) as usize {
            let (value, rose) = lfo.tick(hz, fs, 2, 0.0);
            let changed = value.to_bits() != last.to_bits();
            assert_eq!(changed, rose);
            new_values += usize::from(changed);
            wraps += usize::from(rose);
            last = value;
        }
        assert_eq!(new_values, 17);
        assert_eq!(wraps, 17);
    }

    /// C10's key each sample over `seconds`.
    fn glide(module: &mut Brunello, seconds: f64) -> Vec<f64> {
        (0..(seconds * module.fs) as usize)
            .map(|_| {
                module.sample();
                module.cv
            })
            .collect()
    }

    #[test]
    fn portamento_glides_with_660_ms_at_full_on_every_note_when_on() {
        for fs in RATES {
            let mut module = module(&[(PORTAMENTO, 1.0), (PORTAMENTO_MODE, 0.0)], fs);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 48,
                velocity: 100,
            });
            glide(&mut module, 0.1);
            module.midi(Midi::NoteOff {
                channel: 0,
                key: 48,
                velocity: 64,
            });
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            });
            let mut cv = vec![48.0];
            cv.extend(glide(&mut module, 1.0));
            let tau = envelope_time(&cv, 60.0 - 12.0 / std::f64::consts::E, 60.0, fs);
            assert!((tau / 0.66 - 1.0).abs() < 0.01, "{fs} Hz: {tau}");
        }
    }

    #[test]
    fn portamento_off_jumps_and_auto_glides_only_legato() {
        let fs = 48000.0;
        for (mode, legato_glides, detached_glides) in [(1.0, true, false), (2.0, false, false)] {
            let mut module = module(&[(PORTAMENTO, 1.0), (PORTAMENTO_MODE, mode)], fs);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 48,
                velocity: 100,
            });
            glide(&mut module, 0.1);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            });
            let legato = glide(&mut module, 0.01);
            assert_eq!(legato[0] < 60.0, legato_glides, "{mode}: legato");
            module.midi(Midi::NoteOff {
                channel: 0,
                key: 48,
                velocity: 64,
            });
            module.midi(Midi::NoteOff {
                channel: 0,
                key: 60,
                velocity: 64,
            });
            glide(&mut module, 0.1);
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 36,
                velocity: 100,
            });
            let detached = glide(&mut module, 0.01);
            assert_eq!(detached[0] > 36.0, detached_glides, "{mode}: detached");
        }
    }

    #[test]
    fn auto_glides_into_a_linked_step_and_not_into_a_detached_one() {
        let fs = 48000.0;
        let mut module = module(&[(PORTAMENTO, 1.0), (PORTAMENTO_MODE, 1.0)], fs);
        let at = |note, slide| {
            Some(Step {
                note,
                level: 4,
                slide,
            })
        };
        module.patterns[0].steps[..3].copy_from_slice(&[at(0, false), at(12, true), at(5, false)]);
        let sixteenth = time::samples(time::sixteenths_s(1.0, 120.0), fs) as usize;
        process(&mut module, sixteenth, BLOCK, &[(0, step(0))]);
        assert_eq!(module.gate, Gate::Step(None), "held into the link");
        process(&mut module, BLOCK, BLOCK, &[(0, step(1))]);
        let lowest = f64::from(module.patterns[0].lowest());
        assert!(
            module.cv < lowest + 12.0,
            "glides into the link: {}",
            module.cv
        );
        process(&mut module, sixteenth, BLOCK, &[]);
        assert_eq!(module.gate, Gate::Down, "the linked step's gate falls");
        process(&mut module, BLOCK, BLOCK, &[(0, step(2))]);
        assert_eq!(module.cv, lowest + 5.0, "jumps into a detached step");
    }

    #[test]
    fn the_held_key_that_sounds_is_the_lowest_or_in_gate_trig_the_last() {
        let fs = 48000.0;
        for (trigger, expected) in [(0.0, 64), (1.0, 55), (2.0, 55)] {
            let mut module = module(&[(TRIGGER, trigger)], fs);
            for key in [60, 55, 64] {
                module.midi(Midi::NoteOn {
                    channel: 0,
                    key,
                    velocity: 100,
                });
            }
            assert_eq!(module.key, expected, "{trigger}");
            module.midi(Midi::NoteOff {
                channel: 0,
                key: expected,
                velocity: 64,
            });
            let fallback = if trigger == 0.0 { 55 } else { 60 };
            assert_eq!(module.key, fallback, "{trigger}: falls back");
        }
    }

    #[test]
    fn a_released_note_ends_at_exactly_zero() {
        for fs in RATES {
            for vca in [0.0, 1.0] {
                let mut module = module(&[(VCA_MODE, vca), (NOISE, 1.0), (RELEASE, 0.0)], fs);
                let len = (1.0 * fs) as usize;
                let release = (0.2 * fs) as usize;
                let y = process(
                    &mut module,
                    len,
                    BLOCK,
                    &[(0, note(60, 100)), (release, note_off(60))],
                );
                let silent = silent_from(&y).expect("silent");
                assert!(silent >= release, "{fs} Hz, {vca}: {silent}");
            }
        }
    }

    #[test]
    fn every_control_at_its_ends_stays_finite_and_under_24_dbfs() {
        let ends: Vec<[f32; PARAMS]> = vec![
            std::array::from_fn(|i| BRUNELLO.params[i].min),
            std::array::from_fn(|i| BRUNELLO.params[i].max),
            std::array::from_fn(|i| {
                let desc = &BRUNELLO.params[i];
                if i % 2 == 0 { desc.min } else { desc.max }
            }),
            std::array::from_fn(|i| {
                let desc = &BRUNELLO.params[i];
                if i % 2 == 0 { desc.max } else { desc.min }
            }),
        ];
        for fs in RATES {
            for params in &ends {
                let indexed: Vec<(usize, f32)> = params.iter().copied().enumerate().collect();
                let mut module = module(&indexed, fs);
                let len = (1.0 * fs) as usize;
                let y = process(
                    &mut module,
                    len,
                    BLOCK,
                    &[
                        (0, note(29, 100)),
                        (len / 4, note(120, 100)),
                        (len / 2, note_off(120)),
                        (3 * len / 4, note_off(29)),
                    ],
                );
                let peak = y.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
                assert!(
                    peak.is_finite() && (peak < 15.85),
                    "{fs} Hz, {params:?}: {peak}"
                );
            }
        }
    }
}
