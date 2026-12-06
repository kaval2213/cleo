//! Brunello: a monophonic synthesizer whose voice is a circuit model: one CEM3340's saw and
//! pulse, a sub square from flip-flops on the saw's resets and a dark noise, mixed as currents
//! by resistors into the filter's input node, a discrete ADSR on one capacitor, an LFO of four
//! waveforms, an OTA VCA and an RC portamento in keys. The cited pages are the service notes'
//! (first edition, 1 November 1982) and the owner's manual's.

use crate::circuit::{Oversampled, high_pass, loaded, taper_a};
use crate::rodomonte::{NOTES, RodomontePattern, STEPS};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::nodal::VT;
use cleo_dsp::{BlepEdges, BlepTable, Cem3340, END_LEVEL, FirstNode, Ir3109, Noise, time};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::LN_2;
use std::sync::LazyLock;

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
        shown("vco-mod", "brunello-vco-mod", 0.0, Unit::Cents, |p| {
            (1200.0 * vco_mod_octaves(1.0, p)) as f32
        }),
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
        shown("bend-vco", "brunello-bend-vco", 1.0, Unit::Cents, |p| {
            (1200.0 * bend_octaves(1.0, p)) as f32
        }),
        position("bend-vcf", "brunello-bend-vcf", 0.0),
        shown("lfo-mod", "brunello-lfo-mod", 0.0, Unit::Cents, |p| {
            lfo_mod_cents(p) as f32
        }),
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
const VCO_MOD: usize = 1;
const PULSE_WIDTH: usize = 2;
const PWM_MODE: usize = 3;
const LFO_RATE: usize = 4;
const LFO_WAVEFORM: usize = 5;
const PULSE: usize = 6;
const SAW: usize = 7;
const SUB: usize = 8;
const NOISE: usize = 9;
const SUB_MODE: usize = 10;
const VCF_FREQ: usize = 11;
const VCF_ENV: usize = 12;
const VCF_MOD: usize = 13;
const VCF_KYBD: usize = 14;
const VCF_RES: usize = 15;
const VCA_MODE: usize = 16;
const ATTACK: usize = 17;
const DECAY: usize = 18;
const SUSTAIN: usize = 19;
const RELEASE: usize = 20;
const TRIGGER: usize = 21;
const PORTAMENTO: usize = 22;
const PORTAMENTO_MODE: usize = 23;
const TRANSPOSE: usize = 24;
const BENDER: usize = 25;
const BEND_VCO: usize = 26;
const BEND_VCF: usize = 27;
const LFO_MOD: usize = 28;
const MOD_LEVER: usize = 29;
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

    fn bend_semitones(&self) -> f32 {
        (12.0 * bend_octaves(1.0, self.params[BEND_VCO])) as f32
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

// The VCF (the synth board, p. 7): the IR3109's stages on 240 pF, each OTA's input a node of
// 560 Ω to the signal rail fed through 68k by the stage before and by its own buffer; pin 2's node
// takes the mixer's current through C45, stage 1's buffer through R114 68k and node D through
// R113 15k. The resonance: pin 15 across RES (VR18, 100k B, to true ground), its wiper at TR26's
// base, TR26's collector current through R136 15k followed by TR27 into C52 10 µF, R129 5.6k onto
// node D, which D30 and D31 clip to the rail.
const R_STAGE: f64 = 68e3;
const R_SHUNT: f64 = 560.0;
/// Each 68k's weight at stages 2 to 4.
const STAGE_WEIGHT: f64 = 1.0 / (R_STAGE * (2.0 / R_STAGE + 1.0 / R_SHUNT));
const R_FEEDBACK: f64 = 15e3;
const R_LIMIT: f64 = 5.6e3;
const G_FIRST: f64 = 1.0 / R_STAGE + 1.0 / R_SHUNT + 1.0 / R_FEEDBACK;
/// TR26's emitter: R131 10k, and R132 150k to node X, which the VCA's 1k holds near the rail.
const R_EMITTER: f64 = 1.0 / (1.0 / 10e3 + 1.0 / 150e3);
const R_COLLECTOR: f64 = 15e3;
const C52: f64 = 10e-6;
/// The signal rail over true ground: `IC2a` buffers R5 20k and R6 10k off the 5 V reference
/// ("check").
const RAIL_V: f64 = 5.0 * 10e3 / 30e3;
/// TR26 (2SC1815GR).
const TR26_IS: f64 = 1e-14;
/// D30 and D31 (1S2473) as 1N4148s ("check").
const DIODE_IS: f64 = 2.52e-9;
const DIODE_N: f64 = 1.752;
/// Node X: R130 150k from pin 15 and R132 150k from TR26's emitter onto R139 1k at the VCA's
/// input, through C53 10 µF.
const VCA_PIN: f64 = 1e3 / (150e3 + 2e3);
const C53_TAU_S: f64 = 10e-6 * (75e3 + 1e3);
/// The stages' corner at FREQ 0 and the KCV's 0 V: the specification's 10 Hz (p. 1).
const CORNER_ZERO_HZ: f64 = 10.0;
/// `IC18b`'s sum: KYBD's 1 V an octave through R193 150k is an octave (adjustment 3, p. 4), so
/// an input's octaves are its current times 150k.
const OCTAVE_OHMS: f64 = 150e3;
/// FREQ (VR17) off +15 V into R186 200k; ENV (VR19) from the envelope's peak into R189 100k; MOD
/// (VR20, A taper) from the modulator's swing into R191 100k ("check": the peak and the swing are
/// not in the notes). Each an unbuffered 100k pot.
const FREQ_V: f64 = 15.0;
const R_FREQ: f64 = 200e3;
const ENV_PEAK_V: f64 = 7.5;
const R_ENV: f64 = 100e3;
const MOD_V: f64 = 2.5;
const R_MOD: f64 = 100e3;
const POT_OHMS: f64 = 100e3;
/// The key whose KCV is 0 V: five keys below the lowest F with TRANSPOSE L ("check").
const KCV_KEY: f64 = 36.0;

// The bender board (p. 5): IC3a (R3 100k back) takes VCO MOD (VR11's wiper) through R1 150k at
// its − input, VCO bend (VR4) through R4 100k and LFO MOD (VR6) through R2 150k at its + input;
// its output reaches the CEM3340 at 1 V an octave. VCF bend (VR5) and VR6 reach `IC18b`.
/// R3 / R1: octaves at the pitch per volt of VR11's wiper.
const VCO_MOD_OCTAVES_PER_V: f64 = 100e3 / 150e3;
const R_VCO_MOD: f64 = 150e3;
/// `IC3b` at the lever's ends: VCO bend full bends 1200 cents (the owner's manual, "check").
const BEND_V: f64 = 1.0;
/// VR4's wiper load, R4 and R2 in series to `IC3a`'s + input.
const R_BEND_VCO: f64 = 250e3;
/// VR5's wiper into R185, VR6's into R184 (`IC18b`, "check": which line reaches which).
const R_VCF_BEND: f64 = 100e3;
const R_VCF_LFO: f64 = 220e3;
/// VR6's wiper through R2 onto R4, times `IC3a`'s + gain `1 + R3 / R1`: octaves per volt.
const LFO_MOD_VCO_OCTAVES_PER_V: f64 = 100e3 / 250e3 * (1.0 + 100e3 / 150e3);
/// VR6's wiper load: R2 and R184 in parallel.
const R_LFO_MOD: f64 = 1.0 / (1.0 / 150e3 + 1.0 / R_VCF_LFO);
/// The MOD lever: C9 0.47 µF charged through R22 1M toward +15 V while pushed, emptied through
/// R27 100 Ω on release; TR3 follows it into R25 68k, TR2's tail, from `V_BE` on.
const C9: f64 = 0.47e-6;
const LEVER_TAUS_S: [f64; 2] = [1e6 * C9, 100.0 * C9];
const LEVER_SUPPLY_V: f64 = 15.0;
const V_BE: f64 = 0.65;
const R_TAIL: f64 = 68e3;
/// `IC2a` (R12, R8 22k against R10, R11 68k): volts per amp of TR2's collector difference.
const LEVER_GAIN_OHMS: f64 = 22e3;
/// R13 100k onto R7 2.2k at TR2's base, from the triangle (LFO IN, `MOD_V` at its top).
const LEVER_BASE_V: f64 = MOD_V * 2.2e3 / 102.2e3;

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

/// The bender `b` (−1 … 1) through VCO bend at `p`, in octaves.
fn bend_octaves(b: f64, p: f32) -> f64 {
    BEND_V * loaded(f64::from(p), POT_OHMS, R_BEND_VCO) * b
}

/// VCO MOD at `p` on the modulator `l` (−1 … 1), in octaves.
fn vco_mod_octaves(l: f64, p: f32) -> f64 {
    VCO_MOD_OCTAVES_PER_V * MOD_V * loaded(taper_a(f64::from(p)), POT_OHMS, R_VCO_MOD) * l
}

/// VR6's wiper's share of `IC2a`'s output.
fn lfo_mod_share(p: f32) -> f64 {
    loaded(taper_a(f64::from(p)), POT_OHMS, R_LFO_MOD)
}

/// LFO MOD at `p` on the pitch, in cents, with the lever full at the triangle's top.
fn lfo_mod_cents(p: f32) -> f64 {
    1200.0 * LFO_MOD_VCO_OCTAVES_PER_V * lfo_mod_share(p) * lever_v(LEVER_SUPPLY_V, 1.0)
}

/// `IC2a`'s output for C9 at `c9` volts and the triangle `t` (−1 … 1): TR2's pair rounds its peaks.
fn lever_v(c9: f64, t: f64) -> f64 {
    let tail = (c9 - V_BE).max(0.0) / R_TAIL;
    LEVER_GAIN_OHMS * tail * tanh(LEVER_BASE_V * t / (2.0 * VT))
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

/// The stages' corner from `IC18b`'s sum, in octaves over `CORNER_ZERO_HZ`: FREQ's, and ENV's,
/// MOD's and KYBD's at full.
struct Corner {
    freq: f64,
    env: f64,
    modulation: f64,
    kybd: f64,
    /// The bender's at its end and LFO MOD's per volt of `IC2a`.
    bend: f64,
    lfo_mod: f64,
}

impl Corner {
    fn new(params: &[f32; PARAMS]) -> Self {
        let wiper = |p: f64, load: f64| loaded(p, POT_OHMS, load) / load;
        Self {
            freq: OCTAVE_OHMS * FREQ_V * wiper(f64::from(params[VCF_FREQ]), R_FREQ),
            env: OCTAVE_OHMS * ENV_PEAK_V * wiper(f64::from(params[VCF_ENV]), R_ENV),
            modulation: OCTAVE_OHMS * MOD_V * wiper(taper_a(f64::from(params[VCF_MOD])), R_MOD),
            kybd: f64::from(params[VCF_KYBD]),
            bend: OCTAVE_OHMS * BEND_V * wiper(f64::from(params[BEND_VCF]), R_VCF_BEND),
            lfo_mod: OCTAVE_OHMS / R_VCF_LFO * lfo_mod_share(params[LFO_MOD]),
        }
    }

    /// For the glided `key`, the envelope `e` (0 … 1), the modulator `l` (−1 … 1), the bender `b`
    /// (−1 … 1) and `IC2a`'s `lever` volts.
    fn hz(&self, key: f64, e: f64, l: f64, b: f64, lever: f64) -> f64 {
        let octaves = self.freq
            + self.env * e
            + self.modulation * l
            + self.kybd * (key - KCV_KEY) / 12.0
            + self.bend * b
            + self.lfo_mod * lever;
        CORNER_ZERO_HZ * exp(LN_2 * octaves)
    }
}

/// A function on a uniform grid, read linearly between points and along the end segments past
/// the ends, with its slope.
struct Table {
    values: Vec<f64>,
    low: f64,
    per_volt: f64,
}

impl Table {
    fn new(f: impl Fn(f64) -> f64, low: f64, high: f64, points: usize) -> Self {
        let per_volt = (points - 1) as f64 / (high - low);
        Self {
            values: (0..points).map(|k| f(low + k as f64 / per_volt)).collect(),
            low,
            per_volt,
        }
    }

    fn at(&self, x: f64) -> (f64, f64) {
        let position = (x - self.low) * self.per_volt;
        let k = (position.max(0.0) as usize).min(self.values.len() - 2);
        let rise = self.values[k + 1] - self.values[k];
        (
            self.values[k] + (position - k as f64) * rise,
            rise * self.per_volt,
        )
    }
}

/// TR26's emitter current for its base at `w` volts over true ground, by Shockley's law against
/// its emitter resistor: `I R_E + V_T ln(I / I_s) = w`, bisected on `ln I`.
fn emitter_current(w: f64) -> f64 {
    let (mut low, mut high) = (-60.0, 1e-2_f64.ln());
    for _ in 0..80 {
        let mid = f64::midpoint(low, high);
        if exp(mid) * R_EMITTER + VT * (mid - TR26_IS.ln()) > w {
            high = mid;
        } else {
            low = mid;
        }
    }
    exp(f64::midpoint(low, high))
}

/// Node D over the rail for TR27's side of R129 at `u`, pin 2 taken at the rail:
/// `(u − v) / R129 = v / R113 + 2 I_s sinh(v / n V_T)`, bisected.
fn node_d(u: f64) -> f64 {
    let (mut low, mut high) = (-2.0, 2.0);
    for _ in 0..60 {
        let mid = f64::midpoint(low, high);
        let x = mid / (DIODE_N * VT);
        let rest = (u - mid) / R_LIMIT - mid / R_FEEDBACK - DIODE_IS * (exp(x) - exp(-x));
        if rest == 0.0 {
            return mid;
        }
        if rest > 0.0 {
            low = mid;
        } else {
            high = mid;
        }
    }
    f64::midpoint(low, high)
}

static TR26: LazyLock<Table> = LazyLock::new(|| Table::new(emitter_current, -2.0, 6.0, 8001));
static NODE_D: LazyLock<Table> = LazyLock::new(|| Table::new(node_d, -40.0, 40.0, 40001));

/// TR26's emitter current at rest, pin 15 at the rail, for RES `res`.
fn rest_current(res: f64) -> f64 {
    TR26.at(res * RAIL_V).0
}

/// The IR3109 with its first node fed by the mixer's current and by the resonance loop through
/// node D: TR26 and node D as tables, C52 a state, the loop the ladder's corner term.
struct Vcf {
    ladder: Ir3109,
    tr26: &'static Table,
    node_d: &'static Table,
    /// C52's voltage, TR27's side over node D's.
    c52: f64,
    /// `1 / (R129 C52)` a sample: C52's step per volt across R129.
    c52_rate: f64,
}

impl Vcf {
    /// At rest for RES `res`: C52 charged to TR26's operating point.
    fn new(rate: f64, res: f64) -> Self {
        Self {
            ladder: Ir3109::new(STAGE_WEIGHT, rate),
            tr26: &TR26,
            node_d: &NODE_D,
            c52: -R_COLLECTOR * rest_current(res),
            c52_rate: 1.0 / (R_LIMIT * C52 * rate),
        }
    }

    /// `v4` (pin 15 over the rail) and TR26's emitter (over true ground) for the mixer's
    /// `current` after C45, RES `res`.
    fn tick(&mut self, current: f64, corner_hz: f64, res: f64) -> (f64, f64) {
        let Self {
            tr26, node_d, c52, ..
        } = *self;
        // TR26's current, TR27's side of R129 and its slope in v4
        let behind = |v4: f64| {
            let (i, slope) = tr26.at(res * (RAIL_V + v4));
            (i, -R_COLLECTOR * i - c52, -R_COLLECTOR * slope * res)
        };
        let v4 = self.ladder.tick(corner_hz, |v1, v4| {
            let (_, u, du) = behind(v4);
            let (vd, dvd) = node_d.at(u);
            FirstNode {
                volts: (current + v1 / R_STAGE + vd / R_FEEDBACK) / G_FIRST,
                d_v1: 1.0 / (R_STAGE * G_FIRST),
                d_v4: dvd * du / (R_FEEDBACK * G_FIRST),
            }
        });
        let (i, u, _) = behind(v4);
        self.c52 += (u - node_d.at(u).0) * self.c52_rate;
        (v4, i * R_EMITTER)
    }
}

/// Node X through C53 onto R139, the VCA's OTA (`IC15`), its `I_abc` the level; in the OTA's full
/// scale.
struct Vca {
    c53: (f64, f64),
    c53_pole: f64,
}

impl Vca {
    /// At rest with TR26's emitter at `emitter_v`.
    fn new(rate: f64, emitter_v: f64) -> Self {
        Self {
            c53: (emitter_v * VCA_PIN, 0.0),
            c53_pole: time::decay_multiplier(C53_TAU_S, rate),
        }
    }

    fn tick(&mut self, v4: f64, emitter_v: f64, level: f64) -> f64 {
        let pin = high_pass(&mut self.c53, self.c53_pole, (v4 + emitter_v) * VCA_PIN);
        tanh(pin / (2.0 * VT)) * level
    }
}

/// The VCF and the VCA in one block at the oversampled rate.
struct Filter {
    oversampled: Oversampled,
    vcf: Vcf,
    vca: Vca,
}

impl Filter {
    fn new(fs: f64, res: f64) -> Self {
        let oversampled = Oversampled::new(fs);
        let rate = oversampled.rate(fs);
        Self {
            oversampled,
            vcf: Vcf::new(rate, res),
            vca: Vca::new(rate, R_EMITTER * rest_current(res)),
        }
    }

    fn tick(&mut self, current: f64, corner_hz: f64, res: f64, level: f64) -> f32 {
        let Self {
            oversampled,
            vcf,
            vca,
        } = self;
        oversampled.tick(current, |x| {
            let (v4, emitter_v) = vcf.tick(x, corner_hz, res);
            vca.tick(v4, emitter_v, level)
        })
    }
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

    /// The waveform's value, the triangle (LFO IN, whatever the waveform) and whether the square
    /// rose within the sample.
    fn tick(&mut self, hz: f64, fs: f64, waveform: usize, noise_v: f64) -> (f64, f64, bool) {
        self.phase += hz / fs;
        let rose = self.phase >= 1.0;
        if rose {
            self.phase = self.phase.fract();
            self.random = f64::from(self.randoms.next().expect("endless"));
        }
        let triangle = 1.0 - 4.0 * ((self.phase + 0.25).fract() - 0.5).abs();
        let value = match waveform {
            0 => triangle,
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
        (value, triangle, rose)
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
    corner: Corner,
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
    /// The bender, from its control or MIDI pitch bend, the last wins.
    bend: f64,
    /// The MOD lever, from its control or CC 1, the last wins.
    pushed: bool,
    c9: f64,
    /// C9's factors a sample, pushed and released.
    c9_factors: [f64; 2],
    sources: Sources,
    lfo: Lfo,
    envelope: Envelope,
    filter: Filter,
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
            corner: Corner::new(&params),
            tempo_bpm: 120.0,
            key: 48,
            gate: Gate::Down,
            linked: false,
            trigger: false,
            pressed: [0; 128],
            presses: 0,
            cv: 48.0,
            portamento_pole: time::decay_multiplier(portamento_tau_s(params[PORTAMENTO]), fs),
            bend: f64::from(params[BENDER]),
            pushed: params[MOD_LEVER] >= 0.5,
            c9: 0.0,
            c9_factors: LEVER_TAUS_S.map(|tau| time::one_pole_factor(tau, fs)),
            sources: Sources::new(fs),
            lfo: Lfo::new(),
            envelope: Envelope::default(),
            filter: Filter::new(fs, f64::from(params[VCF_RES])),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        self.rates = Rates::new(&self.params, self.fs);
        self.corner = Corner::new(&self.params);
        match index {
            PORTAMENTO => {
                self.portamento_pole = time::decay_multiplier(portamento_tau_s(value), self.fs);
            }
            BENDER => self.bend = f64::from(value),
            MOD_LEVER => self.pushed = value >= 0.5,
            _ => {}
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
            Midi::PitchBend { value, .. } => {
                self.bend = ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
            }
            Midi::Control {
                controller: 1,
                value,
                ..
            } => self.pushed = value >= 64,
            _ => {}
        }
    }

    fn sample(&mut self) -> f32 {
        let (current, corner_hz, level) = self.voice();
        let res = f64::from(self.params[VCF_RES]);
        self.filter.tick(current, corner_hz, res, level)
    }

    /// The voice before the filter: the mixer's current after C45, the stages' corner and the
    /// VCA's level.
    fn voice(&mut self) -> (f64, f64, f64) {
        match &mut self.gate {
            Gate::Step(Some(0)) => self.gate = Gate::Down,
            Gate::Step(Some(left)) => *left -= 1,
            _ => {}
        }
        let gate = self.gate != Gate::Down;
        let params = &self.params;
        let noise_v = self.sources.noise.tick();
        let waveform = params[LFO_WAVEFORM] as usize;
        let (l, triangle, rose) =
            self.lfo
                .tick(lfo_hz(params[LFO_RATE]), self.fs, waveform, noise_v);
        self.c9 += if self.pushed {
            (LEVER_SUPPLY_V - self.c9) * self.c9_factors[0]
        } else {
            -self.c9 * self.c9_factors[1]
        };
        let ic2a_v = lever_v(self.c9, triangle);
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
        let octaves = vco_mod_octaves(l, params[VCO_MOD])
            + bend_octaves(self.bend, params[BEND_VCO])
            + LFO_MOD_VCO_OCTAVES_PER_V * lfo_mod_share(params[LFO_MOD]) * ic2a_v;
        let cents = f64::from(params[TUNE]) + 1200.0 * octaves;
        let hz = vco_hz(self.cv, params[RANGE] as usize, cents);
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
        let corner_hz = self.corner.hz(self.cv, e, l, self.bend, ic2a_v);
        (current, corner_hz, level)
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
    use cleo_dsp::DenormalGuard;
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};
    use realfft::num_complex::Complex64;
    use std::f64::consts::PI;

    fn module(params: &[(usize, f32)], fs: f64) -> Brunello {
        let mut state = BrunelloState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        Brunello::new(&state, fs)
    }

    /// The filter's input current in µA over `seconds` with the key held from the start.
    fn held(params: &[(usize, f32)], key: u8, seconds: f64, fs: f64) -> Vec<f32> {
        let mut module = module(params, fs);
        module.midi(Midi::NoteOn {
            channel: 0,
            key,
            velocity: 100,
        });
        (0..(seconds * fs) as usize)
            .map(|_| (1e6 * module.voice().0) as f32)
            .collect()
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
                    assert!(swing < 0.1, "{fs} Hz: {swing}");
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
                module.voice();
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
                module.voice();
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
            module.voice();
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
            let (value, _, rose) = lfo.tick(hz, fs, 2, 0.0);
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
                module.voice();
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

    /// Under the engine's flush to zero: without it the decimator's all-pass sections can hold a
    /// subnormal for ever.
    #[test]
    fn a_released_note_ends_at_exactly_zero() {
        let _guard = DenormalGuard::new();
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

    /// The VCF's gain in dB re 68 kΩ, pin 2's current to pin 15, for a sine of 10 nA at `hz` from
    /// rest, over the second half, its mean taken out.
    fn vcf_db(corner_hz: f64, res: f64, hz: f64, rate: f64) -> f64 {
        let mut vcf = Vcf::new(rate, res);
        let len = (rate * (12.0 / hz).max(0.3)) as usize;
        let phase = |n: usize| 2.0 * PI * hz * n as f64 / rate;
        let v4: Vec<f64> = (0..len)
            .map(|n| vcf.tick(1e-8 * phase(n).sin(), corner_hz, res).0)
            .collect();
        let half = len / 2..len;
        let mean = v4[half.clone()].iter().sum::<f64>() / half.len() as f64;
        let sum: Complex64 = half
            .clone()
            .map(|n| (v4[n] - mean) * Complex64::from_polar(1.0, -phase(n)))
            .sum();
        20.0 * (2.0 * sum.norm() / half.len() as f64 / (1e-8 * R_STAGE)).log10()
    }

    /// The circuit's small-signal transfer function, pin 2's current to pin 15, in dB re 68 kΩ.
    fn linear_db(corner_hz: f64, res: f64, hz: f64) -> f64 {
        let s = Complex64::new(0.0, 2.0 * PI * hz);
        let omega = 2.0 * PI * corner_hz;
        let stage = -omega / (s + omega);
        let first_weight = 1.0 / (R_STAGE * G_FIRST);
        // stage 1's output per ampere into its node
        let first = -(omega / STAGE_WEIGHT) / (s + omega * first_weight / STAGE_WEIGHT) / G_FIRST;
        let slope = TR26.at(res * RAIL_V).1;
        let diodes = 2.0 * DIODE_IS / (DIODE_N * VT);
        let z_d = 1.0 / (1.0 / R_FEEDBACK + diodes);
        // amperes into pin 2 per volt of v4
        let feedback =
            -R_COLLECTOR * slope * res * z_d / (z_d + R_LIMIT + 1.0 / (s * C52)) / R_FEEDBACK;
        let path = stage.powi(3) * first;
        20.0 * (path / (1.0 - path * feedback)).norm().log10() - 20.0 * R_STAGE.log10()
    }

    #[test]
    fn response_at_10_na_is_the_linear_function_within_0_1_db() {
        for fs in RATES {
            for corner_hz in [100.0, 1000.0] {
                for res in [0.0, 0.5, 0.7] {
                    for ratio in [0.1, 0.5, 1.0, 2.0, 4.0] {
                        let hz = corner_hz * ratio;
                        let db = vcf_db(corner_hz, res, hz, 4.0 * fs);
                        let off = db - linear_db(corner_hz, res, hz);
                        assert!(
                            off.abs() < 0.1,
                            "{fs} Hz, corner {corner_hz} × {ratio}, RES {res}: {db}, {off}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_pass_band_falls_with_res() {
        for fs in RATES {
            for (res, expected) in [(0.3, -3.8), (0.5, -10.7), (0.7, -13.1)] {
                let db = vcf_db(2000.0, res, 30.0, 4.0 * fs);
                assert!((db - expected).abs() < 0.2, "{fs} Hz, RES {res}: {db}");
            }
        }
    }

    /// The VCF kicked by a 1 µA step and left alone: its pitch, none below 0.01 Vpp, and pin 15's
    /// peak-to-peak over the last 0.2 s.
    fn oscillation(corner_hz: f64, res: f64, seconds: f64, fs: f64) -> (Option<f64>, f64) {
        let rate = 4.0 * fs;
        let mut vcf = Vcf::new(rate, res);
        let len = (seconds * rate) as usize;
        let v4: Vec<f32> = (0..len)
            .map(|n| {
                let current = if n < 10 { 0.0 } else { 1e-6 };
                vcf.tick(current, corner_hz, res).0 as f32
            })
            .collect();
        let tail = &v4[len - (0.2 * rate) as usize..];
        let top = tail.iter().fold(f32::MIN, |a, &b| a.max(b));
        let bottom = tail.iter().fold(f32::MAX, |a, &b| a.min(b));
        let pp = f64::from(top - bottom);
        let hz = (pp >= 0.01).then(|| period_frequency(tail, rate)).flatten();
        (hz, pp)
    }

    #[test]
    fn self_oscillation_starts_at_res_0_784() {
        for fs in RATES {
            for (res, oscillates) in [(0.774, false), (0.794, true)] {
                let (hz, pp) = oscillation(1000.0, res, 1.0, fs);
                assert_eq!(hz.is_some(), oscillates, "{fs} Hz, {res}: {hz:?}, {pp} Vpp");
            }
        }
    }

    #[test]
    fn at_full_res_the_filter_rings_below_its_corner_at_1_15_vpp() {
        for fs in RATES {
            for corner_hz in [100.0, 1000.0, 10e3, 20e3] {
                let (hz, pp) = oscillation(corner_hz, 1.0, 0.5, fs);
                let hz = hz.expect("oscillates");
                let ratio = hz / corner_hz;
                assert!(
                    (ratio / 0.985 - 1.0).abs() < 0.01,
                    "{fs} Hz, {corner_hz} Hz: {ratio}"
                );
                assert!(
                    (pp / 1.15 - 1.0).abs() < 0.05,
                    "{fs} Hz, {corner_hz} Hz: {pp}"
                );
            }
        }
    }

    #[test]
    fn freq_env_and_mod_set_the_corner() {
        // FREQ, ENV, MOD and the envelope and the modulator at their tops
        let cases = [
            (&[(VCF_FREQ, 0.0)][..], 0.0, 0.0, 10.0),
            (&[(VCF_FREQ, 0.5)], 0.0, 0.0, 320.0),
            (&[(VCF_FREQ, 1.0)], 0.0, 0.0, 24355.0),
            (&[(VCF_FREQ, 0.0), (VCF_ENV, 1.0)], 1.0, 0.0, 24355.0),
            (&[(VCF_FREQ, 0.5), (VCF_MOD, 1.0)], 0.0, 1.0, 4305.0),
        ];
        for (params, e, l, expected) in cases {
            let hz = module(params, 48000.0).corner.hz(60.0, e, l, 0.0, 0.0);
            assert!((hz / expected - 1.0).abs() < 0.001, "{params:?}: {hz}");
        }
    }

    /// Adjustment 3: RES and KYBD full, FREQ where A4 rings at 1 kHz; F5 then rings an octave
    /// above F4.
    #[test]
    fn kybd_full_rings_an_octave_an_octave() {
        for fs in RATES {
            let module = module(&[(VCF_FREQ, 0.389), (VCF_KYBD, 1.0)], fs);
            let ring = |key: f64| {
                let (hz, _) = oscillation(module.corner.hz(key, 0.0, 0.0, 0.0, 0.0), 1.0, 0.5, fs);
                hz.expect("oscillates")
            };
            let a4 = ring(69.0);
            assert!((a4 / 1000.0 - 1.0).abs() < 0.01, "{fs} Hz: A4 {a4}");
            let ratio = ring(77.0) / ring(65.0);
            assert!((ratio / 2.0 - 1.0).abs() < 0.001, "{fs} Hz: {ratio}");
        }
    }

    #[test]
    fn silence_in_gives_exactly_0_below_the_onset() {
        for fs in RATES {
            for res in [0.0, 0.3, 0.7, 0.77] {
                let params = [(SAW, 0.0), (VCA_MODE, 1.0), (VCF_RES, res)];
                let len = (0.5 * fs) as usize;
                let y = process(&mut module(&params, fs), len, BLOCK, &[(0, note(60, 100))]);
                assert!(y.iter().all(|&x| x == 0.0), "{fs} Hz, RES {res}");
            }
        }
    }

    /// After RES falls the ring stops and C52 recharges to TR26's new operating point (a time
    /// constant of 0.72 s): pin 15's peak halves each 0.5 s.
    #[test]
    fn the_ringing_decays_to_zero_after_res_falls() {
        for fs in RATES {
            let rate = 4.0 * fs;
            let mut vcf = Vcf::new(rate, 1.0);
            let mut peak = |seconds: f64, current: f64, res: f64| {
                (0..(seconds * rate) as usize)
                    .map(|_| vcf.tick(current, 1000.0, res).0.abs())
                    .fold(0.0, f64::max)
            };
            let ringing = peak(0.5, 1e-6, 1.0);
            assert!(ringing > 0.5, "{fs} Hz: {ringing}");
            let peaks: Vec<f64> = (0..8).map(|_| peak(0.5, 0.0, 0.5)).collect();
            for pair in peaks.windows(2) {
                assert!(pair[1] < 0.6 * pair[0], "{fs} Hz: {peaks:?}");
            }
        }
    }

    #[test]
    fn c7s_saw_at_a_20_khz_corner_and_res_0_6_aliases_at_most_80_db_down() {
        for fs in RATES {
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..30 {
                let mid = f32::midpoint(low, high);
                if module(&[(VCF_FREQ, mid)], fs)
                    .corner
                    .hz(0.0, 0.0, 0.0, 0.0, 0.0)
                    < 20e3
                {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            let params = [(VCF_FREQ, low), (VCF_RES, 0.6), (VCA_MODE, 1.0)];
            let len = 65536.0;
            let y = process(
                &mut module(&params, fs),
                (1.01 * fs + len) as usize,
                BLOCK,
                &[(0, note(96, 100))],
            );
            let alias = alias_db(steady(&y, 1.0, fs), key_hz(96.0), fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    fn cc1(value: u8) -> Midi {
        Midi::Control {
            channel: 0,
            controller: 1,
            value,
        }
    }

    /// `IC2a`'s output at the triangle's top with C9 full.
    fn lever_full_v() -> f64 {
        lever_v(LEVER_SUPPLY_V, 1.0)
    }

    #[test]
    fn the_bender_on_the_vco_follows_its_loaded_wiper() {
        let table = [
            (0.25, 279.069_767_441_860_45),
            (0.5, 545.454_545_454_545_4),
            (0.75, 837.209_302_325_581_5),
            (1.0, 1200.0),
        ];
        for (p, cents) in table {
            let off = 1200.0 * bend_octaves(1.0, p) - cents;
            assert!(off.abs() < 0.1, "{p}: {off}");
        }
        let state = BrunelloState::default();
        assert!((state.bend_semitones() - 12.0).abs() < 1e-6);
    }

    #[test]
    fn the_bender_at_its_ends_with_vco_full_moves_the_pitch_an_octave() {
        for fs in RATES {
            let up = held(&[(BENDER, 1.0), (BEND_VCO, 1.0)], 69, 2.5, fs);
            let off = cents(saw_hz(steady(&up, 1.5, fs), fs), 880.0);
            assert!(off.abs() < 0.1, "{fs} Hz, up: {off}");
            // MIDI pitch bend 0 is the lever's low end, after the control
            let mut module = module(&[(BENDER, 1.0), (BEND_VCO, 1.0)], fs);
            module.midi(Midi::PitchBend {
                channel: 0,
                value: 0,
            });
            module.midi(Midi::NoteOn {
                channel: 0,
                key: 69,
                velocity: 100,
            });
            let down: Vec<f32> = (0..(2.5 * fs) as usize)
                .map(|_| (1e6 * module.voice().0) as f32)
                .collect();
            let off = cents(saw_hz(steady(&down, 1.5, fs), fs), 220.0);
            assert!(off.abs() < 0.1, "{fs} Hz, down: {off}");
        }
    }

    #[test]
    fn the_bender_on_the_vcf_moves_the_corner_by_its_loaded_wiper() {
        for (p, octaves) in [(0.25, 0.315_789_473_684_210_7), (0.5, 0.6), (1.0, 1.5)] {
            let corner = module(&[(BEND_VCF, p)], 48000.0).corner;
            for b in [-1.0, 1.0] {
                let moved = (corner.hz(60.0, 0.0, 0.0, b, 0.0)
                    / corner.hz(60.0, 0.0, 0.0, 0.0, 0.0))
                .log2();
                let off = moved / (b * octaves) - 1.0;
                assert!(off.abs() < 1e-3, "{p}, {b}: {moved}");
            }
        }
    }

    #[test]
    fn vco_mod_at_the_modulators_top_gives_the_tables_cents() {
        let table = [
            (0.25, 86.305_133_168_602_47),
            (0.5, 276.497_695_852_534_55),
            (0.75, 692.030_579_919_643_7),
            (1.0, 2000.0),
        ];
        for (p, cents) in table {
            let off = 1200.0 * vco_mod_octaves(1.0, p) - cents;
            assert!(off.abs() < 0.1, "{p}: {off}");
        }
    }

    #[test]
    fn the_mod_lever_fades_in_with_c9_and_stops_at_once() {
        let full = lever_full_v();
        assert!((full / 3.613_162_308_346_579 - 1.0).abs() < 1e-6, "{full}");
        for fs in RATES {
            let mut module = module(&[], fs);
            module.midi(cc1(64));
            let pushed: Vec<f64> = (0..(1.5 * fs) as usize)
                .map(|_| {
                    module.voice();
                    lever_v(module.c9, 1.0) / full
                })
                .collect();
            let first = |level: f64| {
                let n = pushed.iter().position(|&v| v > level).expect("reached");
                (n + 1) as f64 / fs
            };
            let off = (first(0.0) - 0.020_8) * 1000.0;
            assert!(off.abs() < 0.1, "{fs} Hz, from: {off} ms");
            for (level, at_s) in [(0.5, 0.346_6), (0.9, 1.103)] {
                let off = first(level) / at_s - 1.0;
                assert!(off.abs() < 0.01, "{fs} Hz, {level}: {off}");
            }
            let before = lever_v(module.c9, 1.0);
            module.midi(cc1(63));
            let samples = (0..usize::MAX)
                .position(|_| {
                    module.voice();
                    lever_v(module.c9, 1.0) < 0.01 * before
                })
                .expect("stops");
            let at_s = (samples + 1) as f64 / fs;
            assert!(at_s < 0.14e-3 + 1.0 / fs, "{fs} Hz: {at_s} s");
        }
    }

    #[test]
    fn the_mod_levers_pair_rounds_the_triangles_peaks() {
        let period = 4096_usize;
        let mut lfo = Lfo::new();
        let y: Vec<f64> = (0..period)
            .map(|_| lever_v(LEVER_SUPPLY_V, lfo.tick(1.0, period as f64, 0, 0.0).1))
            .collect();
        let harmonic = |k: f64| {
            let sum: Complex64 = (y.iter().enumerate())
                .map(|(n, &v)| {
                    v * Complex64::from_polar(1.0, -2.0 * PI * k * n as f64 / period as f64)
                })
                .sum();
            sum.norm()
        };
        let db = 20.0 * (harmonic(3.0) / harmonic(1.0)).log10();
        assert!((db + 27.966).abs() < 0.2, "{db}");
    }

    #[test]
    fn lfo_mod_with_the_lever_full_moves_the_pitch_and_corner_together() {
        let full = lever_full_v();
        for (p, cents, octaves) in [
            (0.5, 379.349_711_435_075_3, 0.323_309_413_154_893_64),
            (1.0, 2_890.529_846_677_263, 2.463_519_755_690_85),
        ] {
            let vco = lfo_mod_cents(p);
            assert!((vco / cents - 1.0).abs() < 1e-3, "{p}: {vco}");
            let corner = module(&[(LFO_MOD, p)], 48000.0).corner;
            let moved =
                (corner.hz(60.0, 0.0, 0.0, 0.0, full) / corner.hz(60.0, 0.0, 0.0, 0.0, 0.0)).log2();
            assert!((moved / octaves - 1.0).abs() < 1e-3, "{p}: {moved}");
        }
    }

    #[test]
    fn transpose_h_moves_the_pitch_and_kybd_an_octave() {
        for fs in RATES {
            let y = held(&[(TRANSPOSE, 2.0)], 60, 2.5, fs);
            let off = cents(saw_hz(steady(&y, 1.5, fs), fs), 523.251_130_601_197_3);
            assert!(off.abs() < 0.01, "{fs} Hz: {off}");
            let corner_hz = |transpose: f32| {
                let mut module = module(&[(TRANSPOSE, transpose), (VCF_KYBD, 1.0)], fs);
                module.midi(Midi::NoteOn {
                    channel: 0,
                    key: 60,
                    velocity: 100,
                });
                module.voice().1
            };
            let moved = (corner_hz(2.0) / corner_hz(1.0)).log2();
            assert!((moved - 1.0).abs() < 1e-9, "{fs} Hz: {moved}");
        }
    }

    #[test]
    fn no_nan_with_every_control_jumping_end_to_end_and_the_lever_toggled_every_sample() {
        for fs in RATES {
            let len = (1.0 * fs) as usize;
            let mut events = vec![(0, note(29, 100)), (len / 2, note(120, 100))];
            events.extend(
                (0..len).map(|n| (n, EventKind::Midi(cc1(if n % 2 == 0 { 127 } else { 0 })))),
            );
            let half = len / 4;
            for (index, desc) in BRUNELLO.params.iter().enumerate() {
                let param = |value| EventKind::Param {
                    index: index as u16,
                    value,
                };
                events.extend([
                    (half, param(desc.max)),
                    (half + 1, param(desc.min)),
                    (half + 2, param(desc.max)),
                ]);
            }
            events.sort_by_key(|&(frame, _)| frame);
            let y = process(
                &mut module(&[(LFO_MOD, 1.0), (LFO_RATE, 1.0)], fs),
                len,
                BLOCK,
                &events,
            );
            assert!(
                y.iter().all(|x| x.abs() < 15.85),
                "{fs} Hz: finite, under +24 dBFS"
            );
        }
    }
}
