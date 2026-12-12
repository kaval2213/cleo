//! Francesca: an 8-voice synthesizer of two channels a voice whose voice is a circuit model: the
//! key assigner's rotation of eight voices, nothing stolen; the key voltage linear in frequency,
//! held after the key; each channel a linear VCO under its FEET lever with its rising saw, its
//! pulse under the channel's PWM oscillator, its triangle and the triangle's sine; each channel's
//! white noise for every voice; the mixer's node through the IG00156 high pass into its low pass
//! under the filter envelope, BRILLIANCE, RESONANCE and KEYBOARD CONTROL BRILLIANCE, the sine
//! beside them; both into the amplifier under its envelope, LEVEL and KEYBOARD CONTROL LEVEL;
//! SUSTAIN lengthening the releases; MIX blending the channels; the touch response, velocity and
//! pressure moving each voice's brilliance, level and pitch; the ribbon on every voice's key
//! voltage; portamento and glissando gliding each voice from its last key; the ring modulator's
//! sine carrier under its envelope, the wah and the pedal's volume; the orchestra effect, a
//! bucket brigade's delay moved by two sines and two VCAs swinging the outputs in antiphase. The
//! voices render in two groups of four. The cited parts are the service manual's (the M board
//! p. 41, its chips p. 42 and p. 52, R51 and R52 p. 39, KBC1 and KBC2 p. 15, the pitch adjustment
//! p. 43, the SUB board p. 29, TWS p. 17, TRG1–TRG5 pp. 19–25, PRA p. 53, OE1 p. 55, OE2 p. 57)
//! and the owner's manual's.

use crate::circuit::{Ramp, comparator_edges, passes};
use crate::note_block::{NotePattern, NotePlayer, Play};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::{
    BlepEdges, BlepTable, Ig00156, Interpolator, Kernel, Noise, Oversampler, Response, Svf,
    fixed_point, ig00156_hz, ig00156_q,
};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit, VoiceGroup,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{LN_10, PI};
use std::ops::Range;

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

const fn button(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        steps: Steps::Count(2),
        unit: None,
        ..position(id, name, default)
    }
}

/// An envelope's time slider, `bottom` seconds at 0, shown in ms.
macro_rules! envelope_time {
    ($id:expr, $name:literal, $bottom:expr) => {
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * slider_seconds(f64::from(p), $bottom)) as f32),
            ..position($id, $name, 0.0)
        }
    };
}

/// Each channel's parameters in the order of the indices below, then the global ones.
macro_rules! params {
    ($($channel:literal),*) => {
        &[
            $(
                ParamDesc {
                    max: (FEET_LABELS.len() - 1) as f32,
                    steps: Steps::Labels(FEET_LABELS),
                    unit: None,
                    ..position(concat!("feet-", $channel), "francesca-feet", 1.0)
                },
                ParamDesc {
                    unit: Some(Unit::Hz),
                    shown: Some(|p| pwm_hz(f64::from(p)) as f32),
                    ..position(concat!("pwm-speed-", $channel), "francesca-pwm-speed", 0.3)
                },
                position(concat!("pw-", $channel), "francesca-pw", 0.0),
                position(concat!("pwm-", $channel), "francesca-pwm", 0.0),
                button(concat!("square-", $channel), "francesca-square", 0.0),
                button(concat!("saw-", $channel), "francesca-saw", 1.0),
                position(concat!("noise-", $channel), "francesca-noise", 0.0),
                position(concat!("sine-", $channel), "francesca-sine", 0.0),
            )*
            ParamDesc {
                unit: Some(Unit::Cents),
                shown: Some(|p| (1200.0 * detune_ratio(f64::from(p)).log2()) as f32),
                ..position("detune", "francesca-detune", 0.5)
            },
            $(
                position(concat!("hpf-", $channel), "francesca-hpf", 0.0),
                position(concat!("hpf-res-", $channel), "francesca-hpf-res", 0.0),
                position(concat!("lpf-", $channel), "francesca-lpf", 1.0),
                position(concat!("lpf-res-", $channel), "francesca-lpf-res", 0.0),
                position(concat!("il-", $channel), "francesca-il", 0.0),
                position(concat!("al-", $channel), "francesca-al", 0.0),
                envelope_time!(concat!("vcf-attack-", $channel), "francesca-attack", ATTACK_S),
                envelope_time!(concat!("vcf-decay-", $channel), "francesca-decay", DECAY_S),
                envelope_time!(concat!("vcf-release-", $channel), "francesca-release", DECAY_S),
            )*
            position("brilliance", "francesca-brilliance", 0.5),
            position("resonance", "francesca-resonance", 0.5),
            position("brilliance-low", "francesca-brilliance-low", 0.5),
            position("brilliance-high", "francesca-brilliance-high", 0.5),
            $(
                position(concat!("vcf-level-", $channel), "francesca-vcf-level", 1.0),
                envelope_time!(concat!("vca-attack-", $channel), "francesca-attack", ATTACK_S),
                envelope_time!(concat!("vca-decay-", $channel), "francesca-decay", DECAY_S),
                position(concat!("vca-sustain-", $channel), "francesca-vca-sustain", 1.0),
                ParamDesc {
                    default: 0.23,
                    ..envelope_time!(concat!("vca-release-", $channel), "francesca-release", DECAY_S)
                },
                position(concat!("level-", $channel), "francesca-level", 1.0),
            )*
            position("level-low", "francesca-level-low", 0.5),
            position("level-high", "francesca-level-high", 0.5),
            envelope_time!("sustain", "francesca-sustain", DECAY_S),
            ParamDesc {
                max: 1.0,
                steps: Steps::Labels(&["francesca-sustain-1", "francesca-sustain-2"]),
                unit: None,
                ..position("sustain-mode", "francesca-sustain-mode", 0.0)
            },
            button("sustain-assigner", "francesca-sustain-assigner", 0.0),
            position("mix", "francesca-mix", 0.0),
            $(
                position(concat!("initial-brilliance-", $channel), "francesca-initial-brilliance", 0.0),
                position(concat!("initial-level-", $channel), "francesca-initial-level", 0.0),
                position(concat!("after-brilliance-", $channel), "francesca-after-brilliance", 0.0),
                position(concat!("after-level-", $channel), "francesca-after-level", 0.0),
            )*
            position("touch-pitch-bend", "francesca-pitch-bend", 1.0),
            position("touch-speed", "francesca-speed", 1.0),
            position("touch-vco", "francesca-vco", 1.0),
            position("touch-vcf", "francesca-vcf", 1.0),
            ParamDesc {
                max: (FUNCTION_LABELS.len() - 1) as f32,
                steps: Steps::Labels(FUNCTION_LABELS),
                unit: None,
                ..position("sub-function", "francesca-function", 0.0)
            },
            ParamDesc {
                unit: Some(Unit::Hz),
                shown: Some(|p| sub_hz(lever_v(f64::from(p))) as f32),
                ..position("sub-speed", "francesca-speed", 0.5)
            },
            position("sub-vco", "francesca-vco", 1.0),
            position("sub-vcf", "francesca-vcf", 1.0),
            position("sub-vca", "francesca-vca", 1.0),
            ParamDesc {
                min: -1.0,
                ..position("ribbon", "francesca-ribbon", 0.0)
            },
            ParamDesc {
                unit: Some(Unit::Ms),
                shown: Some(|p| (1000.0 * octave_glide_s(f64::from(p))) as f32),
                ..position("pg", "francesca-pg", 0.0)
            },
            ParamDesc {
                max: 1.0,
                steps: Steps::Labels(&["francesca-portamento", "francesca-glissando"]),
                unit: None,
                ..position("pg-mode", "francesca-pg-mode", 0.0)
            },
            button("pg-assigner", "francesca-pg-assigner", 0.0),
            ParamDesc {
                unit: Some(Unit::Hz),
                shown: Some(|p| rm_hz(lever_v(f64::from(p))) as f32),
                ..position("rm-speed", "francesca-speed", 0.5)
            },
            position("rm-depth", "francesca-depth", 1.0),
            ParamDesc {
                unit: Some(Unit::Ms),
                shown: Some(|p| (1000.0 * slider_seconds(1.0 - f64::from(p), ATTACK_S)) as f32),
                ..position("rm-attack", "francesca-attack-time", 1.0)
            },
            ParamDesc {
                unit: Some(Unit::Ms),
                shown: Some(|p| (1000.0 * slider_seconds(1.0 - f64::from(p), DECAY_S)) as f32),
                ..position("rm-decay", "francesca-decay-time", 1.0)
            },
            position("rm-modulation", "francesca-modulation", 1.0),
            ParamDesc {
                max: 1.0,
                steps: Steps::Labels(&["francesca-exp", "francesca-exp-wah"]),
                unit: None,
                ..position("foot-selector", "francesca-foot-selector", 0.0)
            },
            ParamDesc {
                max: 2.0,
                steps: Steps::Labels(&[
                    "francesca-orchestra-off",
                    "francesca-chorus",
                    "francesca-tremolo",
                ]),
                unit: None,
                ..position("oe-mode", "francesca-orchestra", 0.0)
            },
            position("oe-speed", "francesca-speed", 0.5),
            position("oe-depth", "francesca-depth", 0.5),
            ParamDesc {
                unit: Some(Unit::Cents),
                shown: Some(|p| (1200.0 * pitch_ratio(f64::from(p), 0.5).log2()) as f32),
                ..position("pitch-coarse", "francesca-pitch-coarse", 0.5)
            },
            ParamDesc {
                unit: Some(Unit::Cents),
                shown: Some(|p| (1200.0 * pitch_ratio(0.5, f64::from(p)).log2()) as f32),
                ..position("pitch-fine", "francesca-pitch-fine", 0.5)
            },
        ]
    };
}

const FEET_LABELS: &[&str] = &[
    "francesca-feet-16",
    "francesca-feet-8",
    "francesca-feet-5-1-3",
    "francesca-feet-4",
    "francesca-feet-2-2-3",
    "francesca-feet-2",
];

/// FUNCTION's SIO, SO, NSO, PO and NO3, in `Function`'s order.
const FUNCTION_LABELS: &[&str] = &[
    "francesca-function-sine",
    "francesca-function-saw-down",
    "francesca-function-saw-up",
    "francesca-function-square",
    "francesca-function-noise",
];

