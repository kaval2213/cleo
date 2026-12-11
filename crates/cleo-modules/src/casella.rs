//! Casella: a monophonic synthesizer whose voice is a circuit model: the keyboard's current
//! source into its key chain, whose lowest key sounds with a trigger at every key struck and whose
//! CV holds after the last key; PORTAMENTO's RC on that CV, 1 V an octave, then the pitch bend;
//! three rising ramp cores behind exponential converters whose inputs are currents into one node,
//! VCO 1's saw and square, VCO 2's saw, pulse with PULSE WIDTH and PWM, triangle and the sine a
//! square-law pair rounds from it, VCO 3's saw and pulse; the cross modulation of VCO 2's sine and
//! VCO 1's square through the FM inputs' normals; the clipped noise, its low-frequency filter,
//! COLOR and LEVEL; the ring modulator's two-quadrant multipliers with their couplings; the ADSR
//! with its latch and SUSTAIN's charge sharing, the AR; the VCA's linear and exponential gain on a
//! differential pair; the 4072 low pass behind its five audio sliders, RESONANCE through R161 and
//! C62, its cutoff an octave a volt; the 4015's sample and hold on the noise through LEVEL, clocked
//! by the internal clock's ramp; S8 gating the envelopes from the keyboard or the clock; the mixer
//! of the VCF and the VCA. The parts are the ARP 2600 service manual's (models
//! 2600–2606, September 1977: boards 1, 2, 2-1, 3, 4, 5 and 5-1, section 5.1's 4072 wiring, the
//! 3604P keyboard's corrected schematic SMC-003) and ARP's module drawings (the 4027-1,
//! AP 4027-01E; the 4014; the 4019; the 4020; the 4022; the 4072 as Joachim Verghese redrew it;
//! the 4015 as Tonus drew it, B-4015 rev. D).

use crate::circuit::{
    HeldKeys, Oversampled, Ramp, VT_25C, comparator_edges, high_pass, loaded, passes, taper_a,
};
use crate::rodomonte::{NOTES, RodomontePattern, STEPS};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::{Arp4072, Arp4072Parts, BlepEdges, BlepTable, Noise, Oversampler, math, time};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{LN_2, LN_10, PI};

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

/// INITIAL FREQ: 65.406 Hz at the low C with FINE TUNE at 0.
const INITIAL_FREQ_DEFAULT: f32 = 0.3198;

const fn initial_freq(id: &'static str) -> ParamDesc {
    ParamDesc {
        unit: Some(Unit::Hz),
        shown: Some(|p| (F_ZERO * initial_octaves(f64::from(p), R43).exp2()) as f32),
        ..position(id, "casella-initial-freq", INITIAL_FREQ_DEFAULT)
    }
}

const fn fine_tune(id: &'static str) -> ParamDesc {
    ParamDesc {
        unit: Some(Unit::Cents),
        shown: Some(|p| (1200.0 * initial_octaves(f64::from(p), R44)) as f32),
        ..position(id, "casella-fine-tune", 0.0)
    }
}

const fn range(id: &'static str) -> ParamDesc {
    switch(
        id,
        "casella-range",
        &["casella-range-audio", "casella-range-lf"],
        0.0,
    )
}

const fn pulse_width(id: &'static str) -> ParamDesc {
    ParamDesc {
        unit: Some(Unit::Percent),
        shown: Some(|p| (100.0 * pulse_share(f64::from(p))) as f32),
        ..position(id, "casella-pulse-width", 0.5)
    }
}

/// An envelope slider shown as its time in seconds by `seconds`.
const fn envelope_time(
    id: &'static str,
    name: &'static str,
    default: f32,
    seconds: fn(f32) -> f32,
) -> ParamDesc {
    ParamDesc {
        unit: Some(Unit::Ms),
        shown: Some(seconds),
        ..position(id, name, default)
    }
}

pub(crate) static CASELLA: ModuleType = ModuleType {
    id: "casella",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * portamento_tau_s(p)) as f32),
            ..position("portamento", "casella-portamento", 0.0)
        },
        ParamDesc {
            steps: Steps::Count(2),
            unit: None,
            ..position("portamento-on", "casella-portamento-on", 0.0)
        },
        initial_freq("vco-1-initial-freq"),
        fine_tune("vco-1-fine-tune"),
        position("vco-1-fm-1", "casella-fm-1", 0.0),
        position("vco-1-fm-2", "casella-fm-2", 0.0),
        position("vco-1-fm-3", "casella-fm-3", 0.0),
        range("vco-1-range"),
        initial_freq("vco-2-initial-freq"),
        fine_tune("vco-2-fine-tune"),
        position("vco-2-fm-1", "casella-fm-1", 0.0),
        position("vco-2-fm-2", "casella-fm-2", 0.0),
        position("vco-2-fm-3", "casella-fm-3", 0.0),
        range("vco-2-range"),
        pulse_width("vco-2-pulse-width"),
        position("vco-2-pwm", "casella-pwm", 0.0),
        initial_freq("vco-3-initial-freq"),
        fine_tune("vco-3-fine-tune"),
        position("vco-3-fm-1", "casella-fm-1", 0.0),
        position("vco-3-fm-2", "casella-fm-2", 0.0),
        position("vco-3-fm-3", "casella-fm-3", 0.0),
        range("vco-3-range"),
        pulse_width("vco-3-pulse-width"),
        position("noise-color", "casella-noise-color", 1.0),
        position("noise-level", "casella-noise-level", 1.0),
        position("ring-x", "casella-ring-x", 1.0),
        position("ring-y", "casella-ring-y", 1.0),
        switch(
            "ring-coupling",
            "casella-ring-coupling",
            &["casella-ring-audio", "casella-ring-dc"],
            0.0,
        ),
        envelope_time("adsr-attack", "casella-attack", 0.0, |p| {
            (1000.0 * attack_span() * tau_s(R12, p, C_ADSR)) as f32
        }),
        envelope_time("adsr-decay", "casella-decay", 0.5, |p| {
            (1000.0 * tau_s(R_Q4, p, C_ADSR)) as f32
        }),
        position("adsr-sustain", "casella-sustain", 0.6),
        envelope_time("adsr-release", "casella-release", 0.3, |p| {
            (1000.0 * tau_s(R_Q3, p, C_ADSR)) as f32
        }),
        envelope_time("ar-attack", "casella-attack", 0.0, |p| {
            (1000.0 * tau_s(R_AR_SOURCE, p, C69)) as f32
        }),
        envelope_time("ar-release", "casella-release", 0.3, |p| {
            (1000.0 * tau_s(R_Q5, p, C69)) as f32
        }),
        position("vca-vcf", "casella-vca-vcf", 1.0),
        position("vca-ring", "casella-vca-ring", 0.0),
        position("vca-ar", "casella-vca-ar", 0.0),
        position("vca-adsr", "casella-vca-adsr", 1.0),
        position("vca-initial-gain", "casella-vca-initial-gain", 0.0),
        position("vcf-ring", "casella-vcf-ring", 0.0),
        position("vcf-square-1", "casella-vcf-square-1", 0.0),
        position("vcf-pulse-2", "casella-vcf-pulse-2", 0.0),
        position("vcf-saw-3", "casella-vcf-saw-3", 1.0),
        position("vcf-noise", "casella-vcf-noise", 0.0),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(|p| (POLE_AT_0_HZ * vcf_tune_octaves(f64::from(p), 0.5).exp2()) as f32),
            ..position("vcf-initial-freq", "casella-initial-freq", 1.0)
        },
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * vcf_tune_octaves(0.0, f64::from(p))) as f32),
            ..position("vcf-fine-tune", "casella-fine-tune", 0.5)
        },
        position("vcf-resonance", "casella-resonance", 0.0),
        position("vcf-adsr", "casella-vcf-adsr", 0.0),
        position("vcf-sine-2", "casella-vcf-sine-2", 0.0),
        position("sh-level", "casella-sh-level", 1.0),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(|p| clock_hz(f64::from(p)) as f32),
            ..position("clock-rate", "casella-clock-rate", 0.5)
        },
        switch(
            "gate-selector",
            "casella-gate-selector",
            &["casella-gate-keyboard", "casella-gate-eg-gate"],
            0.0,
        ),
        position("mixer-vcf", "casella-mixer-vcf", 0.0),
        position("mixer-vca", "casella-mixer-vca", 1.0),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const PORTAMENTO: usize = 0;
const PORTAMENTO_ON: usize = 1;
/// Each VCO's INITIAL FREQ; its FINE TUNE, three FM sliders and AUDIO / LF follow.
const INITIAL: [usize; 3] = [2, 8, 16];
const FINE: usize = 1;
const FM: usize = 2;
const RANGE: usize = 5;
const VCO2_PW: usize = 14;
const VCO2_PWM: usize = 15;
const VCO3_PW: usize = 22;
const NOISE_COLOR: usize = 23;
const NOISE_LEVEL: usize = 24;
const RING_X: usize = 25;
const RING_Y: usize = 26;
const RING_COUPLING: usize = 27;
const ADSR_ATTACK: usize = 28;
const ADSR_DECAY: usize = 29;
const ADSR_SUSTAIN: usize = 30;
const ADSR_RELEASE: usize = 31;
const AR_ATTACK: usize = 32;
const AR_RELEASE: usize = 33;
const VCA_VCF: usize = 34;
const VCA_RING: usize = 35;
const VCA_AR: usize = 36;
const VCA_ADSR: usize = 37;
const VCA_INITIAL_GAIN: usize = 38;
/// The VCF's five audio sliders: the ring modulator, VCO 1's square, VCO 2's pulse, VCO 3's saw,
/// the noise.
const VCF_MIX: usize = 39;
const VCF_INITIAL_FREQ: usize = 44;
const VCF_FINE_TUNE: usize = 45;
const VCF_RESONANCE: usize = 46;
const VCF_ADSR: usize = 47;
const VCF_SINE: usize = 48;
const SH_LEVEL: usize = 49;
const CLOCK_RATE: usize = 50;
/// S8: the envelopes' gate and trigger from the keyboard (0) or the clock (1).
const GATE_SELECTOR: usize = 51;
const MIXER_VCF: usize = 52;
const MIXER_VCA: usize = 53;
const PARAMS: usize = 54;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CasellaState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<RodomontePattern>,
}

