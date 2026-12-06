//! Erminia: a 6-voice polyphonic synthesizer whose voice is a circuit model: one master clock
//! divided for each voice into a saw, a pulse and a square an octave down, mixed by resistors with
//! one noise, through an OTA ladder filter with its resonance OTA and an OTA VCA, under an
//! envelope chip a voice and a delayed LFO; one high pass after the voices' sum, then a gain cell
//! and a stereo chorus of two bucket brigades. The cited pages are the service notes' (first
//! edition, 10 April 1983).

use crate::circuit::{Ir3r01, Ir3r01Rates, loaded, taper_a};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::nodal::VT;
use cleo_dsp::{
    BlepEdges, BlepTable, END_LEVEL, FirstNode, Ir3109, MAX_FACTOR, Noise, Oversampler, Response,
    Svf, time,
};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use realfft::num_complex::Complex64;
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{LN_2, LOG2_10, PI};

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

/// An on and off button.
const fn button(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        steps: Steps::Count(2),
        unit: None,
        ..position(id, name, default)
    }
}

pub(crate) static ERMINIA: ModuleType = ModuleType {
    id: "erminia",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        ParamDesc {
            min: -1.0,
            ..position("bender", "erminia-bender", 0.0)
        },
        shown("bend-dco", "erminia-bend-dco", 1.0, Unit::Cents, |p| {
            bend_cents(1.0, p) as f32
        }),
        position("bend-vcf", "erminia-bend-vcf", 0.0),
        switch(
            "octave",
            "erminia-octave",
            &[
                "erminia-octave-down",
                "erminia-octave-normal",
                "erminia-octave-up",
            ],
            1.0,
        ),
        button("lfo-trig", "erminia-lfo-trig", 0.0),
        shown("lfo-rate", "erminia-lfo-rate", 0.5, Unit::Hz, |p| {
            sweep(p, LFO_HZ) as f32
        }),
        shown("lfo-delay", "erminia-lfo-delay", 0.0, Unit::Ms, |p| {
            (1000.0 * DELAY_RAMP_S) as f32 * p
        }),
        switch(
            "lfo-mode",
            "erminia-lfo-mode",
            &["erminia-lfo-mode-auto", "erminia-lfo-mode-man"],
            0.0,
        ),
        switch(
            "range",
            "erminia-range",
            &["erminia-range-16", "erminia-range-8", "erminia-range-4"],
            1.0,
        ),
        position("dco-lfo", "erminia-dco-lfo", 0.0),
        position("pwm", "erminia-pwm", 0.0),
        switch(
            "pwm-mode",
            "erminia-pwm-mode",
            &[
                "erminia-pwm-mode-lfo",
                "erminia-pwm-mode-man",
                "erminia-pwm-mode-env",
            ],
            1.0,
        ),
        button("pulse", "erminia-pulse", 0.0),
        button("saw", "erminia-saw", 1.0),
        button("sub", "erminia-sub", 0.0),
        position("sub-level", "erminia-sub-level", 0.0),
        position("noise", "erminia-noise", 0.0),
        switch(
            "hpf",
            "erminia-hpf",
            &[
                "erminia-hpf-0",
                "erminia-hpf-1",
                "erminia-hpf-2",
                "erminia-hpf-3",
            ],
            0.0,
        ),
        position("vcf-freq", "erminia-vcf-freq", 1.0),
        position("vcf-res", "erminia-vcf-res", 0.0),
        position("vcf-env", "erminia-vcf-env", 0.0),
        switch(
            "vcf-polarity",
            "erminia-vcf-polarity",
            &["erminia-vcf-polarity-plus", "erminia-vcf-polarity-minus"],
            0.0,
        ),
        position("vcf-lfo", "erminia-vcf-lfo", 0.0),
        position("vcf-kybd", "erminia-vcf-kybd", 0.0),
        switch(
            "vca-mode",
            "erminia-vca-mode",
            &["erminia-vca-mode-env", "erminia-vca-mode-gate"],
            0.0,
        ),
        // 0 dB
        shown("vca-level", "erminia-vca-level", 5.0 / 6.0, Unit::Db, |p| {
            level_db(p) as f32
        }),
        shown("attack", "erminia-attack", 0.0, Unit::Ms, |p| {
            (1000.0 * sweep(p, ATTACK_S)) as f32
        }),
        shown("decay", "erminia-decay", 0.5, Unit::Ms, |p| {
            (1000.0 * sweep(p, FALL_S)) as f32
        }),
        position("sustain", "erminia-sustain", 1.0),
        shown("release", "erminia-release", 0.3, Unit::Ms, |p| {
            (1000.0 * sweep(p, FALL_S)) as f32
        }),
        button("chorus-1", "erminia-chorus-1", 0.0),
        button("chorus-2", "erminia-chorus-2", 0.0),
        ParamDesc {
            min: -50.0,
            max: 50.0,
            unit: Some(Unit::Cents),
            ..position("tune", "erminia-tune", 0.0)
        },
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const BENDER: usize = 0;
const BEND_DCO: usize = 1;
const BEND_VCF: usize = 2;
const OCTAVE: usize = 3;
const LFO_TRIG: usize = 4;
const LFO_RATE: usize = 5;
const LFO_DELAY: usize = 6;
const LFO_MODE: usize = 7;
const RANGE: usize = 8;
const DCO_LFO: usize = 9;
const PWM: usize = 10;
const PWM_MODE: usize = 11;
const PULSE: usize = 12;
const SAW: usize = 13;
const SUB: usize = 14;
const SUB_LEVEL: usize = 15;
const NOISE: usize = 16;
const HPF: usize = 17;
const VCF_FREQ: usize = 18;
const VCF_RES: usize = 19;
const VCF_ENV: usize = 20;
const VCF_POLARITY: usize = 21;
const VCF_LFO: usize = 22;
const VCF_KYBD: usize = 23;
const VCA_MODE: usize = 24;
const VCA_LEVEL: usize = 25;
const ATTACK: usize = 26;
const DECAY: usize = 27;
const SUSTAIN: usize = 28;
const RELEASE: usize = 29;
const CHORUS_1: usize = 30;
const CHORUS_2: usize = 31;
const TUNE: usize = 32;
const PARAMS: usize = 33;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ErminiaState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for ErminiaState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| ERMINIA.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for ErminiaState {
    fn module_type(&self) -> &'static ModuleType {
        &ERMINIA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Erminia::new(self, setup.fs))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &["tune"]
    }

    fn bend_semitones(&self) -> f32 {
        (bend_cents(1.0, self.params[BEND_DCO]) / 100.0) as f32
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Erminia(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Erminia(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Erminia(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const VOICES: usize = 6;

/// The master oscillator at TUNE's middle (p. 14), the port's A4 at 440 Hz.
const MASTER_HZ: f64 = 1_902_810.0;
const A4_HZ: f64 = 440.0;
/// RANGE's 16', 8', 4'.
const RANGES: [f64; 3] = [0.5, 1.0, 2.0];
/// The counters' 16 bits.
const LONGEST_DIVISOR: f64 = 65535.0;

/// TP3: the saw falls from 0 V to −12 V at every pitch.
const SAW_PP: f64 = 12.0;
/// IC45's low output, the comparator on ±15 V.
const RAIL: f64 = 13.5;
/// D1 and D2.
const DIODE_V: f64 = 0.6;
/// R37 + R24; with the saw off TR3 grounds their junction, leaving R24.
const R_SAW: f64 = 15e3 + 68e3;
const R_SAW_OFF: f64 = 68e3;
/// R28 + R25 through D2.
const R_PULSE: f64 = 39e3 + 56e3;
/// R22 through D1.
const R_SUB: f64 = 47e3;
/// R21.
const R_NOISE: f64 = 39e3;
/// R23, and C5 into R14 and R6 (the filter's input).
const G_LOAD: f64 = 1.0 / 10e3 + 1.0 / (10e3 + 560.0);
/// TR4's swing at SUB full.
const SUB_V: f64 = 12.0;
/// TP23 at NOISE full.
const NOISE_PP: f64 = 5.0;
/// The noise's xorshift seed.
const NOISE_SEED: u32 = 2463534242;
/// C5 10 µF into R14 + R6.
const C5_TAU_S: f64 = 10e-6 * (10e3 + 560.0);

const ATTACK_S: [f64; 2] = [1e-3, 3.0];
/// The decay's and the release's, each to −60 dB.
const FALL_S: [f64; 2] = [2e-3, 12.0];
const LFO_HZ: [f64; 2] = [0.3, 20.0];
/// The master clock's swing at DCO LFO full (p. 14).
const LFO_CENTS: f64 = 300.0;
/// TP20's ramp at DELAY TIME full, −12 V to 7 V; the LFO is silent below 1 V.
const DELAY_RAMP_S: f64 = 3.0;
const DELAY_SILENT: f64 = 13.0 / 19.0;
/// R47 into C9.
const VCA_TAU_S: f64 = 5.6e3 * 0.22e-6;
/// The bender at its end with BEND SENS DCO full (adjustment 3).
const BEND_CENTS: f64 = 700.0;
/// IC1's swing at the lever's end (the bender board, p. 13): through R6 22k it gives the master
/// clock 700 cents where the LFO's 10 V through R5 47k gives 300.
const BENDER_V: f64 = 10.92;
/// BEND SENS VCF full: the swing through R127 150k into IC20 against FREQ's 5 V through R125 22k.
const BEND_OCTAVES: f64 = FREQ_OCTAVES * (BENDER_V / 150e3) / (5.0 / 22e3);

// The VCF (the CPU board, p. 9): the IR3109's stages on 240 pF, each OTA's input a node of R6
// 560 Ω to ground fed through 68k by the stage before and by its own buffer; at stage 1 the stage
// before is C5 through R14 10k.
const R_STAGE: f64 = 68e3;
const R_SHUNT: f64 = 560.0;
const R_IN: f64 = 10e3;
/// Each 68k's weight at stages 2 to 4.
const STAGE_WEIGHT: f64 = 1.0 / (R_STAGE * (2.0 / R_STAGE + 1.0 / R_SHUNT));
const G_FIRST: f64 = 1.0 / R_IN + 1.0 / R_STAGE + 1.0 / R_SHUNT;
/// The resonance OTA's + input, R5 47k onto R2 1.5k from C5's side of R14, and its − input, R3
/// 100k onto R1 1.5k from the output.
const K_PLUS: f64 = 1.5e3 / (47e3 + 1.5e3);
const K_MINUS: f64 = 1.5e3 / (100e3 + 1.5e3);
/// The resonance OTA's `I_abc` at RESONANCE full: VR1 trimmed so FREQ 3 self-oscillates at 4 Vpp
/// at TP4 (adjustment 8-1).
const RES_MAX_A: f64 = 228.2e-6;
/// The stages' corner that self-oscillates at 248 Hz (adjustment 8-2) at FREQ 3.
const F_248_HZ: f64 = 276.60;
/// FREQ's travel, putting FREQ 3.5 at the centre of adjustment 8-7's sweep.
const FREQ_OCTAVES: f64 = 17.2;
/// VCF LFO full: 45 Hz to 4.5 kHz from FREQ 3.5 (8-7), `log2(4500 / 45) / 2`.
const LFO_OCTAVES: f64 = LOG2_10;
/// ENV full from FREQ 0 oscillates at 30 kHz (8-9), `log2(30000 / 248) + 0.3 FREQ_OCTAVES`.
const ENV_OCTAVES: f64 = 12.07847856988373;
/// The VCF and the VCA run at this power of two times the rate.
const OVERSAMPLE_LOG2: u32 = 2;
/// The VCF's input is band-limited to `Oversampler`'s pass band by a fourth-order Butterworth low
/// pass: no image of the band above it enters the nonlinear stages.
const BAND_HZ: f64 = 20e3;
const BUTTERWORTH_Q: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_376_5];
/// C8 1 µF into R38 56k and GAIN (VR4, at 0) onto R40 470 Ω.
const C8_TAU_S: f64 = 1e-6 * (56e3 + 470.0);
const VCA_PIN: f64 = 470.0 / (56e3 + 470.0);
/// TP4's volts at the VCA's full `tanh`: 4 Vpp for the pulse on C4 with the filter open (5-4).
/// Also the output's full scale, so one voice never passes 0 dBFS.
const VCA_GAIN_V: f64 = 5.798;
/// The chorus board's HPF: C29, C28, C27 picked by IC5 into R69 33k at IC6's virtual ground, R66
/// 470k and the two idle 1M branches; position 0 is a wire.
const HPF_C: [Option<f64>; 4] = [None, Some(0.022e-6), Some(0.01e-6), Some(0.0047e-6)];
const HPF_LOAD: f64 = 1.0 / (1.0 / 33e3 + 1.0 / 470e3 + 2.0 / 1e6);
/// VCA LEVEL's dB at 0 and 1 (IC6, dB linear in the slider: its law is not in the notes).
const LEVEL_DB: [f64; 2] = [-30.0, 6.0];
/// The HPF's and the chorus's states are written as 0 below this while their input is silent.
const SETTLED: f64 = 1.0 / 16_777_216.0;

/// The chorus (the chorus board, p. 11; its LFO on panel board B, p. 25), by Holters and Parker,
/// "A Combined Model for a Bucket Brigade Device and its Input and Output Filters", DAFx-18:
/// each MN3009's input and output filter as partial fractions, their Table 1 with the minus
/// signs that make each a low pass of no zeros. The residue and the pole (rad/s) of the real
/// pole and of one of each conjugate pair; `PAIR_WEIGHT` takes a pair's twice.
const BBD_IN: [(Complex64, Complex64); 3] = [
    (
        Complex64::new(251_589.0, 0.0),
        Complex64::new(-46580.0, 0.0),
    ),
    (
        Complex64::new(-130_428.0, -4165.0),
        Complex64::new(-55482.0, 25082.0),
    ),
    (
        Complex64::new(4634.0, 22873.0),
        Complex64::new(-26292.0, 59437.0),
    ),
];
const BBD_OUT: [(Complex64, Complex64); 3] = [
    (Complex64::new(5092.0, 0.0), Complex64::new(-176_261.0, 0.0)),
    (
        Complex64::new(11256.0, -99566.0),
        Complex64::new(-51468.0, 21437.0),
    ),
    (
        Complex64::new(-13802.0, 24606.0),
        Complex64::new(-26276.0, 59699.0),
    ),
];
const PAIR_WEIGHT: [f64; 3] = [1.0, 2.0, 2.0];
const BBD_STAGES: f64 = 256.0;
/// The BBD's own gain, +2.3 dB, as Holters and Parker measured in the machine.
const BBD_GAIN: f64 = 1.303_166_778_452_299_3;
/// The LFO's Hz off, in I, II and I+II (Harman's measurements of the machine, `Juno60`,
/// `Chorus/README.md`; the notes give 2 s, 1.2 s and about 0.1 s). Off runs on at I's.
const CHORUS_HZ: [f64; 4] = [0.513, 0.513, 0.863, 9.75];
/// I+II: TR1 puts C2 1 µF behind R6 150k.
const C2_TAU_S: f64 = 150e3 * 1e-6;
/// The delay at the triangle's middle and its swing to either end (Harman's 1.66–5.35 ms, the
/// clock's period linear in the triangle).
const DELAY_MID_S: f64 = 3.505e-3;
const DELAY_SWING_S: f64 = 1.845e-3;
/// C6 into R4 before the BBDs; C12 into R27 after each.
const C6_TAU_S: f64 = 0.1e-6 * 100e3;
const C12_TAU_S: f64 = 1e-6 * 22e3;
/// IC8: R95 100k over R86 47k (the direct signal) and over R89 39k (TR8's wet path).
const DRY_GAIN: f64 = 100.0 / 47.0;
const WET_GAIN: f64 = 100.0 / 39.0;
/// CHORUS OFF's fade of the wet paths: R29 10k into C14 2.2 µF.
const FADE_TAU_S: f64 = 10e3 * 2.2e-6;

/// `low` at `p` 0 to `high` at 1, exponential.
fn sweep(p: f32, [low, high]: [f64; 2]) -> f64 {
    low * (high / low).powf(f64::from(p))
}

/// The counter's divisor for the key at the range: the master clock over the equal-tempered key,
/// to the nearest integer, as the CPU's table.
fn divisor(key: u8, range: f64) -> f64 {
    let hz = A4_HZ * ((f64::from(key) - 69.0) / 12.0).exp2() * range;
    (MASTER_HZ / hz).round().clamp(1.0, LONGEST_DIVISOR)
}

/// The bender (−1 … 1) through BEND SENS DCO (VR4, 10k A) loaded by R6 22k and R4 1k, in cents.
fn bend_cents(lever: f64, depth: f32) -> f64 {
    BEND_CENTS * lever * loaded(taper_a(f64::from(depth)), 10e3, 23e3)
}

/// VCA LEVEL's gain at IC6 in dB.
fn level_db(p: f32) -> f64 {
    LEVEL_DB[0] + (LEVEL_DB[1] - LEVEL_DB[0]) * f64::from(p)
}

/// VCA LEVEL's gain at IC6 (R69 33k in, R78 33k back: 1 at 0 dB).
fn level_gain(p: f32) -> f64 {
    exp(level_db(p) / 20.0 * std::f64::consts::LN_10)
}

/// A first-order RC high pass of the pole `e^(−1 / RC fs)`; `state` its last input and output.
fn high_pass(state: &mut (f64, f64), pole: f64, x: f64) -> f64 {
    let (last, y) = state;
    *y = pole * (*y + x - *last);
    *last = x;
    *y
}

/// What the voices read, from the panel.
struct Controls {
    /// TUNE and the bender, in cents on the master clock.
    cents: f64,
    lfo_cents: f64,
    lfo_hz: f64,
    delay_s: f64,
    /// LFO TRIG's held in MAN, `None` in AUTO.
    trigger: Option<bool>,
    pwm: f64,
    pwm_mode: usize,
    mixer: Mixer,
    gate_mode: bool,
    rates: Ir3r01Rates,
    range: f64,
    /// OCTAVE TRANSPOSE in keys.
    transpose: i16,
    /// The corner's exponent from FREQ and the bender, and KYBD's, ENV's (with its polarity) and VCF LFO's
    /// octaves at full.
    freq_octaves: f64,
    kybd: f64,
    env_octaves: f64,
    lfo_octaves: f64,
    /// The resonance OTA's `I_abc`, linear in RESONANCE.
    res_a: f64,
    /// IC6's gain.
    level: f64,
    /// CHORUS I and II as bits: 0 off, 3 I+II.
    chorus: usize,
}

impl Controls {
    fn new(params: &[f32; PARAMS], bend: f64, fs: f64) -> Self {
        let on = |index: usize| params[index] >= 0.5;
        let sub = f64::from(params[SUB_LEVEL]) * SUB_V;
        Self {
            cents: f64::from(params[TUNE]) + bend_cents(bend, params[BEND_DCO]),
            lfo_cents: LFO_CENTS * f64::from(params[DCO_LFO]),
            lfo_hz: sweep(params[LFO_RATE], LFO_HZ),
            delay_s: DELAY_RAMP_S * f64::from(params[LFO_DELAY]),
            trigger: on(LFO_MODE).then(|| on(LFO_TRIG)),
            pwm: f64::from(params[PWM]),
            pwm_mode: (params[PWM_MODE] as usize).min(2),
            mixer: Mixer {
                saw: on(SAW),
                pulse: on(PULSE),
                // D1 conducts only for a swing past its drop
                sub: if on(SUB) && (sub > DIODE_V) { sub } else { 0.0 },
                noise: f64::from(params[NOISE]) * NOISE_PP / 2.0,
            },
            gate_mode: on(VCA_MODE),
            rates: Ir3r01Rates::new(
                sweep(params[ATTACK], ATTACK_S),
                sweep(params[DECAY], FALL_S),
                sweep(params[RELEASE], FALL_S),
                f64::from(params[SUSTAIN]),
                fs,
            ),
            range: RANGES[(params[RANGE] as usize).min(2)],
            transpose: 12 * ((params[OCTAVE] as i16).min(2) - 1),
            freq_octaves: FREQ_OCTAVES * (f64::from(params[VCF_FREQ]) - 0.3)
                + BEND_OCTAVES * bend * f64::from(params[BEND_VCF]),
            kybd: f64::from(params[VCF_KYBD]),
            env_octaves: if on(VCF_POLARITY) { -1.0 } else { 1.0 }
                * ENV_OCTAVES
                * f64::from(params[VCF_ENV]),
            lfo_octaves: LFO_OCTAVES * f64::from(params[VCF_LFO]),
            res_a: RES_MAX_A * f64::from(params[VCF_RES]),
            level: level_gain(params[VCA_LEVEL]),
            chorus: usize::from(on(CHORUS_1)) | (usize::from(on(CHORUS_2)) << 1),
        }
    }

    /// The stages' corner (panel board A's IC20 sums the octaves): the key around C4 by KYBD,
    /// the envelope `e` by ENV, the delayed LFO `l` by VCF LFO.
    fn corner_hz(&self, key: u8, e: f64, l: f64) -> f64 {
        let octaves = self.freq_octaves
            + self.kybd * (f64::from(key) - 60.0) / 12.0
            + self.env_octaves * e
            + self.lfo_octaves * l;
        F_248_HZ * exp(LN_2 * octaves)
    }
}

/// Node M: the sources' branches into R23 and C5's load, each by its resistor; D2 and D1 pass
/// the pulse's and the sub's low halves only.
#[derive(Clone, Copy)]
struct Mixer {
    saw: bool,
    pulse: bool,
    /// The sub's swing in volts, 0 off.
    sub: f64,
    /// The noise's peak in volts.
    noise: f64,
}

/// What the switches leave conducting at an instant.
#[derive(Clone, Copy)]
struct Branches {
    sub_low: bool,
    pulse_low: bool,
}

impl Mixer {
    /// The current into M without the saw, and the conductance M sees.
    fn sum(&self, at: Branches, noise_v: f64) -> (f64, f64) {
        let mut current = noise_v / R_NOISE;
        let mut conductance = G_LOAD
            + 1.0 / R_NOISE
            + if self.saw {
                1.0 / R_SAW
            } else {
                1.0 / R_SAW_OFF
            };
        if self.pulse && at.pulse_low {
            current += (DIODE_V - RAIL) / R_PULSE;
            conductance += 1.0 / R_PULSE;
        }
        if (self.sub > 0.0) && at.sub_low {
            current += (DIODE_V - self.sub) / R_SUB;
            conductance += 1.0 / R_SUB;
        }
        (current, conductance)
    }

    /// M's volts with the saw at `frac` of its fall.
    fn node(&self, frac: f64, at: Branches, noise_v: f64) -> f64 {
        let (current, conductance) = self.sum(at, noise_v);
        let saw = if self.saw { SAW_PP * frac / R_SAW } else { 0.0 };
        (current - saw) / conductance
    }

    /// M's change a period of the saw.
    fn slope(&self, at: Branches) -> f64 {
        if self.saw {
            -SAW_PP / R_SAW / self.sum(at, 0.0).1
        } else {
            0.0
        }
    }
}

/// The IR3109 with Erminia's first node and the resonance OTA's current into it:
/// `I_res tanh((K_PLUS v_in − K_MINUS v4) / 2 V_T)`.
struct Vcf {
    ladder: Ir3109,
}

impl Vcf {
    fn new(rate: f64) -> Self {
        Self {
            ladder: Ir3109::new(STAGE_WEIGHT, rate),
        }
    }

    /// `v4` (pin 15) for `v_in` after C5.
    fn tick(&mut self, v_in: f64, corner_hz: f64, res_a: f64) -> f64 {
        self.ladder.tick(corner_hz, |v1, v4| {
            let resonance = tanh((K_PLUS * v_in - K_MINUS * v4) / (2.0 * VT));
            FirstNode {
                volts: (v_in / R_IN + v1 / R_STAGE + res_a * resonance) / G_FIRST,
                d_v1: 1.0 / (R_STAGE * G_FIRST),
                d_v4: -res_a * (1.0 - resonance * resonance) * K_MINUS / (2.0 * VT * G_FIRST),
            }
        })
    }
}

/// TP4: `v4` through C8 onto R40, the VCA's OTA, its `I_abc` from C9.
struct Vca {
    c8_pole: f64,
    /// C8's high pass: its last input and its output.
    c8: (f64, f64),
}

impl Vca {
    fn new(rate: f64) -> Self {
        Self {
            c8_pole: time::decay_multiplier(C8_TAU_S, rate),
            c8: (0.0, 0.0),
        }
    }

    fn tick(&mut self, v4: f64, level: f64) -> f64 {
        let (last, y) = &mut self.c8;
        *y = self.c8_pole * (*y + v4 - *last);
        *last = v4;
        VCA_GAIN_V * tanh(*y * VCA_PIN / (2.0 * VT)) * level
    }
}

/// A voice's VCF and VCA at the oversampled rate; TP4 back at the rate over full scale.
struct Filter {
    band: [Svf; 2],
    oversampler: Oversampler,
    vcf: Vcf,
    vca: Vca,
}

impl Filter {
    fn new(fs: f64) -> Self {
        let oversampler = Oversampler::new(OVERSAMPLE_LOG2, fs);
        let rate = oversampler.factor() as f64 * fs;
        Self {
            band: BUTTERWORTH_Q.map(|q| Svf::new(Response::LowPass, BAND_HZ, q, fs)),
            oversampler,
            vcf: Vcf::new(rate),
            vca: Vca::new(rate),
        }
    }

    fn tick(&mut self, v_in: f64, corner_hz: f64, res_a: f64, level: f64) -> f32 {
        let mut high = [0.0; MAX_FACTOR];
        let high = &mut high[..self.oversampler.factor()];
        let v_in = (self.band.iter_mut()).fold(v_in, |x, svf| svf.tick(x));
        self.oversampler.up(v_in as f32, high);
        for x in high.iter_mut() {
            let v4 = self.vcf.tick(f64::from(*x), corner_hz, res_a);
            *x = (self.vca.tick(v4, level) / VCA_GAIN_V) as f32;
        }
        self.oversampler.down(high)
    }
}

/// The chorus board's HPF after the voices' sum: a wire, or a first-order high pass,
/// trapezoidal prewarped at its corner.
struct Hpf {
    /// `g / (1 + g)` for `g = tan(π f / fs)`, `None` for the wire.
    gain: Option<f64>,
    state: f64,
}

impl Hpf {
    fn new(position: usize, fs: f64) -> Self {
        let mut hpf = Self {
            gain: None,
            state: 0.0,
        };
        hpf.set(position, fs);
        hpf
    }

    fn set(&mut self, position: usize, fs: f64) {
        self.gain = HPF_C[position.min(3)].map(|c| {
            let hz = 1.0 / (2.0 * PI * c * HPF_LOAD);
            let g = (PI * hz / fs).tan();
            g / (1.0 + g)
        });
    }

    fn tick(&mut self, x: f64) -> f64 {
        let Some(gain) = self.gain else {
            return x;
        };
        let v = (x - self.state) * gain;
        let low = v + self.state;
        self.state = low + v;
        if (x == 0.0) && (self.state.abs() < SETTLED) {
            self.state = 0.0;
        }
        x - low
    }
}

/// `e^(pT d)` for `pt` = pT.
fn pole_power(pt: Complex64, d: f64) -> Complex64 {
    let (sin, cos) = (pt.im * d).sin_cos();
    Complex64::new(cos, sin) * exp(pt.re * d)
}

/// One filter's partial fractions as one poles `x(k) = e^(pT) x(k − 1) + u(k)` at the rate,
/// read as `Re Σ weight · e^(pT d) · x`.
struct OnePoles {
    pt: [Complex64; 3],
    decay: [Complex64; 3],
    weight: [Complex64; 3],
    state: [Complex64; 3],
}

impl OnePoles {
    fn new(
        fractions: &[(Complex64, Complex64); 3],
        fs: f64,
        weight: impl Fn(Complex64, Complex64) -> Complex64,
    ) -> Self {
        let pt = fractions.map(|(_, pole)| pole / fs);
        Self {
            pt,
            decay: pt.map(|pt| pole_power(pt, 1.0)),
            weight: std::array::from_fn(|m| {
                let (residue, pole) = fractions[m];
                weight(residue, pole) * PAIR_WEIGHT[m]
            }),
            state: [Complex64::default(); 3],
        }
    }

    fn tick(&mut self, input: [Complex64; 3]) {
        for ((x, decay), u) in self.state.iter_mut().zip(self.decay).zip(input) {
            *x = decay * *x + u;
        }
    }

    /// The output `d` samples after the last tick, `d` in 0 … 1.
    fn at(&self, d: f64) -> f64 {
        (0..3)
            .map(|m| (self.weight[m] * pole_power(self.pt[m], d) * self.state[m]).re)
            .sum()
    }

    fn read(&self) -> f64 {
        (0..3).map(|m| (self.weight[m] * self.state[m]).re).sum()
    }
}

/// An MN3009 of 256 stages between its filters at the rate, by Holters and Parker: at each even
/// clock edge it takes the input filter's output at the edge's time; at each odd edge its output
/// steps to the sample taken 255 edges before, a step the output filter's one poles take at
/// their next sample from the edge's time. The machine's own filters resample between the rate
/// and the clock.
struct Bbd {
    input: OnePoles,
    output: OnePoles,
    /// The output filter's input at its next tick: the steps since its last.
    pending: [Complex64; 3],
    held: [f64; 128],
    /// The oldest held sample, the next to be replaced.
    head: usize,
    /// The BBD's output, held between odd edges.
    level: f64,
    /// The output filter's gain at DC.
    dc: f64,
    /// The next clock edge in samples from the last tick, and whether it is even.
    edge: f64,
    even: bool,
}

impl Bbd {
    fn new(fs: f64) -> Self {
        let output = OnePoles::new(&BBD_OUT, fs, |residue, pole| residue / pole);
        Self {
            input: OnePoles::new(&BBD_IN, fs, |residue, _| residue / fs),
            dc: -output.weight.iter().map(|w| w.re).sum::<f64>(),
            output,
            pending: [Complex64::default(); 3],
            held: [0.0; 128],
            head: 0,
            level: 0.0,
            edge: 0.0,
            even: true,
        }
    }

    /// One sample of `u` through the path with the delay `N / (2 f_clock)` in samples, read at
    /// the edges this sample holds.
    fn tick(&mut self, u: f64, delay: f64) -> f64 {
        self.input.tick([Complex64::from(u); 3]);
        self.output.tick(std::mem::take(&mut self.pending));
        let y = self.output.read() + self.dc * self.level;
        while self.edge < 1.0 {
            if self.even {
                self.held[self.head] = self.input.at(self.edge);
                self.head = (self.head + 1) % self.held.len();
            } else {
                let step = self.held[self.head] - self.level;
                self.level += step;
                for (pending, pt) in self.pending.iter_mut().zip(self.output.pt) {
                    *pending += step * pole_power(pt, 1.0 - self.edge);
                }
            }
            self.even = !self.even;
            self.edge += delay / BBD_STAGES;
        }
        self.edge -= 1.0;
        y * BBD_GAIN
    }

    fn quiet(&self) -> bool {
        let small = |x: Complex64| x.norm_sqr() < SETTLED * SETTLED;
        (self
            .input
            .state
            .iter()
            .chain(&self.output.state)
            .chain(&self.pending))
        .all(|&x| small(x))
            && (self.level.abs() < SETTLED)
            && self.held.iter().all(|x| x.abs() < SETTLED)
    }

    fn settle(&mut self) {
        for x in (self.input.state.iter_mut())
            .chain(&mut self.output.state)
            .chain(&mut self.pending)
        {
            *x = Complex64::default();
        }
        self.held = [0.0; 128];
        self.level = 0.0;
    }
}

/// The BBDs' delays for pin 40 at `l`: the left one's clock follows it, the right one's its
/// inverse at pin 39.
fn delays_s(l: f64) -> [f64; 2] {
    [
        DELAY_MID_S + DELAY_SWING_S * l,
        DELAY_MID_S - DELAY_SWING_S * l,
    ]
}

/// The chorus board after the HPF and IC6: the direct signal and two BBDs, their delays swept in
/// antiphase by one LFO, mixed by IC8 into two outputs (IC8 inverts both, left out).
struct Chorus {
    fs: f64,
    lfo_phase: f64,
    /// C2's volts over 10 V, kept while TR1 is off.
    c2: f64,
    c2_factor: f64,
    /// The wet paths' share, 0 … 1.
    fade: f64,
    fade_factor: f64,
    c6: (f64, f64),
    c6_pole: f64,
    bbds: [Bbd; 2],
    c12: [(f64, f64); 2],
    c12_pole: f64,
}

impl Chorus {
    fn new(mode: usize, fs: f64) -> Self {
        Self {
            fs,
            lfo_phase: 0.0,
            c2: 0.0,
            c2_factor: time::one_pole_factor(C2_TAU_S, fs),
            fade: if mode == 0 { 0.0 } else { 1.0 },
            fade_factor: time::one_pole_factor(FADE_TAU_S, fs),
            c6: (0.0, 0.0),
            c6_pole: time::decay_multiplier(C6_TAU_S, fs),
            bbds: std::array::from_fn(|_| Bbd::new(fs)),
            c12: [(0.0, 0.0); 2],
            c12_pole: time::decay_multiplier(C12_TAU_S, fs),
        }
    }

    /// Pin 40 over 10 V, −1 … 1: IC2's triangle at the mode's rate, its phase running on through
    /// a mode change; in I+II rounded by C2.
    fn lfo(&mut self, mode: usize) -> f64 {
        self.lfo_phase = (self.lfo_phase + CHORUS_HZ[mode] / self.fs).fract();
        let triangle = 1.0 - 4.0 * ((self.lfo_phase + 0.25).fract() - 0.5).abs();
        if mode != 3 {
            return triangle;
        }
        self.c2 += (triangle - self.c2) * self.c2_factor;
        self.c2
    }

    /// The two outputs for IC7's `x`; `mode` CHORUS I and II as bits.
    fn tick(&mut self, x: f64, mode: usize) -> [f64; 2] {
        let l = self.lfo(mode);
        let target = if mode == 0 { 0.0 } else { 1.0 };
        self.fade += (target - self.fade) * self.fade_factor;
        if (self.fade - target).abs() < SETTLED {
            self.fade = target;
        }
        let u = high_pass(&mut self.c6, self.c6_pole, x);
        let mut out = [DRY_GAIN * x; 2];
        for ((y, delay_s), (bbd, c12)) in
            (out.iter_mut().zip(delays_s(l))).zip(self.bbds.iter_mut().zip(&mut self.c12))
        {
            let w = high_pass(c12, self.c12_pole, bbd.tick(u, delay_s * self.fs));
            *y += WET_GAIN * self.fade * w;
        }
        if (x == 0.0) && self.quiet() {
            self.c6 = (0.0, 0.0);
            self.c12 = [(0.0, 0.0); 2];
            self.bbds.iter_mut().for_each(Bbd::settle);
        }
        out
    }

    fn quiet(&self) -> bool {
        (self.c6.1.abs() < SETTLED)
            && self.c12.iter().all(|c12| c12.1.abs() < SETTLED)
            && self.bbds.iter().all(Bbd::quiet)
    }
}

struct Voice {
    key: u8,
    divisor: f64,
    /// The counter's place in its period, 0 to 1.
    phase: f64,
    branches: Branches,
    edges: BlepEdges,
    /// C5's high pass: its last input and its output.
    c5: (f64, f64),
    filter: Filter,
    envelope: Ir3r01,
    c9: f64,
    /// Its note faded out since the last start.
    faded: bool,
}

impl Voice {
    fn new(fs: f64) -> Self {
        Self {
            key: 69,
            divisor: divisor(69, 1.0),
            phase: 0.0,
            branches: Branches {
                sub_low: false,
                pulse_low: false,
            },
            edges: BlepEdges::new(),
            c5: (0.0, 0.0),
            filter: Filter::new(fs),
            envelope: Ir3r01::default(),
            c9: 0.0,
            faded: false,
        }
    }

    /// The key's divisor; a note after a fade from silence, else from where the envelope stands.
    fn start(&mut self, key: u8, range: f64) {
        self.key = key;
        self.divisor = divisor(key, range);
        if self.faded {
            self.envelope = Ir3r01::default();
            self.c9 = 0.0;
            self.faded = false;
        }
        self.envelope.retrigger();
    }

    /// Node M one sample on, band-limited, `LATENCY` samples late: the counter's edge resets the
    /// saw, toggles the sub's flip-flop and turns the comparator low; the comparator turns high
    /// when the saw falls past the PWM voltage, at `low_part` of the period. Each edge's jump
    /// and change of slope take `Blep`'s residuals at its time.
    fn dco(
        &mut self,
        blep: &BlepTable,
        mixer: &Mixer,
        step: f64,
        low_part: f64,
        noise_v: f64,
    ) -> f64 {
        let edge = |edges: &mut BlepEdges, before: f64, frac: [f64; 2], at: [Branches; 2]| {
            let jump = mixer.node(frac[1], at[1], 0.0) - mixer.node(frac[0], at[0], 0.0);
            let slope = (mixer.slope(at[1]) - mixer.slope(at[0])) * step;
            edges.add(blep, before, jump as f32, slope as f32);
        };
        let start = self.phase;
        // a moving PWM voltage may cross the saw itself: taken at the sample's start
        let low = start < low_part;
        if low != self.branches.pulse_low {
            let after = Branches {
                pulse_low: low,
                ..self.branches
            };
            edge(&mut self.edges, 1.0, [start; 2], [self.branches, after]);
            self.branches = after;
        }
        let end = start + step;
        if self.branches.pulse_low && (low_part <= end) {
            let after = Branches {
                pulse_low: false,
                ..self.branches
            };
            let before = (end - low_part) / step;
            edge(
                &mut self.edges,
                before,
                [low_part; 2],
                [self.branches, after],
            );
            self.branches = after;
        }
        self.phase = end;
        if end >= 1.0 {
            self.phase -= 1.0;
            let after = Branches {
                sub_low: !self.branches.sub_low,
                pulse_low: true,
            };
            edge(
                &mut self.edges,
                self.phase / step,
                [1.0, 0.0],
                [self.branches, after],
            );
            self.branches = after;
            if low_part <= self.phase {
                let after = Branches {
                    pulse_low: false,
                    ..self.branches
                };
                let before = (self.phase - low_part) / step;
                edge(
                    &mut self.edges,
                    before,
                    [low_part; 2],
                    [self.branches, after],
                );
                self.branches = after;
            }
        }
        let naive = mixer.node(self.phase, self.branches, noise_v);
        f64::from(self.edges.push(naive as f32))
    }

    /// The VCF's input: node M through C5's high pass.
    fn node_m(
        &mut self,
        blep: &BlepTable,
        mixer: &Mixer,
        step: f64,
        low_part: f64,
        noise_v: f64,
        c5_pole: f64,
    ) -> f64 {
        let m = self.dco(blep, mixer, step, low_part, noise_v);
        high_pass(&mut self.c5, c5_pole, m)
    }
}

struct Erminia {
    fs: f64,
    blep: BlepTable,
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    params: [f32; PARAMS],
    /// The bender, −1 … 1, from its control or MIDI's pitch bend.
    bend: f64,
    controls: Controls,
    policy: VoicePolicy,
    slots: [Slot<u8>; VOICES],
    /// The channel the cyclic assignment tries first.
    next: usize,
    voices: [Voice; VOICES],
    noise: Noise,
    lfo_phase: f64,
    /// Seconds since TOTAL GATE's last rise, `None` before the first.
    since_gate: Option<f64>,
    total_gate: bool,
    c5_pole: f64,
    c9_factor: f64,
    hpf: Hpf,
    chorus: Chorus,
}

impl Erminia {
    fn new(state: &ErminiaState, fs: f64) -> Self {
        let params = state.params;
        let bend = f64::from(params[BENDER]);
        let controls = Controls::new(&params, bend, fs);
        Self {
            fs,
            blep: BlepTable::new(),
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            params,
            bend,
            chorus: Chorus::new(controls.chorus, fs),
            controls,
            policy: VoicePolicy::new(fs),
            slots: std::array::from_fn(|_| Slot::new(69)),
            next: 0,
            voices: std::array::from_fn(|_| Voice::new(fs)),
            noise: Noise::new(NOISE_SEED),
            lfo_phase: 0.0,
            since_gate: None,
            total_gate: false,
            c5_pole: time::decay_multiplier(C5_TAU_S, fs),
            c9_factor: time::one_pole_factor(VCA_TAU_S, fs),
            hpf: Hpf::new(params[HPF] as usize, fs),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        if index == BENDER {
            self.bend = f64::from(value);
        }
        self.panel_moved();
    }

    fn panel_moved(&mut self) {
        self.controls = Controls::new(&self.params, self.bend, self.fs);
        self.hpf.set(self.params[HPF] as usize, self.fs);
        for voice in &mut self.voices {
            voice.divisor = divisor(voice.key, self.controls.range);
        }
    }

    /// The triangle (IC11, IC12) under the delay's VCA (IC14), −1 … 1: TOTAL GATE's rise (the
    /// first key after none, or LFO TRIG in MAN) restarts TP20's ramp, silent for 13/19 of it,
    /// then opening linearly; in MAN the LFO is 0 while LFO TRIG is up.
    fn lfo(&mut self) -> f64 {
        let c = &self.controls;
        self.lfo_phase = (self.lfo_phase + c.lfo_hz / self.fs).fract();
        let gate = c
            .trigger
            .unwrap_or_else(|| self.slots.iter().any(Slot::held));
        if gate && !self.total_gate {
            self.since_gate = Some(0.0);
        }
        self.total_gate = gate;
        let Some(since) = self.since_gate.as_mut() else {
            return 0.0;
        };
        let level = if c.delay_s > 0.0 {
            ((*since / c.delay_s - DELAY_SILENT) / (1.0 - DELAY_SILENT)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        *since += 1.0 / self.fs;
        if c.trigger == Some(false) {
            return 0.0;
        }
        let triangle = 1.0 - 4.0 * ((self.lfo_phase + 0.25).fract() - 0.5).abs();
        triangle * level
    }

    /// The master oscillator's Hz with the delayed LFO at `l`: TUNE, the bender and the LFO in
    /// cents, moving every voice alike.
    fn clock(&self, l: f64) -> f64 {
        let c = &self.controls;
        MASTER_HZ * ((c.cents + c.lfo_cents * l) / 1200.0).exp2()
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        for i in frames {
            let l = self.lfo();
            let clock = self.clock(l);
            let c = &self.controls;
            let noise_v = c.mixer.noise * f64::from(self.noise.next().expect("endless"));
            let mut sum = 0.0;
            for (slot, voice) in self.slots.iter_mut().zip(&mut self.voices) {
                let share = match self.policy.tick(slot) {
                    Turn::Start => {
                        // the CPU reads OCTAVE TRANSPOSE as it assigns the key
                        let key = (i16::from(slot.note) + c.transpose).clamp(0, 127) as u8;
                        voice.start(key, c.range);
                        1.0
                    }
                    Turn::Sound(share) => share,
                };
                if !slot.sounding {
                    continue;
                }
                voice.faded |= share < 1.0;
                let e = voice.envelope.tick(&c.rates, slot.gate);
                let x = match c.pwm_mode {
                    0 => c.pwm * (1.0 + l) / 2.0,
                    1 => c.pwm,
                    _ => c.pwm * e,
                };
                // a key past the machine's can pass the Nyquist frequency
                let step = (clock / voice.divisor / self.fs).min(0.5);
                let low_part = 0.5 - 0.45 * x;
                let m = voice.node_m(&self.blep, &c.mixer, step, low_part, noise_v, self.c5_pole);
                let target = if c.gate_mode {
                    f64::from(u8::from(slot.gate))
                } else {
                    e
                };
                voice.c9 += (target - voice.c9) * self.c9_factor;
                let end = f64::from(END_LEVEL);
                if (!slot.gate) && (voice.c9 < end) && (target < end) {
                    voice.c9 = 0.0;
                    slot.sounding = false;
                }
                let corner_hz = c.corner_hz(voice.key, e, l);
                sum += share * voice.filter.tick(m, corner_hz, c.res_a, voice.c9);
            }
            let x = self.hpf.tick(f64::from(sum)) * c.level;
            let [left, right] = self.chorus.tick(x, c.chorus);
            outputs[0][i] = left as f32;
            outputs[1][i] = right as f32;
        }
    }

    fn end_all(&mut self) {
        self.player.end_all(&mut |_| {});
        VoicePolicy::release_all(&mut self.slots);
    }
}

/// A pattern's or a MIDI note on the voices; velocity, cutoff and balance are not heard.
fn play(policy: &mut VoicePolicy, slots: &mut [Slot<u8>], next: &mut usize, play: Play) {
    match play {
        Play::On { key, .. } => policy.note_on_cyclic(slots, next, key),
        Play::Off { key } => VoicePolicy::release(slots, |&note| note == key),
    }
}

impl Module for Erminia {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            let Self {
                player,
                patterns,
                policy,
                slots,
                next,
                ..
            } = self;
            let mut on_voices = |kind: Play| play(policy, slots, next, kind);
            match event.kind {
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => on_voices(Play::On {
                    key,
                    velocity,
                    cutoff: 64,
                    balance: 64,
                }),
                EventKind::Midi(Midi::NoteOff { key, .. }) => on_voices(Play::Off { key }),
                EventKind::Midi(Midi::PitchBend { value, .. }) => {
                    self.bend = ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
                    self.panel_moved();
                }
                EventKind::Param { index, value } => self.set_param(usize::from(index), value),
                EventKind::Step {
                    sixteenth,
                    sequence: false,
                    ..
                } => {
                    let pattern = &patterns[usize::from(player.playing())];
                    player.step(pattern, sixteenth, &mut on_voices);
                }
                EventKind::Pattern { index, since } => player.pattern(index, since, &mut on_voices),
                EventKind::Chord(chord) => player.chord(chord),
                EventKind::Play | EventKind::Stop => self.end_all(),
                EventKind::Midi(_) | EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.end_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::{BLOCK, note, note_off, process, process_stereo};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};

    fn module(params: &[(usize, f32)], fs: f64) -> Erminia {
        let mut state = ErminiaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        Erminia::new(&state, fs)
    }

    /// The module's output over `seconds` with the key held from the start.
    fn held(params: &[(usize, f32)], key: u8, seconds: f64, fs: f64) -> Vec<f32> {
        let len = (seconds * fs) as usize;
        process(&mut module(params, fs), len, BLOCK, &[(0, note(key, 100))])
    }

    /// Node M after C5 over `seconds`: the key's divisor at RANGE, PWM in MAN.
    fn node_m(params: &[(usize, f32)], key: u8, seconds: f64, fs: f64) -> Vec<f32> {
        let mut module = module(params, fs);
        let Erminia {
            controls: c,
            noise,
            blep,
            c5_pole,
            ..
        } = &mut module;
        let mut voice = Voice::new(fs);
        let step = MASTER_HZ / divisor(key, c.range) / fs;
        let low_part = 0.5 - 0.45 * c.pwm;
        (0..(seconds * fs) as usize)
            .map(|_| {
                let noise_v = c.mixer.noise * f64::from(noise.next().expect("endless"));
                voice.node_m(blep, &c.mixer, step, low_part, noise_v, *c5_pole) as f32
            })
            .collect()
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

    /// The saw's pitch from its falls through the mean, mid-ramp, where linear interpolation
    /// between samples is exact but for the edges' far ripples.
    fn saw_hz(signal: &[f32], fs: f64) -> f64 {
        let inverted: Vec<f32> = signal.iter().map(|&x| -x).collect();
        period_frequency(&inverted, fs).unwrap()
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    /// From `from_s` on: C5's high pass settles with a time constant of 0.106 s.
    fn steady(signal: &[f32], from_s: f64, fs: f64) -> &[f32] {
        &signal[(from_s * fs) as usize..]
    }

    #[test]
    fn divisors_are_the_nearest_integers_and_every_key_sounds_at_its_divisor() {
        for (range, key, expected) in [
            (0, 36, 58184.0),
            (1, 36, 29092.0),
            (1, 69, 4325.0),
            (1, 96, 909.0),
            (2, 96, 455.0),
        ] {
            assert_eq!(divisor(key, RANGES[range]), expected, "key {key}");
        }
        for fs in RATES {
            for (range, &factor) in RANGES.iter().enumerate() {
                for key in 36..=96 {
                    let y = node_m(&[(RANGE, range as f32)], key, 1.75, fs);
                    let hz = saw_hz(steady(&y, 1.5, fs), fs);
                    let off = cents(hz, MASTER_HZ / divisor(key, factor));
                    assert!(off.abs() < 0.01, "{fs} Hz, range {range}, key {key}: {off}");
                }
            }
        }
    }

    #[test]
    fn tune_and_the_bender_move_the_master_clock_to_their_ends() {
        for fs in RATES {
            let exact = MASTER_HZ / divisor(69, 1.0);
            let pitch = |params: &[(usize, f32)], events: &[(usize, EventKind)]| {
                let mut events = events.to_vec();
                events.push((0, note(69, 100)));
                let y = process(
                    &mut module(params, fs),
                    (1.75 * fs) as usize,
                    BLOCK,
                    &events,
                );
                cents(saw_hz(steady(&y, 1.5, fs), fs), exact)
            };
            for (params, expected) in [
                (vec![(TUNE, -50.0)], -50.0),
                (vec![(TUNE, 50.0)], 50.0),
                (vec![(BENDER, -1.0)], -700.0),
                (vec![(BENDER, 1.0)], 700.0),
            ] {
                let off = pitch(&params, &[]) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, {params:?}: {off}");
            }
            let bend = |value| EventKind::Midi(Midi::PitchBend { channel: 0, value });
            let down = pitch(&[], &[(0, bend(0))]);
            let up = pitch(&[], &[(0, bend(16383))]);
            assert!((down + 700.0).abs() < 0.1, "{fs} Hz: {down}");
            assert!((up - 700.0 * 8191.0 / 8192.0).abs() < 0.1, "{fs} Hz: {up}");
        }
    }

    #[test]
    fn bend_sens_dco_follows_the_loaded_a_taper() {
        for (p, expected) in [(0.0, 0.0), (0.25, 30.5), (0.5, 99.5), (0.75, 254.4)] {
            let off = bend_cents(1.0, p) - expected;
            assert!(off.abs() < 0.1, "{p}: {off}");
        }
        assert!((bend_cents(1.0, 1.0) - 700.0).abs() < 0.01);
        assert!((bend_cents(-1.0, 1.0) + 700.0).abs() < 0.01);
    }

    #[test]
    fn bend_sens_vcf_full_moves_the_corner_5_51_octaves_each_way() {
        let octaves = |bend| {
            let controls =
                Controls::new(&module(&[(BEND_VCF, 1.0)], 48000.0).params, bend, 48000.0);
            (controls.corner_hz(60, 0.0, 0.0) / F_248_HZ).log2() - FREQ_OCTAVES * 0.7
        };
        for (bend, expected) in [(1.0, 5.51), (-1.0, -5.51)] {
            let got = octaves(bend);
            assert!((got / expected - 1.0).abs() < 0.001, "{bend}: {got}");
        }
    }

    #[test]
    fn vca_level_is_db_linear_from_minus_30_to_plus_6() {
        for (p, expected) in [(0.0, -30.0), (0.5, -12.0), (5.0 / 6.0, 0.0), (1.0, 6.0)] {
            let db = 20.0 * level_gain(p).log10();
            assert!((db - expected).abs() < 0.01, "{p}: {db}");
        }
    }

    #[test]
    fn octave_transpose_up_plays_the_key_an_octave_up_with_kybd_following() {
        let fs = 48000.0;
        let mut module = module(&[(OCTAVE, 2.0), (VCF_KYBD, 1.0)], fs);
        process(&mut module, BLOCK, BLOCK, &[(0, note(60, 100))]);
        let voice = (module.voices.iter())
            .find(|voice| voice.key != 69)
            .unwrap();
        assert_eq!(voice.key, 72);
        assert_eq!(voice.divisor, divisor(72, 1.0));
        let corner = module.controls.corner_hz(voice.key, 0.0, 0.0);
        let normal = module.controls.corner_hz(60, 0.0, 0.0);
        assert!(
            (corner / normal - 2.0).abs() < 1e-9,
            "KYBD full follows the octave"
        );
    }

    #[test]
    fn lfo_trig_in_man_opens_the_delay_from_the_press_and_silences_the_lfo_on_release() {
        for fs in RATES {
            let mut module = module(&[(LFO_MODE, 1.0), (LFO_DELAY, 0.5), (LFO_RATE, 1.0)], fs);
            let at = |s: f64| (s * fs).round() as usize;
            let mut lfo: Vec<f64> = (0..at(1.0)).map(|_| module.lfo()).collect();
            module.set_param(LFO_TRIG, 1.0);
            lfo.extend((at(1.0)..at(3.0)).map(|_| module.lfo()));
            module.set_param(LFO_TRIG, 0.0);
            lfo.extend((at(3.0)..at(3.5)).map(|_| module.lfo()));
            let peak = |range: std::ops::Range<usize>| {
                lfo[range].iter().fold(0.0, |a: f64, b| a.max(b.abs()))
            };
            let opening_s = 1.0 + 1.5 * DELAY_SILENT;
            assert_eq!(
                peak(0..at(opening_s) - 1),
                0.0,
                "{fs} Hz: silent before the ramp opens"
            );
            let opening = peak(at(opening_s) + 1..at(opening_s + 0.1));
            assert!(
                (opening > 0.0) && (opening < 0.5),
                "{fs} Hz: opening {opening}"
            );
            let full = peak(at(2.5)..at(3.0));
            assert!((full - 1.0).abs() < 0.01, "{fs} Hz: full {full}");
            assert_eq!(
                peak(at(3.0)..at(3.5)),
                0.0,
                "{fs} Hz: silent from the release"
            );
        }
    }

    #[test]
    fn freq_moves_continuously() {
        let corner = |p: f32| {
            let module = module(&[(VCF_FREQ, p)], 48000.0);
            module.controls.corner_hz(60, 0.0, 0.0)
        };
        assert!(corner(0.5 + 1e-4) > corner(0.5));
    }

    #[test]
    fn the_lfo_at_its_peaks_and_dco_lfo_full_moves_the_clock_300_cents_each_way() {
        for fs in RATES {
            let triangle = lfo(&[(LFO_RATE, 1.0)], 0.06, fs);
            let highest = triangle.iter().fold(f32::MIN, |a, &b| a.max(b));
            let lowest = triangle.iter().fold(f32::MAX, |a, &b| a.min(b));
            // 20 Hz moves the triangle 0.004 a sample at 44100 Hz
            assert!((highest > 0.998) && (lowest < -0.998), "{fs} Hz");
            let module = module(&[(DCO_LFO, 1.0)], fs);
            for (l, expected) in [(1.0, 300.0), (-1.0, -300.0)] {
                let off = cents(module.clock(l), MASTER_HZ) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, {l}: {off}");
            }
        }
    }

    /// Saw, pulse at 50 % and 95 %, sub alone, at full.
    const WAVES: [&[(usize, f32)]; 4] = [
        &[],
        &[(SAW, 0.0), (PULSE, 1.0)],
        &[(SAW, 0.0), (PULSE, 1.0), (PWM, 1.0)],
        &[(SAW, 0.0), (SUB, 1.0), (SUB_LEVEL, 1.0)],
    ];

    #[test]
    fn saw_pulse_and_sub_alias_at_most_80_db_down_to_c7_at_4_feet() {
        for fs in RATES {
            for (range, key) in [(0, 36), (1, 36), (1, 69), (1, 96), (2, 96)] {
                let hz = MASTER_HZ / divisor(key, RANGES[range]);
                for (wave, params) in WAVES.iter().enumerate() {
                    let mut params = params.to_vec();
                    params.push((RANGE, range as f32));
                    let fundamental = if wave == 3 { hz / 2.0 } else { hz };
                    // alias_db parts harmonics 32 bins apart; C5's settling stays under 20 Hz
                    let len = (40.0 * fs / fundamental).log2().ceil().exp2().max(65536.0);
                    let y = node_m(&params, key, 1.01 + len / fs, fs);
                    let alias = alias_db(steady(&y, 1.0, fs), fundamental, fs);
                    assert!(
                        alias <= -80.0,
                        "{fs} Hz, key {key} range {range} wave {wave}: {alias}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pulse_is_high_for_half_to_95_percent_of_the_period() {
        for fs in RATES {
            for (pwm, expected) in [(0.0, 0.5), (0.5, 0.725), (1.0, 0.95)] {
                let y = node_m(&[(SAW, 0.0), (PULSE, 1.0), (PWM, pwm)], 57, 1.1, fs);
                let y = steady(&y, 1.0, fs);
                let rises = crossings(y);
                let falls = crossings(&y.iter().map(|&x| -x).collect::<Vec<_>>());
                let period = (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f64;
                let first_fall = falls.iter().find(|&&fall| fall > rises[0]).unwrap();
                let high = (first_fall - rises[0]) / period;
                assert!(
                    (high - expected).abs() < 0.001,
                    "{fs} Hz, PWM {pwm}: {high}"
                );
            }
        }
    }

    #[test]
    fn each_source_alone_swings_node_m_as_the_mixer_gives() {
        let sources: [(&[(usize, f32)], f64); 4] = [
            (WAVES[0], 0.721),
            (WAVES[1], 0.653),
            (WAVES[3], 1.128),
            (&[(SAW, 0.0), (NOISE, 1.0)], 0.550),
        ];
        for fs in RATES {
            for (params, expected) in sources {
                let y = node_m(params, 57, 2.0, fs);
                let y = steady(&y, 1.0, fs);
                let top = y.iter().fold(f32::MIN, |a, &b| a.max(b));
                let bottom = y.iter().fold(f32::MAX, |a, &b| a.min(b));
                let swing = f64::from(top - bottom);
                assert!(
                    (swing / expected - 1.0).abs() < 0.01,
                    "{fs} Hz, {params:?}: {swing}"
                );
            }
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
    fn attack_reaches_the_peak_and_decay_and_release_fall_60_db_in_their_times() {
        for fs in RATES {
            for p in [0.0, 1.0] {
                let expected = [sweep(p, ATTACK_S), sweep(p, FALL_S)];
                let rates = Ir3r01Rates::new(expected[0], expected[1], expected[1], 0.0, fs);
                let mut envelope = Ir3r01::default();
                let mut attack = vec![0.0];
                while attack[attack.len() - 1] < 1.0 {
                    attack.push(envelope.tick(&rates, true));
                }
                let attack_s = envelope_time(&attack, 1.0, 1.5, fs);
                let len = (13.0 * fs) as usize;
                let mut decay = vec![1.0];
                decay.extend((0..len).map(|_| envelope.tick(&rates, true)));
                let decay_s = envelope_time(&decay, 1e-3, 0.0, fs);
                let mut release = vec![1.0];
                let mut envelope = Ir3r01::default();
                while envelope.tick(&rates, true) < 1.0 {}
                release.extend((0..len).map(|_| envelope.tick(&rates, false)));
                let release_s = envelope_time(&release, 1e-3, 0.0, fs);
                for (time, expected) in [(attack_s, expected[0]), (decay_s, expected[1])] {
                    assert!((time / expected - 1.0).abs() < 0.01, "{fs} Hz, {p}: {time}");
                }
                assert!((release_s / expected[1] - 1.0).abs() < 0.01, "{fs} Hz, {p}");
            }
        }
    }

    /// The LFO's output over `seconds`, LFO TRIG held in MAN from the start.
    fn lfo(params: &[(usize, f32)], seconds: f64, fs: f64) -> Vec<f32> {
        let mut params = params.to_vec();
        params.extend([(LFO_MODE, 1.0), (LFO_TRIG, 1.0)]);
        let mut module = module(&params, fs);
        (0..(seconds * fs) as usize)
            .map(|_| module.lfo() as f32)
            .collect()
    }

    #[test]
    fn lfo_runs_from_03_to_20_hz() {
        for fs in RATES {
            for (rate, expected) in [(0.0, 0.3), (1.0, 20.0)] {
                let hz = period_frequency(&lfo(&[(LFO_RATE, rate)], 10.0, fs), fs).unwrap();
                assert!((hz / expected - 1.0).abs() < 0.001, "{fs} Hz, {rate}: {hz}");
            }
        }
    }

    #[test]
    fn delay_at_full_keeps_the_lfo_silent_to_2_05_s_and_opens_it_fully_at_3_s() {
        for fs in RATES {
            // the first key after none restarts the ramp; a release does not close it
            let mut module = module(&[(LFO_DELAY, 1.0), (LFO_RATE, 1.0)], fs);
            let Erminia {
                policy,
                slots,
                next,
                ..
            } = &mut module;
            play(
                policy,
                slots,
                next,
                Play::On {
                    key: 60,
                    velocity: 100,
                    cutoff: 64,
                    balance: 64,
                },
            );
            let mut levels = Vec::new();
            for n in 0..(3.5 * fs) as usize {
                if n == (0.5 * fs) as usize {
                    VoicePolicy::release_all(&mut module.slots);
                }
                levels.push(module.lfo().abs());
            }
            let opens = levels.iter().position(|&x| x > 0.0).unwrap() as f64 / fs;
            let full = levels.iter().position(|&x| x > 0.999).unwrap() as f64 / fs;
            assert!((opens / 2.0526 - 1.0).abs() < 0.01, "{fs} Hz: {opens}");
            assert!((full / 3.0 - 1.0).abs() < 0.01, "{fs} Hz: {full}");
        }
    }

    #[test]
    fn gate_mode_rises_10_to_90_percent_in_2_7_ms() {
        for fs in RATES {
            let mut module = module(&[(VCA_MODE, 1.0)], fs);
            let mut out = [vec![0.0; 1], vec![0.0; 1]];
            let Erminia {
                policy,
                slots,
                next,
                ..
            } = &mut module;
            play(
                policy,
                slots,
                next,
                Play::On {
                    key: 60,
                    velocity: 100,
                    cutoff: 64,
                    balance: 64,
                },
            );
            let c9: Vec<f64> = (0..(0.02 * fs) as usize)
                .map(|_| {
                    let [left, right] = &mut out;
                    module.render(&mut [left, right], 0..1);
                    module.voices[0].c9
                })
                .collect();
            let at = |level: f64| {
                let n = c9.iter().position(|&x| x >= level).unwrap();
                (n - 1) as f64 + (level - c9[n - 1]) / (c9[n] - c9[n - 1])
            };
            let ms = 1000.0 * (at(0.9) - at(0.1)) / fs;
            assert!((ms / 2.707 - 1.0).abs() < 0.01, "{fs} Hz: {ms}");
        }
    }

    #[test]
    fn channels_are_assigned_cyclically_and_the_first_held_is_stolen() {
        let mut module = module(&[], 48000.0);
        let mut out = [vec![0.0; 1], vec![0.0; 1]];
        let mut channels = Vec::new();
        let on = |key| Play::On {
            key,
            velocity: 100,
            cutoff: 64,
            balance: 64,
        };
        let keys = [
            on(60),
            on(62),
            on(64),
            Play::Off { key: 62 },
            on(65),
            on(67),
            on(69),
            on(71),
            on(72),
        ];
        for kind in keys {
            let Erminia {
                policy,
                slots,
                next,
                ..
            } = &mut module;
            play(policy, slots, next, kind);
            if let Play::On { .. } = kind {
                channels.push((*next + VOICES - 1) % VOICES + 1);
            }
            for _ in 0..100 {
                let [left, right] = &mut out;
                module.render(&mut [left, right], 0..1);
            }
        }
        assert_eq!(channels, [1, 2, 3, 4, 5, 6, 2, 1]);
        let sounding: Vec<u8> = module.slots.iter().map(|slot| slot.note).collect();
        assert_eq!(
            sounding,
            [72, 71, 64, 65, 67, 69],
            "the stolen voice after its fade"
        );
    }

    #[test]
    fn velocity_is_not_heard() {
        let fs = 48000.0;
        let play = |velocity| {
            process(
                &mut module(&[], fs),
                4800,
                BLOCK,
                &[(0, note(60, velocity))],
            )
        };
        assert_eq!(play(1), play(127));
    }

    #[test]
    fn a_released_note_ends_at_exactly_0() {
        for fs in RATES {
            for params in [
                vec![(RELEASE, 1.0)],
                vec![
                    (RELEASE, 1.0),
                    (VCA_MODE, 1.0),
                    (HPF, 3.0),
                    (CHORUS_1, 1.0),
                    (CHORUS_2, 1.0),
                ],
            ] {
                let len = (26.5 * fs) as usize;
                let events = [(0, note(60, 100)), ((0.5 * fs) as usize, note_off(60))];
                let y = process_stereo(&mut module(&params, fs), len, BLOCK, &events);
                let silent = (y.iter())
                    .map(|y| silent_from(y).expect("the tail ends"))
                    .max()
                    .expect("two channels") as f64
                    / fs;
                assert!(
                    silent < 0.5 + 2.0 * 12.0 + 1.0,
                    "{fs} Hz, {params:?}: {silent}"
                );
            }
        }
    }

    #[test]
    fn no_nan_with_every_control_at_its_ends_jumping_and_six_voices_stolen_at_once() {
        for fs in RATES {
            let ends = |pick: fn(&ParamDesc) -> f32| -> Vec<(usize, f32)> {
                (ERMINIA.params.iter().enumerate())
                    .map(|(index, desc)| (index, pick(desc)))
                    .collect()
            };
            let (lows, highs) = (ends(|desc| desc.min), ends(|desc| desc.max));
            for (params, others) in [(&lows, &highs), (&highs, &lows)] {
                let mut events: Vec<(usize, EventKind)> =
                    (0..6).map(|i| (0, note(36 + 12 * i, 100))).collect();
                events.extend((0..6).map(|i| (100, note(127 - i, 100))));
                events.push((
                    200,
                    EventKind::Midi(Midi::PitchBend {
                        channel: 0,
                        value: 16383,
                    }),
                ));
                // every control to its other end for one sample
                let half = (0.5 * fs) as usize;
                for (&(index, value), &(_, other)) in params.iter().zip(others) {
                    let param = |value| EventKind::Param {
                        index: index as u16,
                        value,
                    };
                    events.extend([(half, param(other)), (half + 1, param(value))]);
                }
                events.sort_by_key(|&(frame, _)| frame);
                let y =
                    process_stereo(&mut module(params, fs), (1.0 * fs) as usize, BLOCK, &events);
                assert!(
                    y.iter().flatten().all(|x| x.abs() < 15.85),
                    "{fs} Hz: finite, under +24 dBFS"
                );
            }
        }
    }

    /// The amplitude of `tick`'s output for a sine of 1 at `hz` from rest, over the second half of
    /// `seconds`.
    fn sine_gain(mut tick: impl FnMut(f64) -> f64, hz: f64, rate: f64, seconds: f64) -> f64 {
        let len = (seconds * rate) as usize;
        let mut sum = Complex64::new(0.0, 0.0);
        for n in 0..len {
            let phase = 2.0 * PI * hz * n as f64 / rate;
            let y = tick(phase.sin());
            if n >= len / 2 {
                sum += y * Complex64::from_polar(1.0, -phase);
            }
        }
        2.0 * sum.norm() / (len - len / 2) as f64
    }

    /// The VCF's gain in dB from `v_in` to `v4` at 1 mV.
    fn vcf_db(corner_hz: f64, res: f64, hz: f64, rate: f64) -> f64 {
        let mut vcf = Vcf::new(rate);
        let tick = |x: f64| vcf.tick(1e-3 * x, corner_hz, RES_MAX_A * res) / 1e-3;
        20.0 * sine_gain(tick, hz, rate, (12.0 / hz).max(0.08)).log10()
    }

    /// The circuit's small-signal transfer function from `v_in` to `v4`, in dB.
    fn linear_db(corner_hz: f64, res: f64, hz: f64) -> f64 {
        let s = Complex64::new(0.0, 2.0 * PI * hz);
        let omega = 2.0 * PI * corner_hz;
        let stage = -omega / (s + omega);
        let first_weight = 1.0 / (R_STAGE * G_FIRST);
        // stage 1's output per ampere into its node
        let first = -(omega / STAGE_WEIGHT) / (s + omega * first_weight / STAGE_WEIGHT) / G_FIRST;
        let g_res = RES_MAX_A * res / (2.0 * VT);
        let path = stage.powi(3) * first;
        let h = path * (1.0 / R_IN + g_res * K_PLUS) / (1.0 + path * g_res * K_MINUS);
        20.0 * h.norm().log10()
    }

    #[test]
    fn response_at_1_mv_is_the_linear_function_within_0_1_db() {
        for fs in RATES {
            let rate = 4.0 * fs;
            for (corner_hz, ratios) in [
                (100.0, &[0.1, 0.5, 1.0, 2.0, 4.0][..]),
                (1000.0, &[0.1, 0.5, 1.0, 2.0, 4.0]),
                (10e3, &[0.1, 0.5]),
            ] {
                for res in [0.0, 0.5] {
                    for &ratio in ratios {
                        let hz = corner_hz * ratio;
                        let off = vcf_db(corner_hz, res, hz, rate) - linear_db(corner_hz, res, hz);
                        assert!(
                            off.abs() < 0.1,
                            "{fs} Hz, corner {corner_hz} × {ratio}, RESONANCE {res}: {off}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn pass_band_falls_from_16_6_db_to_9_6_db_toward_self_oscillation() {
        for fs in RATES {
            for (res, expected) in [(0.0, 16.6), (0.5, 11.0), (0.9, 9.6)] {
                let db = vcf_db(1000.0, res, 30.0, 4.0 * fs);
                assert!((db - expected).abs() < 0.1, "{fs} Hz, {res}: {db}");
            }
        }
    }

    /// The VCF kicked by a 10 mV step and left alone: its pitch from `v4`, none below 0.01 Vpp,
    /// and TP4's peak-to-peak back at the rate, over the last 0.2 s.
    fn oscillation(corner_hz: f64, res: f64, seconds: f64, fs: f64) -> (Option<f64>, f64) {
        let mut down = Oversampler::new(OVERSAMPLE_LOG2, fs);
        let rate = 4.0 * fs;
        let (mut vcf, mut vca) = (Vcf::new(rate), Vca::new(rate));
        let mut v4 = Vec::new();
        let mut tp4 = Vec::new();
        for n in 0..(seconds * fs) as usize {
            let mut high = [0.0; 4];
            for (k, x) in high.iter_mut().enumerate() {
                let v_in = if 4 * n + k < 10 { 0.0 } else { 0.01 };
                let y = vcf.tick(v_in, corner_hz, RES_MAX_A * res);
                v4.push(y as f32);
                *x = vca.tick(y, 1.0) as f32;
            }
            tp4.push(down.down(&high));
        }
        let pp = |y: &[f32]| {
            let top = y.iter().fold(f32::MIN, |a, &b| a.max(b));
            let bottom = y.iter().fold(f32::MAX, |a, &b| a.min(b));
            f64::from(top - bottom)
        };
        let tail = &v4[v4.len() - (0.2 * rate) as usize..];
        let hz = (pp(tail) >= 0.01)
            .then(|| period_frequency(tail, rate))
            .flatten();
        (hz, pp(&tp4[tp4.len() - (0.2 * fs) as usize..]))
    }

    #[test]
    fn self_oscillation_starts_at_resonance_0_901() {
        for fs in RATES {
            for (res, oscillates) in [(0.896, false), (0.906, true)] {
                let (hz, pp) = oscillation(1000.0, res, 1.0, fs);
                assert_eq!(hz.is_some(), oscillates, "{fs} Hz, {res}: {hz:?}, {pp} Vpp");
            }
        }
    }

    #[test]
    fn the_adjustments_oscillate_at_their_pitches_and_levels() {
        // FREQ, KYBD and key, VCF LFO and the LFO, ENV and the envelope
        type Panel = (&'static [(usize, f32)], u8, f64, f64);
        // the stages' corner, the self-oscillation and TP4's Vpp (None above 20 kHz)
        let cases: [(Panel, f64, f64, Option<f64>); 6] = [
            ((&[(VCF_FREQ, 0.3)], 60, 0.0, 0.0), 276.6, 248.0, Some(4.0)),
            (
                (&[(VCF_FREQ, 0.3), (VCF_KYBD, 1.0)], 84, 0.0, 0.0),
                1106.4,
                992.1,
                Some(4.0),
            ),
            (
                (&[(VCF_FREQ, 0.35), (VCF_LFO, 1.0)], 60, -1.0, 0.0),
                50.2,
                50.2,
                Some(2.17),
            ),
            (
                (&[(VCF_FREQ, 0.35), (VCF_LFO, 1.0)], 60, 1.0, 0.0),
                5020.4,
                4503.4,
                Some(4.0),
            ),
            (
                (&[(VCF_FREQ, 0.0), (VCF_ENV, 1.0)], 60, 0.0, 1.0),
                33459.7,
                30412.8,
                None,
            ),
            (
                (&[(VCF_FREQ, 0.5)], 60, 0.0, 0.0),
                3001.9,
                2692.0,
                Some(4.0),
            ),
        ];
        for fs in RATES {
            for ((params, key, l, e), corner, pitch, vpp) in cases {
                let corner_hz = module(params, fs).controls.corner_hz(key, e, l);
                assert!(
                    (corner_hz / corner - 1.0).abs() < 0.001,
                    "{params:?}: {corner_hz}"
                );
                let (hz, pp) = oscillation(corner_hz, 1.0, 0.5, fs);
                let hz = hz.expect("oscillates");
                // the table's rate is 4 × 44100 Hz, where a 30 kHz ring is warped by 1 % against
                // the higher rates'
                let tolerance = if pitch > 20e3 { 0.012 } else { 0.002 };
                assert!(
                    (hz / pitch - 1.0).abs() < tolerance,
                    "{fs} Hz, {params:?}: {hz}"
                );
                if let Some(vpp) = vpp {
                    assert!((pp / vpp - 1.0).abs() < 0.03, "{fs} Hz, {params:?}: {pp}");
                }
            }
        }
    }

    /// Patch 82's 4.00 Vpp at TP4 is the model's, through linear-phase resampling;
    /// `Oversampler`'s phase near 20 kHz raises the pulse's peaks, so the test takes its RMS.
    #[test]
    fn the_pulse_on_c4_with_the_filter_open_is_1_696_v_rms_at_tp4() {
        for fs in RATES {
            let params = [(SAW, 0.0), (PULSE, 1.0), (VCF_KYBD, 1.0)];
            let y = held(&params, 60, 2.5, fs);
            let y = steady(&y, 2.0, fs);
            let mean = y.iter().map(|&x| f64::from(x)).sum::<f64>() / y.len() as f64;
            let power = (y.iter())
                .map(|&x| (f64::from(x) - mean).powi(2))
                .sum::<f64>()
                / y.len() as f64;
            let rms = power.sqrt() * VCA_GAIN_V / DRY_GAIN;
            assert!((rms / 1.696 - 1.0).abs() < 0.01, "{fs} Hz: {rms}");
        }
    }

    #[test]
    fn hpf_corners_are_249_548_and_1166_hz() {
        for fs in RATES {
            for (position, corner_hz) in [(1, 249.0), (2, 548.0), (3, 1166.0)] {
                let gain = |hz: f64| {
                    let mut hpf = Hpf::new(position, fs);
                    sine_gain(|x| hpf.tick(x), hz, fs, 0.2)
                };
                let half_power = 0.5_f64.sqrt();
                assert!(
                    (gain(0.99 * corner_hz) < half_power) && (gain(1.01 * corner_hz) > half_power),
                    "{fs} Hz, position {position}"
                );
            }
            let mut wire = Hpf::new(0, fs);
            assert_eq!(wire.tick(0.25), 0.25);
        }
    }

    #[test]
    fn c7s_saw_at_a_20_khz_corner_and_resonance_0_8_aliases_at_most_80_db_down() {
        let freq = 0.3 + (20e3 / F_248_HZ).log2() / FREQ_OCTAVES;
        let params = [(VCF_FREQ, freq as f32), (VCF_RES, 0.8)];
        for fs in RATES {
            let hz = MASTER_HZ / divisor(96, 1.0);
            let y = held(&params, 96, 1.01 + 65536.0 / fs, fs);
            let alias = alias_db(steady(&y, 1.0, fs), hz, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    /// `tick`'s output for a sine of 1 at `hz` from rest over the second half of `seconds`: its
    /// complex amplitude against the sine and the energy left after it, in dB under the output's.
    fn sine_fit(
        mut tick: impl FnMut(f64) -> f64,
        hz: f64,
        rate: f64,
        seconds: f64,
    ) -> (Complex64, f64) {
        let len = (seconds * rate) as usize;
        let phase = |n: usize| 2.0 * PI * hz * n as f64 / rate;
        let y: Vec<f64> = (0..len).map(|n| tick(phase(n).sin())).collect();
        let half = len / 2..len;
        let sum: Complex64 = half
            .clone()
            .map(|n| y[n] * Complex64::from_polar(1.0, -phase(n)))
            .sum();
        let z = Complex64::new(0.0, 2.0) * sum / half.len() as f64;
        let (rest, all) = half.fold((0.0, 0.0), |(rest, all), n| {
            let fit = (z * Complex64::from_polar(1.0, phase(n))).im;
            (rest + (y[n] - fit).powi(2), all + y[n].powi(2))
        });
        (z, 10.0 * (rest / all).log10())
    }

    /// `Σ r / (s − p)` over the fractions and their conjugates.
    fn fractions_at(fractions: &[(Complex64, Complex64); 3], s: Complex64) -> Complex64 {
        (fractions.iter().zip(PAIR_WEIGHT))
            .map(|(&(r, p), weight)| {
                let h = r / (s - p);
                if weight > 1.0 {
                    h + (r.conj() / (s - p.conj()))
                } else {
                    h
                }
            })
            .sum()
    }

    #[test]
    fn the_bbd_path_at_a_held_delay_is_the_formula_and_its_spurs_at_1_66_ms_stay_75_db_down() {
        for fs in RATES {
            // the spurs' bound at the shortest delay only
            for (delay_s, spurs_bound_db) in [(1.66e-3, -75.0), (3.5e-3, 0.0), (5.35e-3, 0.0)] {
                let clock_hz = BBD_STAGES / (2.0 * delay_s);
                for hz in [100.0, 1000.0, 5000.0, 10000.0] {
                    let mut bbd = Bbd::new(fs);
                    let (z, spurs_db) = sine_fit(|x| bbd.tick(x, delay_s * fs), hz, fs, 0.5);
                    let s = Complex64::new(0.0, 2.0 * PI * hz);
                    let sinc = (PI * hz / clock_hz).sin() / (PI * hz / clock_hz);
                    let formula = BBD_GAIN
                        * sinc
                        * (-s * delay_s).exp()
                        * fractions_at(&BBD_IN, s)
                        * fractions_at(&BBD_OUT, s);
                    let ratio = z / formula;
                    let (db, degrees) = (20.0 * ratio.norm().log10(), ratio.arg().to_degrees());
                    assert!(
                        (db.abs() < 0.05) && (degrees.abs() < 0.1),
                        "{fs} Hz, {delay_s} s, {hz} Hz: {db} dB, {degrees}°"
                    );
                    assert!(
                        spurs_db <= spurs_bound_db,
                        "{fs} Hz, {delay_s} s, {hz} Hz: {spurs_db} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn the_chorus_lfo_runs_at_its_three_rates_and_i_ii_swings_1_70_vpp() {
        for fs in RATES {
            for (mode, hz, vpp) in [(1, 0.513, 20.0), (2, 0.863, 20.0), (3, 9.75, 1.70)] {
                let mut chorus = Chorus::new(mode, fs);
                let l: Vec<f32> = (0..(20.0 * fs) as usize)
                    .map(|_| chorus.lfo(mode) as f32)
                    .skip((5.0 * fs) as usize)
                    .collect();
                let rate = period_frequency(&l, fs).expect("swings");
                assert!(
                    (rate / hz - 1.0).abs() < 0.001,
                    "{fs} Hz, mode {mode}: {rate}"
                );
                let top = l.iter().fold(f32::MIN, |a, &b| a.max(b));
                let bottom = l.iter().fold(f32::MAX, |a, &b| a.min(b));
                let pp = 10.0 * f64::from(top - bottom);
                assert!(
                    (pp / vpp - 1.0).abs() < 0.01,
                    "{fs} Hz, mode {mode}: {pp} Vpp"
                );
            }
        }
    }

    #[test]
    fn the_left_and_right_delays_sum_to_7_01_ms_at_every_sample() {
        let mut chorus = Chorus::new(1, 44100.0);
        for n in 0..100_000 {
            let [left, right] = delays_s(chorus.lfo(n / 25_000));
            assert!(
                (left + right - 7.01e-3).abs() < 1e-15,
                "{n}: {left} + {right}"
            );
            assert!(
                (1.66e-3 - 1e-15..=5.35e-3 + 1e-15).contains(&left),
                "{n}: {left}"
            );
        }
    }

    #[test]
    fn chorus_off_gives_2_128_x_on_both_outputs_and_its_fade_reaches_1_percent_in_101_ms() {
        assert!((DRY_GAIN - 2.128).abs() < 0.0005);
        for fs in RATES {
            let mut off = Chorus::new(0, fs);
            for n in 0..(0.5 * fs) as usize {
                let x = (2.0 * PI * 440.0 * n as f64 / fs).sin();
                assert_eq!(off.tick(x, 0), [DRY_GAIN * x; 2], "{fs} Hz, {n}");
            }
            let mut on = Chorus::new(2, fs);
            let at_1_percent = (1..fs as u32)
                .find(|_| {
                    on.tick(0.0, 0);
                    on.fade <= 0.01
                })
                .map(f64::from)
                .expect("fades")
                / fs;
            assert!(
                (0.101..0.102).contains(&at_1_percent),
                "{fs} Hz: {at_1_percent} s"
            );
        }
    }

    #[test]
    fn no_nan_in_the_chorus_with_a_mode_change_every_sample_and_the_delay_jumping_end_to_end() {
        for fs in RATES {
            let mut chorus = Chorus::new(0, fs);
            let mut bbd = Bbd::new(fs);
            for n in 0..fs as usize {
                let x = (2.0 * PI * 5000.0 * n as f64 / fs).sin();
                let ends = [1.66e-3, 5.35e-3][n % 2] * fs;
                let y = bbd.tick(x, ends);
                let [left, right] = chorus.tick(x, n % 4);
                assert!(
                    [y, left, right].iter().all(|y| y.abs() < 15.85),
                    "{fs} Hz, {n}: {y}, {left}, {right}"
                );
            }
        }
    }
}