pub(crate) static FRANCESCA: ModuleType = ModuleType {
    id: "francesca",
    kind: Kind::Instrument,
    inputs: 0,
    params: params!("1", "2"),
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

// A channel's parameters, from its first (`CHANNEL`).
const FEET: usize = 0;
const PWM_SPEED: usize = 1;
const PW: usize = 2;
const PWM: usize = 3;
const SQUARE: usize = 4;
const SAW: usize = 5;
const NOISE: usize = 6;
const SINE: usize = 7;
const CHANNEL_PARAMS: usize = 8;
/// Channel I's and channel II's first parameter.
const CHANNEL: [usize; 2] = [0, CHANNEL_PARAMS];
const DETUNE: usize = 2 * CHANNEL_PARAMS;
// A channel's filter parameters, from its first (`FILTERS`).
const HPF: usize = 0;
const HPF_RES: usize = 1;
const LPF: usize = 2;
const LPF_RES: usize = 3;
const IL: usize = 4;
const AL: usize = 5;
const VCF_ATTACK: usize = 6;
const VCF_DECAY: usize = 7;
const VCF_RELEASE: usize = 8;
const FILTER_PARAMS: usize = 9;
/// Channel I's and channel II's first filter parameter.
const FILTERS: [usize; 2] = [DETUNE + 1, DETUNE + 1 + FILTER_PARAMS];
const BRILLIANCE: usize = DETUNE + 1 + 2 * FILTER_PARAMS;
const RESONANCE: usize = BRILLIANCE + 1;
const BRILLIANCE_LOW: usize = BRILLIANCE + 2;
const BRILLIANCE_HIGH: usize = BRILLIANCE + 3;
// A channel's amplifier parameters, from its first (`AMPLIFIERS`).
const VCF_LEVEL: usize = 0;
const VCA_ATTACK: usize = 1;
const VCA_DECAY: usize = 2;
const VCA_SUSTAIN: usize = 3;
const VCA_RELEASE: usize = 4;
const LEVEL: usize = 5;
const AMPLIFIER_PARAMS: usize = 6;
/// Channel I's and channel II's first amplifier parameter.
const AMPLIFIERS: [usize; 2] = [BRILLIANCE + 4, BRILLIANCE + 4 + AMPLIFIER_PARAMS];
/// KEYBOARD CONTROL LEVEL's LOW, then HIGH.
const LEVEL_LOW: usize = BRILLIANCE + 4 + 2 * AMPLIFIER_PARAMS;
const LEVEL_HIGH: usize = LEVEL_LOW + 1;
const SUSTAIN: usize = LEVEL_LOW + 2;
/// SUSTAIN I or II.
const SUSTAIN_MODE: usize = LEVEL_LOW + 3;
/// The SUSTAIN FOOT SWITCH ASSIGNER.
const SUSTAIN_ASSIGNER: usize = LEVEL_LOW + 4;
const MIX: usize = LEVEL_LOW + 5;
// A channel's touch response, from its first (`TOUCHES`).
const INITIAL_BRILLIANCE: usize = 0;
const INITIAL_LEVEL: usize = 1;
const AFTER_BRILLIANCE: usize = 2;
const AFTER_LEVEL: usize = 3;
const TOUCH_PARAMS: usize = 4;
/// Channel I's and channel II's first touch response parameter.
const TOUCHES: [usize; 2] = [MIX + 1, MIX + 1 + TOUCH_PARAMS];
/// The touch response's PITCH BEND lever: 0 down, the most; 1 up, nothing.
const PITCH_BEND: usize = MIX + 1 + 2 * TOUCH_PARAMS;
// The touch response's SPEED, VCO and VCF levers, then the sub oscillator's FUNCTION, SPEED and
// its VCO, VCF and VCA levers; every lever 0 down, the most; 1 up, nothing.
const TOUCH_SPEED: usize = PITCH_BEND + 1;
const TOUCH_VCO: usize = PITCH_BEND + 2;
const TOUCH_VCF: usize = PITCH_BEND + 3;
const SUB_FUNCTION: usize = PITCH_BEND + 4;
const SUB_SPEED: usize = PITCH_BEND + 5;
/// The sub oscillator's VCO, VCF and VCA levers.
const SUB_DEPTHS: [usize; 3] = [PITCH_BEND + 6, PITCH_BEND + 7, PITCH_BEND + 8];
/// The ribbon, MIDI pitch bend's state: −1 to 1.
const RIBBON: usize = PITCH_BEND + 9;
/// P/G: 0 SHORT, off; 1 LONG.
const PG: usize = PITCH_BEND + 10;
/// P/G SELECTOR: PORTAMENTO, GLISSANDO.
const PG_MODE: usize = PITCH_BEND + 11;
const PG_ASSIGNER: usize = PITCH_BEND + 12;
// The ring modulator's SPEED, DEPTH, ATTACK TIME, DECAY TIME and MODULATION levers, 0 down, 1 up.
const RM_SPEED: usize = PITCH_BEND + 13;
const RM_DEPTH: usize = PITCH_BEND + 14;
const RM_ATTACK: usize = PITCH_BEND + 15;
const RM_DECAY: usize = PITCH_BEND + 16;
const RM_MODULATION: usize = PITCH_BEND + 17;
/// FOOT PEDAL SELECTOR: EXP, EXP & WAH.
const FOOT_SELECTOR: usize = PITCH_BEND + 18;
/// The orchestra effect: OFF, CHORUS, TREMOLO; its SPEED and DEPTH knobs.
const OE_MODE: usize = PITCH_BEND + 19;
const OE_SPEED: usize = PITCH_BEND + 20;
const OE_DEPTH: usize = PITCH_BEND + 21;
/// PITCH's COARSE and FINE knobs, module controls.
const COARSE: usize = PITCH_BEND + 22;
const FINE: usize = PITCH_BEND + 23;
const PARAMS: usize = PITCH_BEND + 24;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrancescaState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for FrancescaState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| FRANCESCA.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for FrancescaState {
    fn module_type(&self) -> &'static ModuleType {
        &FRANCESCA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Francesca::new(self, setup.fs, setup.max_block))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Francesca(
            self.patterns[usize::from(index)].clone(),
        ))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &["pitch-coarse", "pitch-fine"]
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Francesca(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Francesca(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const VOICES: usize = 8;
/// The voices of a `VoiceGroup`.
const GROUP_VOICES: usize = 4;

// The key voltage: the octave and note ladders from TU, 4.000 V at the C6 key (MIDI 96, p. 43
// step 1); the IG00153 linear in it, the C6 key at C6 at 8' (p. 43 step 5).
const TU_V: f64 = 4.0;
const KEY_TOP: f64 = 96.0;
const C6_HZ: f64 = 2093.004522404789;
const HZ_PER_V: f64 = C6_HZ / TU_V;
/// FEET's multiples of 8': FT's currents through 80k, 40k, 20k, 10k, the D. MATRIX joining 5⅓'
/// and 2⅔' to two of them, so its fifths are just.
const FEET_RATIO: [f64; 6] = [0.5, 1.0, 1.5, 2.0, 3.0, 4.0];
/// DETUNE CH II's ±1 semitone at its ends, a linear ratio ("check").
const DETUNE_SPAN: f64 = 0.059_463_094_359_295_26;
/// Each voice's and channel's residual after VR2 and VR3, uniform in ±1 cent (p. 43 step 3).
const SPREAD_CENTS: [[f64; 2]; VOICES] = [
    [-0.7428595944616008, -0.0014442751197700776],
    [0.20299671524671492, -0.9426219832561109],
    [-0.7041478308450881, 0.856422045920739],
    [-0.8591588476916063, -0.740452101201404],
    [0.8966569065835501, 0.24376718559276567],
    [-0.26201375254041803, 0.022780043606525302],
    [0.3256859050335985, -0.4493823684777414],
    [-0.7240638542660893, 0.5760791890079837],
];
/// The core's increment's ceiling: a key past the keyboard at 2' asks for more than the rate.
// shortcut: the pitch stops rising past it (MIDI 118 at 2' and 44100 Hz); fold it if a test needs
// those keys
const MOST_INCREMENT: f64 = 0.45;

// The IG00158's waves in volts: SO the saw inverted, rising; PO against PWO; TO the fold; SIO its
// sine through a pair's tanh, set for the least distortion, at twice the rate.
const SAW_PP: f64 = 3.5;
/// Not given ("check").
const PULSE_PP: f64 = 3.5;
const TRI_PP: f64 = 3.2;
const SINE_PP: f64 = 3.0;
const K_SINE: f64 = 1.40;
/// The sine's shaper, the filters and the amplifiers at twice the rate.
const OVERSAMPLE_LOG2: u32 = 1;
const OVERSAMPLE: usize = 1 << OVERSAMPLE_LOG2;
/// PW's 50 % to 90 %, PWM 10 swinging ±20 % (the owner's: PW at 75 % with PWM 10 sweeps PW's
/// whole range).
const PW_LOW: f64 = 0.5;
const PW_HIGH: f64 = 0.9;
const PWM_DEPTH: f64 = 0.2;

// The SUB board's PWM oscillators (IG00150s): a triangle ±1, exponential in SPEED.
const SPEED_LOW_HZ: f64 = 0.7;
const SPEED_HIGH_HZ: f64 = 60.0;
/// Each channel's PWM oscillator's phase at the module's start.
const PWM_PHASE: [f64; 2] = [0.25, 0.35];

// The noise: one white source a channel into its NOISE VCA, σ 1.0 V at NOISE 10 ("check").
const NOISE_SIGMA_V: f64 = 1.0;
const NOISE_SEEDS: [u32; 2] = [2463534242, 88675123];

/// The voices' sum at full scale.
const FULL_SCALE_V: f64 = 5.0;

// The filters: R51's (R52's) resistors into FH, the high pass's Vf, and FL, the low pass's, from
// the HPF and LPF sliders, BRILLIANCE, KC (TF, AB, IB and SUB alike) and the filter envelope; R6
// and R7 make both nodes' scales a slider's volts.
const R_SLIDER: f64 = 39e3;
const R_BRILLIANCE: [f64; 2] = [680e3, 220e3];
const R_KC: [f64; 2] = [120e3, 39e3];
const R_ENVELOPE: [f64; 2] = [100e3, 47e3];
/// HPF, LPF, RES, RESONANCE: 0 to 10 V ("check").
const SLIDER_V: f64 = 10.0;
/// BRILLIANCE from +15 V (down, brighter) to −15 V ("check").
const BRILLIANCE_V: f64 = 15.0;
/// KEYBOARD CONTROL BRILLIANCE at the keyboard's ends ("check"), nothing at its middle key.
const KC_V: f64 = 5.0;
const KC_MIDDLE: f64 = 66.0;
const KC_SPAN: f64 = 30.0;

// The IG00152 with IC1: OUT rests at IL (0 to −5 V), the attack toward AL (0 to +5 V), the decay
// toward 0 V; IC1 slews it at `dv/dt = (1 V / τ) tanh((target − v) / 1 V)`.
const ENVELOPE_V: f64 = 5.0;
/// IC1's tanh scale ("check").
const SLEW_V: f64 = 1.0;
/// The attack ends this close to its target ("check").
const DONE_V: f64 = 0.05;
/// A stated time over `τ`: a full step to within `DONE_V`, `ln(sinh 5 / sinh 0.05)`.
const FILTER_STEPS: f64 = 7.302_123_060_083_72;
/// A's, then D's and R's time at the slider's bottom, a thousand times it at the top,
/// exponential between ("check").
const ATTACK_S: f64 = 1e-3;
const DECAY_S: f64 = 10e-3;

// The IG00159 with IC2: OUT rests at 0 V, the attack toward +10 V, the decay toward S (0 to
// 10 V), on the IG00152's law and times.
const AMP_V: f64 = 10.0;
/// A stated time over `τ`: a full step to within `DONE_V`, `ln(sinh 10 / sinh 0.05)`.
const AMP_STEPS: f64 = 12.302_168_458_982_937;
/// A released voice stops once both amplifier envelopes are below it.
const FREE_V: f64 = 1e-3;

// IC5's LC (R51, R52): LEVEL through 560k, KEYBOARD CONTROL LEVEL (TI, TA) through 270k, in
// LEVEL's volts, 0 to 10 V ("check").
const LEVEL_V: f64 = 10.0;
const R_LEVEL: f64 = 560e3;
const R_KB: f64 = 270e3;

// The touch response (TWS, TRG1–TRG5): b, the initial touch, and a, the after touch, 5 V at
// MIDI 127, linear ("check"); the TRG VCAs unity at a slider's 10 V ("check").
const TOUCH_V: f64 = 5.0;
/// a's lag: 100k on 1 µF.
const AFTER_S: f64 = 0.1;
/// c, b's pulse at the key: 1 µF into 100k.
const PULSE_S: f64 = 0.1;
/// Panel 2's levers: 0 V up to +10.6 V down.
const LEVER_V: f64 = 10.6;
/// The VIB pin's ratio a volt of TP (TV alike) through 56k, at DETUNE CH II's scale: its ±15 V
/// through 1M giving `DETUNE_SPAN`; 7.08 %.
const PITCH_PER_V: f64 = DETUNE_SPAN * 1e6 / (R_TV * 15.0);
const R_TV: f64 = 56e3;

// The SUB board's sub oscillator (IC5, an IG00150): VC3, the SPEED lever, and VC4, SP, through
// 120k each, on the PWM oscillators' law over the lever's volts; FUNCTION's wave into IC13 is SUO.
const SUB_SINE_PP: f64 = 3.2;
const SUB_SAW_PP: f64 = 3.5;
/// PO: IC6 comparing SIO with 0 V, swinging ±13 V, through 15k onto 1.8k.
const SUB_SQUARE_PP: f64 = 2.0 * 13.0 * 1.8e3 / 16.8e3;
/// NO3: IC1 2/2 through 22k onto 0.1 µF and 3.3k; σ 1.0 V ("check").
const SUB_NOISE_HZ: f64 = 1.0 / (2.0 * PI * (22e3 * 3.3e3 / 25.3e3) * 0.1e-6);
const SUB_NOISE_SIGMA_V: f64 = 1.0;
const SUB_NOISE_SEED: u32 = 521288629;
/// The depths: VI into the V lines through 100k, AM into LC through 180k.
const R_VI: f64 = 100e3;
const R_AM: f64 = 180e3;

/// P/G's octave at SHORT, its LONG 100 times it (the owner's "about 2 seconds per octave").
const PG_SHORT_S: f64 = 0.02;

// PRA's carrier (IC9, an IG00150): VC1, the SPEED lever, through 100k and VC2, DEPTH's share of
// E0, through 180k; 0.7 Hz up to 100 Hz down, exponential, going on above ("check").
const RM_LOW_HZ: f64 = 0.7;
const RM_HIGH_HZ: f64 = 100.0;
const R_RM_SPEED: f64 = 100e3;
const R_RM_DEPTH: f64 = 180e3;
/// E0's release pin, 2DT: +15 V through 6.8k over 3.3k.
const RM_RELEASE_V: f64 = 15.0 * 3.3e3 / (6.8e3 + 3.3e3);

// The EXP-WAH circuit: IC2 1/2's all-pass on 10k onto 33 nF; IC1 2/2's on R1 onto 8.2 nF, R1
// VR1 at 0 and 10k across the photocell, dark, then lit at 500 Ω ("check"); node B's
// conductances, WI through 10k, IC2 1/2 through 470, IC1 1/2's 10k input; IC2 2/2's gain, VR2
// (B100K) at its centre over 10k ("check").
const WAH_TAU: f64 = 10e3 * 33e-9;
const WAH_C: f64 = 8.2e-9;
const WAH_R: [f64; 2] = [10e3, 10e3 * 500.0 / (10e3 + 500.0)];
const WAH_NODE: f64 = 1.0 / 10e3 + 1.0 / 470.0 + 1.0 / 10e3;
const WAH_ALPHA: f64 = 1.0 / 10e3 / WAH_NODE;
const WAH_BETA: f64 = 1.0 / 470.0 / WAH_NODE;
const WAH_GAIN: f64 = 50e3 / 10e3;
/// The photocells' lag, which also smooths CC 11's steps ("check").
const PEDAL_S: f64 = 0.02;

// The orchestra effect (OE1 p. 55, OE2 p. 57). IC3's rate, the fast sine's, over SPEED by the
// owner's ranges, CHORUS then TREMOLO, exponential ("check"); IC5 at IC3's 0.022 µF over its
// 0.1 µF ("check" the trims).
const OE_HZ: [[f64; 2]; 2] = [[0.5, 5.0], [5.0, 20.0]];
const OE_SLOW: f64 = 0.022 / 0.1;
/// L's peak at DEPTH up: SIO's 3.2 V p-p (p. 52) through IC4's and IC6's gain of 2.
const OE_L_V: f64 = 2.0 * 1.6;
/// TREMOLO's DO' through 150k into DEPTH's B500K.
const OE_TREMOLO_DEPTH: f64 = 500e3 / (150e3 + 500e3);
/// Each VCA's control at rest in L's volts: +15 V through 330k against L's 100k.
const OE_VCA_REST_V: f64 = 15.0 * 100e3 / 330e3;
/// The MN3001's 512 stages at a 50 kHz clock at rest, ±0.5 ms at the clock node's ±3.2 V
/// ("check" both).
const OE_STAGES: f64 = 512.0;
const OE_DELAY_S: f64 = 5.12e-3;
const OE_DELAY_PER_V: f64 = 0.5e-3 / OE_L_V;
/// IC3's and IC5's unity-gain Sallen–Keys: 10k, 10k, 0.0018 µF back, 680 pF down.
const OE_SK: [f64; 4] = [10e3, 10e3, 1.8e-9, 680e-12];
/// The preamp's 39k with 220 pF.
const OE_PRE_HZ: f64 = 1.0 / (2.0 * PI * 39e3 * 220e-12);
/// IC2: O1 through 100k, the wet sum through 68k.
const OE_DRY: f64 = (1.0 / 100e3) / (1.0 / 100e3 + 1.0 / 68e3);
/// The FETs' gates through 10k onto 2.2 µF beside 100k ("check").
const OE_FADE_S: f64 = 0.02;

/// An octave's glide at the P/G slider's `p`.
fn octave_glide_s(p: f64) -> f64 {
    PG_SHORT_S * exp(p * 2.0 * LN_10)
}

/// TU's ratio on PITCH: COARSE linear in TU each half to −500 and +700 cents, FINE ±30 cents
/// linear (the specifications).
fn pitch_ratio(coarse: f64, fine: f64) -> f64 {
    let x = 2.0 * coarse - 1.0;
    let coarse_span = if x < 0.0 {
        1.0 - (-5.0_f64 / 12.0).exp2()
    } else {
        (7.0_f64 / 12.0).exp2() - 1.0
    };
    let fine_span = (30.0_f64 / 1200.0).exp2() - 1.0;
    1.0 + coarse_span * x + fine_span * (2.0 * fine - 1.0)
}

/// TU's ratio on the ribbon: twice at +1, half at −1, linear in volts each half.
fn ribbon_ratio(bend: f64) -> f64 {
    if bend < 0.0 {
        1.0 + bend / 2.0
    } else {
        1.0 + bend
    }
}

fn pwm_hz(p: f64) -> f64 {
    SPEED_LOW_HZ * (SPEED_HIGH_HZ / SPEED_LOW_HZ).powf(p)
}

/// A panel 2 lever's volts.
fn lever_v(p: f64) -> f64 {
    LEVER_V * (1.0 - p)
}

/// The sub oscillator's rate from VI's volts, the SPEED lever's and SP.
fn sub_hz(v: f64) -> f64 {
    SPEED_LOW_HZ * exp((SPEED_HIGH_HZ / SPEED_LOW_HZ).ln() * v / LEVER_V)
}

/// The ring modulator's carrier rate from VI's volts, SPEED's and DEPTH's share of E0.
fn rm_hz(v: f64) -> f64 {
    RM_LOW_HZ * exp((RM_HIGH_HZ / RM_LOW_HZ).ln() * v / LEVER_V)
}

/// The wah's peak, where the two all-passes turn 180 degrees, `1 / (2π √(R1 C τ))`, exponential
/// in the light between R1's ends ("check" the photocell's law).
fn wah_hz(light: f64) -> f64 {
    let [dark, lit] = WAH_R.map(|r| 1.0 / (2.0 * PI * (r * WAH_C * WAH_TAU).sqrt()));
    dark * exp((lit / dark).ln() * light)
}

/// IC3's rate, the fast sine's, at SPEED's `s`.
fn oe_hz(s: f64, tremolo: bool) -> f64 {
    let [low, high] = OE_HZ[usize::from(tremolo)];
    low * (high / low).powf(s)
}

/// The Sallen–Key's corner and Q.
fn oe_sk() -> (f64, f64) {
    let [r1, r2, c1, c2] = OE_SK;
    let root = (r1 * r2 * c1 * c2).sqrt();
    (1.0 / (2.0 * PI * root), root / ((r1 + r2) * c2))
}

/// The sum of four uniforms, the Gaussian's stand-in, its σ `1 / √0.75`.
// shortcut: four uniforms' sum stands for a Gaussian, as Casella's, exact on every platform;
// upgrade if a test needs its tails
fn four_uniforms(noise: &mut Noise) -> f64 {
    noise.by_ref().take(4).map(f64::from).sum()
}

fn slider_seconds(p: f64, bottom_s: f64) -> f64 {
    bottom_s * exp(p * 3.0 * LN_10)
}

/// KEYBOARD CONTROL BRILLIANCE's volts at a key, LOW and HIGH its levers (0 down, brighter; 0.5
/// nothing): each acts linearly from the middle key to its end.
fn kc_v(key: u8, low: f64, high: f64) -> f64 {
    let n = f64::from(key);
    let below = ((KC_MIDDLE - n) / KC_SPAN).max(0.0);
    let above = ((n - KC_MIDDLE) / KC_SPAN).max(0.0);
    KC_V * ((1.0 - 2.0 * low) * below + (1.0 - 2.0 * high) * above)
}

/// A filter's Vf in a slider's volts: `chip` 0 the high pass, 1 the low pass.
fn vf_v(chip: usize, slider: f64, brilliance_v: f64, envelope_v: f64, kc_v: f64) -> f64 {
    SLIDER_V * slider
        + brilliance_v * R_SLIDER / R_BRILLIANCE[chip]
        + envelope_v * R_SLIDER / R_ENVELOPE[chip]
        + kc_v * R_SLIDER / R_KC[chip]
}

/// VQ: RES (1 the most) and RESONANCE (0 the most) through 220k each, their mean.
fn q(res: f64, resonance: f64) -> f64 {
    ig00156_q(SLIDER_V * ((1.0 - res) + resonance) / 2.0)
}

/// IC5's gain: LEVEL (0 to 1), KEYBOARD CONTROL LEVEL's volts and the sub oscillator's AM,
/// nothing below 0 (the OTA's bias does not reverse).
fn level_gain(level: f64, kb_v: f64, am_v: f64) -> f64 {
    (level + R_LEVEL / R_KB * kb_v / LEVEL_V + R_LEVEL / R_AM * am_v / LEVEL_V).max(0.0)
}

fn detune_ratio(p: f64) -> f64 {
    1.0 + DETUNE_SPAN * (2.0 * p - 1.0)
}

/// The YM26700's key voltage of a register in MIDI half steps; keys past the 61 continue the rule.
fn key_v(semitones: f64) -> f64 {
    TU_V * ((semitones - KEY_TOP) / 12.0).exp2()
}

/// PO's high share at the PWM oscillator's `lfo` (±1).
fn width(pw: f64, pwm: f64, lfo: f64) -> f64 {
    PW_LOW + (PW_HIGH - PW_LOW) * pw + PWM_DEPTH * pwm * lfo
}

/// The mixer's node: each wave switched on and NI through 150k onto it, 150k to ground, so NI
/// always loads it.
fn node_gain(waves_on: usize) -> f64 {
    1.0 / (waves_on as f64 + 2.0)
}

fn triangle(phase: f64) -> f64 {
    TRI_PP / 2.0 * (2.0 * (2.0 * phase - 1.0).abs() - 1.0)
}

fn sine_of(triangle_v: f64) -> f64 {
    SINE_PP / 2.0 * tanh(K_SINE * triangle_v / (TRI_PP / 2.0)) / tanh(K_SINE)
}

/// A channel's panel.
#[derive(Clone, Copy, PartialEq)]
struct ChannelControls {
    feet: f64,
    pw: f64,
    pwm: f64,
    saw: bool,
    square: bool,
    node_gain: f64,
    sine: f64,
    /// The high pass's and the low pass's slider and Q.
    sliders: [f64; 2],
    q: [f64; 2],
    envelope: Segments,
    vcf_level: f64,
    level: f64,
    amplifier: Segments,
    /// INITIAL BRILLIANCE, INITIAL LEVEL, AFTER BRILLIANCE, AFTER LEVEL: their TRG VCAs' gains.
    touch: [f64; TOUCH_PARAMS],
}

/// The foot switch's lines as the groups have them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Foot {
    /// The sustain control on the release pins.
    sustaining: bool,
    /// CC 64.
    pedal: bool,
}

#[derive(PartialEq)]
struct Controls {
    fs: f64,
    foot: Foot,
    channels: [ChannelControls; 2],
    /// Channel II's ratio.
    detune: f64,
    brilliance_v: f64,
    /// KEYBOARD CONTROL BRILLIANCE's LOW and HIGH.
    brilliance_keys: [f64; 2],
    /// KEYBOARD CONTROL LEVEL's LOW and HIGH.
    level_keys: [f64; 2],
    /// TRG4's gain of c into TP.
    pitch_bend: f64,
    /// TRG3's gains of a into TRG5's TV and IC17's TF.
    touch_vco: f64,
    touch_vcf: f64,
    /// The sub oscillator's VCO, VCF and VCA levers' shares of SUO.
    sub_depths: [f64; 3],
    /// c's decay a sample.
    pulse_decay: f64,
    /// TU's ratio on PITCH and the ribbon.
    tu: f64,
    /// The register's most half steps a sample while P/G is on.
    glide: Option<f64>,
    glissando: bool,
    /// A released voice's SH samples: SUSTAIN II with its control enabled.
    sh_follows: bool,
}

impl Controls {
    fn new(params: &[f32; PARAMS], fs: f64, foot: Foot) -> Self {
        let resonance = f64::from(params[RESONANCE]);
        let sustain_s = slider_seconds(f64::from(params[SUSTAIN]), DECAY_S);
        // the attack's, the decay's and the release's rate from their sliders; with the sustain
        // control on, a release pin takes the longer of R's and SUSTAIN's times
        let rates = |steps: f64, [a, d, r]: [f64; 3]| {
            let r_s = slider_seconds(r, DECAY_S);
            let r_s = if foot.sustaining {
                r_s.max(sustain_s)
            } else {
                r_s
            };
            [slider_seconds(a, ATTACK_S), slider_seconds(d, DECAY_S), r_s].map(|t| steps / (fs * t))
        };
        let channels = [0, 1].map(|ch| {
            let p = |index: usize| f64::from(params[CHANNEL[ch] + index]);
            let filter = |index: usize| f64::from(params[FILTERS[ch] + index]);
            let amplifier = |index: usize| f64::from(params[AMPLIFIERS[ch] + index]);
            let on = |index: usize| p(index) >= 0.5;
            ChannelControls {
                feet: FEET_RATIO[(p(FEET).round() as usize).min(FEET_RATIO.len() - 1)],
                pw: p(PW),
                pwm: p(PWM),
                saw: on(SAW),
                square: on(SQUARE),
                node_gain: node_gain(usize::from(on(SAW)) + usize::from(on(SQUARE))),
                sine: p(SINE),
                sliders: [filter(HPF), filter(LPF)],
                q: [q(filter(HPF_RES), resonance), q(filter(LPF_RES), resonance)],
                envelope: Segments {
                    rest_v: -ENVELOPE_V * filter(IL),
                    peak_v: ENVELOPE_V * filter(AL),
                    sustain_v: 0.0,
                    rates: rates(
                        FILTER_STEPS,
                        [VCF_ATTACK, VCF_DECAY, VCF_RELEASE].map(filter),
                    ),
                },
                vcf_level: amplifier(VCF_LEVEL),
                level: amplifier(LEVEL),
                amplifier: Segments {
                    rest_v: 0.0,
                    peak_v: AMP_V,
                    sustain_v: AMP_V * amplifier(VCA_SUSTAIN),
                    rates: rates(
                        AMP_STEPS,
                        [VCA_ATTACK, VCA_DECAY, VCA_RELEASE].map(amplifier),
                    ),
                },
                touch: [
                    INITIAL_BRILLIANCE,
                    INITIAL_LEVEL,
                    AFTER_BRILLIANCE,
                    AFTER_LEVEL,
                ]
                .map(|index| f64::from(params[TOUCHES[ch] + index])),
            }
        });
        let p = |index: usize| f64::from(params[index]);
        let on = |index: usize| p(index) >= 0.5;
        let enabled = |assigner: usize| (!on(assigner)) || foot.pedal;
        Self {
            fs,
            foot,
            channels,
            detune: detune_ratio(p(DETUNE)),
            brilliance_v: BRILLIANCE_V * (1.0 - 2.0 * p(BRILLIANCE)),
            brilliance_keys: [p(BRILLIANCE_LOW), p(BRILLIANCE_HIGH)],
            level_keys: [p(LEVEL_LOW), p(LEVEL_HIGH)],
            pitch_bend: lever_v(p(PITCH_BEND)) / SLIDER_V,
            touch_vco: lever_v(p(TOUCH_VCO)) / SLIDER_V,
            touch_vcf: lever_v(p(TOUCH_VCF)) / SLIDER_V,
            sub_depths: SUB_DEPTHS.map(|index| 1.0 - p(index)),
            pulse_decay: exp(-1.0 / (PULSE_S * fs)),
            tu: pitch_ratio(p(COARSE), p(FINE)) * ribbon_ratio(p(RIBBON)),
            glide: ((p(PG) > 0.0) && enabled(PG_ASSIGNER))
                .then(|| 12.0 / (octave_glide_s(p(PG)) * fs)),
            glissando: on(PG_MODE),
            sh_follows: on(SUSTAIN_MODE) && enabled(SUSTAIN_ASSIGNER),
        }
    }
}

/// An envelope's levels and its segments' rates (a stated time's share a sample): attack,
/// decay, release.
#[derive(Clone, Copy, PartialEq)]
struct Segments {
    rest_v: f64,
    peak_v: f64,
    sustain_v: f64,
    rates: [f64; 3],
}

/// An IG00152 or IG00159 with the IG00151 slewing OUT: at rest, a gate's rise starts the attack
/// from where OUT stands; within `DONE_V` of the peak the decay; the gate's fall the release.
#[derive(Clone, Copy, Default)]
struct Envelope {
    v: f64,
    attacking: bool,
    held: bool,
}

impl Envelope {
    /// The volts one sample on: each sample solves the slew with `tanh(e) / e` held at its start.
    fn tick(&mut self, gate: bool, s: &Segments) -> f64 {
        self.attacking |= gate && !self.held;
        self.held = gate;
        self.attacking &= gate && (self.v < s.peak_v - DONE_V);
        let (target, rate) = match (self.attacking, gate) {
            (true, _) => (s.peak_v, s.rates[0]),
            (false, true) => (s.sustain_v, s.rates[1]),
            (false, false) => (s.rest_v, s.rates[2]),
        };
        let e = (target - self.v) / SLEW_V;
        let shape = if e.abs() > 1e-9 { tanh(e) / e } else { 1.0 };
        self.v += (target - self.v) * (1.0 - exp(-rate * shape));
        self.v
    }
}

/// The waves of a core, in volts: SO, PO, TO.
type Waves = [f64; 3];

/// A channel's IG00153 core, a falling ramp read as SO's rising phase, and its IG00158's waves
/// band limited by their edges' residuals.
struct Core {
    phase: f64,
    /// SO's, PO's and TO's.
    edges: [BlepEdges; 3],
    sine: Oversampler,
}

impl Core {
    fn new(fs: f64) -> Self {
        Self {
            phase: 0.0,
            edges: [const { BlepEdges::new() }; 3],
            sine: Oversampler::new(OVERSAMPLE_LOG2, fs),
        }
    }

    /// The waves one sample on, `cleo_dsp`'s `LATENCY` late, PO high for the share `width`,
    /// vanishing past 100 %; and SIO at the high rate, the oversampler's up later.
    // shortcut: a moved width changes the naive pulse without a residual, as Casella's; add one
    // if a take clicks
    fn tick(
        &mut self,
        table: &BlepTable,
        increment: f64,
        width: f64,
    ) -> (Waves, [f64; OVERSAMPLE]) {
        let phase = self.phase;
        let [saw, pulse, tri] = &mut self.edges;
        let add = |edges: &mut BlepEdges, t: f64, jump: f64, slope: f64| {
            edges.add(table, 1.0 - t, jump as f32, slope as f32);
        };
        passes(phase, increment, 0.0, |t| add(saw, t, -SAW_PP, 0.0));
        // the falling ramp below its value at `at` from there to its reset
        let at = (1.0 - width).max(0.0);
        if at > 0.0 {
            for (t, rises) in comparator_edges(Ramp::Falling, phase, increment, at) {
                add(pulse, t, if rises { PULSE_PP } else { -PULSE_PP }, 0.0);
            }
        }
        let corner = 4.0 * TRI_PP * increment;
        passes(phase, increment, 0.5, |t| add(tri, t, 0.0, corner));
        passes(phase, increment, 0.0, |t| add(tri, t, 0.0, -corner));
        let p = (phase + increment).fract();
        self.phase = p;
        let so = f64::from(saw.push((SAW_PP * (p - 0.5)) as f32));
        let high = if p >= at { PULSE_PP } else { -PULSE_PP };
        let po = f64::from(pulse.push((high / 2.0) as f32));
        let to = f64::from(tri.push(triangle(p) as f32));
        let mut up = [0.0; OVERSAMPLE];
        self.sine.up(to as f32, &mut up);
        ([so, po, to], up.map(|x| sine_of(f64::from(x))))
    }
}

/// Every voice's sources a sample: each channel's PWM oscillator (±1) and NI's volts; MIX; each
/// voice's after touch a; the sub oscillator's SUO; and for `end`, MODULATION's wiper as O1's
/// gain, the pedal's light, the orchestra effect's L1 and L2 and its share of the outputs.
#[derive(Clone, Copy, Default)]
struct Shared {
    lfo: [f64; 2],
    noise_v: [f64; 2],
    mix: f64,
    after_v: [f64; VOICES],
    sub_v: f64,
    ring: f64,
    light: f64,
    oe_l: [f64; 2],
    oe_on: f64,
}

/// The SUB board's sources for every voice: the channels' PWM oscillators and noise, the sub
/// oscillator; TWS's after touch of each voice, whose largest is SP; PRA's carrier with its
/// envelope E0 and the pedal's light; OE1's two sines and the FETs' gates.
struct Instrument {
    fs: f64,
    phases: [f64; 2],
    increments: [f64; 2],
    noise: [Noise; 2],
    sigmas_v: [f64; 2],
    mix: f64,
    /// Each voice's pressure in volts, 0 V while its key is up.
    pressed_v: [f64; VOICES],
    after_v: [f64; VOICES],
    after_lag: f64,
    table: BlepTable,
    sub: Core,
    function: usize,
    /// The SPEED lever's volts.
    sub_speed_v: f64,
    /// TRG5's gain of the largest a into SP.
    sp_gain: f64,
    no3: Noise,
    /// NO3's pole's state, its share a sample and the gain to its σ.
    no3_v: f64,
    no3_pole: f64,
    no3_gain: f64,
    /// The KAS's TR: any key down.
    key_down: bool,
    e0: Envelope,
    e0_segments: Segments,
    rm_phase: f64,
    /// The SPEED lever's volts, DEPTH's share of E0, MODULATION's of RMO.
    rm_speed_v: f64,
    rm_depth: f64,
    modulation: f64,
    /// CC 11, 0–1, and the light following it.
    pedal: f64,
    light: f64,
    light_lag: f64,
    /// IC3's and IC5's phases, IC3's cycles a sample, L's peak.
    oe_phases: [f64; 2],
    oe_increment: f64,
    oe_peak_v: f64,
    /// ON's share of the outputs, moving toward `oe_target` by `oe_fade` a sample.
    oe_on: f64,
    oe_target: bool,
    oe_fade: f64,
}

impl Instrument {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let no3_k = exp(-2.0 * PI * SUB_NOISE_HZ / fs);
        let mut instrument = Self {
            fs,
            phases: PWM_PHASE,
            increments: [0.0; 2],
            noise: NOISE_SEEDS.map(Noise::new),
            sigmas_v: [0.0; 2],
            mix: 0.0,
            pressed_v: [0.0; VOICES],
            after_v: [0.0; VOICES],
            after_lag: 1.0 - exp(-1.0 / (AFTER_S * fs)),
            table: BlepTable::new(),
            sub: Core::new(fs),
            function: 0,
            sub_speed_v: 0.0,
            sp_gain: 0.0,
            no3: Noise::new(SUB_NOISE_SEED),
            no3_v: 0.0,
            no3_pole: 1.0 - no3_k,
            no3_gain: SUB_NOISE_SIGMA_V * ((1.0 + no3_k) / (1.0 - no3_k)).sqrt() * 0.75_f64.sqrt(),
            key_down: false,
            e0: Envelope::default(),
            e0_segments: Segments {
                rest_v: 0.0,
                peak_v: AMP_V,
                sustain_v: 0.0,
                rates: [0.0; 3],
            },
            rm_phase: 0.0,
            rm_speed_v: 0.0,
            rm_depth: 0.0,
            modulation: 0.0,
            pedal: 1.0,
            light: 1.0,
            light_lag: 1.0 - exp(-1.0 / (PEDAL_S * fs)),
            oe_phases: [0.0; 2],
            oe_increment: 0.0,
            oe_peak_v: 0.0,
            oe_on: 0.0,
            oe_target: false,
            oe_fade: 1.0 / (OE_FADE_S * fs),
        };
        instrument.set_params(params);
        instrument
    }

    fn set_params(&mut self, params: &[f32; PARAMS]) {
        for (channel, first) in CHANNEL.into_iter().enumerate() {
            self.increments[channel] = pwm_hz(f64::from(params[first + PWM_SPEED])) / self.fs;
            self.sigmas_v[channel] = NOISE_SIGMA_V * f64::from(params[first + NOISE]);
        }
        self.mix = f64::from(params[MIX]);
        self.function = (params[SUB_FUNCTION].round() as usize).min(FUNCTION_LABELS.len() - 1);
        self.sub_speed_v = lever_v(f64::from(params[SUB_SPEED]));
        self.sp_gain = lever_v(f64::from(params[TOUCH_SPEED])) / SLIDER_V;
        let p = |index: usize| f64::from(params[index]);
        // the levers down long, as the amplifier envelope's sliders up
        self.e0_segments.rates = [
            slider_seconds(1.0 - p(RM_ATTACK), ATTACK_S),
            slider_seconds(1.0 - p(RM_DECAY), DECAY_S),
            slider_seconds(1.0 - RM_RELEASE_V / AMP_V, DECAY_S),
        ]
        .map(|t| AMP_STEPS / (self.fs * t));
        self.rm_speed_v = lever_v(p(RM_SPEED));
        self.rm_depth = 1.0 - p(RM_DEPTH);
        self.modulation = 1.0 - p(RM_MODULATION);
        let mode = p(OE_MODE).round();
        let tremolo = mode >= 2.0;
        self.oe_increment = oe_hz(p(OE_SPEED), tremolo) / self.fs;
        let share = if tremolo { OE_TREMOLO_DEPTH } else { 1.0 };
        self.oe_peak_v = OE_L_V * p(OE_DEPTH) * share;
        self.oe_target = mode >= 1.0;
    }

    /// VI's volts: the SPEED lever's and SP, the largest a through TRG5's SPEED VCA.
    fn sub_v(&self) -> f64 {
        let largest = self
            .after_v
            .iter()
            .fold(0.0_f64, |largest, &a| largest.max(a));
        self.sub_speed_v + largest * self.sp_gain
    }

    fn tick(&mut self) -> Shared {
        let mut shared = Shared {
            mix: self.mix,
            ..Shared::default()
        };
        for channel in 0..2 {
            let phase = self.phases[channel];
            shared.lfo[channel] = 2.0 * (2.0 * phase - 1.0).abs() - 1.0;
            self.phases[channel] = (phase + self.increments[channel]).fract();
            let sum = four_uniforms(&mut self.noise[channel]);
            shared.noise_v[channel] = self.sigmas_v[channel] * 0.75_f64.sqrt() * sum;
        }
        for (after, pressed) in self.after_v.iter_mut().zip(self.pressed_v) {
            *after += (pressed - *after) * self.after_lag;
        }
        shared.after_v = self.after_v;
        let increment = sub_hz(self.sub_v()) / self.fs;
        let ([so, po, to], _) = self.sub.tick(&self.table, increment, 0.5);
        let white = four_uniforms(&mut self.no3);
        self.no3_v += (white - self.no3_v) * self.no3_pole;
        shared.sub_v = match self.function {
            0 => SUB_SINE_PP / SINE_PP * sine_of(to),
            1 => -SUB_SAW_PP / SAW_PP * so,
            2 => SUB_SAW_PP / SAW_PP * so,
            3 => SUB_SQUARE_PP / PULSE_PP * po,
            _ => self.no3_gain * self.no3_v,
        };
        let e0 = self.e0.tick(self.key_down, &self.e0_segments);
        let rm_v = self.rm_speed_v + self.rm_depth * e0 * R_RM_SPEED / R_RM_DEPTH;
        self.rm_phase = (self.rm_phase + rm_hz(rm_v) / self.fs).fract();
        let carrier = (2.0 * PI * self.rm_phase).sin();
        shared.ring = 1.0 - self.modulation + self.modulation * carrier;
        self.light += (self.pedal - self.light) * self.light_lag;
        shared.light = self.light;
        shared.oe_l = self
            .oe_phases
            .map(|phase| self.oe_peak_v * (2.0 * PI * phase).sin());
        let [fast, slow] = self.oe_phases;
        self.oe_phases = [
            (fast + self.oe_increment).fract(),
            (slow + OE_SLOW * self.oe_increment).fract(),
        ];
        let toward = if self.oe_target { 1.0 } else { -1.0 };
        self.oe_on = (self.oe_on + toward * self.oe_fade).clamp(0.0, 1.0);
        shared.oe_on = self.oe_on;
        shared
    }
}