impl Default for CasellaState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| CASELLA.params[i].default),
            patterns: vec![RodomontePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for CasellaState {
    fn module_type(&self) -> &'static ModuleType {
        &CASELLA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Casella::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Casella(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Casella(RodomontePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Casella(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const V_RAIL: f64 = 15.0;
/// An LM301's output on ±15 V ("check").
const V_SWING: f64 = 13.5;
const V_DIODE: f64 = 0.6;
/// The output's full scale.
const FULL_SCALE_V: f64 = 10.0;

// The keyboard: the chain trimmed to 1 V an octave, 0 V at the low C.
const KEY_LOW: u8 = 36;
const START_KEY: u8 = 60;
/// The pitch bend's ±2 semitones on the CV after PORTAMENTO.
const BEND_V: f64 = 1.0 / 6.0;
/// A step's note sounds this long unless it links into the next.
const GATE_SIXTEENTHS: f64 = 0.5;

fn key_cv(key: u8) -> f64 {
    (f64::from(key) - f64::from(KEY_LOW)) / 12.0
}

// PORTAMENTO: 500k audio onto C6 ("check": taper and capacitor).
const PORTAMENTO_POT: f64 = 500e3;
const C6: f64 = 1e-6;

fn portamento_tau_s(p: f32) -> f64 {
    PORTAMENTO_POT * taper_a(f64::from(p)) * C6
}

// The 4027-1: each input a current into the converter's node, R56 and R60 trimmed so that every
// input resistance `R` gives `R_KBD / R` octaves a volt.
const R_KBD: f64 = 97e3;
/// Every slider at 0, AUDIO (R52 FREQ CAL).
const F_ZERO: f64 = 10.0;
/// LF: the owner's 1/333, the KBD CV's normal broken.
const LF_RATIO: f64 = 1.0 / 333.0;
/// INITIAL FREQ and FINE TUNE: 100k linear from +15 V through R43, R44.
const TUNE_POT: f64 = 100e3;
const R43: f64 = 150e3;
const R44: f64 = 3.3e6;
/// The FM sliders: 100k audio into R57, R58, R59 (VCO 2's R74–R76, VCO 3's R98, R100, R101).
const FM_POT: f64 = 100e3;
const R_FM: [f64; 3] = [100e3, 220e3, 470e3];

/// INITIAL FREQ (`r` R43) or FINE TUNE (R44) at `p`, in octaves.
fn initial_octaves(p: f64, r: f64) -> f64 {
    V_RAIL * p / (TUNE_POT * p * (1.0 - p) + r) * R_KBD
}

/// FM input `k`'s octaves a volt with its slider at `p`.
fn fm_octaves_per_v(p: f64, k: usize) -> f64 {
    let share = taper_a(p);
    share / (FM_POT * share * (1.0 - share) + R_FM[k]) * R_KBD
}

// The waves: the cores' saws 0 to 10 V; the comparators through CR7 (CR14, CR8) onto R50 1k and
// R51 3.9k.
const SAW_V: f64 = 10.0;
const PULSE_V: f64 = (V_SWING - V_DIODE) * 3.9e3 / (1e3 + 3.9e3);
/// VCO 1's square: R18 trimmed for 50 %.
const SQUARE_SHARE: f64 = 0.5;
/// PULSE WIDTH's ends ("check").
const PW_LOW: f64 = 0.1;
const PW_HIGH: f64 = 0.9;
/// PWM: its 100k linear slider through R77 onto R134, A14 at 1 + R111 / R110.
const PWM_POT: f64 = 100e3;
const R77: f64 = 120e3;
const R134: f64 = 180e3;
const A14_GAIN: f64 = 1.0 + 121e3 / 143e3;
const TRI_V: f64 = 5.0;
const SINE_V: f64 = 5.0;
/// Q3's drive at the triangle's peak (R121 PURITY), set for the least distortion.
const K_SINE: f64 = 1.10;
const SINE_OVERSAMPLE_LOG2: u32 = 1;

/// PULSE WIDTH at `p`: the share of the period the pulse is high, PWM at 0 V.
fn pulse_share(p: f64) -> f64 {
    PW_LOW + (PW_HIGH - PW_LOW) * p
}

/// PWM's share of the period a volt with its slider at `p`.
fn pwm_share_per_v(p: f64) -> f64 {
    A14_GAIN * p * R134 / (PWM_POT * p * (1.0 - p) + R77 + R134) / SAW_V
}

fn triangle(phase: f64) -> f64 {
    TRI_V * (2.0 * (2.0 * phase - 1.0).abs() - 1.0)
}

/// A square-law pair's output share for its input over its full scale, flat beyond it.
fn jfet_pair(x: f64) -> f64 {
    let x = x.clamp(-1.0, 1.0);
    x * (2.0 - x * x).sqrt()
}

/// Q3 and A17: the triangle rounded at `k` times the pair's full scale, inverted.
fn sine_of(triangle_v: f64, k: f64) -> f64 {
    -SINE_V * jfet_pair(k * triangle_v / TRI_V) / jfet_pair(k.min(1.0))
}

// The noise: the 4022's Gaussian clipped at the rails' "+20 V.P.P." ("check": σ); A35's C90
// into R326 and R327 with C92; COLOR (100k linear) loaded by LEVEL (100k audio) into A36.
const NOISE_SIGMA_V: f64 = 5.0;
const NOISE_CLIP_V: f64 = 10.0;
const NOISE_SEED: u32 = 7;
const LF_HIGH_PASS_HZ: f64 = 1.0 / (2.0 * PI * 270e3 * 0.02e-6);
const LF_LOW_PASS_HZ: f64 = 1.0 / (2.0 * PI * 5.6e6 * 2000e-12);
const LF_GAIN: f64 = -5.6e6 / 270e3;

// The ring modulator (board 1, the 4014): X through R29 (100k linear) and R30 onto R3 at the
// pairs' bases, Y through R31 (100k linear) and R32 into A1's virtual ground behind R13; out
// `x y / 5` (R35 trimmed). AUDIO couples each through two 10 µF back to back.
const RING_POT: f64 = 100e3;
const R30: f64 = 47e3;
const R32: f64 = 18e3;
const RING_BASE_OHMS: f64 = 220.0;
const RING_COUPLING_F: f64 = 5e-6;
/// The pairs' tanh in X's volts: `2 V_T` at the bases, R30 onto R3 dividing.
const RING_X_SCALE_V: f64 = 2.0 * VT_25C * (R30 + RING_BASE_OHMS) / RING_BASE_OHMS;
const RING_OVERSAMPLE_LOG2: u32 = 1;

// The ADSR (the 4020): Q6 saturated through CR6, R12 and ATTACK charges C1 + C2, A1 at
// 1 + R8 / R7 gives the output and Q5 drops the latch at 10 V; Q4 and DECAY share the charge with
// C68, which SUSTAIN holds from +10 V through Q6's emitter, R183 and R184; Q3 and RELEASE discharge
// it ("check": Q4's and Q3's on resistances).
const C_ADSR: f64 = 2e-6;
const ADSR_GAIN: f64 = 2.0;
const ADSR_PEAK_V: f64 = 10.0;
const V_ATTACK: f64 = V_RAIL - 0.2 - V_DIODE;
const R12: f64 = 1e3;
const R_Q4: f64 = 300.0;
const R_Q3: f64 = 100.0;
/// ATTACK, DECAY, RELEASE and the AR's two: 1M audio.
const ENVELOPE_POT: f64 = 1e6;
/// SUSTAIN's source ("check": R181's arrow unlabelled).
const V_REF: f64 = 10.0;
const R183: f64 = 9.1e3;
const R184: f64 = 10e3;
const C68: f64 = 10e-6;
// The AR (board 4): the gate through R172 and R173 with CR25, ATTACK onto C69, A20 toward 10 V;
// Q5 and RELEASE discharge it.
const C69: f64 = 1e-6;
const R_AR_SOURCE: f64 = 6.8e3 * 3.9e3 / (6.8e3 + 3.9e3);
const R_Q5: f64 = 300.0;
const AR_PEAK_V: f64 = 10.0;

/// An envelope's time constant through `fixed_ohms` and its slider at `p` onto `farads`.
fn tau_s(fixed_ohms: f64, p: f32, farads: f64) -> f64 {
    (fixed_ohms + ENVELOPE_POT * taper_a(f64::from(p))) * farads
}

/// The ADSR's attack from 0 to the peak in time constants.
fn attack_span() -> f64 {
    (V_ATTACK / (V_ATTACK - ADSR_PEAK_V / ADSR_GAIN)).ln()
}

/// C68's rest for SUSTAIN at `p`: its wiper less Q6's base-emitter drop, through R183 onto R184.
fn sustain_v(p: f64) -> f64 {
    (V_REF * p - V_DIODE).max(0.0) * R184 / (R183 + R184)
}

// The VCA (the 4019 and board 4): the audio inputs through R185, R186 (100k audio), R189, R190,
// R20 (R16) onto R21 (R17) at the pair's bases; the linear current from the AR through R187
// (100k linear) and R191 and from INITIAL GAIN (100k linear from +15 V) through R197, unity at
// 100 µA (R196 trimmed); the ADSR through R188 (100k linear) and R192 into the exponential
// converter, 10 dB a volt, 0 dB at 10 V.
const VCA_POT: f64 = 100e3;
const VCA_INPUT_OHMS: f64 = 100e3 + 1e3 + 220.0;
const VCA_SCALE_V: f64 = 2.0 * VT_25C * VCA_INPUT_OHMS / 220.0;
const R191: f64 = 100e3;
const R192: f64 = 54.9e3;
const R197: f64 = 150e3;
const UNITY_A: f64 = 100e-6;

// The VCF (board 3, the 4072 as section 5.1 wires it): the five audio sliders (100k audio) through
// R148–R152 onto pin 1's R35; RESONANCE (R160, linear from pin 5) through R161 with C62 across it
// into pin 2's R36 ("check": C62's 50 pF); pin 3 summing INITIAL FREQ (100k linear from +15 V)
// through R159, FINE TUNE (100k linear across ±15 V) through R157, the KBD CV through R145 and R153
// trimmed for 1 V an octave, the ADSR's and VCO 2's sine's sliders (100k linear) through R154,
// R155. Inside, each stage's pair sits on R3 (R4, …) to the bus and takes its own and the stage
// before's outputs through R1 (R21, …); Z2B takes `v_4` out at R42 / R41.
const R_STAGE_LOAD: f64 = 220.0;
const R_STAGE: f64 = 12.1e3;
const STAGE_WEIGHT: f64 = 1.0 / (1.0 / R_STAGE_LOAD + 2.0 / R_STAGE) / R_STAGE;
const FIRST_WEIGHT: f64 = 1.0 / (1.0 / R_STAGE_LOAD + 1.0 / R_STAGE) / R_STAGE;
/// Q9's and Q10's collectors into Q1's and Q2's bases: their loads' mean.
const R_Q: f64 = f64::midpoint(
    R_STAGE_LOAD * R_STAGE / (R_STAGE_LOAD + R_STAGE),
    R_STAGE_LOAD,
);
const VCF_OUTPUT_GAIN: f64 = 100e3 / 13e3;
const R35: f64 = 220.0;
const R36: f64 = 2.2e3;
const R148: f64 = 100e3;
const VCF_MIX_POT: f64 = 100e3;
const VCF_INPUTS: usize = 5;
/// One audio slider at 1's share at pin 1, every branch loading the node.
const PIN1_SHARE: f64 = 1.0 / R148 / (1.0 / R35 + VCF_INPUTS as f64 / R148);
/// R163 GAIN trimmed for unity from one audio slider at its top, RESONANCE at 0.
const TAIL_A: f64 = 2.0 * VT_25C * FIRST_WEIGHT / (R_Q * VCF_OUTPUT_GAIN * PIN1_SHARE);
const VCF_PARTS: Arp4072Parts = Arp4072Parts {
    weight: STAGE_WEIGHT,
    first_weight: FIRST_WEIGHT,
    tail_a: TAIL_A,
    r_q: R_Q,
    output_gain: VCF_OUTPUT_GAIN,
    swing_v: V_SWING,
    r28: 1.87e3,
};
const R160: f64 = 100e3;
const R161: f64 = 150e3;
const C62: f64 = 50e-12;
const R157: f64 = 3.3e6;
const R159: f64 = 150e3;
const R154: f64 = 100e3;
/// R164: the oscillation at RESONANCE 1 at 10 Hz with INITIAL FREQ 0 and FINE TUNE at its middle,
/// where it runs at `OSC_RATIO` of the stages' pole (the model's).
const OSC_RATIO: f64 = 0.9201;
const POLE_AT_0_HZ: f64 = 10.0 / OSC_RATIO;
const VCF_OVERSAMPLE_LOG2: u32 = 2;
const VCF_SEED: u32 = 3;

// The S/H (the 4015): the noise through R325 and R321 onto C86, LEVEL (100k linear) into R1 + R2
// at pin 1, which pin 5 repeats.
const R_NOISE_SH: f64 = 1e3 + 22e3;
const C86: f64 = 0.002e-6;
const SH_POT: f64 = 100e3;
const R_4015: f64 = 61.9e3 + 30.1e3;

/// LEVEL at `p`: pin 1's share of A36's volts at DC, and C86's time constant.
fn sh_input(p: f64) -> (f64, f64) {
    let r_down = SH_POT * p;
    let r_low = r_down * R_4015 / (r_down + R_4015);
    let r_load = SH_POT - r_down + r_low;
    let share = r_low / (R_NOISE_SH + r_load);
    (share, C86 * R_NOISE_SH * r_load / (R_NOISE_SH + r_load))
}

// The internal clock: CLOCK RATE (100k linear from +15 V) through CR51 and R378 into Q44's
// emitter, R379 from +15 V beside it; Q44 charges C115 until Q45, a UJT, empties it.
const CLOCK_POT: f64 = 100e3;
const R378: f64 = 33e3;
const R379: f64 = 12e6;
const C115: f64 = 1.5e-6;
/// The owner's "approximately .2Hz to 100Hz".
const CLOCK_RANGE_HZ: [f64; 2] = [0.2, 100.0];

fn clock_amperes(p: f64) -> f64 {
    let wiper_ohms = CLOCK_POT * p * (1.0 - p);
    (V_RAIL * p - 2.0 * V_DIODE).max(0.0) / (R378 + wiper_ohms) + (V_RAIL - V_DIODE) / R379
}

/// C115's ramp between the UJT's valley and peak, which are not drawn: fitted so that the
/// slider's ends straddle the owner's range geometrically ("check").
fn clock_ramp_v() -> f64 {
    let [low, high] = CLOCK_RANGE_HZ;
    (clock_amperes(0.0) * clock_amperes(1.0) / (low * high)).sqrt() / C115
}

fn clock_hz(p: f64) -> f64 {
    clock_amperes(p) / (C115 * clock_ramp_v())
}

// The mixer (A25): the VCF through R45 and the VCA through R199, each through its 100k audio
// slider and R202 (R203) into the virtual ground, R258 back.
const R_MIX_SOURCE: f64 = 1e3;
const MIX_POT: f64 = 100e3;
const R_MIX: f64 = 100e3;
const R258: f64 = 47e3;

/// A mixer slider at `p`: the output's volts a volt of its source, inverted.
fn mixer_gain(p: f64) -> f64 {
    let share = taper_a(p);
    let divider = MIX_POT / (R_MIX_SOURCE + MIX_POT);
    let wiper_ohms = (R_MIX_SOURCE + MIX_POT * (1.0 - share)) * share * divider;
    -R258 * share * divider / (wiper_ohms + R_MIX)
}

/// INITIAL FREQ at `initial` and FINE TUNE at `fine` (0.5 its middle), in octaves at pin 3.
fn vcf_tune_octaves(initial: f64, fine: f64) -> f64 {
    let wiper_ohms = |p: f64| TUNE_POT * p * (1.0 - p);
    let amps = V_RAIL * initial / (wiper_ohms(initial) + R159)
        + V_RAIL * (2.0 * fine - 1.0) / (wiper_ohms(fine) + R157);
    amps * VCF_PARTS.octaves_per_amp()
}

/// The parameters' values as the circuit uses them.
#[derive(PartialEq)]
struct Controls {
    glide_factor: f64,
    portamento_on: bool,
    /// Each VCO's INITIAL FREQ and FINE TUNE in octaves.
    octaves: [f64; 3],
    /// Each VCO's FM inputs' octaves a volt.
    fm_per_v: [[f64; 3]; 3],
    lf: [bool; 3],
    /// VCO 2's and VCO 3's PULSE WIDTH as shares of the period.
    pw: [f64; 2],
    pwm_per_v: f64,
    color: f64,
    /// LEVEL with COLOR's wiper loading it.
    noise_gain: f64,
    /// X's and Y's shares through their sliders, and their couplings' poles.
    ring_shares: [f64; 2],
    ring_poles: [f64; 2],
    ring_dc: bool,
    /// The ADSR's factors a sample: the attack, the decay's charge sharing, the release, C68
    /// toward SUSTAIN.
    adsr_factors: [f64; 4],
    /// C68's rest.
    sustain_v: f64,
    /// The AR's attack and release factors a sample.
    ar_factors: [f64; 2],
    /// The audio inputs' shares, `+` and `−`.
    vca_shares: [f64; 2],
    /// The linear current's amperes a volt of the AR and from INITIAL GAIN.
    vca_amperes_per_ar_v: f64,
    vca_initial_a: f64,
    /// The ADSR's share into the exponential converter.
    vca_exp_share: f64,
    /// Each VCF audio input's share at pin 1.
    vcf_shares: [f64; VCF_INPUTS],
    /// INITIAL FREQ and FINE TUNE in octaves; the ADSR's and VCO 2's sine's octaves a volt.
    vcf_octaves: f64,
    vcf_per_v: [f64; 2],
    resonance: f64,
    /// LEVEL's share at pin 1 and C86's factor a sample.
    sh_share: f64,
    sh_factor: f64,
    clock_increment: f64,
    gate_from_clock: bool,
    /// The VCF's and the VCA's gains into the output.
    mixer_gains: [f64; 2],
}

impl Controls {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let at = |index: usize| f64::from(params[index]);
        let color = at(NOISE_COLOR);
        Self {
            glide_factor: time::one_pole_factor(portamento_tau_s(params[PORTAMENTO]), fs),
            portamento_on: params[PORTAMENTO_ON] >= 0.5,
            octaves: INITIAL
                .map(|i| initial_octaves(at(i), R43) + initial_octaves(at(i + FINE), R44)),
            fm_per_v: INITIAL.map(|i| std::array::from_fn(|k| fm_octaves_per_v(at(i + FM + k), k))),
            lf: INITIAL.map(|i| params[i + RANGE] >= 0.5),
            pw: [VCO2_PW, VCO3_PW].map(|i| pulse_share(at(i))),
            pwm_per_v: pwm_share_per_v(at(VCO2_PWM)),
            color,
            noise_gain: taper_a(at(NOISE_LEVEL)) / (1.0 + color * (1.0 - color)),
            ring_shares: [(RING_X, R30), (RING_Y, R32)]
                .map(|(i, r)| loaded(at(i), RING_POT, r + RING_BASE_OHMS)),
            ring_poles: [(RING_X, R30), (RING_Y, R32)].map(|(i, r)| {
                let wiper_ohms = RING_POT * at(i) * (1.0 - at(i));
                let tau = RING_COUPLING_F * (r + RING_BASE_OHMS + wiper_ohms);
                time::decay_multiplier(tau, fs)
            }),
            ring_dc: params[RING_COUPLING] >= 0.5,
            adsr_factors: [
                tau_s(R12, params[ADSR_ATTACK], C_ADSR),
                // C1 + C2 and C68 in series through Q4 and DECAY
                tau_s(R_Q4, params[ADSR_DECAY], C_ADSR) * C68 / (C_ADSR + C68),
                tau_s(R_Q3, params[ADSR_RELEASE], C_ADSR),
                R183 * R184 / (R183 + R184) * C68,
            ]
            .map(|tau| time::one_pole_factor(tau, fs)),
            sustain_v: sustain_v(at(ADSR_SUSTAIN)),
            ar_factors: [
                tau_s(R_AR_SOURCE, params[AR_ATTACK], C69),
                tau_s(R_Q5, params[AR_RELEASE], C69),
            ]
            .map(|tau| time::one_pole_factor(tau, fs)),
            vca_shares: [VCA_VCF, VCA_RING]
                .map(|i| loaded(taper_a(at(i)), VCA_POT, VCA_INPUT_OHMS)),
            vca_amperes_per_ar_v: loaded(at(VCA_AR), VCA_POT, R191) / R191,
            vca_initial_a: V_RAIL * loaded(at(VCA_INITIAL_GAIN), VCA_POT, R197) / R197,
            vca_exp_share: loaded(at(VCA_ADSR), VCA_POT, R192),
            vcf_shares: {
                let tapers: [f64; VCF_INPUTS] = std::array::from_fn(|k| taper_a(at(VCF_MIX + k)));
                let ohms = tapers.map(|t| VCF_MIX_POT * t * (1.0 - t) + R148);
                let conductance = 1.0 / R35 + ohms.iter().map(|r| 1.0 / r).sum::<f64>();
                std::array::from_fn(|k| tapers[k] / ohms[k] / conductance)
            },
            vcf_octaves: vcf_tune_octaves(at(VCF_INITIAL_FREQ), at(VCF_FINE_TUNE)),
            vcf_per_v: [VCF_ADSR, VCF_SINE]
                .map(|i| loaded(at(i), TUNE_POT, R154) / R154 * VCF_PARTS.octaves_per_amp()),
            resonance: at(VCF_RESONANCE),
            sh_share: sh_input(at(SH_LEVEL)).0,
            sh_factor: time::one_pole_factor(sh_input(at(SH_LEVEL)).1, fs),
            clock_increment: clock_hz(at(CLOCK_RATE)) / fs,
            gate_from_clock: params[GATE_SELECTOR] >= 0.5,
            mixer_gains: [MIXER_VCF, MIXER_VCA].map(|i| mixer_gain(at(i))),
        }
    }

    /// The stages' pole for the KBD CV at `kbd_v`, the ADSR at `adsr_v` and VCO 2's sine at
    /// `sine_v`.
    fn vcf_pole_hz(&self, kbd_v: f64, adsr_v: f64, sine_v: f64) -> f64 {
        let [adsr, sine] = self.vcf_per_v;
        let octaves = self.vcf_octaves + kbd_v + adsr * adsr_v + sine * sine_v;
        POLE_AT_0_HZ * math::exp(LN_2 * octaves)
    }
}

/// The ADSR's and the AR's capacitors.
struct Envelopes {
    /// C1 + C2's volts, half the ADSR's output.
    c12: f64,
    c68: f64,
    /// Q8 and Q6 latched: the attack.
    latch: bool,
    c69: f64,
}

impl Envelopes {
    fn new(c: &Controls) -> Self {
        Self {
            c12: 0.0,
            c68: c.sustain_v,
            latch: false,
            c69: 0.0,
        }
    }

    /// The ADSR's and the AR's volts one sample on. A trigger with the gate high restarts the
    /// attack from where it stands; a gate without one goes toward SUSTAIN at DECAY's rate.
    fn tick(&mut self, gate: bool, trigger: bool, c: &Controls) -> (f64, f64) {
        let [attack, decay, release, sustain] = c.adsr_factors;
        if gate {
            self.latch |= trigger;
            if self.latch {
                self.c12 += (V_ATTACK - self.c12) * attack;
                if ADSR_GAIN * self.c12 >= ADSR_PEAK_V {
                    self.c12 = ADSR_PEAK_V / ADSR_GAIN;
                    self.latch = false;
                }
            } else {
                // the charge moved between C1 + C2 and C68
                let charge = (self.c12 - self.c68) * decay * C_ADSR * C68 / (C_ADSR + C68);
                self.c12 -= charge / C_ADSR;
                self.c68 += charge / C68;
            }
        } else {
            self.latch = false;
            self.c12 -= self.c12 * release;
        }
        self.c68 += (c.sustain_v - self.c68) * sustain;
        let [ar_attack, ar_release] = c.ar_factors;
        self.c69 += if gate {
            (AR_PEAK_V - self.c69) * ar_attack
        } else {
            -self.c69 * ar_release
        };
        (ADSR_GAIN * self.c12, self.c69)
    }
}

/// The 4014's couplings and its product at twice the rate.
struct RingModulator {
    couplings: [(f64, f64); 2],
    product: Oversampled<2>,
}

impl RingModulator {
    fn new(fs: f64) -> Self {
        Self {
            couplings: [(0.0, 0.0); 2],
            product: Oversampled::times(RING_OVERSAMPLE_LOG2, fs),
        }
    }

    /// The output in volts for X at `x_v` and Y at `y_v`.
    fn tick(&mut self, x_v: f64, y_v: f64, c: &Controls) -> f64 {
        let mut inputs = [x_v, y_v];
        for ((v, share), (state, pole)) in
            (inputs.iter_mut().zip(c.ring_shares)).zip(self.couplings.iter_mut().zip(c.ring_poles))
        {
            // the couplings charge in DC too, so AUDIO takes over from where they stand
            let coupled = high_pass(state, pole, *v * share);
            *v = if c.ring_dc { *v * share } else { coupled };
        }
        let product = self.product.tick(inputs, |[x, y]| {
            RING_X_SCALE_V * math::tanh(x / RING_X_SCALE_V) * y / 5.0
        });
        f64::from(product)
    }
}

/// The VCA's output for its audio inputs at `plus_v` and `minus_v`, the ADSR at `adsr_v` and the
/// AR at `ar_v`.
fn vca(plus_v: f64, minus_v: f64, adsr_v: f64, ar_v: f64, c: &Controls) -> f64 {
    let linear_a = c.vca_amperes_per_ar_v * ar_v + c.vca_initial_a;
    let exponential_db = 10.0 * (c.vca_exp_share * adsr_v - 10.0);
    let gain = linear_a.max(0.0) / UNITY_A + math::exp(exponential_db / 20.0 * LN_10);
    let v = c.vca_shares[0] * plus_v - c.vca_shares[1] * minus_v;
    gain * VCA_SCALE_V * math::tanh(v / VCA_SCALE_V)
}

/// The 4072 with RESONANCE's wiper through R161 ∥ C62 into pin 2, at the circuit's rate.
struct Resonant {
    chip: Arp4072,
    /// C62's volts and its current, the trapezoid's history.
    c62: (f64, f64),
    /// Half a step over C62.
    half_step_per_c62: f64,
}

impl Resonant {
    fn new(rate: f64) -> Self {
        Self {
            chip: Arp4072::new(VCF_PARTS, rate, VCF_SEED),
            c62: (0.0, 0.0),
            half_step_per_c62: 1.0 / (2.0 * rate * C62),
        }
    }

    /// The output for pin 1 at `pin1_v`, the stages' pole at `pole_hz` and RESONANCE at `p`.
    /// Within the step pin 2 is affine in `v_4`: C62's trapezoid solved for the wiper's volts.
    fn tick(&mut self, pin1_v: f64, pole_hz: f64, p: f64) -> f64 {
        let h = self.half_step_per_c62;
        let (c62_v, c62_a) = self.c62;
        let r_s = R36 + R160 * p * (1.0 - p);
        let d = 1.0 + h * (1.0 / r_s + 1.0 / R161);
        // C62's volts at the step's end: `rest` plus `per_wiper` times the wiper's
        let rest = (c62_v + h * c62_a) / d;
        let per_wiper = h / (r_s * d);
        let wiper_per_v4 = p * VCF_OUTPUT_GAIN;
        let out = self.chip.tick(
            pole_hz,
            pin1_v,
            R36 / r_s * (1.0 - per_wiper) * wiper_per_v4,
            -R36 / r_s * rest,
        );
        let wiper_v = wiper_per_v4 * self.chip.stages()[3];
        let c62_v = rest + per_wiper * wiper_v;
        self.c62 = (c62_v, (wiper_v - c62_v) / r_s - c62_v / R161);
        out
    }
}

/// The VCF at four times the rate.
struct Vcf {
    oversampled: Oversampled<1>,
    resonant: Resonant,
}

impl Vcf {
    fn new(fs: f64) -> Self {
        let oversampled = Oversampled::times(VCF_OVERSAMPLE_LOG2, fs);
        let rate = oversampled.rate(fs);
        Self {
            oversampled,
            resonant: Resonant::new(rate),
        }
    }

    /// The output for pin 1 at `pin1_v`, the pole and RESONANCE held over the frames.
    fn tick(&mut self, pin1_v: f64, pole_hz: f64, resonance: f64) -> f64 {
        let resonant = &mut self.resonant;
        let y = (self.oversampled).tick([pin1_v], |[x]| resonant.tick(x, pole_hz, resonance));
        f64::from(y)
    }
}

/// A42's square, high for C115's ramp's first half (R385 trimmed for 50 %), and C118's trigger at
/// each rise; free running from the module's start.
struct Clock {
    phase: f64,
    high: bool,
}

impl Clock {
    const START: Self = Self {
        phase: 0.0,
        high: false,
    };

    /// The square's state and its trigger at this sample, then one sample on.
    fn tick(&mut self, increment: f64) -> (bool, bool) {
        let high = self.phase < 0.5;
        let rises = high && !self.high;
        self.high = high;
        self.phase = (self.phase + increment).fract();
        (high, rises)
    }
}

/// C86 at the S/H's input and the 4015's C8.
struct SampleHold {
    c86: f32,
    held: f32,
}

impl SampleHold {
    const START: Self = Self {
        c86: 0.0,
        held: 0.0,
    };

    /// Pin 1's volts for A36 at `noise_v`, one sample on.
    fn input(&mut self, noise_v: f64, c: &Controls) -> f64 {
        let c86 = f64::from(self.c86);
        self.c86 = (c86 + (noise_v - c86) * c.sh_factor) as f32;
        f64::from(self.c86) * c.sh_share
    }

    /// Pin 5's volts: pin 1's at `pin1_v` taken at a trigger and held exactly (Q4's and Q7's
    /// leakage left out).
    fn hold(&mut self, pin1_v: f64, trigger: bool) -> f64 {
        if trigger {
            self.held = pin1_v.clamp(-V_SWING, V_SWING) as f32;
        }
        f64::from(self.held)
    }
}

/// The 4022 and A35, COLOR and LEVEL.
struct NoiseSource {
    uniform: Noise,
    high_pass: (f64, f64),
    low_pass: f64,
    high_pass_pole: f64,
    low_pass_factor: f64,
}

impl NoiseSource {
    fn new(fs: f64) -> Self {
        let tau = |hz: f64| 1.0 / (2.0 * PI * hz);
        Self {
            uniform: Noise::new(NOISE_SEED),
            high_pass: (0.0, 0.0),
            low_pass: 0.0,
            high_pass_pole: time::decay_multiplier(tau(LF_HIGH_PASS_HZ), fs),
            low_pass_factor: time::one_pole_factor(tau(LF_LOW_PASS_HZ), fs),
        }
    }

    /// The 4022's output in volts.
    fn white(&mut self) -> f64 {
        // shortcut: four uniforms' sum stands for a Gaussian, as Orrilo's, exact on every
        // platform; upgrade if a test needs its tails
        let sum: f64 = (self.uniform.by_ref().take(4)).map(f64::from).sum();
        (NOISE_SIGMA_V * 0.75_f64.sqrt() * sum).clamp(-NOISE_CLIP_V, NOISE_CLIP_V)
    }

    /// A36's output for the 4022 at `white_v`.
    fn tick(&mut self, white_v: f64, c: &Controls) -> f64 {
        let high = high_pass(&mut self.high_pass, self.high_pass_pole, white_v);
        self.low_pass += (high - self.low_pass) * self.low_pass_factor;
        (c.color * white_v + (1.0 - c.color) * LF_GAIN * self.low_pass) * c.noise_gain
    }
}

// The cores' waves, in their order.
const SAW1: usize = 0;
const SQUARE1: usize = 1;
const SAW2: usize = 2;
const TRIANGLE2: usize = 3;
const PULSE2: usize = 4;
const SAW3: usize = 5;
const PULSE3: usize = 6;
const WAVES: usize = 7;

/// The three rising cores and their waves, band limited by their edges' residuals.
struct Cores {
    phases: [f64; 3],
    edges: [BlepEdges; WAVES],
}

impl Cores {
    const REST: Self = Self {
        phases: [0.0; 3],
        edges: [const { BlepEdges::new() }; WAVES],
    };

    /// VCO 2's sine and VCO 1's square from where the cores stand, unlimited: the cross
    /// modulation's modulators.
    fn naive_modulators(&self) -> (f64, f64) {
        let [one, two, _] = self.phases;
        let square = if one < SQUARE_SHARE { PULSE_V } else { 0.0 };
        (sine_of(triangle(two), K_SINE), square)
    }

    /// The waves in volts one sample on, `cleo_dsp`'s `LATENCY` late: `increments` the cores',
    /// `[pw2, pw3]` the pulses' shares.
    // shortcut: a moved threshold (PULSE WIDTH, PWM) changes the naive pulse without a residual;
    // add one if a take clicks.
    fn tick(
        &mut self,
        table: &BlepTable,
        increments: [f64; 3],
        [pw2, pw3]: [f64; 2],
    ) -> [f64; WAVES] {
        let phases = self.phases;
        let [pw2, pw3] = [pw2, pw3].map(|share| share.clamp(0.0, 1.0));
        let e = &mut self.edges;
        let add = |edges: &mut BlepEdges, t: f64, jump: f64, slope: f64| {
            edges.add(table, 1.0 - t, jump as f32, slope as f32);
        };
        let pulse = |edges: &mut BlepEdges, vco: usize, at: f64| {
            for (t, rises) in comparator_edges(Ramp::Rising, phases[vco], increments[vco], at) {
                add(edges, t, if rises { PULSE_V } else { -PULSE_V }, 0.0);
            }
        };
        for (vco, wave) in [SAW1, SAW2, SAW3].into_iter().enumerate() {
            passes(phases[vco], increments[vco], 0.0, |t| {
                add(&mut e[wave], t, -SAW_V, 0.0);
            });
        }
        pulse(&mut e[SQUARE1], 0, SQUARE_SHARE);
        pulse(&mut e[PULSE2], 1, pw2);
        pulse(&mut e[PULSE3], 2, pw3);
        let corner = 8.0 * TRI_V * increments[1];
        passes(phases[1], increments[1], 0.5, |t| {
            add(&mut e[TRIANGLE2], t, 0.0, corner);
        });
        passes(phases[1], increments[1], 0.0, |t| {
            add(&mut e[TRIANGLE2], t, 0.0, -corner);
        });
        let p: [f64; 3] = std::array::from_fn(|vco| (phases[vco] + increments[vco]).fract());
        self.phases = p;
        let high = |phase: f64, at: f64| if phase < at { PULSE_V } else { 0.0 };
        let naive = [
            SAW_V * p[0],
            high(p[0], SQUARE_SHARE),
            SAW_V * p[1],
            triangle(p[1]),
            high(p[1], pw2),
            SAW_V * p[2],
            high(p[2], pw3),
        ];
        std::array::from_fn(|wave| f64::from(e[wave].push(naive[wave] as f32)))
    }
}

/// The triangle rounded into the sine at twice the rate.
fn sine_tick(oversampler: &mut Oversampler, triangle_v: f64, k: f64) -> f64 {
    let mut high = [0.0; 2];
    oversampler.up(triangle_v as f32, &mut high);
    let shaped = high.map(|x| sine_of(f64::from(x), k) as f32);
    f64::from(oversampler.down(&shaped))
}

/// The voice's sources at one sample, in volts.
struct Sources {
    waves: [f64; WAVES],
    sine2: f64,
    noise: f64,
    /// The KBD CV after PORTAMENTO and the bend.
    kbd: f64,
    adsr: f64,
    ar: f64,
}

#[derive(PartialEq)]
enum Gate {
    Down,
    /// A step's note: the samples until it falls, none while it holds into a linked step.
    Step(Option<u64>),
    /// MIDI keys, until the last is released.
    Keys,
}

struct Casella {
    fs: f64,
    table: BlepTable,
    patterns: Vec<RodomontePattern>,
    playing: u8,
    /// Beatrice's last chord, in keys.
    chord: u8,
    params: [f32; PARAMS],
    controls: Controls,
    tempo_bpm: f64,
    /// The sounding key, which stays after the last is up.
    key: u8,
    gate: Gate,
    /// An envelope trigger at the next sample.
    trigger: bool,
    keys: HeldKeys,
    /// CC 64: PORTAMENTO on while held.
    pedal: bool,
    /// The pitch bend's volts.
    bend_v: f64,
    /// C6's volts.
    cv: f64,
    cores: Cores,
    sine: Oversampler,
    noise: NoiseSource,
    envelopes: Envelopes,
    ring: RingModulator,
    vcf: Vcf,
    clock: Clock,
    sample_hold: SampleHold,
}

/// A25's output for the VCF's and the VCA's volts.
fn mixer(sources_v: [f64; 2], c: &Controls) -> f64 {
    let sum: f64 = (c.mixer_gains.iter().zip(sources_v))
        .map(|(k, v)| k * v)
        .sum();
    sum.clamp(-V_SWING, V_SWING)
}

impl Casella {
    fn new(state: &CasellaState, fs: f64) -> Self {
        let controls = Controls::new(&state.params, fs);
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            playing: 0,
            chord: 0,
            params: state.params,
            envelopes: Envelopes::new(&controls),
            controls,
            tempo_bpm: 120.0,
            key: START_KEY,
            gate: Gate::Down,
            trigger: false,
            keys: HeldKeys::default(),
            pedal: false,
            bend_v: 0.0,
            cv: key_cv(START_KEY),
            cores: Cores::REST,
            sine: Oversampler::new(SINE_OVERSAMPLE_LOG2, fs),
            noise: NoiseSource::new(fs),
            ring: RingModulator::new(fs),
            vcf: Vcf::new(fs),
            clock: Clock::START,
            sample_hold: SampleHold::START,
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        self.controls = Controls::new(&self.params, self.fs);
    }

    /// A step's note: it triggers only with the gate down, and a linked step holds the gate into
    /// the next.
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
        self.trigger |= self.gate == Gate::Down;
        self.gate = Gate::Step(left);
        self.key = key;
    }

    /// The lowest held key sounds, and every key struck triggers; releasing the sounding key falls
    /// back to the lowest still held without one, releasing the last drops the gate and leaves
    /// its pitch.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, .. } => {
                self.keys.press(key);
                self.trigger = true;
                self.key = self.keys.lowest().expect("the key pressed is held");
                self.gate = Gate::Keys;
            }
            Midi::NoteOff { key, .. } => {
                self.keys.release(key);
                if self.gate != Gate::Keys {
                    return;
                }
                match self.keys.lowest() {
                    Some(key) => self.key = key,
                    None => self.gate = Gate::Down,
                }
            }
            Midi::PitchBend { value, .. } => {
                self.bend_v = BEND_V * ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
            }
            Midi::Control {
                controller: 64,
                value,
                ..
            } => self.pedal = value >= 64,
            _ => {}
        }
    }

    /// The gate and the trigger, one sample on.
    fn keyboard(&mut self) -> (bool, bool) {
        match &mut self.gate {
            Gate::Step(Some(0)) => self.gate = Gate::Down,
            Gate::Step(Some(left)) => *left -= 1,
            _ => {}
        }
        (self.gate != Gate::Down, std::mem::take(&mut self.trigger))
    }

    /// Each core's frequency for the KBD CV `kbd_v`, its FM inputs at `fm_v`.
    fn hz(&self, kbd_v: f64, fm_v: [[f64; 3]; 3]) -> [f64; 3] {
        let c = &self.controls;
        std::array::from_fn(|vco| {
            let fm: f64 = (c.fm_per_v[vco].iter().zip(fm_v[vco]))
                .map(|(k, v)| k * v)
                .sum();
            let kbd = if c.lf[vco] { 0.0 } else { kbd_v };
            let ratio = if c.lf[vco] { LF_RATIO } else { 1.0 };
            F_ZERO * math::exp(LN_2 * (c.octaves[vco] + kbd + fm)) * ratio
        })
    }

    /// The voice's sources one sample on.
    fn voice(&mut self) -> Sources {
        let keyboard = self.keyboard();
        let c = &self.controls;
        let (clock_high, clock_rises) = self.clock.tick(c.clock_increment);
        // S8: the envelopes' gate and trigger lines from the keyboard or both from the clock
        let (gate, trigger) = if c.gate_from_clock {
            (clock_high, clock_rises)
        } else {
            keyboard
        };
        let (adsr, ar) = self.envelopes.tick(gate, trigger, c);
        // with no key the bus floats and C6 holds the last key's volts, which `key` keeps
        let glide = if c.portamento_on || self.pedal {
            c.glide_factor
        } else {
            1.0
        };
        self.cv += (key_cv(self.key) - self.cv) * glide;
        let white_v = self.noise.white();
        let noise = self.noise.tick(white_v, c);
        let pin1_v = self.sample_hold.input(noise, c);
        let sh = self.sample_hold.hold(pin1_v, clock_rises);
        // the cross modulation: each modulator's wave from the sample before
        let (sine2, square1) = self.cores.naive_modulators();
        let fm_v = [[sh, adsr, sine2], [sh, adsr, square1], [noise, adsr, sine2]];
        // shortcut: each core stops at half the rate, past which it would only alias; the 4027-1's
        // own limit is not drawn
        let kbd = self.cv + self.bend_v;
        let increments = self.hz(kbd, fm_v).map(|hz| (hz / self.fs).min(0.5));
        let pw = [c.pw[0] + c.pwm_per_v * noise, c.pw[1]];
        let waves = self.cores.tick(&self.table, increments, pw);
        let sine2 = sine_tick(&mut self.sine, waves[TRIANGLE2], K_SINE);
        Sources {
            waves,
            sine2,
            noise,
            kbd,
            adsr,
            ar,
        }
    }

    /// The mixer's output of the VCF and the VCA, the VCF into the VCA's `+`, the ring modulator
    /// into its `−`.
    fn sample(&mut self) -> f32 {
        let s = self.voice();
        let c = &self.controls;
        let ring = self.ring.tick(s.sine2, s.waves[SAW1], c);
        let mixed = [
            ring,
            s.waves[SQUARE1],
            s.waves[PULSE2],
            s.waves[SAW3],
            s.noise,
        ];
        let pin1_v: f64 = (c.vcf_shares.iter().zip(mixed)).map(|(k, v)| k * v).sum();
        let pole_hz = c.vcf_pole_hz(s.kbd, s.adsr, s.sine2);
        let vcf = self.vcf.tick(pin1_v, pole_hz, c.resonance);
        let vca = vca(vcf, ring, s.adsr, s.ar, c);
        (mixer([vcf, vca], c) / FULL_SCALE_V) as f32
    }
}