/// The EXP-WAH circuit: IC1 1/2 inverting node B (WI and IC2 1/2's output), IC1 2/2's and IC2
/// 1/2's first-order all-passes (`2 LP − x`) as TPT integrators (Zavalishin 2012) with the loop
/// solved each sample, IC2 2/2 inverting by `WAH_GAIN`; IC1 2/2's pole set each sample so the
/// digital peak sits at `wah_hz`.
struct Wah {
    fs: f64,
    /// IC2 1/2's integrator gain.
    g2: f64,
    /// The integrators' states.
    s: [f64; 2],
}

impl Wah {
    fn new(fs: f64) -> Self {
        Self {
            fs,
            g2: (1.0 / (2.0 * fs * WAH_TAU)).tan(),
            s: [0.0; 2],
        }
    }

    fn tick(&mut self, x: f64, light: f64) -> f64 {
        let g1 = (PI * wah_hz(light) / self.fs).tan().powi(2) / self.g2;
        let [g1, g2] = [g1, self.g2].map(|g| g / (1.0 + g));
        let [a1, a2] = [g1, g2].map(|g| 2.0 * g - 1.0);
        let [s1, s2] = self.s;
        let b1 = 2.0 * (1.0 - g1) * s1;
        let b2 = 2.0 * (1.0 - g2) * s2;
        let v1 = -(WAH_ALPHA * x + WAH_BETA * (a2 * b1 + b2)) / (1.0 + WAH_BETA * a1 * a2);
        let lp1 = g1 * (v1 - s1) + s1;
        let v3 = 2.0 * lp1 - v1;
        let lp2 = g2 * (v3 - s2) + s2;
        self.s = [2.0 * lp1 - s1, 2.0 * lp2 - s2];
        -WAH_GAIN * (2.0 * lp2 - v3)
    }
}

/// The orchestra effect after WO. OE2's MN3001 between its filters, one delay for both halves:
/// IC3's Sallen–Key, the hold's `sinc(f / f_clk)` at the clock at rest as `[a, 1 − 2a, a]` (its
/// second-order term), IC5's Sallen–Key and the preamp's pole, the Sallen–Keys and the pole TPT
/// filters (Zavalishin 2012) at `fs`; then the delay, read band-limited between the samples.
struct Orchestra {
    fs: f64,
    sallen_keys: [Svf; 2],
    hold: f64,
    held: [f64; 2],
    /// The preamp's integrator gain and state.
    pre_g: f64,
    pre: f64,
    /// The last `len` samples twice over, so any read is one slice; the next to write.
    ring: Vec<f32>,
    len: usize,
    write: usize,
    kernel: &'static Kernel,
}

impl Orchestra {
    fn new(fs: f64) -> Self {
        let (sk_hz, sk_q) = oe_sk();
        let kernel = Interpolator::shared().kernel(1.0);
        let most_delay_s = OE_DELAY_S + OE_DELAY_PER_V * OE_L_V;
        let len = (most_delay_s * fs).ceil() as usize + kernel.taps();
        let g = (PI * OE_PRE_HZ / fs).tan();
        let clock_hz = OE_STAGES / (2.0 * OE_DELAY_S);
        Self {
            fs,
            sallen_keys: [(); 2].map(|()| Svf::new(Response::LowPass, sk_hz, sk_q, fs)),
            hold: (fs / clock_hz).powi(2) / 24.0,
            held: [0.0; 2],
            pre_g: g / (1.0 + g),
            pre: 0.0,
            ring: vec![0.0; 2 * len],
            len,
            write: 0,
            kernel,
        }
    }

    /// The left and right outputs: the delay moved by `(L2 − L1) / 2`, its VCAs' sums `1 ± m`,
    /// each with WO by IC2; `on` their share against WO alone, which OFF gives exactly.
    fn tick(&mut self, wo: f64, [l1, l2]: [f64; 2], on: f64) -> [f64; 2] {
        let w = self.delay(wo, OE_DELAY_S + OE_DELAY_PER_V * (l2 - l1) / 2.0);
        if on == 0.0 {
            return [wo; 2];
        }
        let m = (l1 + l2) / (2.0 * OE_VCA_REST_V);
        [1.0 + m, 1.0 - m].map(|gain| {
            let effect = OE_DRY * wo + (1.0 - OE_DRY) * w * gain;
            wo + on * (effect - wo)
        })
    }

    fn delay(&mut self, x: f64, delay_s: f64) -> f64 {
        let y = self.sallen_keys[0].tick(x);
        let [last, before] = self.held;
        let held = self.hold * (y + before) + (1.0 - 2.0 * self.hold) * last;
        self.held = [y, last];
        let y = self.sallen_keys[1].tick(held);
        let v = (y - self.pre) * self.pre_g;
        let y = (v + self.pre) as f32;
        self.pre += 2.0 * v;
        self.ring[self.write] = y;
        self.ring[self.write + self.len] = y;
        let newest = self.write + self.len;
        self.write = (self.write + 1) % self.len;
        // the hold's taps lag a sample
        let back = delay_s * self.fs - 1.0;
        f64::from(
            self.kernel
                .read(&self.ring, fixed_point(newest as f64 - back)),
        )
    }
}

/// A voice's two channels: their sources sounding while its key is held or an amplifier envelope
/// is at `FREE_V` or above, their envelopes always.
struct Voice {
    /// The SH's: KV while the key is down, held after it.
    kv: f64,
    /// The KAS's register in half steps, from the voice's first key.
    register: Option<f64>,
    /// The last key, for KEYBOARD CONTROL.
    key: u8,
    gate: bool,
    /// b, the last key's initial touch, held to the next.
    initial_v: f64,
    /// c, b's pulse decaying from the key's start.
    pulse_v: f64,
    /// Each channel's spread as a ratio.
    spread: [f64; 2],
    cores: [Core; 2],
    envelopes: [Envelope; 2],
    amplifiers: [Envelope; 2],
}

impl Voice {
    fn new(index: usize, fs: f64) -> Self {
        Self {
            kv: key_v(60.0),
            register: None,
            key: 60,
            gate: false,
            initial_v: 0.0,
            pulse_v: 0.0,
            spread: SPREAD_CENTS[index].map(|cents| (cents / 1200.0).exp2()),
            cores: [Core::new(fs), Core::new(fs)],
            envelopes: [Envelope::default(); 2],
            amplifiers: [Envelope::default(); 2],
        }
    }

    /// A key at `velocity` on this voice: the KAS's trigger opening TWS's window for b.
    fn press(&mut self, key: u8, velocity: u8) {
        (self.key, self.gate) = (key, true);
        self.register.get_or_insert(f64::from(key));
        self.initial_v = TOUCH_V * f64::from(velocity) / 127.0;
        self.pulse_v = self.initial_v;
    }

    /// The register one sample on toward the key, portamento itself or glissando's half step
    /// rounded toward where it came from; then the SH sampling KV, the register on TU'.
    fn follow(&mut self, c: &Controls) {
        let Some(register) = &mut self.register else {
            return;
        };
        let key = f64::from(self.key);
        *register = c
            .glide
            .map_or(key, |step| *register + (key - *register).clamp(-step, step));
        // the register lands on whole half steps only within its sums' rounding
        let semitones = match (c.glissando, key >= *register) {
            (false, _) => *register,
            (true, true) => (*register + 1e-9).floor(),
            (true, false) => (*register - 1e-9).ceil(),
        };
        if self.gate || c.sh_follows {
            self.kv = c.tu * key_v(semitones);
        }
    }

    /// Each channel's VCO frequency: DETUNE CH II on the VIB pin, and the V line's TP, TV and
    /// the sub oscillator's VI, as volts through TP's 56k.
    fn hz(&self, c: &Controls, after_v: f64, sub_v: f64) -> [f64; 2] {
        let detune = [1.0, c.detune];
        let bend_v = -self.pulse_v * c.pitch_bend;
        let vibrato_v = sub_v * (after_v * c.touch_vco) / SLIDER_V;
        let sub_pitch_v = sub_v * c.sub_depths[0] * R_TV / R_VI;
        std::array::from_fn(|ch| {
            let vib = detune[ch] + PITCH_PER_V * (bend_v + vibrato_v + sub_pitch_v);
            HZ_PER_V * c.channels[ch].feet * self.kv * self.spread[ch] * vib
        })
    }

    /// Each channel's waves one sample on.
    fn waves(
        &mut self,
        table: &BlepTable,
        c: &Controls,
        s: &Shared,
        after_v: f64,
    ) -> [(Waves, [f64; OVERSAMPLE]); 2] {
        let hz = self.hz(c, after_v, s.sub_v);
        self.pulse_v *= c.pulse_decay;
        std::array::from_fn(|ch| {
            let cc = &c.channels[ch];
            let increment = (hz[ch] / c.fs).min(MOST_INCREMENT);
            self.cores[ch].tick(table, increment, width(cc.pw, cc.pwm, s.lfo[ch]))
        })
    }

    /// Each channel's mixer node, and its sine through the sine's VCA at the high rate.
    fn sources(
        &mut self,
        table: &BlepTable,
        c: &Controls,
        s: &Shared,
        after_v: f64,
    ) -> ([f64; 2], [[f64; OVERSAMPLE]; 2]) {
        let waves = self.waves(table, c, s, after_v);
        let (mut nodes, mut sines) = ([0.0; 2], [[0.0; OVERSAMPLE]; 2]);
        for (ch, (cc, ([so, po, _], sio))) in c.channels.iter().zip(waves).enumerate() {
            let on = |on: bool, v: f64| if on { v } else { 0.0 };
            nodes[ch] = (on(cc.saw, so) + on(cc.square, po) + s.noise_v[ch]) * cc.node_gain;
            sines[ch] = sio.map(|x| cc.sine * x);
        }
        (nodes, sines)
    }

    /// Each channel's touch response volts into R51 or R52 from b and `after_v`, a: the brilliance's
    /// IB, AB, TF and the sub oscillator's SUB, the level's TI and TA.
    fn touch_v(&self, c: &Controls, after_v: f64, sub_v: f64) -> [[f64; 2]; 2] {
        let tf_v = sub_v * (after_v * c.touch_vcf) / SLIDER_V + sub_v * c.sub_depths[1];
        c.channels.map(|cc| {
            let [ib, ti, ab, ta] = cc.touch;
            [
                self.initial_v * ib + after_v * ab + tf_v,
                self.initial_v * ti + after_v * ta,
            ]
        })
    }

    /// Each channel's amplifier gain, IC6 under its envelope one sample on times IC5's; none on a
    /// free voice.
    fn amplifiers(&mut self, c: &Controls, after_v: f64, sub_v: f64) -> Option<[f64; 2]> {
        let envelopes_v =
            [0, 1].map(|ch| self.amplifiers[ch].tick(self.gate, &c.channels[ch].amplifier));
        if (!self.gate) && envelopes_v.iter().all(|&v| v < FREE_V) {
            return None;
        }
        let [low, high] = c.level_keys;
        let kb = kc_v(self.key, low, high);
        let touch_v = self.touch_v(c, after_v, sub_v);
        let am_v = sub_v * c.sub_depths[2];
        Some([0, 1].map(|ch| {
            let gain = level_gain(c.channels[ch].level, kb + touch_v[ch][1], am_v);
            envelopes_v[ch] / AMP_V * gain
        }))
    }

    /// Each channel's high pass and low pass cutoff, its filter envelope one sample on.
    fn cutoffs(&mut self, c: &Controls, after_v: f64, sub_v: f64) -> [[f64; 2]; 2] {
        let [low, high] = c.brilliance_keys;
        let kc = kc_v(self.key, low, high);
        let touch_v = self.touch_v(c, after_v, sub_v);
        std::array::from_fn(|ch| {
            let cc = &c.channels[ch];
            let envelope_v = self.envelopes[ch].tick(self.gate, &cc.envelope);
            let kc = kc + touch_v[ch][0];
            std::array::from_fn(|chip| {
                let vf = vf_v(chip, cc.sliders[chip], c.brilliance_v, envelope_v, kc);
                ig00156_hz(self.kv, vf)
            })
        })
    }
}

/// The KAS: a key takes the next free voice after the last one taken; a voice is free once its
/// key is up; nothing is stolen, so a ninth key with eight held is not heard; a key struck again
/// takes the next voice, and a held key's repeat none.
struct Assigner {
    keys: [Option<u8>; VOICES],
    next: usize,
}

impl Assigner {
    const fn new() -> Self {
        Self {
            keys: [None; VOICES],
            next: 0,
        }
    }

    fn press(&mut self, key: u8) -> Option<usize> {
        if self.keys.contains(&Some(key)) {
            return None;
        }
        let voice = (0..VOICES)
            .map(|offset| (self.next + offset) % VOICES)
            .find(|&voice| self.keys[voice].is_none())?;
        self.keys[voice] = Some(key);
        self.next = (voice + 1) % VOICES;
        Some(voice)
    }

    fn release(&mut self, key: u8) -> Option<usize> {
        let voice = self.keys.iter().position(|&held| held == Some(key))?;
        self.keys[voice] = None;
        Some(voice)
    }
}

#[derive(Clone, Copy, Debug)]
enum Cue {
    On { voice: usize, key: u8, velocity: u8 },
    Off { voice: usize },
    Param { index: usize, value: f32 },
    Foot(Foot),
}

/// A group's channels, voice `v`'s channel `ch` the lane `2 v + ch`.
const LANES: usize = 2 * GROUP_VOICES;

/// Four voices rendering the block's cues into their bus: both channels blended by MIX, at the
/// high rate.
struct Group {
    table: BlepTable,
    params: [f32; PARAMS],
    controls: Controls,
    first_voice: usize,
    voices: [Voice; GROUP_VOICES],
    /// The block's gates and parameters at their frames, in order; at most a block's frames.
    cues: Vec<(usize, Cue)>,
    /// The SUB board's sources for the block, a frame each.
    shared: Vec<Shared>,
    bus: Vec<[f32; OVERSAMPLE]>,
    /// Each lane's mixer node up to the filters' rate.
    oversamplers: [Oversampler; LANES],
    /// IC10 and IC11 of every lane.
    high_passes: Ig00156<LANES>,
    low_passes: Ig00156<LANES>,
}

impl Group {
    fn new(params: &[f32; PARAMS], first_voice: usize, fs: f64, max_block: usize) -> Self {
        Self {
            table: BlepTable::new(),
            controls: Controls::new(params, fs, Foot::default()),
            first_voice,
            voices: std::array::from_fn(|i| Voice::new(first_voice + i, fs)),
            params: *params,
            cues: Vec::with_capacity(max_block),
            shared: vec![Shared::default(); max_block],
            bus: vec![[0.0; OVERSAMPLE]; max_block],
            oversamplers: std::array::from_fn(|_| Oversampler::new(OVERSAMPLE_LOG2, fs)),
            high_passes: Ig00156::new(OVERSAMPLE as f64 * fs),
            low_passes: Ig00156::new(OVERSAMPLE as f64 * fs),
        }
    }

    /// A cue past the room makes the block's cues so far take effect at its start, in order.
    fn cue(&mut self, frame: usize, cue: Cue) {
        if self.cues.len() == self.cues.capacity() {
            for i in 0..self.cues.len() {
                self.apply(self.cues[i].1);
            }
            self.cues.clear();
        }
        self.cues.push((frame, cue));
    }

    fn apply(&mut self, cue: Cue) {
        match cue {
            Cue::On {
                voice,
                key,
                velocity,
            } => self.voices[voice].press(key, velocity),
            Cue::Off { voice } => self.voices[voice].gate = false,
            Cue::Param { index, value } => {
                self.params[index] = value;
                let c = &self.controls;
                self.controls = Controls::new(&self.params, c.fs, c.foot);
            }
            Cue::Foot(foot) => {
                self.controls = Controls::new(&self.params, self.controls.fs, foot);
            }
        }
    }

    /// Each frame: the voices' nodes (0 V on a free voice) through every lane's high pass and low
    /// pass at once, with the sines into the amplifiers, each channel's sum weighed by MIX.
    fn run(&mut self, frames: Range<usize>) {
        let c = &self.controls;
        let q: [[f64; LANES]; 2] =
            std::array::from_fn(|chip| std::array::from_fn(|lane| c.channels[lane % 2].q[chip]));
        for frame in frames {
            let s = &self.shared[frame];
            let mix = [1.0 - s.mix, s.mix];
            let mut up = [[0.0; LANES]; OVERSAMPLE];
            let mut sines = [[0.0; LANES]; OVERSAMPLE];
            let mut hz = [[0.0; LANES]; 2];
            let mut gains = [0.0; LANES];
            for (v, voice) in self.voices.iter_mut().enumerate() {
                let after_v = s.after_v[self.first_voice + v];
                voice.follow(c);
                let cutoffs = voice.cutoffs(c, after_v, s.sub_v);
                let amplifiers = voice.amplifiers(c, after_v, s.sub_v);
                let (nodes, sio) = match amplifiers {
                    Some(_) => voice.sources(&self.table, c, s, after_v),
                    None => ([0.0; 2], [[0.0; OVERSAMPLE]; 2]),
                };
                for ch in 0..2 {
                    let lane = 2 * v + ch;
                    let mut high = [0.0; OVERSAMPLE];
                    self.oversamplers[lane].up(nodes[ch] as f32, &mut high);
                    for k in 0..OVERSAMPLE {
                        up[k][lane] = f64::from(high[k]);
                        sines[k][lane] = sio[ch][k];
                    }
                    for chip in 0..2 {
                        hz[chip][lane] = cutoffs[ch][chip];
                    }
                    // a free voice's gain 0 makes its output exactly 0.0
                    gains[lane] = mix[ch] * amplifiers.map_or(0.0, |gains| gains[ch]);
                }
            }
            for (k, x) in up.into_iter().enumerate() {
                let hp = self.high_passes.tick(x, hz[0], q[0]).hp;
                let lp = self.low_passes.tick(hp, hz[1], q[1]).lp;
                let sum: f64 = (0..LANES)
                    .map(|lane| {
                        let vcf_level = c.channels[lane % 2].vcf_level;
                        gains[lane] * (vcf_level * lp[lane] + sines[k][lane])
                    })
                    .sum();
                self.bus[frame][k] = (sum / FULL_SCALE_V) as f32;
            }
        }
    }
}