impl Module for Casella {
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
        self.keys.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rodomonte::Step;
    use crate::test_events::{BLOCK, note, note_off, process};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, response};

    fn module(params: &[(usize, f32)], fs: f64) -> Casella {
        let mut state = CasellaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        Casella::new(&state, fs)
    }

    fn press(module: &mut Casella, key: u8) {
        module.midi(Midi::NoteOn {
            channel: 0,
            key,
            velocity: 100,
        });
    }

    fn release(module: &mut Casella, key: u8) {
        module.midi(Midi::NoteOff {
            channel: 0,
            key,
            velocity: 64,
        });
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.log10()
    }

    #[test]
    fn the_lowest_key_sounds_every_key_struck_triggers_and_the_cv_holds() {
        let mut module = module(&[], 48000.0);
        let strike = |module: &mut Casella, key: u8| {
            module.trigger = false;
            press(module, key);
            (module.trigger, module.key)
        };
        let lift = |module: &mut Casella, key: u8| {
            module.trigger = false;
            release(module, key);
            (module.trigger, module.key)
        };
        assert_eq!(strike(&mut module, 60), (true, 60), "a key triggers");
        assert_eq!(
            strike(&mut module, 67),
            (true, 60),
            "a higher key triggers and changes nothing else"
        );
        assert_eq!(
            strike(&mut module, 55),
            (true, 55),
            "a lower key takes over"
        );
        assert_eq!(
            lift(&mut module, 55),
            (false, 60),
            "the fall back to the lowest held, no trigger"
        );
        assert_eq!(
            lift(&mut module, 67),
            (false, 60),
            "a key that does not sound"
        );
        assert_eq!(
            module.keyboard(),
            (true, false),
            "the gate while a key is held"
        );
        assert_eq!(lift(&mut module, 60), (false, 60), "the last pitch stays");
        assert_eq!(module.keyboard(), (false, false), "no key, no gate");
        assert_eq!(key_cv(36), 0.0);
        assert_eq!(key_cv(84), 4.0);
    }

    #[test]
    fn a_linked_step_holds_the_gate_without_a_trigger() {
        let fs = 48000.0;
        let mut state = CasellaState::default();
        let mut pattern = RodomontePattern::default();
        let step = |note, slide| {
            Some(Step {
                note,
                level: 4,
                slide,
            })
        };
        pattern.steps[0] = step(0, false);
        pattern.steps[1] = step(7, true);
        state.patterns[0] = pattern;
        let mut module = Casella::new(&state, fs);
        module.play_step(0);
        assert!(module.keyboard().1, "the first step triggers");
        // the linked step comes while its gate still holds
        let sixteenth = time::samples(time::sixteenths_s(1.0, module.tempo_bpm), fs);
        for _ in 1..sixteenth {
            assert!(module.keyboard().0, "the gate holds into the linked step");
        }
        module.play_step(1);
        assert_eq!(module.keyboard(), (true, false), "legato: no trigger");
    }

    #[test]
    fn the_sliders_and_inputs_reach_their_octaves() {
        let hz = |p: f64| F_ZERO * initial_octaves(p, R43).exp2();
        for (p, expected) in [(0.0, 10.0), (0.5, 178.4), (1.0, 8318.0)] {
            assert!(
                (hz(p) / expected - 1.0).abs() < 0.005,
                "INITIAL FREQ {p}: {}",
                hz(p)
            );
        }
        let fine = 1200.0 * initial_octaves(1.0, R44);
        assert!((fine / 529.0 - 1.0).abs() < 0.005, "FINE TUNE: {fine}");
        for (k, expected) in [0.970, 0.441, 0.206].into_iter().enumerate() {
            let got = fm_octaves_per_v(1.0, k);
            assert!((got / expected - 1.0).abs() < 0.005, "FM {k}: {got}");
        }
        let low_c = F_ZERO * initial_octaves(f64::from(INITIAL_FREQ_DEFAULT), R43).exp2();
        assert!(
            cents(low_c, 65.406).abs() < 1.0,
            "the default's low C: {low_c}"
        );
        // the module's sum: an octave a volt on the KBD CV; LF a 333rd and no keyboard
        let mut module = module(&[(INITIAL[1] + RANGE, 1.0)], 48000.0);
        let fm = [[0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]];
        let at = |module: &Casella, kbd: f64| module.hz(kbd, [[0.0; 3]; 3]);
        assert!(cents(at(&module, 1.0)[0], 2.0 * at(&module, 0.0)[0]).abs() < 1e-9);
        assert_eq!(
            at(&module, 1.0)[1],
            at(&module, 0.0)[1],
            "LF breaks the KBD CV"
        );
        assert!(cents(333.0 * at(&module, 0.0)[1], low_c).abs() < 1e-6);
        module.set_param(INITIAL[2] + FM, 1.0);
        let up = module.hz(0.0, fm)[2] / at(&module, 0.0)[2];
        assert!((up.log2() / 0.970 - 1.0).abs() < 0.005, "FM 1 at 1 V: {up}");
    }

    /// The glided CV a sample, for `seconds`.
    fn glide(module: &mut Casella, seconds: f64) -> Vec<f64> {
        (0..(seconds * module.fs) as usize)
            .map(|_| {
                module.voice();
                module.cv
            })
            .collect()
    }

    #[test]
    fn portamento_glides_on_its_time_constant_with_its_switch_or_cc_64() {
        for fs in RATES {
            let tau = portamento_tau_s(0.5);
            assert!((tau / 75e-3 - 1.0).abs() < 0.01, "{tau}");
            let mut synth = module(&[(PORTAMENTO, 0.5)], fs);
            press(&mut synth, 36);
            glide(&mut synth, 0.001);
            assert_eq!(synth.cv, 0.0, "{fs} Hz: the switch off, no glide");
            synth.midi(Midi::Control {
                channel: 0,
                controller: 64,
                value: 127,
            });
            press(&mut synth, 24);
            release(&mut synth, 36);
            let levels = glide(&mut synth, tau);
            let reached = levels.last().unwrap() / key_cv(24);
            assert!(
                (reached - (1.0 - (-1.0f64).exp())).abs() < 0.01 * reached,
                "{fs} Hz: CC 64, {reached} of the way at tau"
            );
            // the switch, and with no key C6 holds; the bend adds after it
            let mut synth = module(&[(PORTAMENTO, 0.5), (PORTAMENTO_ON, 1.0)], fs);
            assert_eq!(synth.cv, key_cv(START_KEY));
            press(&mut synth, 48);
            release(&mut synth, 48);
            let held = glide(&mut synth, 0.05);
            assert!(held[0] > key_cv(48), "{fs} Hz: gliding");
            assert!(
                held.windows(2).all(|w| w[1] < w[0]),
                "{fs} Hz: toward the last key"
            );
        }
        let mut synth = module(&[], 48000.0);
        synth.midi(Midi::PitchBend {
            channel: 0,
            value: 16383,
        });
        assert!((synth.bend_v - BEND_V).abs() < 1e-3);
    }

    /// The cores' waves and the sine with every FM slider at 0, the cores at `hz`.
    fn waves(hz: [f64; 3], pw: [f64; 2], len: usize, fs: f64) -> Vec<[f64; 6]> {
        let (table, mut cores) = (BlepTable::new(), Cores::REST);
        let mut sine = Oversampler::new(SINE_OVERSAMPLE_LOG2, fs);
        (0..len)
            .map(|_| {
                let w = cores.tick(&table, hz.map(|f| f / fs), pw);
                let s = sine_tick(&mut sine, w[TRIANGLE2], K_SINE);
                [w[SAW1], w[SQUARE1], w[PULSE2], w[TRIANGLE2], s, w[PULSE3]]
            })
            .collect()
    }

    #[test]
    fn the_saw_rises_at_its_pitch() {
        let fs = 48000.0;
        let c4 = 261.625_565_3;
        let y: Vec<f32> = (waves([c4; 3], [0.5; 2], 48000, fs).iter())
            .map(|w| (w[0] - 5.0) as f32)
            .collect();
        let got = period_frequency(&y[4000..], fs).unwrap();
        assert!(cents(got, c4).abs() < 0.01, "{got}");
        let rising = y[4000..4100].windows(2).filter(|w| w[1] > w[0]).count();
        assert!(rising > 90, "{rising}");
    }

    #[test]
    fn each_wave_aliases_at_most_80_db_down_from_midi_36_to_96() {
        let names = [
            "saw",
            "square",
            "pulse 10 %",
            "triangle",
            "sine",
            "pulse 90 %",
        ];
        for fs in RATES {
            for key in [36, 48, 60, 69, 72, 84, 96] {
                let f0 = 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
                let len = (fs as usize / 2).next_power_of_two();
                let all = waves([f0; 3], [0.1, 0.9], 4096 + len, fs);
                for (wave, name) in names.iter().enumerate() {
                    let y: Vec<f32> = all[4096..].iter().map(|w| w[wave] as f32).collect();
                    let alias = alias_db(&y, f0, fs);
                    assert!(alias < -80.0, "{fs} Hz, MIDI {key}, {name}: {alias:.1} dB");
                }
            }
        }
    }

    #[test]
    fn the_pulses_are_high_for_their_shares() {
        for (p, expected) in [(0.0, 0.1), (0.5, 0.5), (1.0, 0.9)] {
            assert!((pulse_share(p) - expected).abs() < 1e-12);
        }
        for (v, expected) in [(1.0, 0.611), (-1.0, 0.389)] {
            let share = pulse_share(0.5) + pwm_share_per_v(1.0) * v;
            assert!((share - expected).abs() < 0.001, "PWM at {v} V: {share}");
        }
        // a period of 100 samples: the band-limited pulses' means over whole periods
        let fs = 48000.0;
        let y = waves([480.0; 3], [0.1, 0.9], 10100, fs);
        let mean = |wave: usize| y[100..].iter().map(|w| w[wave]).sum::<f64>() / 10000.0 / PULSE_V;
        for (wave, expected) in [(1, 0.5), (2, 0.1), (5, 0.9)] {
            assert!(
                (mean(wave) - expected).abs() < 0.001,
                "{wave}: {}",
                mean(wave)
            );
        }
        assert!((PULSE_V - 10.27).abs() < 0.005);
        // vanishing at 0 % and 100 %
        let y = waves([480.0; 3], [-0.2, 1.3], 1000, fs);
        assert!(
            y[100..]
                .iter()
                .all(|w| (w[2] == 0.0) && ((w[5] - PULSE_V).abs() < 1e-5))
        );
    }

    #[test]
    fn the_sine_is_least_distorted_at_k_sine() {
        // the 2nd to the 9th harmonic, as the model counts them, over whole periods
        let fs = 48000.0;
        let hz = 240.0;
        let triangle: Vec<f64> = waves([hz; 3], [0.5; 2], 4000 + 48000, fs)
            .iter()
            .map(|w| w[3])
            .collect();
        let thd = |k: f64| {
            let mut oversampler = Oversampler::new(SINE_OVERSAMPLE_LOG2, fs);
            let y: Vec<f32> = (triangle.iter())
                .map(|&x| sine_tick(&mut oversampler, x, k) as f32)
                .collect();
            let harmonic = |k: f64| response(&y[4000..], k * hz, fs).0;
            let rest: f64 = (2..=9).map(|k| harmonic(f64::from(k)).powi(2)).sum();
            db(rest.sqrt() / harmonic(1.0))
        };
        let at = thd(K_SINE);
        assert!((at + 41.3).abs() < 0.5, "{at:.2} dB");
        for k in [K_SINE - 0.01, K_SINE + 0.01] {
            assert!(thd(k) > at, "{k}: {:.2} dB", thd(k));
        }
        // inverted against the triangle
        assert!((sine_of(TRI_V, K_SINE) + SINE_V).abs() < 1e-12);
    }

    #[test]
    fn color_takes_the_noise_from_6_db_an_octave_to_white() {
        let fs = 48000.0;
        let impulse = |color: f32| -> Vec<f32> {
            let module = module(&[(NOISE_COLOR, color)], fs);
            let mut noise = NoiseSource::new(fs);
            (0..fs as usize)
                .map(|i| noise.tick(if i == 0 { 1.0 } else { 0.0 }, &module.controls) as f32)
                .collect()
        };
        let slope = |y: &[f32]| {
            let gain = |hz: f64| response(y, hz, fs).0;
            db(gain(1000.0) / gain(100.0)) / 10.0_f64.log2()
        };
        let low = slope(&impulse(0.0));
        assert!((low + 6.0).abs() < 0.5, "COLOR 0: {low:.2} dB an octave");
        let white = slope(&impulse(1.0));
        assert!(white.abs() < 1e-6, "COLOR 1: {white}");
        let mut noise = NoiseSource::new(fs);
        let n = 4.0 * fs;
        let rms = ((0..n as usize).map(|_| noise.white().powi(2)).sum::<f64>() / n).sqrt();
        assert!((rms / 4.79 - 1.0).abs() < 0.02, "{rms} V rms");
    }

    /// The ring modulator's output for X and Y a sample.
    fn ring(params: &[(usize, f32)], x: impl Fn(f64) -> f64, y: &[f64], fs: f64) -> Vec<f32> {
        let c = module(params, fs).controls;
        let mut ring = RingModulator::new(fs);
        (y.iter().enumerate())
            .map(|(i, &y)| ring.tick(x(i as f64 / fs), y, &c) as f32)
            .collect()
    }

    fn sine(volts: f64, hz: f64) -> impl Fn(f64) -> f64 {
        move |t| volts * (2.0 * PI * hz * t).sin()
    }

    #[test]
    fn the_ring_modulator_multiplies_x_by_y_over_5() {
        let fs = 48000.0;
        let dc = [(RING_COUPLING, 1.0)];
        for (x_v, expected_db) in [(1.0, 0.0), (5.0, -0.57), (10.0, -2.0)] {
            let y = ring(&dc, |_| x_v, &vec![10.0; 4096], fs);
            let got = db(f64::from(y[4095]) / (x_v * 10.0 / 5.0));
            assert!((got - expected_db).abs() < 0.05, "X {x_v} V: {got:.3} dB");
        }
        // a 5 V sine at 100 Hz times the saw at 440 Hz, over the last of four seconds
        let saw: Vec<f64> = (waves([440.0; 3], [0.5; 2], 4 * 48000, fs).iter())
            .map(|w| w[0])
            .collect();
        let level = |y: &[f32], hz: f64| response(&y[3 * 48000..], hz, fs).0;
        let audio = ring(&[], sine(5.0, 100.0), &saw, fs);
        let sideband = level(&audio, 340.0);
        assert!(db(level(&audio, 540.0) / sideband).abs() < 0.1);
        for hz in [780.0, 980.0] {
            let got = db(level(&audio, hz) / sideband);
            assert!((got + 6.02).abs() < 0.1, "{hz} Hz: {got:.2} dB");
        }
        for hz in [100.0, 440.0] {
            let got = db(level(&audio, hz) / sideband);
            assert!(got < -120.0, "AUDIO passes {hz} Hz: {got:.1} dB");
        }
        let alone = ring(&[], |_| 0.0, &saw, fs).into_iter().chain(ring(
            &[],
            sine(5.0, 100.0),
            &vec![0.0; 4800],
            fs,
        ));
        assert!(alone.into_iter().all(|v| v == 0.0), "one input alone");
        // DC passes the saw's mean, 5 V, as the sine
        let with_saw = level(&ring(&dc, sine(5.0, 100.0), &saw, fs), 100.0);
        let with_mean = level(
            &ring(&dc, sine(5.0, 100.0), &vec![5.0; saw.len()], fs),
            100.0,
        );
        assert!(db(with_saw / with_mean).abs() < 0.01);
    }

    #[test]
    fn the_ring_modulator_aliases_at_most_80_db_down() {
        for fs in RATES {
            for key in [84, 96] {
                let f0 = 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
                let len = 4096 + (fs as usize / 2).next_power_of_two();
                let saw: Vec<f64> = waves([f0; 3], [0.5; 2], len, fs)
                    .iter()
                    .map(|w| w[0])
                    .collect();
                let y = ring(&[(RING_COUPLING, 1.0)], sine(5.0, 1.5 * f0), &saw, fs);
                let alias = alias_db(&y[4096..], f0 / 2.0, fs);
                assert!(alias < -80.0, "{fs} Hz, MIDI {key}: {alias:.1} dB");
            }
        }
    }

    /// The envelopes' volts a sample under `gate` and `trigger` for `seconds`.
    fn envelopes(
        params: &[(usize, f32)],
        fs: f64,
        seconds: f64,
        gate: impl Fn(f64) -> bool,
        trigger: impl Fn(usize) -> bool,
    ) -> Vec<(f64, f64)> {
        let c = module(params, fs).controls;
        let mut envelopes = Envelopes::new(&c);
        (0..(seconds * fs) as usize)
            .map(|i| envelopes.tick(gate(i as f64 / fs), trigger(i), &c))
            .collect()
    }

    /// Samples from 0 to the first at which `reached` holds, that one counted.
    fn ticks_until(levels: impl Iterator<Item = f64>, reached: impl Fn(f64) -> bool) -> usize {
        1 + levels.take_while(|&v| !reached(v)).count()
    }

    #[test]
    fn the_adsr_peaks_at_10_v_settles_at_sustain_repeats_on_a_trigger_and_releases() {
        let table = [
            (0.0, 0.87e-3, 0.60e-3, 0.20e-3),
            (0.5, 131e-3, 301e-3, 300e-3),
            (1.0, 0.869, 2.00, 2.00),
        ];
        for (p, attack, decay, release) in table {
            for (got, expected) in [
                (attack_span() * tau_s(R12, p, C_ADSR), attack),
                (tau_s(R_Q4, p, C_ADSR), decay),
                (tau_s(R_Q3, p, C_ADSR), release),
            ] {
                assert!((got / expected - 1.0).abs() < 0.01, "{p}: {got}");
            }
        }
        assert!((ADSR_GAIN * sustain_v(1.0) - 9.84).abs() < 0.005);
        let params = [
            (ADSR_ATTACK, 0.5),
            (ADSR_DECAY, 0.25),
            (ADSR_SUSTAIN, 0.5),
            (ADSR_RELEASE, 0.5),
        ];
        let sustain = ADSR_GAIN * sustain_v(0.5);
        let tau_a = tau_s(R12, 0.5, C_ADSR);
        let within = |ticks: usize, seconds: f64, fs: f64| {
            (ticks as f64 / fs - seconds).abs() < 0.01 * seconds + 2.0 / fs
        };
        for fs in RATES {
            let at = |s: f64| (s * fs) as usize;
            let y: Vec<f64> = envelopes(
                &params,
                fs,
                2.0,
                |t| t < 1.2,
                |i| (i == 0) || (i == at(0.8)),
            )
            .into_iter()
            .map(|(adsr, _)| adsr)
            .collect();
            let peak = |v: f64| v >= ADSR_PEAK_V;
            assert_eq!(
                y.iter().fold(0.0f64, |a, &b| a.max(b)),
                ADSR_PEAK_V,
                "{fs} Hz"
            );
            let attack = ticks_until(y.iter().copied(), peak);
            assert!(
                within(attack, attack_span() * tau_a, fs),
                "{fs} Hz: {attack}"
            );
            let before = y[at(0.8) - 1];
            assert!((before - sustain).abs() < 0.02, "{fs} Hz: {before} V");
            // the second trigger's attack from where the output stands
            let again = ticks_until(y[at(0.8)..].iter().copied(), peak);
            let span = (V_ATTACK - before / ADSR_GAIN) / (V_ATTACK - ADSR_PEAK_V / ADSR_GAIN);
            assert!(within(again, tau_a * span.ln(), fs), "{fs} Hz: {again}");
            let tau_r = tau_s(R_Q3, 0.5, C_ADSR);
            let released = y[at(1.2) - 1 + time::samples(tau_r, fs) as usize] / y[at(1.2) - 1];
            assert!(
                (released * 1.0f64.exp() - 1.0).abs() < 0.01,
                "{fs} Hz: {released}"
            );
            // a gate without a trigger goes to SUSTAIN
            let alone = envelopes(&params, fs, 1.2, |_| true, |_| false);
            let settled = alone.last().unwrap().0;
            assert!((settled - sustain).abs() < 0.02, "{fs} Hz: {settled} V");
        }
    }

    #[test]
    fn the_ar_follows_the_gate_on_its_time_constants() {
        for (p, attack, release) in [
            (0.0, 2.48e-3, 0.30e-3),
            (0.5, 152e-3, 150e-3),
            (1.0, 1.0, 1.0),
        ] {
            let got = [tau_s(R_AR_SOURCE, p, C69), tau_s(R_Q5, p, C69)];
            assert!((got[0] / attack - 1.0).abs() < 0.01, "{p}: {got:?}");
            assert!((got[1] / release - 1.0).abs() < 0.01, "{p}: {got:?}");
        }
        let params = [(AR_ATTACK, 0.5), (AR_RELEASE, 0.5)];
        let [tau_a, tau_r] = [tau_s(R_AR_SOURCE, 0.5, C69), tau_s(R_Q5, 0.5, C69)];
        for fs in RATES {
            let y: Vec<f64> = envelopes(&params, fs, 2.0, |t| t < 1.0, |_| false)
                .into_iter()
                .map(|(_, ar)| ar)
                .collect();
            let rise = y[time::samples(tau_a, fs) as usize - 1] / AR_PEAK_V;
            assert!(
                (rise / (1.0 - (-1.0f64).exp()) - 1.0).abs() < 0.01,
                "{fs} Hz: {rise}"
            );
            let gate_off = fs as usize;
            let fall = y[gate_off - 1 + time::samples(tau_r, fs) as usize] / y[gate_off - 1];
            assert!((fall * 1.0f64.exp() - 1.0).abs() < 0.01, "{fs} Hz: {fall}");
        }
    }

    #[test]
    fn the_vca_is_unity_at_initial_gain_1_and_the_ars_10_v_and_10_db_a_volt_exponential() {
        let controls = |params: &[(usize, f32)]| module(params, 48000.0).controls;
        let small = 1e-3;
        let gain = |c: &Controls, adsr_v: f64, ar_v: f64| vca(small, 0.0, adsr_v, ar_v, c) / small;
        let initial = controls(&[(VCA_ADSR, 0.0), (VCA_INITIAL_GAIN, 1.0)]);
        assert!((gain(&initial, 0.0, 0.0) - 1.0).abs() < 1e-3);
        let ar = controls(&[(VCA_ADSR, 0.0), (VCA_AR, 1.0)]);
        assert!((gain(&ar, 0.0, AR_PEAK_V) - 1.0).abs() < 1e-3);
        let exponential = controls(&[]);
        assert!((gain(&exponential, 10.0, 0.0) - 1.0).abs() < 1e-6);
        let at_5_v = db(gain(&exponential, 5.0, 0.0));
        assert!((at_5_v + 50.0).abs() < 0.05, "{at_5_v}");
        // a 10 V p-p sine at unity
        let fs = 48000.0;
        let y: Vec<f32> = (0..48000)
            .map(|i| {
                vca(
                    sine(5.0, 220.0)(f64::from(i) / fs),
                    0.0,
                    10.0,
                    0.0,
                    &exponential,
                ) as f32
            })
            .collect();
        let third = db(response(&y, 660.0, fs).0 / response(&y, 220.0, fs).0);
        assert!((third + 48.8).abs() < 0.5, "{third:.2} dB");
    }

    #[test]
    fn the_output_is_silent_with_the_vcas_audio_sliders_at_0() {
        let mut module = module(
            &[(VCA_VCF, 0.0), (VCA_RING, 0.0), (VCA_INITIAL_GAIN, 1.0)],
            48000.0,
        );
        press(&mut module, 60);
        assert!((0..4800).all(|_| module.sample() == 0.0));
    }

    /// An LM3900's swing around the 4072's bus ("check").
    const V_STAGE: f64 = 5.3;

    #[test]
    fn the_vcfs_sliders_and_inputs_reach_their_octaves() {
        let r153 = VCF_PARTS.octaves_per_amp() * 1.0 - 88.7e3;
        assert!((0.0..25e3).contains(&r153), "R153: {r153}");
        assert!(
            (TAIL_A / 251.5e-6 - 1.0).abs() < 0.005,
            "R163's tail: {TAIL_A}"
        );
        assert!((1.0 / PIN1_SHARE - 459.5).abs() < 0.05);
        for (p, expected) in [(0.0, 10.868), (0.5, 246.0), (1.0, 15711.0)] {
            let pole = POLE_AT_0_HZ * vcf_tune_octaves(p, 0.5).exp2();
            assert!(
                (pole / expected - 1.0).abs() < 0.005,
                "INITIAL FREQ {p}: {pole}"
            );
        }
        for (p, expected) in [(0.0, -573.0), (1.0, 573.0)] {
            let got = 1200.0 * vcf_tune_octaves(0.0, p);
            assert!((got / expected - 1.0).abs() < 0.005, "FINE TUNE {p}: {got}");
        }
        let c = module(&[(VCF_ADSR, 1.0), (VCF_SINE, 1.0)], 48000.0).controls;
        for per_v in c.vcf_per_v {
            assert!((per_v / 1.050 - 1.0).abs() < 0.005, "{per_v}");
        }
        let at = |kbd: f64| c.vcf_pole_hz(kbd, 0.0, 0.0);
        assert!(
            (at(1.0) / at(0.0) - 2.0).abs() < 1e-12,
            "the KBD CV at 1 V an octave"
        );
    }

    type Complex = (f64, f64);

    fn times(a: Complex, b: Complex) -> Complex {
        (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
    }

    fn over(a: Complex, b: Complex) -> Complex {
        let norm = b.0 * b.0 + b.1 * b.1;
        times(a, (b.0 / norm, -b.1 / norm))
    }

    /// The small-signal loop at `hz`: the forward path from pin 1 to the output, re the input at a
    /// slider of 1, and the feedback from the output to pin 2, for the stages' pole at `pole_hz`
    /// and RESONANCE at `p`.
    fn small_signal(pole_hz: f64, p: f64, hz: f64) -> (Complex, Complex) {
        let x = hz / pole_hz;
        let first = (1.0, x * STAGE_WEIGHT / FIRST_WEIGHT);
        let stages = times(first, times((1.0, x), times((1.0, x), (1.0, x))));
        let forward = over((1.0 / PIN1_SHARE, 0.0), stages);
        let lead = over((R161, 0.0), (1.0, 2.0 * PI * hz * R161 * C62));
        let feedback = over(
            (p * R36, 0.0),
            (R36 + R160 * p * (1.0 - p) + lead.0, lead.1),
        );
        (forward, feedback)
    }

    /// The closed loop's gain at `hz` in dB re the input at a slider of 1.
    fn response_db(pole_hz: f64, p: f64, hz: f64) -> f64 {
        let (forward, feedback) = small_signal(pole_hz, p, hz);
        let loop_gain = times(forward, feedback);
        let h = over(forward, (1.0 + loop_gain.0, loop_gain.1));
        db(PIN1_SHARE * h.0.hypot(h.1))
    }

    /// The amplitude of `hz` in `y`, a whole number of its periods long.
    fn amplitude(y: &[f32], hz: f64, fs: f64) -> f64 {
        2.0 * response(y, hz, fs).0 / y.len() as f64
    }

    #[test]
    fn the_vcfs_response_follows_the_table_and_the_simulation_follows_it() {
        let table = [
            (0.0, [-0.17, -3.85, -11.97, -27.84, -49.07, -72.37]),
            (0.25, [-7.79, -5.37, -7.92, -27.66, -49.09, -72.37]),
            (0.5, [-11.63, -9.20, -0.99, -27.52, -49.11, -72.37]),
            (0.65, [-13.47, -11.33, 11.08, -27.44, -49.12, -72.37]),
        ];
        for (p, row) in table {
            for (ratio, expected) in [0.1, 0.5, 1.0, 2.0, 4.0, 8.0].into_iter().zip(row) {
                let got = response_db(1000.0, p, 1000.0 * ratio);
                assert!((got - expected).abs() < 0.1, "{p}, {ratio}: {got:.2} dB");
            }
        }
        // 0.1 V at 500 Hz, 1 kHz and 2 kHz at once, each a whole number of periods in 0.1 s
        let tones = [500.0, 1000.0, 2000.0];
        for fs in RATES {
            let mut vcf = Vcf::new(fs);
            let len = (0.2 * fs) as usize;
            let y: Vec<f32> = (0..len)
                .map(|n| {
                    let t = n as f64 / fs;
                    let x: f64 = tones.iter().map(|hz| 0.1 * (2.0 * PI * hz * t).sin()).sum();
                    vcf.tick(PIN1_SHARE * x, 1000.0, 0.5) as f32
                })
                .collect();
            for hz in tones {
                let got = db(amplitude(&y[len / 2..], hz, fs) / 0.1);
                let expected = response_db(1000.0, 0.5, hz);
                assert!(
                    (got - expected).abs() < 0.2,
                    "{fs} Hz, {hz} Hz: {got:.2} dB"
                );
            }
        }
    }

    #[test]
    fn the_vcf_starts_to_oscillate_at_its_onsets() {
        // the loop's phase falls through −180° once: its frequency there, then RESONANCE where its
        // gain there reaches 1
        let phase = |pole_hz: f64, p: f64, hz: f64| {
            let x = hz / pole_hz;
            let (_, feedback) = small_signal(pole_hz, p, hz);
            feedback.1.atan2(feedback.0) - (x * STAGE_WEIGHT / FIRST_WEIGHT).atan() - 3.0 * x.atan()
        };
        let bisect = |mut low: f64, mut high: f64, below: &dyn Fn(f64) -> bool| {
            for _ in 0..60 {
                let middle = f64::midpoint(low, high);
                (low, high) = if below(middle) {
                    (middle, high)
                } else {
                    (low, middle)
                };
            }
            f64::midpoint(low, high)
        };
        for (pole_hz, expected) in [
            (10.0, 0.687),
            (100.0, 0.690),
            (1000.0, 0.712),
            (10e3, 0.964),
        ] {
            let gain_at_180 = |p: f64| {
                let octaves = bisect(-4.0, 8.0, &|o| phase(pole_hz, p, pole_hz * o.exp2()) > -PI);
                let (forward, feedback) = small_signal(pole_hz, p, pole_hz * octaves.exp2());
                let loop_gain = times(forward, feedback);
                loop_gain.0.hypot(loop_gain.1)
            };
            let onset = bisect(0.01, 1.0, &|p| gain_at_180(p) < 1.0);
            assert!((onset - expected).abs() < 0.005, "{pole_hz} Hz: {onset:.4}");
        }
    }

    /// RESONANCE 1 with no input from the 4072's own noise: the pitch over the last half of
    /// `seconds`, and the stages' largest swing there.
    fn oscillation(pole_hz: f64, seconds: f64, rate: f64) -> (f64, f64) {
        let mut resonant = Resonant::new(rate);
        let len = (seconds * rate) as usize;
        let mut swing = 0.0f64;
        let y: Vec<f32> = (0..len)
            .map(|n| {
                let y = resonant.tick(0.0, pole_hz, 1.0);
                if n >= len / 2 {
                    swing = (resonant.chip.stages().iter()).fold(swing, |s, v| s.max(v.abs()));
                }
                y as f32
            })
            .collect();
        (period_frequency(&y[len / 2..], rate).unwrap(), swing)
    }

    #[test]
    fn resonance_1_oscillates_at_10_hz_at_r164s_setting_and_below_the_pole_above_it() {
        // at 10 Hz the rate does not matter
        let (hz, _) = oscillation(POLE_AT_0_HZ, 12.0, 48000.0);
        assert!((hz / 10.0 - 1.0).abs() < 0.001, "{hz}");
        for fs in RATES {
            for (pole_hz, ratio) in [(100.0, 0.922), (1000.0, 0.945)] {
                let (hz, swing) = oscillation(pole_hz, 0.5, 4.0 * fs);
                assert!((hz / pole_hz / ratio - 1.0).abs() < 0.005, "{fs} Hz: {hz}");
                assert!(swing < V_STAGE, "{fs} Hz, {pole_hz} Hz: {swing} V");
            }
        }
    }

    #[test]
    fn the_pass_band_is_unity_and_10_v_p_p_leaves_the_limiter_with_its_3rd_at_minus_48_7_db() {
        for fs in RATES {
            let run = |volts: f64| {
                let mut vcf = Vcf::new(fs);
                let len = (0.2 * fs) as usize;
                let y: Vec<f32> = (0..len)
                    .map(|n| {
                        let x = volts * (2.0 * PI * 100.0 * n as f64 / fs).sin();
                        vcf.tick(PIN1_SHARE * x, 1e6, 0.0) as f32
                    })
                    .collect();
                y[len / 2..].to_vec()
            };
            let unity = db(amplitude(&run(0.1), 100.0, fs) / 0.1);
            assert!(unity.abs() < 0.05, "{fs} Hz: {unity:.3} dB");
            let y = run(5.0);
            let third = db(amplitude(&y, 300.0, fs) / amplitude(&y, 100.0, fs));
            assert!((third + 48.7).abs() < 0.5, "{fs} Hz: {third:.2} dB");
        }
    }

    #[test]
    fn a_saw_at_midi_84_and_96_through_the_vcf_aliases_at_most_80_db_down() {
        for fs in RATES {
            for key in [84, 96] {
                let f0 = 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
                let skip = 4096;
                let saw: Vec<f64> = (waves([f0; 3], [0.5; 2], skip + (1 << 14), fs).iter())
                    .map(|w| w[0])
                    .collect();
                for (pole_hz, resonance) in [(1e6, 0.0), (2000.0, 0.5), (4000.0, 0.68)] {
                    let mut vcf = Vcf::new(fs);
                    let y: Vec<f64> = (saw.iter())
                        .map(|&x| vcf.tick(PIN1_SHARE * x, pole_hz, resonance))
                        .collect();
                    // the saw's mean taken out: at 96 kHz its window's lobe would reach 20 Hz
                    let mean = y[skip..].iter().sum::<f64>() / (y.len() - skip) as f64;
                    let ac: Vec<f32> = y[skip..].iter().map(|v| (v - mean) as f32).collect();
                    let alias = alias_db(&ac, f0, fs);
                    assert!(
                        alias < -80.0,
                        "{fs} Hz, MIDI {key}, {pole_hz} Hz, {resonance}: {alias:.1} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn the_clock_runs_at_its_rates_with_a_square_of_50_percent() {
        for (p, expected) in [
            (0.0, 0.239),
            (0.25, 10.06),
            (0.5, 21.89),
            (0.75, 38.95),
            (1.0, 83.60),
        ] {
            let hz = clock_hz(p);
            assert!((hz / expected - 1.0).abs() < 0.005, "CLOCK RATE {p}: {hz}");
        }
        assert!((clock_ramp_v() - 3.34).abs() < 0.005, "{}", clock_ramp_v());
        assert!((PULSE_V - 10.27).abs() < 0.005, "{PULSE_V}");
        for fs in RATES {
            let mut clock = Clock::START;
            let len = (10.0 * fs) as usize;
            let ticks: Vec<(bool, bool)> =
                (0..len).map(|_| clock.tick(clock_hz(0.5) / fs)).collect();
            let rises: Vec<usize> = (0..len).filter(|&n| ticks[n].1).collect();
            let periods = (rises.len() - 1) as f64;
            let hz = periods / ((rises[rises.len() - 1] - rises[0]) as f64 / fs);
            assert!((hz / clock_hz(0.5) - 1.0).abs() < 0.001, "{fs} Hz: {hz}");
            let high = ticks.iter().filter(|t| t.0).count() as f64 / len as f64;
            assert!((high - 0.5).abs() < 0.001, "{fs} Hz: {high}");
        }
    }

    #[test]
    fn the_sample_and_hold_takes_its_input_at_each_rise_and_holds_it_exactly() {
        let fs = 48000.0;
        let mut clock = Clock::START;
        let mut sh = SampleHold::START;
        let before = 100;
        let (mut edges, mut taken) = (0, 0.0);
        for n in 0..(2.0 * fs) as usize {
            let x = 2.0 * n as f64 / fs - 10.0;
            let rises = (n >= before) && clock.tick(clock_hz(0.5) / fs).1;
            if rises {
                edges += 1;
                taken = f64::from(x as f32);
            }
            assert_eq!(sh.hold(x, rises), taken, "sample {n}");
        }
        assert_eq!(edges, 44, "two seconds at 21.9 Hz");
        for (p, expected) in [(1.0, 0.676), (0.5, 0.307)] {
            let share = sh_input(p).0;
            assert!((share / expected - 1.0).abs() < 0.005, "LEVEL {p}: {share}");
        }
    }

    #[test]
    fn s8_down_peaks_the_adsr_once_a_clock_period() {
        for fs in RATES {
            let mut module = module(
                &[
                    (ADSR_DECAY, 0.3),
                    (ADSR_SUSTAIN, 0.3),
                    (ADSR_RELEASE, 0.2),
                    (GATE_SELECTOR, 1.0),
                ],
                fs,
            );
            let mut clock = Clock::START;
            let (mut peaks, mut rises, mut last) = (0, 0, 0.0);
            for _ in 0..(2.0 * fs) as usize {
                rises += usize::from(clock.tick(module.controls.clock_increment).1);
                let adsr = module.voice().adsr;
                peaks += usize::from((adsr >= ADSR_PEAK_V) && (last < ADSR_PEAK_V));
                last = adsr;
            }
            assert_eq!(peaks, rises, "{fs} Hz");
        }
    }

    #[test]
    fn the_mixer_inverts_at_minus_0_4608_and_its_sliders_follow_their_taper() {
        for (p, expected) in [(1.0, -0.4608), (0.75, -0.1504), (0.5, -0.0619)] {
            let gain = mixer_gain(p);
            assert!((gain - expected).abs() < 1e-4, "{p}: {gain}");
        }
        // the defaults: only the VCA's slider, at 1
        let c = module(&[], 48000.0).controls;
        for vca_v in [-5.0, 0.1, 3.0, 20.0] {
            let expected = (mixer_gain(1.0) * vca_v).clamp(-V_SWING, V_SWING);
            assert!(
                (mixer([7.0, vca_v], &c) - expected).abs() < 1e-12,
                "{vca_v}"
            );
        }
    }

    #[test]
    fn every_knob_is_continuous() {
        let knobs = (0..PARAMS).filter(|&i| matches!(CASELLA.params[i].steps, Steps::Continuous));
        for index in knobs {
            for p in [0.1, 0.5, 0.9] {
                let at = |p: f32| module(&[(index, p)], 48000.0).controls;
                assert!(at(p) != at(p + 1e-4), "{} at {p}", CASELLA.params[index].id);
            }
        }
    }

    #[test]
    fn every_control_jumping_end_to_end_stays_finite_and_under_24_dbfs() {
        // one render a rate: every 0.125 s all controls jump at once to the next of four end
        // patterns, twice over, under key 0 held and key 127 coming and going
        let all: [fn(usize) -> bool; 4] = [|_| false, |_| true, |i| i % 2 == 1, |i| i % 2 == 0];
        for fs in RATES {
            let mut module = module(&[], fs);
            let len = (0.125 * fs) as usize;
            for (segment, pick) in all.into_iter().cycle().take(8).enumerate() {
                let mut events: Vec<(usize, EventKind)> = (0..PARAMS)
                    .map(|i| {
                        let desc = &CASELLA.params[i];
                        let value = if pick(i) { desc.max } else { desc.min };
                        let index = u16::try_from(i).unwrap();
                        (0, EventKind::Param { index, value })
                    })
                    .collect();
                if segment == 0 {
                    events.push((0, note(0, 100)));
                }
                let key = if segment % 2 == 0 {
                    note(127, 100)
                } else {
                    note_off(127)
                };
                events.push((len / 2, key));
                let y = process(&mut module, len, BLOCK, &events);
                let peak = y.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
                assert!(
                    peak.is_finite() && (peak < 15.85),
                    "{fs} Hz, segment {segment}: {peak}"
                );
            }
        }
    }
}