impl VoiceGroup for Group {
    fn render(&mut self, frames: usize) {
        let mut start = 0;
        for index in 0..self.cues.len() {
            let (frame, cue) = self.cues[index];
            self.run(start..frame);
            start = frame;
            self.apply(cue);
        }
        self.cues.clear();
        self.run(start..frames);
    }
}

fn group_mut(group: &mut Box<dyn VoiceGroup>) -> &mut Group {
    (group.as_mut() as &mut dyn Any)
        .downcast_mut()
        .expect("Francesca's own groups")
}

fn group(group: &dyn VoiceGroup) -> &Group {
    (group as &dyn Any)
        .downcast_ref()
        .expect("Francesca's own groups")
}

struct Francesca {
    params: [f32; PARAMS],
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    assigner: Assigner,
    instrument: Instrument,
    /// The SUB board's sources for the block, a frame each.
    shared: Vec<Shared>,
    /// Two `Group`s, voices 1–4 and 5–8.
    groups: Vec<Box<dyn VoiceGroup>>,
    /// Each voice's key pressure, 0–1, from its key's start.
    key_pressures: [f64; VOICES],
    channel_pressure: f64,
    /// CC 64.
    pedal: bool,
    /// The foot switch's lines as the groups have them.
    foot: Foot,
    /// The groups' sum down to the rate.
    decimator: Oversampler,
    wah: Wah,
    orchestra: Orchestra,
}

impl Francesca {
    fn new(state: &FrancescaState, fs: f64, max_block: usize) -> Self {
        let groups = (0..VOICES / GROUP_VOICES)
            .map(|group| {
                let group = Group::new(&state.params, group * GROUP_VOICES, fs, max_block);
                Box::new(group) as Box<dyn VoiceGroup>
            })
            .collect();
        Self {
            params: state.params,
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            assigner: Assigner::new(),
            instrument: Instrument::new(&state.params, fs),
            shared: vec![Shared::default(); max_block],
            groups,
            key_pressures: [0.0; VOICES],
            channel_pressure: 0.0,
            pedal: false,
            foot: Foot::default(),
            decimator: Oversampler::new(OVERSAMPLE_LOG2, fs),
            wah: Wah::new(fs),
            orchestra: Orchestra::new(fs),
        }
    }

    /// Whether the sustain control holds its bus on the release pins: with its assigner off
    /// always, on while CC 64 is down; in SUSTAIN II only while no key is held.
    fn sustain_on(&self) -> bool {
        let assigner = self.params[SUSTAIN_ASSIGNER] >= 0.5;
        let mode_ii = self.params[SUSTAIN_MODE] >= 0.5;
        let key_held = self.assigner.keys.iter().any(Option::is_some);
        ((!assigner) || self.pedal) && (!(mode_ii && key_held))
    }

    fn fill_shared(&mut self, frames: Range<usize>) {
        for s in &mut self.shared[frames] {
            *s = self.instrument.tick();
        }
    }

    /// An event on the voices at `frame`, then the after touch's and the sustain control's
    /// changes. Velocity, the pattern's and MIDI's, is the initial touch; cutoff and balance are
    /// not heard. Key pressure presses its key's voice, channel pressure every voice whose key is
    /// down, a voice taking the larger.
    fn event(&mut self, frame: usize, kind: EventKind) {
        let held = self.assigner.keys;
        let Self {
            player,
            patterns,
            assigner,
            groups,
            key_pressures,
            ..
        } = self;
        let mut play = |play: Play| {
            let taken = match play {
                Play::On { key, velocity, .. } => assigner.press(key).map(|voice| {
                    key_pressures[voice] = 0.0;
                    (voice, Some((key, velocity)))
                }),
                Play::Off { key } => assigner.release(key).map(|voice| (voice, None)),
            };
            if let Some((voice, on)) = taken {
                let group = group_mut(&mut groups[voice / GROUP_VOICES]);
                let voice = voice % GROUP_VOICES;
                let cue = on.map_or(Cue::Off { voice }, |(key, velocity)| Cue::On {
                    voice,
                    key,
                    velocity,
                });
                group.cue(frame, cue);
            }
        };
        match kind {
            EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => play(Play::On {
                key,
                velocity,
                cutoff: 64,
                balance: 64,
            }),
            EventKind::Midi(Midi::NoteOff { key, .. }) => play(Play::Off { key }),
            EventKind::Midi(Midi::Control {
                controller: 64,
                value,
                ..
            }) => self.pedal = value >= 64,
            EventKind::Midi(Midi::Control {
                controller: 11,
                value,
                ..
            }) => self.instrument.pedal = f64::from(value) / 127.0,
            EventKind::Midi(Midi::KeyPressure { key, pressure, .. }) => {
                let voice = self.assigner.keys.iter().position(|&k| k == Some(key));
                if let Some(voice) = voice {
                    self.key_pressures[voice] = f64::from(pressure) / 127.0;
                }
            }
            EventKind::Midi(Midi::ChannelPressure { pressure, .. }) => {
                self.channel_pressure = f64::from(pressure) / 127.0;
            }
            EventKind::Midi(Midi::PitchBend { value, .. }) => {
                let bend = ((f32::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
                self.set_param(frame, RIBBON, bend);
            }
            EventKind::Param { index, value } => self.set_param(frame, usize::from(index), value),
            EventKind::Step {
                sixteenth,
                sequence: false,
                ..
            } => {
                let pattern = &patterns[usize::from(player.playing())];
                player.step(pattern, sixteenth, &mut play);
            }
            EventKind::Pattern { index, since } => player.pattern(index, since, &mut play),
            EventKind::Chord(chord) => player.chord(chord),
            EventKind::Play | EventKind::Stop => {
                player.end_all(&mut |_| {});
                for key in held.into_iter().flatten() {
                    play(Play::Off { key });
                }
            }
            EventKind::Midi(_) | EventKind::Step { .. } => {}
        }
        self.instrument.key_down = self.assigner.keys.iter().any(Option::is_some);
        for (voice, key) in self.assigner.keys.iter().enumerate() {
            let pressure = self.key_pressures[voice].max(self.channel_pressure);
            self.instrument.pressed_v[voice] = key.map_or(0.0, |_| TOUCH_V * pressure);
        }
        let foot = Foot {
            sustaining: self.sustain_on(),
            pedal: self.pedal,
        };
        if foot != self.foot {
            self.foot = foot;
            for group in &mut self.groups {
                group_mut(group).cue(frame, Cue::Foot(foot));
            }
        }
    }

    fn set_param(&mut self, frame: usize, index: usize, value: f32) {
        self.params[index] = value;
        self.instrument.set_params(&self.params);
        for group in &mut self.groups {
            group_mut(group).cue(frame, Cue::Param { index, value });
        }
    }
}

impl Module for Francesca {
    fn process(&mut self, block: &mut Block<'_>) {
        self.begin(block);
        for group in &mut self.groups {
            group.render(block.frames());
        }
        self.end(block);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    /// Every key released at the next block's start.
    fn stop(&mut self) {
        self.event(0, EventKind::Stop);
    }

    fn groups(&mut self) -> &mut [Box<dyn VoiceGroup>] {
        &mut self.groups
    }

    /// Hands each group the SUB board's sources for the block and its gates and parameters at
    /// their frames.
    fn begin(&mut self, block: &mut Block<'_>) {
        let frames = block.frames();
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.fill_shared(start..event.frame);
            start = event.frame;
            self.event(event.frame, event.kind);
        }
        self.fill_shared(start..frames);
        for group in &mut self.groups {
            group_mut(group).shared[..frames].copy_from_slice(&self.shared[..frames]);
        }
    }

    /// The groups' buses summed and decimated, MODULATION's wiper, SW8's choice of it or the wah
    /// (WO), the orchestra effect: WO and its delay's two VCA sums by IC2, crossfaded against WO
    /// alone; then the pedal's volume, the square of its light, on both outputs.
    fn end(&mut self, block: &mut Block<'_>) {
        let wah_on = self.params[FOOT_SELECTOR] >= 0.5;
        for frame in 0..block.frames() {
            let mut high = [0.0; OVERSAMPLE];
            for g in &self.groups {
                for (high, x) in high.iter_mut().zip(group(g.as_ref()).bus[frame]) {
                    *high += x;
                }
            }
            let s = &self.shared[frame];
            let wi = f64::from(self.decimator.down(&high)) * s.ring;
            let wah = self.wah.tick(wi, s.light);
            let wo = if wah_on { wah } else { wi };
            let outputs = self.orchestra.tick(wo, s.oe_l, s.oe_on);
            for (output, y) in block.outputs.iter_mut().zip(outputs) {
                output[frame] = (y * s.light * s.light) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::{BLOCK, note, note_off, process, process_stereo};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, response, thd_n_db};
    use cleo_engine::{Command, Engine, EngineSetup, NodeId};
    use std::time::Instant;

    fn state(params: &[(usize, f32)]) -> FrancescaState {
        let mut state = FrancescaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn param(index: usize, value: f32) -> EventKind {
        let index = u16::try_from(index).unwrap();
        EventKind::Param { index, value }
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    #[test]
    fn the_key_assigner_takes_the_next_free_voice_and_steals_nothing() {
        let mut kas = Assigner::new();
        let taken: Vec<_> = [60, 62, 64, 65, 67, 69, 71, 72, 74]
            .into_iter()
            .map(|key| {
                let voice = kas.press(key);
                kas.release(key);
                voice
            })
            .collect();
        let expected: Vec<_> = [0, 1, 2, 3, 4, 5, 6, 7, 0].map(Some).into();
        assert_eq!(
            taken, expected,
            "keys one at a time take the voices in turn"
        );
        let mut kas = Assigner::new();
        let again: Vec<_> = (0..8)
            .map(|_| {
                let voice = kas.press(60);
                kas.release(60);
                voice
            })
            .collect();
        let expected: Vec<_> = (0..8).map(Some).collect();
        assert_eq!(
            again, expected,
            "one key struck again sounds on each voice in turn"
        );
        let mut kas = Assigner::new();
        let held: Vec<_> = (60..68).map(|key| kas.press(key)).collect();
        assert_eq!(held, expected, "eight held keys take the eight voices");
        assert_eq!(kas.press(70), None, "a ninth key with eight held");
        assert_eq!(kas.press(63), None, "a held key's repeat");
        kas.release(63);
        assert_eq!(kas.press(70), Some(3), "the one voice freed");
        kas.release(60);
        kas.release(66);
        assert_eq!(
            kas.press(71),
            Some(6),
            "after the last voice taken, before voice 0"
        );
    }

    #[test]
    fn the_key_voltage_is_four_volts_at_c6_and_an_eighth_at_c1() {
        assert!((key_v(96.0) - 4.0).abs() < 1e-12);
        assert!((key_v(36.0) - 0.125).abs() < 1e-12);
    }

    #[test]
    fn every_feet_meets_the_pitch_adjustment_and_its_fifths_are_just() {
        let hz = |feet: usize, key: u8| HZ_PER_V * FEET_RATIO[feet] * key_v(f64::from(key));
        // p. 43: 2' at the C1 and C6 keys, then the C6 key at 4', 8' and 16'
        for (feet, key, adjusted_hz) in [
            (5, 36, 261.6),
            (5, 96, 8372.0),
            (3, 96, 4186.0),
            (1, 96, 2093.0),
            (0, 96, 1046.4),
        ] {
            assert!(
                cents(hz(feet, key), adjusted_hz).abs() < 1.0,
                "{feet} {key}"
            );
        }
        assert_eq!(FEET_RATIO[2] / FEET_RATIO[1], 1.5);
        assert_eq!(FEET_RATIO[4] / FEET_RATIO[3], 1.5);
        let wider = cents(1.5, 1.0) - 700.0;
        assert!((wider - 1.955).abs() < 1e-3, "{wider}");
        assert!(SPREAD_CENTS.as_flattened().iter().all(|c| c.abs() < 1.0));
    }

    /// One render a rate of key 69 on voice 1, both channels' saws: MIX 0, then 1 at DETUNE 0,
    /// then at 1, each half a second. Either channel joining the other would beat.
    #[test]
    fn each_channel_sounds_alone_at_mix_s_ends_with_its_spread_and_detune_ch_ii() {
        assert!((cents(detune_ratio(0.0), 1.0) + 106.1).abs() < 0.1);
        assert!((cents(detune_ratio(1.0), 1.0) - 100.0).abs() < 0.1);
        for fs in RATES {
            let mut module = Francesca::new(&state(&[]), fs, BLOCK);
            let half = (0.5 * fs) as usize;
            let events = [
                (0, note(69, 100)),
                (half, param(MIX, 1.0)),
                (half, param(DETUNE, 0.0)),
                (2 * half, param(DETUNE, 1.0)),
            ];
            let out = process(&mut module, 3 * half, BLOCK, &events);
            let spread = SPREAD_CENTS[0];
            let segment = |i: usize| &out[i * half + half / 4..(i + 1) * half];
            for (i, expected) in [
                spread[0],
                spread[1] + cents(detune_ratio(0.0), 1.0),
                spread[1] + cents(detune_ratio(1.0), 1.0),
            ]
            .into_iter()
            .enumerate()
            {
                let hz = period_frequency(segment(i), fs).unwrap();
                let off = cents(hz, 440.0) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, segment {i}: {off} cents");
            }
        }
    }

    /// A core's waves for `len` samples at `hz`, PO high for the share `width`: SO, PO, TO and
    /// SIO decimated.
    fn core_waves(hz: f64, width: f64, fs: f64, len: usize) -> [Vec<f32>; 4] {
        let (table, mut core) = (BlepTable::new(), Core::new(fs));
        let mut decimator = Oversampler::new(OVERSAMPLE_LOG2, fs);
        let mut waves: [Vec<f32>; 4] = Default::default();
        for _ in 0..len {
            let (three, sio) = core.tick(&table, hz / fs, width);
            let sio = decimator.down(&sio.map(|x| x as f32));
            for (wave, v) in waves
                .iter_mut()
                .zip(three.map(|x| x as f32).into_iter().chain([sio]))
            {
                wave.push(v);
            }
        }
        waves
    }

    #[test]
    fn every_wave_aliases_below_60_db() {
        for fs in RATES {
            let mut worst = f64::NEG_INFINITY;
            let keys = [36, 48, 60, 69, 72, 84, 96].map(|key| (key, 1));
            for (key, feet) in keys.into_iter().chain([(96, 5)]) {
                let hz = HZ_PER_V * FEET_RATIO[feet] * key_v(f64::from(key));
                let waves = core_waves(hz, 0.6, fs, fs as usize);
                for wave in &waves {
                    let tail = &wave[wave.len() / 8..];
                    let mean = tail.iter().map(|&x| f64::from(x)).sum::<f64>() / tail.len() as f64;
                    let centred: Vec<f32> = tail.iter().map(|&x| x - mean as f32).collect();
                    worst = worst.max(alias_db(&centred, hz, fs));
                }
            }
            assert!(worst < -60.0, "{fs} Hz: {worst} dB");
        }
    }

    #[test]
    fn the_pulse_is_high_for_its_width_and_pwm_swings_it_55_to_95_percent() {
        for (pw, share) in [(0.0, 0.5), (0.5, 0.7), (1.0, 0.9), (0.625, 0.75)] {
            assert!((width(pw, 0.0, 0.0) - share).abs() < 1e-12);
        }
        assert!((width(0.625, 1.0, -1.0) - 0.55).abs() < 1e-12);
        assert!((width(0.625, 1.0, 1.0) - 0.95).abs() < 1e-12);
        for fs in RATES {
            for share in [0.5, 0.7, 0.9, 0.75, 0.55, 0.95] {
                // whole periods of 200 Hz
                let period = (fs / 200.0) as usize;
                let [_, pulse, _, _] = core_waves(200.0, share, fs, 21 * period);
                let tail = &pulse[period..];
                let high = tail
                    .iter()
                    .map(|&x| f64::from(x) / PULSE_PP + 0.5)
                    .sum::<f64>();
                let measured = high / tail.len() as f64;
                assert!(
                    (measured - share).abs() < 0.005,
                    "{fs} Hz, {share}: {measured}"
                );
            }
            let [_, pulse, _, _] = core_waves(200.0, 1.05, fs, 1000);
            assert!(
                pulse[100..]
                    .iter()
                    .all(|x| x.to_bits() == pulse[100].to_bits()),
                "past 100 %"
            );
        }
    }

    #[test]
    fn the_sine_distorts_under_1_6_percent() {
        for fs in RATES {
            let [_, _, _, sine] = core_waves(220.5, 0.5, fs, fs as usize);
            let db = thd_n_db(&sine[sine.len() / 8..], 220.5, fs);
            assert!(db < 20.0 * 0.016_f64.log10(), "{fs} Hz: {db} dB");
        }
    }

    #[test]
    fn switching_the_square_on_lowers_the_saw_by_2_5_db() {
        let db = 20.0 * (node_gain(2) / node_gain(1)).log10();
        assert!((db + 2.499).abs() < 0.001, "{db}");
        assert!(
            (node_gain(1) - 1.0 / 3.0).abs() < 1e-15,
            "the saw alone a third of SO"
        );
    }

    #[test]
    fn the_pwm_oscillator_runs_at_its_speeds_and_the_noise_at_its_sigma() {
        for (p, hz) in [(0.0, 0.7), (0.5, 6.481), (1.0, 60.0)] {
            assert!((pwm_hz(p) / hz - 1.0).abs() < 1e-3, "{p}");
        }
        for fs in RATES {
            let params = state(&[(CHANNEL[0] + PWM_SPEED, 1.0), (CHANNEL[1] + NOISE, 1.0)]).params;
            let mut instrument = Instrument::new(&params, fs);
            let shared: Vec<Shared> = (0..fs as usize).map(|_| instrument.tick()).collect();
            let lfo: Vec<f32> = shared.iter().map(|s| s.lfo[0] as f32).collect();
            let hz = period_frequency(&lfo, fs).unwrap();
            assert!((hz / 60.0 - 1.0).abs() < 1e-3, "{fs} Hz: {hz}");
            assert!(lfo.iter().all(|x| x.abs() <= 1.0));
            let sigma = |ch: usize| {
                let sum: f64 = shared.iter().map(|s| s.noise_v[ch].powi(2)).sum();
                (sum / shared.len() as f64).sqrt()
            };
            assert!(
                (sigma(1) - NOISE_SIGMA_V).abs() < 0.02,
                "{fs} Hz: {}",
                sigma(1)
            );
            assert_eq!(sigma(0), 0.0, "NOISE 0");
        }
    }

    #[test]
    fn the_sliders_brilliance_resonance_and_keyboard_control_set_the_filters() {
        let c2 = key_v(48.0);
        for chip in 0..2 {
            for (slider, hz) in [(0.0, 31.25), (0.5, 1000.0), (1.0, 32000.0)] {
                let at = ig00156_hz(c2, vf_v(chip, slider, 0.0, 0.0, 0.0));
                assert!((at / hz - 1.0).abs() < 1e-9, "{chip}, {slider}: {at} Hz");
            }
        }
        let brighter = [0, 1].map(|chip| vf_v(chip, 0.0, BRILLIANCE_V, 0.0, 0.0));
        assert!((brighter[0] - 0.86).abs() < 0.005, "{brighter:?}");
        assert!((brighter[1] - 2.66).abs() < 0.005, "{brighter:?}");
        for (res, expected) in [(0.0, 0.889), (0.5, 1.581), (1.0, 2.812)] {
            let at = q(res, 0.5);
            assert!((at - expected).abs() < 1e-3, "{res}: {at}");
        }
        assert!((q(1.0, 0.0) - 5.0).abs() < 1e-12);
        assert!((kc_v(36, 0.0, 0.5) - KC_V).abs() < 1e-12);
        assert!((kc_v(96, 0.5, 1.0) + KC_V).abs() < 1e-12);
        assert_eq!(kc_v(66, 0.0, 0.0), 0.0);
        let envelope = [0, 1].map(|chip| vf_v(chip, 0.0, 0.0, ENVELOPE_V, 0.0));
        assert!((envelope[0] - 1.95).abs() < 1e-12 && (envelope[1] - 4.149).abs() < 1e-3);
    }

    /// The samples `envelope` takes from where it stands to pass `threshold` under `gate`,
    /// between samples linearly.
    fn crossing(envelope: &mut Envelope, gate: bool, segments: &Segments, threshold: f64) -> f64 {
        let rising = envelope.v < threshold;
        let mut last = envelope.v;
        for n in 1.. {
            let v = envelope.tick(gate, segments);
            if (v > threshold) == rising {
                return f64::from(n) - 1.0 + (threshold - last) / (v - last);
            }
            last = v;
        }
        unreachable!()
    }

    #[test]
    fn the_filter_envelopes_attack_takes_its_time_and_il_and_al_at_0_give_none() {
        let steps = (ENVELOPE_V.sinh() / DONE_V.sinh()).ln();
        assert!((FILTER_STEPS - steps).abs() < 1e-12);
        let al = FILTERS[0] + AL;
        for fs in RATES {
            for p in [0.0, 0.5, 1.0] {
                let params = state(&[(al, 1.0), (FILTERS[0] + VCF_ATTACK, p)]).params;
                let segments = Controls::new(&params, fs, Foot::default()).channels[0].envelope;
                let crossed = crossing(
                    &mut Envelope::default(),
                    true,
                    &segments,
                    ENVELOPE_V - DONE_V,
                );
                let expected = slider_seconds(f64::from(p), ATTACK_S);
                let off = crossed / fs / expected - 1.0;
                assert!(off.abs() < 0.02, "{fs} Hz, A {p}: {off}");
            }
            let params = state(&[(FILTERS[0] + VCF_RELEASE, 0.9)]).params;
            let segments = Controls::new(&params, fs, Foot::default()).channels[0].envelope;
            let mut envelope = Envelope::default();
            let gates = (0..(0.1 * fs) as usize).map(|n| (n / 1000) % 2 == 1);
            assert!(
                gates
                    .map(|gate| envelope.tick(gate, &segments))
                    .all(|v| v == 0.0)
            );
        }
    }

    #[test]
    fn the_amplifier_envelope_takes_its_times_and_holds_s() {
        let steps = (AMP_V.sinh() / DONE_V.sinh()).ln();
        assert!((AMP_STEPS - steps).abs() < 1e-12);
        let amplifier = |params: &[(usize, f32)], fs: f64, sustaining: bool| {
            let params = state(params).params;
            Controls::new(
                &params,
                fs,
                Foot {
                    sustaining,
                    pedal: false,
                },
            )
            .channels[0]
                .amplifier
        };
        let [attack, decay, sustain, release] =
            [VCA_ATTACK, VCA_DECAY, VCA_SUSTAIN, VCA_RELEASE].map(|i| AMPLIFIERS[0] + i);
        let top = AMP_V - DONE_V;
        for fs in RATES {
            for p in [0.0, 0.5, 1.0] {
                let segments = amplifier(&[(attack, p)], fs, false);
                let crossed = crossing(&mut Envelope::default(), true, &segments, top);
                let expected = slider_seconds(f64::from(p), ATTACK_S) * fs;
                assert!(
                    (crossed - expected).abs() < 0.02 * expected + 1.0,
                    "{fs} Hz, A {p}: {crossed} samples"
                );
            }
            let segments = amplifier(&[(decay, 0.5), (sustain, 0.0)], fs, false);
            let mut envelope = Envelope::default();
            crossing(&mut envelope, true, &segments, top);
            let crossed = crossing(&mut envelope, true, &segments, DONE_V) / fs;
            let off = crossed / slider_seconds(0.5, DECAY_S) - 1.0;
            assert!(off.abs() < 0.02, "{fs} Hz, D 0.5: {off}");
            let segments = amplifier(&[(sustain, 0.6)], fs, false);
            let mut envelope = Envelope::default();
            for _ in 0..(0.1 * fs) as usize {
                envelope.tick(true, &segments);
            }
            assert!(
                (envelope.v - 6.0).abs() < 1e-3,
                "{fs} Hz: S 0.6 holds {}",
                envelope.v
            );
            // SUSTAIN 0.8 over R 0, from S 10
            let sustained = &[(SUSTAIN, 0.8), (release, 0.0)];
            let mut envelope = Envelope::default();
            crossing(&mut envelope, true, &amplifier(sustained, fs, true), top);
            let crossed = crossing(
                &mut envelope,
                false,
                &amplifier(sustained, fs, true),
                DONE_V,
            );
            let off = crossed / fs / slider_seconds(0.8, DECAY_S) - 1.0;
            assert!(off.abs() < 0.02, "{fs} Hz, SUSTAIN 0.8: {off}");
        }
    }

    #[test]
    fn sustain_is_on_by_its_mode_its_assigner_and_cc_64() {
        let mut module = Francesca::new(&state(&[]), 48000.0, BLOCK);
        // (assigner, pedal, SUSTAIN II, a key held)
        for (case, on) in [
            ((false, false, false, false), true),
            ((false, false, false, true), true),
            ((false, false, true, false), true),
            ((false, false, true, true), false),
            ((true, false, false, false), false),
            ((true, true, false, false), true),
            ((true, true, true, true), false),
        ] {
            let (assigner, pedal, mode_ii, key_held) = case;
            module.params[SUSTAIN_ASSIGNER] = f32::from(u8::from(assigner));
            module.params[SUSTAIN_MODE] = f32::from(u8::from(mode_ii));
            module.pedal = pedal;
            module.assigner.keys[3] = key_held.then_some(60);
            assert_eq!(module.sustain_on(), on, "{case:?}");
        }
    }

    /// SUSTAIN II with SUSTAIN 0.8 over R 0: the released key sustains until a new key ends it.
    #[test]
    fn a_new_key_ends_sustain_ii_within_15_ms() {
        let params = [
            (SUSTAIN, 0.8),
            (SUSTAIN_MODE, 1.0),
            (AMPLIFIERS[0] + VCA_RELEASE, 0.0),
        ];
        for fs in RATES {
            let mut module = Francesca::new(&state(&params), fs, BLOCK);
            let ms = |t: f64| (t * fs / 1000.0) as usize;
            let first =
                |module: &mut Francesca| group_mut(&mut module.groups[0]).voices[0].amplifiers[0].v;
            let events = [(0, note(60, 100)), (ms(50.0), note_off(60))];
            process(&mut module, ms(100.0), BLOCK, &events);
            assert!(first(&mut module) > 9.0, "{fs} Hz: 50 ms after the key");
            process(&mut module, ms(15.0), BLOCK, &[(0, note(62, 100))]);
            assert!(
                first(&mut module) < DONE_V,
                "{fs} Hz: 15 ms after a new key"
            );
        }
    }

    #[test]
    fn level_and_keyboard_control_level_set_ic5s_gain() {
        let gain = |level: f64, low: f64, key: u8| level_gain(level, kc_v(key, low, 0.5), 0.0);
        assert_eq!(gain(1.0, 0.5, 36), 1.0);
        assert_eq!(gain(0.5, 0.5, 36), 0.5);
        assert!(
            (gain(1.0, 0.0, 36) - 2.04).abs() < 0.005,
            "{}",
            gain(1.0, 0.0, 36)
        );
        assert_eq!(gain(1.0, 1.0, 36), 0.0, "LOW up silences its end key");
        assert_eq!(gain(1.0, 0.0, 66), 1.0, "the middle key");
    }

    fn channel_pressure(pressure: u8) -> EventKind {
        EventKind::Midi(Midi::ChannelPressure {
            channel: 0,
            pressure,
        })
    }

    fn key_pressure(key: u8, pressure: u8) -> EventKind {
        EventKind::Midi(Midi::KeyPressure {
            channel: 0,
            key,
            pressure,
        })
    }

    #[test]
    fn velocity_is_b_and_pressure_presses_only_held_voices_through_100_ms() {
        let mut module = Francesca::new(&state(&[]), 48000.0, BLOCK);
        let events = [(0, note(60, 127)), (1, note_off(60)), (2, note(60, 72))];
        process(&mut module, BLOCK, BLOCK, &events);
        let voices = &group(module.groups[0].as_ref()).voices;
        assert_eq!(
            voices[0].initial_v, TOUCH_V,
            "velocity 127, kept after the key"
        );
        assert!(
            (voices[1].initial_v - TOUCH_V * 72.0 / 127.0).abs() < 1e-12,
            "the key struck again on another voice: its own b"
        );
        let pressed = |module: &Francesca| module.instrument.pressed_v[..3].to_vec();
        module.event(0, channel_pressure(127));
        assert_eq!(
            pressed(&module),
            [0.0, TOUCH_V, 0.0],
            "only the held key's voice"
        );
        module.event(0, channel_pressure(0));
        module.event(0, key_pressure(60, 127));
        assert_eq!(pressed(&module), [0.0, TOUCH_V, 0.0], "its key's pressure");
        module.event(0, note_off(60));
        assert_eq!(pressed(&module), [0.0; 3], "nothing once its key is up");
        for fs in RATES {
            let mut instrument = Instrument::new(&state(&[]).params, fs);
            instrument.pressed_v[2] = TOUCH_V;
            let reached = TOUCH_V * (1.0 - (-1.0_f64).exp());
            let n = (1..fs as u32)
                .find(|_| instrument.tick().after_v[2] >= reached)
                .expect("within a second");
            assert!(
                (f64::from(n) - AFTER_S * fs).abs() <= 1.0,
                "{fs} Hz: 63 % in {n} samples"
            );
        }
    }

    #[test]
    fn pitch_bend_down_starts_the_pitch_below_and_slides_it_up() {
        let table = BlepTable::new();
        let shared = Shared::default();
        for fs in RATES {
            let params = state(&[(PITCH_BEND, 0.0), (DETUNE, 0.8)]).params;
            let c = Controls::new(&params, fs, Foot::default());
            let pressed = |velocity: u8| {
                let mut voice = Voice::new(0, fs);
                voice.press(69, velocity);
                voice.follow(&c);
                voice
            };
            let untouched = pressed(0);
            let reference = untouched.hz(&c, 0.0, 0.0);
            let detuned =
                HZ_PER_V * key_v(69.0) * untouched.spread[1] * detune_ratio(f64::from(0.8_f32));
            assert_eq!(
                reference[1], detuned,
                "DETUNE CH II unchanged with no touch"
            );
            let below = |voice: &Voice| cents(voice.hz(&c, 0.0, 0.0)[0], reference[0]);
            assert!((below(&pressed(72)) + 414.0).abs() < 0.5, "velocity 72");
            let mut voice = pressed(127);
            assert!((below(&voice) + 814.0).abs() < 0.5, "{}", below(&voice));
            let n = (1..fs as u32)
                .find(|_| {
                    voice.waves(&table, &c, &shared, 0.0);
                    below(&voice) > -1.0
                })
                .expect("within a second");
            let ms = 1000.0 * f64::from(n) / fs;
            assert!(
                (ms - 648.0).abs() < 1.0,
                "{fs} Hz: within a cent {ms} ms on"
            );
        }
    }

    /// At velocity 127 with no pressure, then at full pressure with velocity 0: the initial,
    /// then the after controls at 10, against both at 0, on channel I alone.
    #[test]
    fn brilliance_and_level_touch_move_the_filters_and_ic5() {
        let fs = 48000.0;
        let base = [
            (FILTERS[0] + HPF, 0.5),
            (FILTERS[0] + LPF, 0.5),
            (AMPLIFIERS[0] + LEVEL, 0.5),
        ];
        for (velocity, after_v, brilliance, level) in [
            (127, 0.0, INITIAL_BRILLIANCE, INITIAL_LEVEL),
            (0, TOUCH_V, AFTER_BRILLIANCE, AFTER_LEVEL),
        ] {
            let touched = [(TOUCHES[0] + brilliance, 1.0), (TOUCHES[0] + level, 1.0)];
            let [touched, plain] = [[&base[..], &touched].concat(), base.to_vec()]
                .map(|params| Controls::new(&state(&params).params, fs, Foot::default()));
            let pressed = || {
                let mut voice = Voice::new(0, fs);
                voice.press(66, velocity);
                voice.follow(&plain);
                voice
            };
            let (mut voice, mut reference) = (pressed(), pressed());
            let [moved, other] = voice.cutoffs(&touched, after_v, 0.0);
            let [from, other_from] = reference.cutoffs(&plain, after_v, 0.0);
            let octaves = [0, 1].map(|chip| (moved[chip] / from[chip]).log2());
            assert!((octaves[0] - 1.625).abs() < 1e-9, "{octaves:?}");
            assert!((octaves[1] - 5.0).abs() < 1e-9, "{octaves:?}");
            assert_eq!(other, other_from, "channel II untouched");
            let gain = voice.amplifiers(&touched, after_v, 0.0).unwrap();
            let reference = reference.amplifiers(&plain, after_v, 0.0).unwrap();
            let ic5 = 0.5 * gain[0] / reference[0];
            assert!((ic5 - 1.537).abs() < 1e-3, "{ic5}");
            assert_eq!(gain[1], reference[1], "channel II untouched");
        }
    }

    /// The touch controls at 0 and PITCH BEND up: velocity and pressure unheard.
    #[test]
    fn with_touch_at_0_velocity_and_pressure_are_not_heard() {
        let render = |velocity: u8, pressure: u8| {
            let events = [
                (0, note(60, velocity)),
                (100, channel_pressure(pressure)),
                (500, note(64, velocity)),
                (1000, key_pressure(64, pressure)),
                (3000, note_off(60)),
            ];
            let mut module = Francesca::new(&state(&[]), 48000.0, BLOCK);
            process(&mut module, 6000, BLOCK, &events)
        };
        let pressed = render(127, 127);
        assert!(pressed.iter().any(|&x| x != 0.0));
        let bits = |out: &[f32]| out.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&pressed), bits(&render(20, 0)));
    }

    #[test]
    fn sp_is_the_most_pressed_voices_after_touch_through_speed() {
        let params = state(&[(TOUCH_SPEED, 0.0), (SUB_SPEED, 1.0)]).params;
        let mut instrument = Instrument::new(&params, 48000.0);
        instrument.after_v = [0.0, 1.0, TOUCH_V, 2.0, 0.0, 0.0, 0.0, 0.0];
        let expected = TOUCH_V * LEVER_V / SLIDER_V;
        assert!((instrument.sub_v() - expected).abs() < 1e-12);
    }

    /// The sub oscillator's SUO a sample at a time for `seconds`.
    fn suo(function: usize, speed: f32, fs: f64, seconds: f64) -> Vec<f32> {
        let params = state(&[(SUB_FUNCTION, function as f32), (SUB_SPEED, speed)]).params;
        let mut instrument = Instrument::new(&params, fs);
        let len = (seconds * fs) as usize;
        (0..len).map(|_| instrument.tick().sub_v as f32).collect()
    }

    #[test]
    fn the_sub_oscillator_runs_at_its_speeds_and_its_waves_alias_below_87_db() {
        for (p, hz) in [(1.0, 0.7), (0.5, 6.481), (0.0, 60.0)] {
            assert!((sub_hz(lever_v(p)) / hz - 1.0).abs() < 1e-3, "{p}");
        }
        for fs in RATES {
            let sine = suo(0, 0.5, fs, 4.0);
            let hz = period_frequency(&sine, fs).unwrap();
            let off = hz / sub_hz(lever_v(0.5)) - 1.0;
            assert!(off.abs() < 1e-3, "{fs} Hz: the sine at {hz} Hz");
            for function in 0..4 {
                let wave = suo(function, 0.0, fs, 1.0);
                let tail = &wave[wave.len() / 8..];
                let mean = tail.iter().map(|&x| f64::from(x)).sum::<f64>() / tail.len() as f64;
                let centred: Vec<f32> = tail.iter().map(|&x| x - mean as f32).collect();
                let db = alias_db(&centred, SPEED_HIGH_HZ, fs);
                assert!(db < -87.0, "{fs} Hz, FUNCTION {function}: {db} dB");
            }
            let quarter = (fs / 4.0) as usize;
            let saw_down = suo(1, 1.0, fs, 1.0);
            assert!(
                saw_down[2 * quarter] < saw_down[quarter],
                "{fs} Hz: falling"
            );
            let noise = suo(4, 0.5, fs, 8.0);
            let sum: f64 = noise.iter().map(|&x| f64::from(x).powi(2)).sum();
            let sigma = (sum / noise.len() as f64).sqrt();
            assert!((sigma - SUB_NOISE_SIGMA_V).abs() < 0.02, "{fs} Hz: {sigma}");
        }
    }

    /// At the sine's peak and trough, the square's high, with the sub oscillator's levers down;
    /// then the touch response's VCO and VCF down at full pressure, against the sub's VCO and VCF
    /// levers at the same share.
    #[test]
    fn the_depths_and_the_touch_levers_move_the_pitch_the_cutoffs_and_ic5() {
        let fs = 48000.0;
        let down = SUB_DEPTHS.map(|index| (index, 0.0));
        let c = Controls::new(&state(&down).params, fs, Foot::default());
        let pressed = || {
            let mut voice = Voice::new(0, fs);
            voice.press(66, 0);
            voice.follow(&c);
            voice
        };
        let voice = pressed();
        let peak = SUB_SINE_PP / 2.0;
        let pitch = |sub_v: f64| cents(voice.hz(&c, 0.0, sub_v)[0], voice.hz(&c, 0.0, 0.0)[0]);
        assert_eq!(pitch(peak).round(), 106.0, "{}", pitch(peak));
        assert_eq!(pitch(-peak).round(), -113.0, "{}", pitch(-peak));
        assert_eq!(pitch(SUB_SQUARE_PP / 2.0).round(), 93.0);
        let octaves = |c: &Controls, after_v: f64, sub_v: f64| {
            let [moved, _] = pressed().cutoffs(c, after_v, sub_v);
            let [from, _] = pressed().cutoffs(c, after_v, 0.0);
            [0, 1].map(|chip| (moved[chip] / from[chip]).log2())
        };
        for sub_v in [peak, -peak] {
            let [high, low] = octaves(&c, 0.0, sub_v);
            assert!((high - 0.325 * sub_v).abs() < 1e-9, "{high}");
            assert!((low - sub_v).abs() < 1e-9, "{low}");
        }
        let gain = |sub_v: f64| pressed().amplifiers(&c, 0.0, sub_v).unwrap()[0];
        let ic5 = gain(peak) / gain(0.0);
        assert!((ic5 - 1.498).abs() < 1e-3, "{ic5}");
        // full pressure through a lever down is TOUCH_V · LEVER_V / 10 V of the sub's share
        let share = TOUCH_V * LEVER_V / SLIDER_V / SLIDER_V;
        let touched = [(TOUCH_VCO, 0.0), (TOUCH_VCF, 0.0)];
        let touched = Controls::new(&state(&touched).params, fs, Foot::default());
        let lever = [SUB_DEPTHS[0], SUB_DEPTHS[1]].map(|index| (index, (1.0 - share) as f32));
        let lever = Controls::new(&state(&lever).params, fs, Foot::default());
        let tv = voice.hz(&touched, TOUCH_V, peak)[0] / voice.hz(&touched, TOUCH_V, 0.0)[0];
        let vi = voice.hz(&lever, 0.0, peak * R_VI / R_TV)[0] / voice.hz(&lever, 0.0, 0.0)[0];
        assert!((tv / vi - 1.0).abs() < 1e-6, "TV {tv}, VI {vi}");
        let tf = octaves(&touched, TOUCH_V, peak);
        let sub = octaves(&lever, 0.0, peak);
        assert!((tf[1] - sub[1]).abs() < 1e-6, "TF {tf:?}, SUB {sub:?}");
    }

    #[test]
    fn the_saw_alone_into_q_5_aliases_below_60_db() {
        for fs in RATES {
            for key in [60, 96] {
                let hz = HZ_PER_V * key_v(f64::from(key));
                let [saw, ..] = core_waves(hz, 0.5, fs, fs as usize);
                let mut oversampler = Oversampler::new(OVERSAMPLE_LOG2, fs);
                let mut chip = Ig00156::<1>::new(OVERSAMPLE as f64 * fs);
                let out: Vec<f32> = saw
                    .iter()
                    .map(|&x| {
                        let mut up = [0.0; OVERSAMPLE];
                        oversampler.up(x * node_gain(1) as f32, &mut up);
                        let low =
                            up.map(|x| chip.tick([f64::from(x)], [2.5 * hz], [5.0]).lp[0] as f32);
                        oversampler.down(&low)
                    })
                    .collect();
                let db = alias_db(&out[out.len() / 8..], hz, fs);
                assert!(db < -60.0, "{fs} Hz, MIDI {key}: {db} dB");
            }
        }
    }

    fn controls(params: &[(usize, f32)], fs: f64, pedal: bool) -> Controls {
        let foot = Foot {
            sustaining: false,
            pedal,
        };
        Controls::new(&state(params).params, fs, foot)
    }

    /// A voice that played `from` and now plays `to`.
    fn retuned(c: &Controls, from: u8, to: u8) -> Voice {
        let mut voice = Voice::new(0, c.fs);
        voice.press(from, 0);
        voice.follow(c);
        assert_eq!(voice.kv, key_v(f64::from(from)), "the first key at its key");
        voice.press(to, 0);
        voice
    }

    #[test]
    fn the_ribbon_bends_pitch_and_cutoffs_an_octave_at_either_end_and_midi_sets_it() {
        let fs = 48000.0;
        let centred = controls(&[], fs, false);
        for bend in [1.0, -1.0] {
            let c = controls(&[(RIBBON, bend)], fs, false);
            let [mut bent, mut reference] = [&c, &centred].map(|c| {
                let mut voice = Voice::new(0, fs);
                voice.press(69, 0);
                voice.follow(c);
                voice
            });
            let octaves = (bent.kv / reference.kv).log2();
            assert_eq!(octaves, f64::from(bend));
            let [[high, low], _] = bent.cutoffs(&c, 0.0, 0.0);
            let [[high_0, low_0], _] = reference.cutoffs(&centred, 0.0, 0.0);
            assert!(((high / high_0).log2() - octaves).abs() < 1e-12);
            assert!(((low / low_0).log2() - octaves).abs() < 1e-12);
        }
        // MIDI pitch bend and the slider set one state, the last wins
        let ribbon = |module: &Francesca| group(module.groups[0].as_ref()).controls.tu;
        let mut module = Francesca::new(&state(&[(RIBBON, -1.0)]), fs, BLOCK);
        let bend = EventKind::Midi(Midi::PitchBend {
            channel: 0,
            value: 16383,
        });
        process(&mut module, BLOCK, BLOCK, &[(0, bend)]);
        assert!((ribbon(&module) - 2.0).abs() < 1e-3, "{}", ribbon(&module));
        process(&mut module, BLOCK, BLOCK, &[(0, param(RIBBON, -0.5))]);
        assert_eq!(ribbon(&module), 0.75);
    }

    /// C3 to C4 at P/G LONG.
    #[test]
    fn an_octave_glides_in_2_s_at_long_and_glissando_takes_twelve_half_steps() {
        for fs in RATES {
            let second = fs as usize;
            for mode in [0.0, 1.0] {
                let c = controls(&[(PG, 1.0), (PG_MODE, mode)], fs, false);
                let mut voice = retuned(&c, 48, 60);
                let kvs: Vec<f64> = (0..3 * second)
                    .map(|_| {
                        voice.follow(&c);
                        voice.kv
                    })
                    .collect();
                let semitones = |kv: f64| 48.0 + 12.0 * (kv / key_v(48.0)).log2();
                if mode == 0.0 {
                    let arrived = 1 + kvs
                        .iter()
                        .position(|&kv| kv.to_bits() == key_v(60.0).to_bits())
                        .unwrap();
                    assert!(
                        (arrived as f64 - 2.0 * fs).abs() <= 1.0,
                        "{fs} Hz: {arrived} samples"
                    );
                    let half = semitones(kvs[second - 1]);
                    assert!((half - 54.0).abs() < 1e-6, "{fs} Hz: {half}");
                } else {
                    let steps: Vec<f64> = (kvs.windows(2))
                        .filter(|pair| pair[0].to_bits() != pair[1].to_bits())
                        .map(|pair| semitones(pair[1]) - semitones(pair[0]))
                        .collect();
                    assert_eq!(steps.len(), 12, "{fs} Hz");
                    assert!(steps.iter().all(|step| (step - 1.0).abs() < 1e-9));
                }
            }
        }
    }

    /// P/G with its assigner on glides only while CC 64 is down.
    #[test]
    fn cc_64_up_ends_a_glide_within_a_sample() {
        let fs = 48000.0;
        let params = [(PG, 1.0), (PG_ASSIGNER, 1.0)];
        let (down, up) = (controls(&params, fs, true), controls(&params, fs, false));
        assert!(up.glide.is_none());
        let mut voice = retuned(&down, 48, 60);
        for _ in 0..(0.5 * fs) as usize {
            voice.follow(&down);
        }
        assert!(voice.kv < key_v(52.0), "half a second into the glide");
        voice.follow(&up);
        assert_eq!(voice.kv, key_v(60.0));
        let glides = |module: &Francesca| group(module.groups[0].as_ref()).controls.glide;
        let mut module = Francesca::new(&state(&params), fs, BLOCK);
        let cc_64 = |value| {
            let control = Midi::Control {
                channel: 0,
                controller: 64,
                value,
            };
            [(0, EventKind::Midi(control))]
        };
        process(&mut module, BLOCK, BLOCK, &cc_64(127));
        assert!(glides(&module).is_some());
        process(&mut module, BLOCK, BLOCK, &cc_64(0));
        assert!(glides(&module).is_none());
    }

    /// The ribbon moved after the key is up.
    #[test]
    fn the_sh_holds_a_released_voice_in_sustain_i_and_follows_the_ribbon_in_ii() {
        let fs = 48000.0;
        // (SUSTAIN II, its assigner, CC 64), the SH following
        for (case, follows) in [
            ((0.0, 0.0, false), false),
            ((1.0, 0.0, false), true),
            ((1.0, 1.0, false), false),
            ((1.0, 1.0, true), true),
        ] {
            let (mode, assigner, pedal) = case;
            let panel = [(SUSTAIN_MODE, mode), (SUSTAIN_ASSIGNER, assigner)];
            let mut voice = Voice::new(0, fs);
            voice.press(60, 0);
            voice.follow(&controls(&panel, fs, pedal));
            voice.gate = false;
            voice.follow(&controls(&[panel[0], panel[1], (RIBBON, 1.0)], fs, pedal));
            let ratio = if follows { 2.0 } else { 1.0 };
            assert_eq!(voice.kv, ratio * key_v(60.0), "{case:?}");
        }
    }

    /// R 0.23 (49 ms) to 1 mV takes about 66 ms at 48 kHz.
    #[test]
    fn a_ninth_key_is_not_heard_and_released_voices_end_at_exactly_zero() {
        let fs = 48000.0;
        let chord: Vec<(usize, EventKind)> = (60..68).map(|key| (0, note(key, 100))).collect();
        let ninth = [chord.clone(), vec![(1000, note(70, 100))]].concat();
        let render = |events: &[(usize, EventKind)]| {
            process(
                &mut Francesca::new(&state(&[]), fs, BLOCK),
                8000,
                BLOCK,
                events,
            )
        };
        assert!(render(&chord).iter().any(|&x| x != 0.0));
        assert_eq!(render(&chord), render(&ninth));
        let mut module = Francesca::new(&state(&[]), fs, BLOCK);
        let released = [chord, (60..68).map(|key| (4000, note_off(key))).collect()].concat();
        let out = process(&mut module, 8000, BLOCK, &released);
        assert!(out[5000..5100].iter().any(|&x| x != 0.0), "the release");
        // the voices' sum before the decimator, whose ring outlasts them
        assert!(
            (module.groups.iter()).all(|g| group(g.as_ref()).bus[..BLOCK]
                .as_flattened()
                .iter()
                .all(|&x| x == 0.0)),
            "the last block"
        );
    }

    fn expression(value: u8) -> EventKind {
        EventKind::Midi(Midi::Control {
            channel: 0,
            controller: 11,
            value,
        })
    }

    #[test]
    fn the_carrier_runs_0_7_to_100_hz_over_speed_and_depth_takes_it_13_5_times_up() {
        assert!((rm_hz(lever_v(1.0)) - 0.7).abs() < 1e-9);
        assert!((rm_hz(lever_v(0.0)) - 100.0).abs() < 1e-9);
        let up = rm_hz(lever_v(0.5) + AMP_V * R_RM_SPEED / R_RM_DEPTH) / rm_hz(lever_v(0.5));
        assert!((up / 13.5 - 1.0).abs() < 0.01, "{up}");
        let release_s = slider_seconds(1.0 - RM_RELEASE_V / AMP_V, DECAY_S);
        assert!((release_s - 0.339).abs() < 1e-3, "{release_s}");
    }

    /// 500 Hz into the modulator with SPEED and MODULATION down, 2 s a rate under a Hann window.
    #[test]
    fn modulation_down_gives_the_sum_and_difference_and_cancels_the_input_up_passes_it() {
        for fs in RATES {
            let mut instrument = Instrument::new(&state(&[]).params, fs);
            assert!(
                (0..1000).all(|_| instrument.tick().ring.to_bits() == 1.0_f64.to_bits()),
                "{fs} Hz: MODULATION up, O1 alone"
            );
            let params = state(&[(RM_SPEED, 0.0), (RM_MODULATION, 0.0)]).params;
            let mut instrument = Instrument::new(&params, fs);
            let len = (2.0 * fs) as usize;
            let y: Vec<f32> = (0..len)
                .map(|n| {
                    let t = n as f64 / fs;
                    let hann = 0.5 - 0.5 * (2.0 * PI * n as f64 / len as f64).cos();
                    (hann * (2.0 * PI * 500.0 * t).sin() * instrument.tick().ring) as f32
                })
                .collect();
            let [below, input, above] = [400.0, 500.0, 600.0].map(|hz| response(&y, hz, fs).0);
            let db = |x: f64| 20.0 * (x / below.max(above)).log10();
            assert!(db(below.min(above)) > -0.1, "{fs} Hz: {below} {above}");
            assert!(db(input) < -100.0, "{fs} Hz: 500 Hz at {} dB", db(input));
        }
    }

    /// E0's attack as stated at each rate; then the KAS's TR at 48 kHz: a key, a second while it
    /// is held, both up, a key again.
    #[test]
    fn e0_attacks_in_its_time_once_while_any_key_is_held_and_again_after_all_are_up() {
        let settings = [(RM_ATTACK, 0.5), (RM_DECAY, 0.5)];
        let params = state(&settings).params;
        for fs in RATES {
            let instrument = Instrument::new(&params, fs);
            let threshold = AMP_V - DONE_V;
            let crossed = crossing(
                &mut Envelope::default(),
                true,
                &instrument.e0_segments,
                threshold,
            );
            let off = crossed / fs / slider_seconds(0.5, ATTACK_S) - 1.0;
            assert!(off.abs() < 0.02, "{fs} Hz: {off}");
        }
        let fs = 48000.0;
        let mut module = Francesca::new(&state(&settings), fs, BLOCK);
        let at = |seconds: f64| (seconds * fs) as usize;
        let events = [
            (at(0.1), note(60, 100)),
            (at(0.5), note(64, 100)),
            (at(1.0), note_off(64)),
            (at(2.0), note_off(60)),
            (at(3.0), note(62, 100)),
        ];
        let mut attacks = 0;
        let mut last = 0.0;
        for n in 0..at(3.5) {
            for &(_, kind) in events.iter().filter(|&&(frame, _)| frame == n) {
                module.event(0, kind);
            }
            module.instrument.tick();
            let v = module.instrument.e0.v;
            attacks += usize::from((last <= AMP_V - DONE_V) && (v > AMP_V - DONE_V));
            last = v;
        }
        assert_eq!(attacks, 2);
    }

    /// The impulse response's magnitude on a grid of 0.05 % steps within 2 % of `wah_hz`.
    #[test]
    fn the_wahs_peak_sits_at_its_frequency_with_its_gain() {
        let gain = WAH_GAIN * WAH_ALPHA / (1.0 - WAH_BETA);
        assert!((20.0 * gain.log10() - 8.0).abs() < 0.1, "{gain}");
        for fs in RATES {
            for light in [0.0, 0.5, 1.0] {
                let mut wah = Wah::new(fs);
                let h: Vec<f32> = (0..(0.1 * fs) as usize)
                    .map(|n| wah.tick(if n == 0 { 1.0 } else { 0.0 }, light) as f32)
                    .collect();
                let f0 = wah_hz(light);
                let (peak_hz, peak) = (-40..=40)
                    .map(|k| {
                        let hz = f0 * (1.0 + 5e-4 * f64::from(k));
                        (hz, response(&h, hz, fs).0)
                    })
                    .fold((0.0, 0.0), |best, x| if x.1 > best.1 { x } else { best });
                assert!(
                    (peak_hz / f0 - 1.0).abs() < 0.01,
                    "{fs} Hz, {light}: {peak_hz}"
                );
                assert!((peak / gain - 1.0).abs() < 0.01, "{fs} Hz, {light}: {peak}");
            }
        }
        assert!((wah_hz(0.0) - 968.0).abs() < 1.0 && (wah_hz(1.0) - 4434.0).abs() < 1.0);
    }

    #[test]
    fn the_pedals_light_lags_20_ms_and_cc_11_at_0_is_silence() {
        for fs in RATES {
            let mut instrument = Instrument::new(&state(&[]).params, fs);
            instrument.pedal = 0.0;
            let n = (1..fs as u32)
                .find(|_| instrument.tick().light < (-1.0_f64).exp())
                .expect("within a second");
            assert!(
                (f64::from(n) - PEDAL_S * fs).abs() <= 1.0,
                "{fs} Hz: 63 % in {n} samples"
            );
        }
        let fs = 48000.0;
        let mut module = Francesca::new(&state(&[]), fs, BLOCK);
        let len = fs as usize;
        let out = process(
            &mut module,
            len,
            BLOCK,
            &[(0, expression(0)), (0, note(60, 100))],
        );
        assert!(out[len / 2..].iter().all(|x| x.abs() < 1e-15));
    }

    /// A key at 48 kHz with the ring modulator's other levers moved, MODULATION up, EXP and CC 11
    /// at 127, against the defaults.
    #[test]
    fn modulation_up_exp_and_cc_11_at_127_pass_wi_bit_for_bit() {
        let fs = 48000.0;
        let len = (0.25 * fs) as usize;
        let events = [(0, note(60, 100)), (len / 2, note_off(60))];
        let mut module = Francesca::new(&state(&[]), fs, BLOCK);
        let plain = process(&mut module, len, BLOCK, &events);
        let moved = state(&[
            (RM_SPEED, 0.0),
            (RM_DEPTH, 0.0),
            (RM_ATTACK, 0.3),
            (RM_DECAY, 0.3),
        ]);
        let mut module = Francesca::new(&moved, fs, BLOCK);
        let mut events = events.to_vec();
        events.insert(0, (0, expression(127)));
        let passed = process(&mut module, len, BLOCK, &events);
        assert!(plain.iter().any(|&x| x != 0.0));
        assert!(
            plain
                .iter()
                .zip(&passed)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    /// The impulse response at the delay at rest against the TPT filters' own responses, the
    /// hold's taps and the delay.
    #[test]
    fn the_bbd_path_is_its_filters_and_its_delay() {
        let (sk_hz, sk_q) = oe_sk();
        assert!((sk_hz - 14386.0).abs() < 1.0 && (sk_q - 0.8135).abs() < 1e-4);
        for fs in RATES {
            let mut orchestra = Orchestra::new(fs);
            let h: Vec<f32> = (0..(0.02 * fs) as usize)
                .map(|n| orchestra.delay(if n == 0 { 1.0 } else { 0.0 }, OE_DELAY_S) as f32)
                .collect();
            for hz in [100.0, 1000.0, 5000.0, 10000.0] {
                let warped = |corner_hz: f64| (PI * hz / fs).tan() / (PI * corner_hz / fs).tan();
                let u = warped(sk_hz);
                let v = warped(OE_PRE_HZ);
                let omega = 2.0 * PI * hz / fs;
                let hold = 1.0 - 2.0 * orchestra.hold * (1.0 - omega.cos());
                let gain = hold / ((1.0 - u * u).powi(2) + (u / sk_q).powi(2)) / v.hypot(1.0);
                let phase =
                    -2.0 * (u / sk_q).atan2(1.0 - u * u) - v.atan() - omega * OE_DELAY_S * fs;
                let (got, got_phase) = response(&h, hz, fs);
                let db = 20.0 * (got / gain).log10();
                let degrees = (got_phase - phase + PI).rem_euclid(2.0 * PI) - PI;
                assert!(db.abs() < 0.1, "{fs} Hz, {hz} Hz: {db} dB");
                assert!(
                    degrees.to_degrees().abs() < 0.1,
                    "{fs} Hz, {hz} Hz: {degrees} rad"
                );
            }
        }
    }

    #[test]
    fn ic3_runs_at_its_rates_in_both_modes() {
        for tremolo in [false, true] {
            assert_eq!(oe_hz(0.0, tremolo), OE_HZ[usize::from(tremolo)][0]);
            let mode = if tremolo { 2.0 } else { 1.0 };
            let params = state(&[(OE_MODE, mode), (OE_SPEED, 1.0), (OE_DEPTH, 1.0)]).params;
            for fs in RATES {
                let mut instrument = Instrument::new(&params, fs);
                let l1: Vec<f32> = (0..(2.0 * fs) as usize)
                    .map(|_| instrument.tick().oe_l[0] as f32)
                    .collect();
                let hz = period_frequency(&l1, fs).expect("a sine");
                let off = hz / oe_hz(1.0, tremolo) - 1.0;
                assert!(off.abs() < 1e-3, "{fs} Hz, tremolo {tremolo}: {hz}");
            }
        }
    }

    /// Over the sines' common period of 10 s at SPEED up: the delay's and the VCAs' swings.
    #[test]
    fn chorus_and_tremolo_at_depth_and_speed_up_swing_the_delay_and_the_vcas() {
        let fs = 44100.0;
        for (mode, delay_ms, sums) in [(1.0, [4.620, 5.620], 0.296), (2.0, [4.735, 5.505], 0.459)] {
            let params = state(&[(OE_MODE, mode), (OE_SPEED, 1.0), (OE_DEPTH, 1.0)]).params;
            let mut instrument = Instrument::new(&params, fs);
            let (mut delays, mut most_m) = ([f64::MAX, f64::MIN], 0.0_f64);
            for _ in 0..(10.0 * fs) as usize {
                let [l1, l2] = instrument.tick().oe_l;
                let delay = 1e3 * (OE_DELAY_S + OE_DELAY_PER_V * (l2 - l1) / 2.0);
                delays = [delays[0].min(delay), delays[1].max(delay)];
                most_m = most_m.max(((l1 + l2) / (2.0 * OE_VCA_REST_V)).abs());
            }
            for (got, stated) in delays.into_iter().zip(delay_ms) {
                assert!((got - stated).abs() < 1e-3, "mode {mode}: {got} ms");
            }
            assert!((1.0 - most_m - sums).abs() < 1e-3, "mode {mode}: {most_m}");
        }
    }

    /// DC through the effect with L1 and L2 held, ON: the outputs by IC2 from `1 ± m`.
    #[test]
    fn the_vcas_sums_are_1_plus_and_minus_m() {
        for fs in RATES {
            let mut orchestra = Orchestra::new(fs);
            let l = [1.0, 2.0];
            let m = 3.0 / (2.0 * OE_VCA_REST_V);
            let mut out = [0.0; 2];
            for _ in 0..(0.05 * fs) as usize {
                out = orchestra.tick(1.0, l, 1.0);
            }
            for (y, gain) in out.into_iter().zip([1.0 + m, 1.0 - m]) {
                let sum = (y - OE_DRY) / (1.0 - OE_DRY);
                assert!((sum - gain).abs() < 1e-4, "{fs} Hz: {sum} for {gain}");
            }
        }
    }

    #[test]
    fn on_and_off_crossfade_over_20_ms() {
        for fs in RATES {
            let mut params = state(&[]).params;
            let mut instrument = Instrument::new(&params, fs);
            let fade = OE_FADE_S * fs;
            for (mode, target) in [(1.0, 1.0), (0.0, 0.0)] {
                params[OE_MODE] = mode;
                instrument.set_params(&params);
                let start = instrument.oe_on;
                let n = (1..fs as u32)
                    .find(|&n| {
                        let on = instrument.tick().oe_on;
                        let ramp = start + (target - start) * f64::from(n) / fade;
                        assert!((on - ramp.clamp(0.0, 1.0)).abs() < 1e-9, "{fs} Hz: {n}");
                        on.to_bits() == target.to_bits()
                    })
                    .expect("ends");
                assert!((f64::from(n) - fade).abs() <= 1.0, "{fs} Hz: {n} samples");
            }
        }
    }

    /// White noise through the effect ON with DEPTH down at the model's rate, against WO: 4.2 dB
    /// down, where the analog filters give 4.5, since the TPT filters' warping passes more near
    /// Nyquist (their own responses' power predicts 4.21).
    #[test]
    fn the_effect_lowers_white_noise_4_2_db() {
        let fs = 44100.0;
        let mut orchestra = Orchestra::new(fs);
        let x = cleo_dsp::test_util::noise(7, (4.0 * fs) as usize, 0.5);
        let (mut on, mut off) = (0.0, 0.0);
        for (n, &x) in x.iter().enumerate() {
            let [y, right] = orchestra.tick(f64::from(x), [0.0; 2], 1.0);
            assert_eq!(
                y.to_bits(),
                right.to_bits(),
                "DEPTH down: the outputs equal"
            );
            if n >= fs as usize {
                on += y * y;
                off += f64::from(x).powi(2);
            }
        }
        let db = 10.0 * (on / off).log10();
        assert!((db + 4.2).abs() < 0.1, "{db} dB");
    }

    /// A key at 48 kHz: OFF with SPEED and DEPTH moved, and CHORUS switched off again, against
    /// the defaults on both outputs; CHORUS with DEPTH down mono, with DEPTH up stereo.
    #[test]
    fn off_passes_wo_on_both_outputs_and_depth_down_gives_equal_outputs() {
        let fs = 48000.0;
        let len = (0.25 * fs) as usize;
        let events = [(0, note(60, 100)), (len / 2, note_off(60))];
        let run = |settings: &[(usize, f32)], extra: &[(usize, EventKind)]| {
            let mut module = Francesca::new(&state(settings), fs, BLOCK);
            let mut events = events.to_vec();
            events.extend_from_slice(extra);
            events.sort_by_key(|&(frame, _)| frame);
            process_stereo(&mut module, len, BLOCK, &events)
        };
        let [plain, plain_right] = run(&[], &[]);
        assert!(plain.iter().any(|&x| x != 0.0));
        assert_eq!(plain, plain_right);
        let same = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
        for [left, right] in [
            run(&[(OE_SPEED, 1.0), (OE_DEPTH, 1.0)], &[]),
            run(&[(OE_MODE, 1.0)], &[(len / 8, param(OE_MODE, 0.0))]),
        ] {
            let back = len / 8 + (OE_FADE_S * fs) as usize + 1;
            assert!(same(&plain[back..], &left[back..]) && same(&plain[back..], &right[back..]));
        }
        let [left, right] = run(&[(OE_MODE, 1.0), (OE_DEPTH, 0.0)], &[]);
        assert!(same(&left, &right) && (!same(&left, &plain)));
        let [left, right] = run(&[(OE_MODE, 1.0), (OE_DEPTH, 1.0)], &[]);
        assert!(!same(&left, &right));
    }

    #[test]
    fn no_nan_with_the_mode_switched_every_sample() {
        for fs in RATES {
            let settings = [(OE_SPEED, 1.0), (OE_DEPTH, 1.0)];
            let mut module = Francesca::new(&state(&settings), fs, BLOCK);
            let len = (0.1 * fs) as usize;
            let mut events = vec![(0, note(60, 127))];
            events.extend((0..len).map(|n| (n, param(OE_MODE, (n % 3) as f32))));
            let out = process_stereo(&mut module, len, BLOCK, &events);
            assert!(out.iter().flatten().all(|x| x.is_finite()), "{fs} Hz");
        }
    }

    #[test]
    fn no_nan_with_every_control_at_its_ends_and_nine_keys() {
        let all: [fn(usize) -> bool; 4] = [|_| false, |_| true, |i| i % 2 == 1, |i| i % 2 == 0];
        for fs in RATES {
            let mut module = Francesca::new(&state(&[]), fs, BLOCK);
            let len = (0.125 * fs) as usize;
            for (segment, pick) in all.into_iter().cycle().take(8).enumerate() {
                let mut events: Vec<(usize, EventKind)> = (0..PARAMS)
                    .map(|i| {
                        let desc = &FRANCESCA.params[i];
                        (0, param(i, if pick(i) { desc.max } else { desc.min }))
                    })
                    .collect();
                if segment == 0 {
                    let keys = [0, 127, 36, 96, 60, 61, 62, 63, 64];
                    events.extend(keys.map(|key| (0, note(key, 127))));
                    events.push((0, channel_pressure(127)));
                }
                let out = process_stereo(&mut module, len, BLOCK, &events);
                let peak = out
                    .iter()
                    .flatten()
                    .fold(0.0_f32, |peak, x| peak.max(x.abs()));
                assert!(
                    peak < 15.85,
                    "{fs} Hz, segment {segment}: {peak} (+24 dBFS)"
                );
            }
        }
    }

    #[test]
    fn pitch_centred_puts_a4_at_440_hz_and_its_ends_at_the_specifications() {
        let cents = |settings: &[(usize, f32)]| {
            let module = Francesca::new(&state(settings), 48000.0, BLOCK);
            1200.0 * group(module.groups[0].as_ref()).controls.tu.log2()
        };
        let a4 = HZ_PER_V * key_v(69.0) * 2.0_f64.powf(cents(&[]) / 1200.0);
        assert!((1200.0 * (a4 / 440.0).log2()).abs() < 0.01, "{a4} Hz");
        for (settings, expected) in [
            ([(COARSE, 0.0)], -500.0),
            ([(COARSE, 1.0)], 700.0),
            ([(FINE, 0.0)], -30.5),
            ([(FINE, 1.0)], 30.0),
        ] {
            let cents = cents(&settings);
            assert!((cents - expected).abs() < 0.1, "{settings:?}: {cents}");
        }
    }

    #[test]
    fn the_times_and_speeds_are_the_panels_at_0_half_and_1() {
        let attack: fn(f64) -> f64 = |p| slider_seconds(p, ATTACK_S);
        let laws = [
            ("A, s", attack, [1e-3, 31.62e-3, 1.0]),
            (
                "D, R, SUSTAIN, s",
                |p| slider_seconds(p, DECAY_S),
                [0.01, 0.3162, 10.0],
            ),
            ("P/G, s an octave", octave_glide_s, [0.02, 0.2, 2.0]),
            ("RM SPEED, Hz", |p| rm_hz(lever_v(p)), [100.0, 8.367, 0.7]),
            (
                "RM ATTACK, s",
                |p| slider_seconds(1.0 - p, ATTACK_S),
                [1.0, 31.62e-3, 1e-3],
            ),
        ];
        for (name, law, points) in laws {
            for (p, expected) in [0.0, 0.5, 1.0].into_iter().zip(points) {
                let got = law(p);
                assert!((got / expected - 1.0).abs() < 1e-3, "{name} at {p}: {got}");
            }
        }
    }

    #[test]
    fn every_knob_is_continuous() {
        let at = |index: usize, p: f32| {
            let params = state(&[(index, p)]).params;
            let i = Instrument::new(&params, 48000.0);
            let instrument = (
                (i.increments, i.sigmas_v, i.mix, i.function, i.sub_speed_v),
                (
                    i.sp_gain,
                    i.e0_segments.rates,
                    i.rm_speed_v,
                    i.rm_depth,
                    i.modulation,
                ),
                (i.oe_increment, i.oe_peak_v, i.oe_target),
            );
            // sustaining, so SUSTAIN reaches the release pins
            let foot = Foot {
                sustaining: true,
                pedal: false,
            };
            (Controls::new(&params, 48000.0, foot), instrument)
        };
        let knobs = (0..PARAMS).filter(|&i| matches!(FRANCESCA.params[i].steps, Steps::Continuous));
        for index in knobs {
            for p in [0.1, 0.5, 0.9] {
                assert!(
                    at(index, p) != at(index, p + 1e-4),
                    "{} at {p}",
                    FRANCESCA.params[index].id
                );
            }
        }
    }

    /// The master of `blocks` blocks of a chord of eight keys and their releases.
    fn render(workers: usize, blocks: usize) -> Vec<f32> {
        let (mut engine, mut remote) = Engine::new(EngineSetup {
            fs: 48000.0,
            max_block: BLOCK,
            driver_inputs: 0,
            driver_outputs: 2,
            workers,
            realtime: false,
        });
        let state = state(&[(CHANNEL[1] + SQUARE, 1.0), (CHANNEL[0] + NOISE, 0.5)]);
        let module = Francesca::new(&state, 48000.0, BLOCK);
        remote.add_node(NodeId(0), &FRANCESCA, Box::new(module));
        let mut master = Vec::new();
        for block in 0..blocks {
            let velocity = match block {
                1 => 100,
                50 => 0,
                _ => u8::MAX,
            };
            if velocity != u8::MAX {
                for key in 60..68 {
                    let midi = Midi::NoteOn {
                        channel: 0,
                        key,
                        velocity,
                    };
                    remote.send(Command::Midi {
                        node: NodeId(0),
                        midi,
                    });
                }
            }
            let mut out = vec![vec![0.0; BLOCK]; 2];
            let mut slices: Vec<&mut [f32]> = out.iter_mut().map(Vec::as_mut_slice).collect();
            engine.process(&[], &mut slices, BLOCK, Instant::now());
            master.extend(out.concat());
        }
        master
    }

    #[test]
    fn voices_render_alike_on_any_worker_count() {
        let alone = render(0, 100);
        assert!(alone.iter().any(|&x| x != 0.0));
        let pooled = render(3, 100);
        assert!(
            alone
                .iter()
                .zip(&pooled)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "3 workers: the same bits as the callback's thread alone"
        );
    }
}
