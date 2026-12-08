//! Melissa: a 5-voice polyphonic synthesizer whose voice is a circuit model: two CEM3340s running
//! free, the second able to reset the first, mixed by two CA3280 OTAs with one noise for the
//! instrument into a CEM3320 low pass, two CEM3310 envelopes and an OTA VCA a voice; in unison all
//! five voices on the lowest held key, gliding. The cited sections are the technical manual's
//! (TM1000D, voice schematic SD431, theory 2-2 to 2-7) and the owner's manual's (revision 3.3).

use crate::circuit::{OVERSAMPLE_LOG2, Oversampled, Table, VT_25C, grounded_emitter};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::{
    BlepTable, CEM3310_PEAK_V, Cem3310, Cem3310Rates, Cem3320, Cem3320Parts, Cem3340, MAX_FACTOR,
    Noise, time,
};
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

/// An on and off switch.
const fn button(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        steps: Steps::Count(2),
        unit: None,
        ..position(id, name, default)
    }
}

/// A rate knob shown as its segment's time constant.
const fn rate(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        unit: Some(Unit::Ms),
        shown: Some(|p| (1000.0 * envelope_tau_s(f64::from(p))) as f32),
        ..position(id, name, default)
    }
}

pub(crate) static MELISSA: ModuleType = ModuleType {
    id: "melissa",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        position("glide", "melissa-glide", 0.0),
        button("unison", "melissa-unison", 0.0),
        button("release", "melissa-release", 1.0),
        ParamDesc {
            steps: Steps::Count(FREQUENCY_SEMITONES as u16 + 1),
            ..position("osc-a-frequency", "melissa-osc-a-frequency", 0.5)
        },
        button("osc-a-saw", "melissa-osc-a-saw", 1.0),
        button("osc-a-pulse", "melissa-osc-a-pulse", 0.0),
        button("osc-a-sync", "melissa-osc-a-sync", 0.0),
        position("osc-a-pulse-width", "melissa-osc-a-pulse-width", 0.5),
        position("osc-b-frequency", "melissa-osc-b-frequency", 0.5),
        position("osc-b-fine", "melissa-osc-b-fine", 0.0),
        button("osc-b-saw", "melissa-osc-b-saw", 0.0),
        button("osc-b-tri", "melissa-osc-b-tri", 0.0),
        button("osc-b-pulse", "melissa-osc-b-pulse", 0.0),
        position("osc-b-pulse-width", "melissa-osc-b-pulse-width", 0.5),
        button("osc-b-lo-freq", "melissa-osc-b-lo-freq", 0.0),
        button("osc-b-keyboard", "melissa-osc-b-keyboard", 1.0),
        position("mix-osc-a", "melissa-mix-osc-a", 1.0),
        position("mix-osc-b", "melissa-mix-osc-b", 0.0),
        position("mix-noise", "melissa-mix-noise", 0.0),
        rate("amp-attack", "melissa-amp-attack", 0.0),
        rate("amp-decay", "melissa-amp-decay", 0.5),
        position("amp-sustain", "melissa-amp-sustain", 0.6),
        rate("amp-release", "melissa-amp-release", 0.3),
        position("filter-cutoff", "melissa-filter-cutoff", 1.0),
        position("filter-resonance", "melissa-filter-resonance", 0.0),
        position("filter-env-amount", "melissa-filter-env-amount", 0.0),
        button("filter-keyboard", "melissa-filter-keyboard", 0.0),
        rate("filter-attack", "melissa-filter-attack", 0.0),
        rate("filter-decay", "melissa-filter-decay", 0.5),
        position("filter-sustain", "melissa-filter-sustain", 0.6),
        rate("filter-release", "melissa-filter-release", 0.3),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const GLIDE: usize = 0;
const UNISON: usize = 1;
const RELEASE: usize = 2;
const A_FREQUENCY: usize = 3;
const A_SAW: usize = 4;
const A_PULSE: usize = 5;
const SYNC: usize = 6;
const A_PULSE_WIDTH: usize = 7;
const B_FREQUENCY: usize = 8;
const B_FINE: usize = 9;
const B_SAW: usize = 10;
const B_TRI: usize = 11;
const B_PULSE: usize = 12;
const B_PULSE_WIDTH: usize = 13;
const LO_FREQ: usize = 14;
const B_KEYBOARD: usize = 15;
const MIX_A: usize = 16;
const MIX_B: usize = 17;
const MIX_NOISE: usize = 18;
const AMP_ATTACK: usize = 19;
const AMP_DECAY: usize = 20;
const AMP_SUSTAIN: usize = 21;
const AMP_RELEASE: usize = 22;
const CUTOFF: usize = 23;
const RESONANCE: usize = 24;
const ENV_AMOUNT: usize = 25;
const FILTER_KEYBOARD: usize = 26;
const FILTER_ATTACK: usize = 27;
const FILTER_DECAY: usize = 28;
const FILTER_SUSTAIN: usize = 29;
const FILTER_RELEASE: usize = 30;
const PARAMS: usize = 31;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MelissaState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for MelissaState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| MELISSA.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for MelissaState {
    fn module_type(&self) -> &'static ModuleType {
        &MELISSA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Melissa::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Melissa(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Melissa(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Melissa(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const VOICES: usize = 5;

/// Every oscillator's 0 V: A4 at 440 Hz with FREQUENCY at its middle (24 semitones) and MIDI 69.
const C0_HZ: f64 = 16.351_597_831_287_414;
/// The MIDI key of the keyboard's C0, its 0 V; its 61 keys C0–C5 are 0–5 V.
const KEY_C0: f64 = 36.0;
/// The 14-bit DAC's full scale into the OSC S/H (2-4): 16384 steps of 651 µV.
const CV_MAX: f64 = 16384.0 * 0.000651;
/// FREQUENCY's four octaves of semitones (owner's 2-3), nine with LO FREQ on (2-4).
const FREQUENCY_SEMITONES: f64 = 48.0;
const LO_FREQ_SEMITONES: f64 = 108.0;
/// LO FREQ's offset through B SUM (R3105 200k from +15 V).
const LO_FREQ_OCTAVES: f64 = -7.5;

/// The pulse's top on R4295 10k, the CEM3340's `15 V − 0.3 V − 1.3 kΩ · I`.
const PULSE_TOP_V: f64 = 14.7 / 1.13;
/// Pin 5 from PW SUM through R4162 52.3k against R4163 100k: 5 V there for the whole period.
const PULSE_WIDTH_GAIN: f64 = 52.3e3 / 100e3 * 10.0 / 5.0;
/// U451's 5-V TRI REF as loaded: B's triangle shifted to `2 v − 4.54 V`.
const TRI_REF_V: f64 = 4.54;
/// A's saw through R4364 150k and its pulse through R4366 200k, each onto 330 Ω at its input.
const A_SAW_SHARE: f64 = 330.0 / (150e3 + 330.0);
const A_PULSE_SHARE: f64 = 330.0 / (200e3 + 330.0);
/// B's saw through R4241 onto R4370 at +; its pulse through R4250 and its shifted triangle
/// through R4285 onto R4371 at −.
const R_B_SAW: f64 = 150e3;
const R_B_PULSE: f64 = 200e3;
const R_B_TRI: f64 = 150e3;
const R_B_GROUND: f64 = 330.0;
/// The CA3280's peak output over `I_abc`.
const OTA_PEAK: f64 = 0.82;
/// The V-to-I converters' emitter resistors: MIX OSC A and B (R328, R322), MIX NOISE (R327),
/// shared by the five voices' OTAs, a fifth each; the AMP envelope's Q410 (R4496).
const R_MIX: f64 = 33e3;
const R_NOISE: f64 = 75e3;
const R_AMP: f64 = 3.3e3;
/// The noise bus: U430's output on R4129 10k, into each voice through R4367 100k.
const NOISE_SHARE: f64 = 10e3 / 100e3;
const NOISE_SEED: u32 = 2463534242;

/// The CEM3310s' `R_X C_X` (R418 24.3k, C424 0.039 µF).
const RX_CX_S: f64 = 24.3e3 * 0.039e-6;
/// A rate knob's `10 (1 − p)` V through R415 24.3k onto R407 13k to −5 V and R402 806 Ω.
const EG_LOAD_OHMS: f64 = 13e3 * 806.0 / (13e3 + 806.0);
const EG_SCALE: f64 = EG_LOAD_OHMS / (24.3e3 + EG_LOAD_OHMS);
const EG_PULL_OHMS: f64 = 24.3e3 * 806.0 / (24.3e3 + 806.0);
const EG_OFFSET_V: f64 = -5.0 * EG_PULL_OHMS / (13e3 + EG_PULL_OHMS);
/// A released voice is free below this AMP envelope (−160 dB at the VCA).
const RELEASED_V: f64 = 1e-3;

/// U381A charging C376: Q309's tail through R3126 30k from +15 V, GLIDE's CV through R3124 100k
/// onto R3125 2.7k at its base, its current capped by R3123 100k.
const GLIDE_C: f64 = 0.1e-6;
const GLIDE_TAIL_A: f64 = (15.0 - 0.6) / 30e3;
const GLIDE_DIVIDER: f64 = 2.7e3 / 102.7e3;
const GLIDE_MOST_A: f64 = (0.6 - 0.1 + 15.0 - 2.0 * 0.6) / 100e3;

/// The VCF's stages (U469): `R_F` 100k with the cell's reflected 1 MΩ, `R_C` 91k, `R_B` 240k.
const R_EQ: f64 = 100e3 * 1e6 / (100e3 + 1e6);
const VCF_BETA: f64 = R_EQ / 91e3;
const VCF_PARTS: Cem3320Parts = Cem3320Parts {
    r_eq: R_EQ,
    beta: VCF_BETA,
    knee_v: VT_25C * R_EQ * (1.0 / 100e3 + 1.0 / 91e3 + 1.0 / 240e3),
};
/// The chips' noise seeds, one a voice from this.
const VCF_SEED: u32 = 5;
/// C4164 into R4460 68k: OUT D's coupling, 1.06 Hz.
const C4164_TAU_S: f64 = 68e3 * 2.2e-6;
/// U474B after C4164 (R4500 240k over R4499 100k): the VCA's input and the resonance loop.
const BUFFER_GAIN: f64 = 1.0 + 240e3 / 100e3;
/// FILT RES CV, `10 p` V, through R4414 into pin 9.
const R_RESONANCE: f64 = 200e3;
/// The resonance knob's self-oscillation onset, the manuals' "beyond 7".
const RESONANCE_ONSET: f64 = 0.7;
/// Pin 8's share of U474B through R4416 51k, as the onset implies: there the loop reaches the
/// 4 / β³ four stages need (pin 8's impedance 2.68 kΩ, the sheet's 3.6 kΩ less 25 %).
const PIN8_SHARE: f64 = 4.0
    / (VCF_BETA * VCF_BETA * VCF_BETA)
    / (BUFFER_GAIN
        * (Cem3320::transconductance(10.0 * RESONANCE_ONSET / R_RESONANCE) * R_EQ - 1.0));
/// Test 4-20's point: 440 Hz at U433B's 5.75 V.
const CUTOFF_REF_HZ: f64 = 440.0;
const CUTOFF_REF_V: f64 = 5.75;
/// U433B (FILT FREQ SMR): its inputs through 100k; its feedback R4145 + R4133 makes 1 V an
/// octave at pin 12 through R4458 187k onto R4459 1.82k, with R4502 249k and INIT FREQ at its
/// middle to +15 V; C464 1 nF across it; its swing ±13.5 V.
const SMR_INPUT_OHMS: f64 = 100e3;
const INIT_FREQ_OHMS: f64 = 249e3 + 50e3;
const PIN12_LOAD_OHMS: f64 = 1.82e3 * INIT_FREQ_OHMS / (1.82e3 + INIT_FREQ_OHMS);
const PIN12_SHARE: f64 = PIN12_LOAD_OHMS / (187e3 + PIN12_LOAD_OHMS);
const SMR_OHMS: f64 = SMR_INPUT_OHMS * VT_25C * LN_2 / PIN12_SHARE;
const SMR_TAU_S: f64 = SMR_OHMS * 1e-9;
const SMR_RAIL_OCTAVES: f64 = 13.5 * SMR_INPUT_OHMS / SMR_OHMS;
/// FILT SUM CV's R357 100k and C363 0.01 µF.
const FILT_SUM_TAU_S: f64 = 100e3 * 0.01e-6;
/// U422B (ENV AMOUNT): the FILT ENV through R452 47.5k, `I_d` through R451 121k from +15 V past
/// its input diodes, `I_abc` from Q301's R321 5.1k, shared by the five voices.
const R_ENV_IN: f64 = 47.5e3;
const ENV_ID_A: f64 = (15.0 - 2.0 * 0.6) / 121e3;
const R_ENV_AMOUNT: f64 = 5.1e3;
/// The volts at the VCA's input that the output's full scale is.
const FULL_SCALE_V: f64 = 10.0;

/// A rate knob's segment time constant: `0.4432 ms · 10^(5.048 p)`.
fn envelope_tau_s(p: f64) -> f64 {
    Cem3310::tau_s(RX_CX_S, EG_SCALE * 10.0 * (1.0 - p) + EG_OFFSET_V)
}

/// The glide's slew in volts (octaves) a second at GLIDE `p`.
fn glide_slew(p: f64) -> f64 {
    let base_v = 10.0 * p * GLIDE_DIVIDER;
    OTA_PEAK * (GLIDE_TAIL_A / (1.0 + exp(base_v / VT_25C))).min(GLIDE_MOST_A) / GLIDE_C
}

/// The pulse's high share at PULSE WIDTH `p`.
fn pulse_width(p: f32) -> f64 {
    (PULSE_WIDTH_GAIN * f64::from(p)).clamp(0.0, 1.0)
}

/// ENV AMOUNT's octaves for the FILT ENV at `volts`: U422B's current, `amps` at its peak, into
/// U433B's node.
fn env_octaves(volts: f64, amps: f64) -> f64 {
    SMR_INPUT_OHMS * amps * (volts / R_ENV_IN).clamp(-ENV_ID_A, ENV_ID_A) / ENV_ID_A
}

/// A mixer OTA's peak current at its MIX knob `p`: a fifth of one converter's.
fn mix_amps(p: f32, ohms: f64) -> f64 {
    OTA_PEAK * grounded_emitter(10.0 * f64::from(p), ohms) / VOICES as f64
}

/// The keyboard's CV for a MIDI key.
fn key_cv(key: u8) -> f64 {
    (f64::from(key) - KEY_C0) / 12.0
}

fn hz(cv: f64) -> f64 {
    C0_HZ * exp(LN_2 * cv)
}

/// The VCA's gain at the AMP envelope's volts: Q410's current over the one at the peak.
fn vca_gain(volts: f64) -> f64 {
    grounded_emitter(volts, R_AMP) / grounded_emitter(CEM3310_PEAK_V, R_AMP)
}

static VCA_GAIN: LazyLock<Table> = LazyLock::new(|| Table::new(vca_gain, 0.0, 6.5, 6501));

/// The two OTAs' inputs per volt of each wave, and their peak currents.
struct Mixer {
    a_saw: f64,
    a_pulse: f64,
    b_saw: f64,
    b_triangle: f64,
    b_offset: f64,
    b_pulse: f64,
    a_amps: f64,
    b_amps: f64,
}

/// What the voices read, from the panel.
struct Controls {
    unison: bool,
    /// The glide's volts a sample at its full slew.
    glide_step: f64,
    /// FREQUENCY's octaves, FINE's and LO FREQ's.
    a_octaves: f64,
    b_octaves: f64,
    b_fine: f64,
    b_lo: f64,
    b_keyboard: bool,
    sync: bool,
    a_width: f64,
    b_width: f64,
    mixer: Mixer,
    /// The noise bus's current each way.
    noise_amps: f64,
    amp: Cem3310Rates,
    sustain_v: f64,
    filter: Cem3310Rates,
    filter_sustain_v: f64,
    /// FILT KBD: the cutoff's octaves a volt of the key, 1 or 0.
    filter_tracking: f64,
    /// FILT CTF's `10 p` V.
    cutoff_v: f64,
    /// Pin 9's current.
    i_cr: f64,
    /// U422B's peak current.
    env_amps: f64,
}

impl Controls {
    fn new(params: &[f32; PARAMS], footswitch: bool, fs: f64) -> Self {
        let on = |index: usize| params[index] >= 0.5;
        let lo = on(LO_FREQ);
        let b_steps = if lo {
            LO_FREQ_SEMITONES
        } else {
            FREQUENCY_SEMITONES
        };
        let semitones = |p: f32, steps: f64| (steps * f64::from(p)).round() / 12.0;
        let switch = |index: usize, share: f64| if on(index) { share } else { 0.0 };
        let b_minus = 1.0 / R_B_GROUND + 1.0 / R_B_TRI + switch(B_PULSE, 1.0 / R_B_PULSE);
        let knob = |index: usize| envelope_tau_s(f64::from(params[index]));
        // with RELEASE off and the footswitch up both releases read 0
        let release = |index: usize| {
            if on(RELEASE) || footswitch {
                knob(index)
            } else {
                envelope_tau_s(0.0)
            }
        };
        Self {
            unison: on(UNISON),
            glide_step: glide_slew(f64::from(params[GLIDE])) / fs,
            a_octaves: semitones(params[A_FREQUENCY], FREQUENCY_SEMITONES),
            b_octaves: semitones(params[B_FREQUENCY], b_steps),
            b_fine: f64::from(params[B_FINE]) / 12.0,
            b_lo: if lo { LO_FREQ_OCTAVES } else { 0.0 },
            b_keyboard: on(B_KEYBOARD),
            sync: on(SYNC),
            a_width: pulse_width(params[A_PULSE_WIDTH]),
            b_width: pulse_width(params[B_PULSE_WIDTH]),
            mixer: Mixer {
                a_saw: switch(A_SAW, A_SAW_SHARE),
                a_pulse: -switch(A_PULSE, A_PULSE_SHARE * PULSE_TOP_V),
                b_saw: switch(B_SAW, R_B_GROUND / (R_B_SAW + R_B_GROUND)),
                b_triangle: switch(B_TRI, 2.0 / R_B_TRI / b_minus),
                b_offset: switch(B_TRI, -TRI_REF_V / R_B_TRI / b_minus),
                b_pulse: switch(B_PULSE, PULSE_TOP_V / R_B_PULSE / b_minus),
                a_amps: mix_amps(params[MIX_A], R_MIX),
                b_amps: mix_amps(params[MIX_B], R_MIX),
            },
            noise_amps: OTA_PEAK
                * grounded_emitter(10.0 * f64::from(params[MIX_NOISE]), R_NOISE)
                * NOISE_SHARE,
            amp: Cem3310Rates::new(knob(AMP_ATTACK), knob(AMP_DECAY), release(AMP_RELEASE), fs),
            sustain_v: CEM3310_PEAK_V * f64::from(params[AMP_SUSTAIN]),
            filter: Cem3310Rates::new(
                knob(FILTER_ATTACK),
                knob(FILTER_DECAY),
                release(FILTER_RELEASE),
                fs,
            ),
            filter_sustain_v: CEM3310_PEAK_V * f64::from(params[FILTER_SUSTAIN]),
            filter_tracking: switch(FILTER_KEYBOARD, 1.0),
            cutoff_v: 10.0 * f64::from(params[CUTOFF]),
            i_cr: 10.0 * f64::from(params[RESONANCE]) / R_RESONANCE,
            env_amps: OTA_PEAK
                * grounded_emitter(10.0 * f64::from(params[ENV_AMOUNT]), R_ENV_AMOUNT)
                / VOICES as f64,
        }
    }

    /// Oscillator A's CV for the keyboard's `k`: the OSC S/H's sum within the DAC's range.
    fn a_cv(&self, k: f64) -> f64 {
        (k + self.a_octaves).clamp(0.0, CV_MAX)
    }

    /// Oscillator B's, its keyboard switched, with FINE and LO FREQ after the DAC.
    fn b_cv(&self, k: f64) -> f64 {
        let k = if self.b_keyboard { k } else { 0.0 };
        (k + self.b_octaves).clamp(0.0, CV_MAX) + self.b_fine + self.b_lo
    }
}

/// The cutoff at U433B, in octaves around 440 Hz: FILT SUM CV's one-pole, then C464's on the
/// whole sum, held by U433B's swing.
struct CutoffCv {
    sum_v: f64,
    octaves: f64,
    sum_factor: f64,
    smr_factor: f64,
}

impl CutoffCv {
    fn new(rate: f64) -> Self {
        Self {
            sum_v: 0.0,
            octaves: 0.0,
            sum_factor: time::one_pole_factor(FILT_SUM_TAU_S, rate),
            smr_factor: time::one_pole_factor(SMR_TAU_S, rate),
        }
    }

    /// The corner one instant on, FILT SUM CV's inputs at `sum_v` and U433B's others at `rest_v`.
    fn tick(&mut self, sum_v: f64, rest_v: f64) -> f64 {
        self.sum_v += (sum_v - self.sum_v) * self.sum_factor;
        self.octaves += (self.sum_v + rest_v - CUTOFF_REF_V - self.octaves) * self.smr_factor;
        let octaves = self.octaves.clamp(-SMR_RAIL_OCTAVES, SMR_RAIL_OCTAVES);
        CUTOFF_REF_HZ * exp(LN_2 * octaves)
    }
}

/// U469, OUT D through C4164 into U474B, which feeds the VCA and pin 8.
struct Vcf {
    chip: Cem3320,
    /// C4164's charge as OUT D's volts it follows.
    c4164_v: f64,
    c4164_factor: f64,
}

impl Vcf {
    fn new(rate: f64, seed: Option<u32>) -> Self {
        Self {
            chip: Cem3320::new(VCF_PARTS, rate, seed),
            c4164_v: 0.0,
            c4164_factor: time::one_pole_factor(C4164_TAU_S, rate),
        }
    }

    /// U474B's volts one instant on, `amps` into IN A; C4164 is the last instant's in the loop.
    fn tick(&mut self, amps: f64, corner_hz: f64, i_cr: f64) -> f64 {
        let pin8_gain = PIN8_SHARE * BUFFER_GAIN;
        let out_d = self
            .chip
            .tick(corner_hz, amps, i_cr, pin8_gain, -pin8_gain * self.c4164_v);
        let out = BUFFER_GAIN * (out_d - self.c4164_v);
        self.c4164_v += (out_d - self.c4164_v) * self.c4164_factor;
        out
    }
}

/// The mixer's current into IN A at an instant for the OTAs' inputs: each `0.82 I_abc
/// tanh(v / 2 V_T)`.
fn mix(m: &Mixer, [a_v, b_v]: [f64; 2]) -> f64 {
    m.a_amps * tanh(a_v / (2.0 * VT_25C)) + m.b_amps * tanh(b_v / (2.0 * VT_25C))
}

struct Voice {
    a: Cem3340,
    b: Cem3340,
    mixer: Oversampled<2>,
    cutoff: CutoffCv,
    vcf: Vcf,
    amp: Cem3310,
    filter: Cem3310,
    /// Its note faded out since the last start.
    faded: bool,
}

impl Voice {
    fn new(fs: f64, seed: u32) -> Self {
        let mixer = Oversampled::new(fs);
        let rate = mixer.rate(fs);
        Self {
            a: Cem3340::new(),
            b: Cem3340::new(),
            mixer,
            cutoff: CutoffCv::new(rate),
            vcf: Vcf::new(rate, Some(seed)),
            amp: Cem3310::new(),
            filter: Cem3310::new(),
            faded: false,
        }
    }

    /// The mixer OTAs' inputs one sample on, for the keyboard's CV `k`: B first, its reset
    /// restarting A with SYNC.
    fn oscillators(&mut self, blep: &BlepTable, c: &Controls, k: f64, fs: f64) -> [f64; 2] {
        let increment = |cv: f64| (hz(cv) / fs).min(0.5);
        let b = self.b.tick(blep, increment(c.b_cv(k)), c.b_width, None);
        let sync = self.b.wrap().filter(|_| c.sync);
        let a = self.a.tick(blep, increment(c.a_cv(k)), c.a_width, sync);
        let m = &c.mixer;
        let a_v = m.a_saw * f64::from(a.saw) + m.a_pulse * f64::from(a.pulse);
        let b_v = m.b_saw * f64::from(b.saw)
            - (m.b_triangle * f64::from(b.triangle) + m.b_offset + m.b_pulse * f64::from(b.pulse));
        [a_v, b_v]
    }

    /// U474B's volts one sample on, for the keyboard's CV `k` and ENV AMOUNT's octaves: the
    /// mixer, the noise bus's values for the block's instants, the cutoff's CV and the VCF at
    /// the block's rate. FILT KBD's key goes through FILT SUM CV in UNISON (the glided key), else
    /// through the voice's FILT S/H.
    fn tick(
        &mut self,
        blep: &BlepTable,
        c: &Controls,
        k: f64,
        env_octaves: f64,
        noise: &[f64],
        fs: f64,
    ) -> f64 {
        let inputs = self.oscillators(blep, c, k, fs);
        let key = c.filter_tracking * k.clamp(0.0, CV_MAX);
        let (sum_v, held_v) = if c.unison {
            (c.cutoff_v + key, 0.0)
        } else {
            (c.cutoff_v, key)
        };
        let Self {
            mixer, cutoff, vcf, ..
        } = self;
        let mut noise = noise.iter();
        let out = mixer.tick(inputs, |inputs| {
            let amps = mix(&c.mixer, inputs) + noise.next().expect("a noise value an instant");
            vcf.tick(amps, cutoff.tick(sum_v, held_v + env_octaves), c.i_cr)
        });
        f64::from(out)
    }
}

/// The keys on the voices.
struct Front {
    policy: VoicePolicy,
    slots: [Slot<u8>; VOICES],
    /// The keys held, a bit each.
    down: u128,
    /// The UNISON CV, the lowest held key's.
    unison_cv: f64,
}

impl Front {
    /// A key on the voices; velocity, cutoff and balance are not heard. In UNISON every voice
    /// takes the lowest held key, its gate up while any key is.
    fn play(&mut self, unison: bool, play: Play) {
        match play {
            Play::On { key, .. } => self.down |= 1 << key,
            Play::Off { key } => self.down &= !(1 << key),
        }
        if unison {
            if self.down != 0 {
                self.unison_cv = key_cv(self.down.trailing_zeros() as u8);
            }
            for slot in &mut self.slots {
                slot.gate = self.down != 0;
                slot.sounding |= slot.gate;
            }
            return;
        }
        match play {
            Play::On { key, .. } => self.policy.note_on_earliest(&mut self.slots, key),
            Play::Off { key } => VoicePolicy::release(&mut self.slots, |&note| note == key),
        }
    }
}

struct Melissa {
    fs: f64,
    blep: BlepTable,
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    params: [f32; PARAMS],
    /// The RELEASE FOOTSWITCH, CC 64.
    footswitch: bool,
    controls: Controls,
    front: Front,
    voices: [Voice; VOICES],
    /// The glide's voltage toward the UNISON CV.
    glide_v: f64,
    noise: Noise,
}

impl Melissa {
    fn new(state: &MelissaState, fs: f64) -> Self {
        let params = state.params;
        let middle_c = key_cv(60);
        Self {
            fs,
            blep: BlepTable::new(),
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            params,
            footswitch: false,
            controls: Controls::new(&params, false, fs),
            front: Front {
                policy: VoicePolicy::new(fs),
                slots: std::array::from_fn(|_| Slot::new(60)),
                down: 0,
                unison_cv: middle_c,
            },
            voices: std::array::from_fn(|i| Voice::new(fs, VCF_SEED + i as u32)),
            glide_v: middle_c,
            noise: Noise::new(NOISE_SEED),
        }
    }

    /// A mode change releases every voice; the keys held through it sound again with the next
    /// key.
    fn set_param(&mut self, index: usize, value: f32) {
        let unison = self.controls.unison;
        self.params[index] = value;
        self.controls = Controls::new(&self.params, self.footswitch, self.fs);
        if self.controls.unison != unison {
            VoicePolicy::release_all(&mut self.front.slots);
        }
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let factor = 1 << OVERSAMPLE_LOG2;
        for i in frames {
            let c = &self.controls;
            let Front {
                policy,
                slots,
                unison_cv,
                ..
            } = &mut self.front;
            if !slots.iter().any(|slot| slot.sounding || slot.held()) {
                outputs[0][i] = 0.0;
                outputs[1][i] = 0.0;
                continue;
            }
            let mut noise = [0.0; MAX_FACTOR];
            for x in &mut noise[..factor] {
                let sign = self.noise.next().expect("endless");
                *x = if sign < 0.0 {
                    -c.noise_amps
                } else {
                    c.noise_amps
                };
            }
            if c.unison {
                self.glide_v += c.glide_step * tanh((*unison_cv - self.glide_v) / (2.0 * VT_25C));
            }
            let mut sum = 0.0;
            for (slot, voice) in slots.iter_mut().zip(&mut self.voices) {
                let share = match policy.tick(slot) {
                    Turn::Start => {
                        if voice.faded {
                            voice.amp = Cem3310::new();
                            voice.filter = Cem3310::new();
                            voice.faded = false;
                        }
                        voice.amp.trigger();
                        voice.filter.trigger();
                        1.0
                    }
                    Turn::Sound(share) => share,
                };
                if !slot.sounding {
                    continue;
                }
                voice.faded |= share < 1.0;
                let k = if c.unison {
                    self.glide_v
                } else {
                    key_cv(slot.note)
                };
                let filter = voice.filter.tick(slot.gate, &c.filter, c.filter_sustain_v);
                let e = env_octaves(filter, c.env_amps);
                let v_in = voice.tick(&self.blep, c, k, e, &noise[..factor], self.fs);
                let envelope = voice.amp.tick(slot.gate, &c.amp, c.sustain_v);
                if (!slot.gate) && (envelope < RELEASED_V) {
                    slot.sounding = false;
                    continue;
                }
                sum += f64::from(share) * v_in * VCA_GAIN.at(envelope).0;
            }
            let y = (sum / FULL_SCALE_V) as f32;
            outputs[0][i] = y;
            outputs[1][i] = y;
        }
    }

    fn end_all(&mut self) {
        self.player.end_all(&mut |_| {});
        self.front.down = 0;
        VoicePolicy::release_all(&mut self.front.slots);
    }
}

impl Module for Melissa {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            let Self {
                player,
                patterns,
                front,
                controls,
                ..
            } = self;
            let unison = controls.unison;
            let mut on_voices = |play: Play| front.play(unison, play);
            match event.kind {
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => on_voices(Play::On {
                    key,
                    velocity,
                    cutoff: 64,
                    balance: 64,
                }),
                EventKind::Midi(Midi::NoteOff { key, .. }) => on_voices(Play::Off { key }),
                EventKind::Midi(Midi::Control {
                    controller: 64,
                    value,
                    ..
                }) => {
                    self.footswitch = value >= 64;
                    self.controls = Controls::new(&self.params, self.footswitch, self.fs);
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
    use crate::test_events::{BLOCK, note, note_off, process};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};
    use cleo_dsp::{DenormalGuard, Oversampler};
    use realfft::num_complex::Complex64;
    use std::f64::consts::PI;

    fn state(params: &[(usize, f32)]) -> MelissaState {
        let mut state = MelissaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn controls(params: &[(usize, f32)]) -> Controls {
        Controls::new(&state(params).params, false, 48000.0)
    }

    /// A lone voice's mixer current in µA over `seconds` for the key, without noise.
    fn current(params: &[(usize, f32)], key: u8, seconds: f64, fs: f64) -> Vec<f32> {
        let melissa = Melissa::new(&state(params), fs);
        let c = &melissa.controls;
        let mut voice = Voice::new(fs, VCF_SEED);
        (0..(seconds * fs) as usize)
            .map(|_| {
                let inputs = voice.oscillators(&melissa.blep, c, key_cv(key), fs);
                let amps = voice.mixer.tick(inputs, |inputs| mix(&c.mixer, inputs));
                1e6 * amps
            })
            .collect()
    }

    /// From 0.1 s on, past the band limit's and the decimator's settling.
    fn steady(signal: &[f32], fs: f64) -> &[f32] {
        &signal[(0.1 * fs) as usize..]
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    /// A saw's pitch from its falls.
    fn saw_hz(signal: &[f32], fs: f64) -> f64 {
        let inverted: Vec<f32> = signal.iter().map(|&x| -x).collect();
        period_frequency(&inverted, fs).unwrap()
    }

    fn std(signal: &[f32]) -> f64 {
        let mean = signal.iter().map(|&x| f64::from(x)).sum::<f64>() / signal.len() as f64;
        let power = signal
            .iter()
            .map(|&x| (f64::from(x) - mean).powi(2))
            .sum::<f64>();
        (power / signal.len() as f64).sqrt()
    }

    const A_ALONE: [(usize, f32); 0] = [];
    const B_ALONE: [(usize, f32); 4] = [(MIX_A, 0.0), (MIX_B, 1.0), (A_SAW, 0.0), (B_SAW, 1.0)];

    #[test]
    fn every_key_c0_to_c5_at_frequency_0_half_and_1_is_a_volt_an_octave_from_a4_at_440_hz() {
        for p in [0.0, 0.5, 1.0] {
            let c = controls(&[(A_FREQUENCY, p), (B_FREQUENCY, p)]);
            let s = (48.0 * f64::from(p)).round();
            for key in 36..=96 {
                let expected = 440.0 * ((f64::from(key) - 69.0 + s - 24.0) / 12.0).exp2();
                for cv in [c.a_cv(key_cv(key)), c.b_cv(key_cv(key))] {
                    let off = cents(hz(cv), expected);
                    assert!(off.abs() < 0.01, "key {key} at {p}: {off}");
                }
            }
        }
    }

    #[test]
    fn both_oscillators_sound_their_pitch_and_fine_full_is_a_semitone() {
        for fs in RATES {
            for (key, p, fine, expected) in [
                (36, 0.0, 0.0, 16.351_597_831_287_414),
                (69, 0.5, 0.0, 440.0),
                (69, 0.5, 1.0, 466.163_761_518_089_9),
                (96, 1.0, 0.0, 8_372.018_089_619_156),
            ] {
                for (osc, waves) in [("A", &A_ALONE[..]), ("B", &B_ALONE[..])] {
                    let mut params = waves.to_vec();
                    params.extend([(A_FREQUENCY, p), (B_FREQUENCY, p), (B_FINE, fine)]);
                    if (osc == "A") && (fine > 0.0) {
                        continue;
                    }
                    let y = current(&params, key, 2.1, fs);
                    let off = cents(saw_hz(steady(&y, fs), fs), expected);
                    let within = if fine > 0.0 { 0.1 } else { 0.01 };
                    assert!(off.abs() < within, "{osc} key {key} at {p}, {fs} Hz: {off}");
                }
            }
        }
    }

    #[test]
    fn lo_freq_spans_0_090_to_46_2_hz_and_the_dac_clamps_the_cv() {
        let lo = |p: f32| {
            let c = controls(&[(LO_FREQ, 1.0), (B_KEYBOARD, 0.0), (B_FREQUENCY, p)]);
            hz(c.b_cv(key_cv(96)))
        };
        assert!((lo(0.0) / 0.090_325 - 1.0).abs() < 1e-3, "{}", lo(0.0));
        assert!((lo(1.0) / 46.249 - 1.0).abs() < 1e-3, "{}", lo(1.0));
        let c = controls(&[(A_FREQUENCY, 1.0)]);
        assert!((hz(c.a_cv(key_cv(127))) / 26_567.0 - 1.0).abs() < 1e-4);
        let c = controls(&[]);
        assert_eq!(hz(c.a_cv(key_cv(0))), C0_HZ, "the bottom");
    }

    #[test]
    fn each_wave_through_the_mixer_aliases_at_most_80_db_down_from_c0_to_c9() {
        let waves: [&[(usize, f32)]; 5] = [
            &[],
            &[(A_SAW, 0.0), (A_PULSE, 1.0)],
            &[(A_SAW, 0.0), (A_PULSE, 1.0), (A_PULSE_WIDTH, 0.1 / 1.046)],
            &[(MIX_A, 0.0), (MIX_B, 1.0), (B_TRI, 1.0)],
            &[(MIX_A, 0.0), (MIX_B, 1.0), (B_PULSE, 1.0)],
        ];
        for fs in RATES {
            for (key, p) in [(36, 0.0), (69, 0.5), (96, 1.0)] {
                let fundamental = hz(controls(&[(A_FREQUENCY, p)]).a_cv(key_cv(key)));
                let len = (40.0 * fs / fundamental).log2().ceil().exp2().max(65536.0);
                for (wave, &params) in waves.iter().enumerate() {
                    let mut params = params.to_vec();
                    params.extend([(A_FREQUENCY, p), (B_FREQUENCY, p)]);
                    let y = current(&params, key, 0.11 + len / fs, fs);
                    let alias = alias_db(steady(&y, fs), fundamental, fs);
                    assert!(alias <= -80.0, "{fs} Hz, key {key}, wave {wave}: {alias}");
                }
            }
        }
    }

    #[test]
    fn a_synced_to_b_stays_80_db_down_off_bs_harmonics() {
        for fs in RATES {
            // A a fifth over B's 220 Hz
            let params = [(SYNC, 1.0), (A_FREQUENCY, 31.0 / 48.0)];
            let y = current(&params, 57, 0.11 + 65536.0 / fs, fs);
            let alias = alias_db(steady(&y, fs), 220.0, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    #[test]
    fn the_pulse_is_high_for_none_52_3_percent_and_all_of_the_period() {
        for (p, expected) in [(0.0, 0.0), (0.5, 0.523), (0.956, 1.0)] {
            let width = pulse_width(p);
            assert!((width - expected).abs() < 1e-3, "{p}: {width}");
        }
        for fs in RATES {
            let y = current(&[(A_SAW, 0.0), (A_PULSE, 1.0)], 57, 1.1, fs);
            // the pulse enters the OTA's − input: high where the current is low
            let y: Vec<f32> = steady(&y, fs).iter().map(|&x| -x).collect();
            let mean = y.iter().map(|&x| f64::from(x)).sum::<f64>() / y.len() as f64;
            let high = y.iter().filter(|&&x| f64::from(x) > mean).count() as f64 / y.len() as f64;
            assert!((high - 0.523).abs() < 2e-3, "{fs} Hz: {high}");
        }
    }

    #[test]
    fn each_wave_alone_at_a3_gives_the_mixers_current() {
        // rms in µA of the model's mixer at A3, each wave alone at full
        let cases: [(&[(usize, f32)], f64); 5] = [
            (&[], 5.4316),
            (&[(A_SAW, 0.0), (A_PULSE, 1.0)], 9.1681),
            (&B_ALONE, 5.4316),
            (
                &[(MIX_A, 0.0), (MIX_B, 1.0), (A_SAW, 0.0), (B_TRI, 1.0)],
                5.6950,
            ),
            (
                &[(MIX_A, 0.0), (MIX_B, 1.0), (A_SAW, 0.0), (B_PULSE, 1.0)],
                9.1501,
            ),
        ];
        for fs in RATES {
            for (wave, &(params, expected)) in cases.iter().enumerate() {
                let rms = std(steady(&current(params, 57, 1.1, fs), fs));
                assert!(
                    (rms / expected - 1.0).abs() < 0.01,
                    "{fs} Hz, wave {wave}: {rms}"
                );
            }
        }
    }

    #[test]
    fn mix_is_silent_below_0_06_and_steep_above_and_full_noise_is_10_28_microamperes() {
        for (p, expected) in [(0.05, 0.147), (0.1, 2.281), (0.5, 21.871), (1.0, 46.62)] {
            let micro = 1e6 * mix_amps(p, R_MIX);
            assert!((micro / expected - 1.0).abs() < 0.01, "{p}: {micro}");
        }
        let noise = 1e6 * controls(&[(MIX_NOISE, 1.0)]).noise_amps;
        assert!((noise / 10.28 - 1.0).abs() < 0.01, "{noise}");
    }

    #[test]
    fn the_envelopes_time_constants_peak_and_sustain_follow_the_rate_cv() {
        for (p, expected_s) in [(0.0, 0.443_23e-3), (0.5, 0.148_08), (1.0, 49.472)] {
            let tau = envelope_tau_s(p);
            assert!((tau / expected_s - 1.0).abs() < 0.01, "{p}: {tau}");
        }
        for fs in RATES {
            let c = Controls::new(&state(&[(AMP_ATTACK, 0.5)]).params, false, fs);
            let mut amp = Cem3310::new();
            let peak = (1..u32::MAX)
                .find(|_| amp.tick(true, &c.amp, c.sustain_v) >= CEM3310_PEAK_V)
                .unwrap();
            let expected = (6.5_f64 / 1.5).ln() * envelope_tau_s(0.5) * fs;
            assert!((f64::from(peak) - expected).abs() <= 1.0, "{fs} Hz: {peak}");
            for _ in 0..(10.0 * fs) as usize {
                amp.tick(true, &c.amp, c.sustain_v);
            }
            assert!((amp.volts() - 3.0).abs() < 1e-6, "SUSTAIN 0.6 is 3 V");
        }
    }

    /// The samples the AMP envelope takes from its peak to 1/e of it, released.
    fn release_tau_s(c: &Controls, fs: f64) -> f64 {
        let mut amp = Cem3310::new();
        while amp.tick(true, &c.amp, CEM3310_PEAK_V) < CEM3310_PEAK_V {}
        let samples = (1..u32::MAX)
            .find(|_| {
                amp.tick(false, &c.amp, CEM3310_PEAK_V) < CEM3310_PEAK_V / std::f64::consts::E
            })
            .unwrap();
        f64::from(samples) / fs
    }

    #[test]
    fn release_off_releases_at_the_shortest_unless_the_footswitch_is_held() {
        let fs = 48000.0;
        let knob = envelope_tau_s(0.3);
        for (release, footswitch, expected) in [
            (1.0, false, knob),
            (0.0, false, envelope_tau_s(0.0)),
            (0.0, true, knob),
        ] {
            let params = state(&[(RELEASE, release)]).params;
            let tau = release_tau_s(&Controls::new(&params, footswitch, fs), fs);
            assert!(
                (tau - expected).abs() * fs <= 1.0,
                "{release} {footswitch}: {tau}"
            );
        }
        let mut melissa = Melissa::new(&state(&[(RELEASE, 0.0)]), fs);
        let pedal = |value| {
            EventKind::Midi(Midi::Control {
                channel: 0,
                controller: 64,
                value,
            })
        };
        process(&mut melissa, BLOCK, BLOCK, &[(0, pedal(127))]);
        assert!((release_tau_s(&melissa.controls, fs) / knob - 1.0).abs() < 0.01);
        process(&mut melissa, BLOCK, BLOCK, &[(0, pedal(0))]);
        let shortest = release_tau_s(&melissa.controls, fs);
        assert!(
            (shortest - envelope_tau_s(0.0)).abs() * fs <= 1.0,
            "{shortest}"
        );
    }

    #[test]
    fn the_vca_is_linear_in_the_envelope_above_a_volt_and_nearly_silent_below_0_6_v() {
        for (sustain, expected_db) in [
            (0.1, -55.782_203_7),
            (0.2, -20.645_690_3),
            (0.5, -7.346_091_6),
        ] {
            let db = 20.0 * VCA_GAIN.at(CEM3310_PEAK_V * sustain).0.log10();
            assert!((db - expected_db).abs() < 0.1, "{sustain}: {db}");
        }
        assert_eq!(VCA_GAIN.at(CEM3310_PEAK_V).0, 1.0);
    }

    #[test]
    fn glide_slews_at_its_converters_rate_in_unison() {
        for (p, expected) in [(0.0, 1172.6), (0.6, 8.482_29), (1.0, 0.142_025)] {
            let slew = glide_slew(p);
            assert!((slew / expected - 1.0).abs() < 0.01, "{p}: {slew}");
        }
        for fs in RATES {
            // from C2's 2 V at build down toward C0's 0 V
            let mut melissa = Melissa::new(&state(&[(UNISON, 1.0), (GLIDE, 0.6)]), fs);
            process(
                &mut melissa,
                (0.1 * fs) as usize,
                BLOCK,
                &[(0, note(36, 100))],
            );
            let moved = 2.0 - melissa.glide_v;
            assert!(
                (moved / (0.1 * 8.482_29) - 1.0).abs() < 0.01,
                "{fs} Hz: {moved}"
            );
        }
        let mut melissa = Melissa::new(&state(&[(GLIDE, 0.6)]), 48000.0);
        process(&mut melissa, 4800, BLOCK, &[(0, note(36, 100))]);
        assert_eq!(melissa.glide_v, key_cv(60), "no glide outside UNISON");
    }

    #[test]
    fn unison_sounds_the_lowest_held_key_on_every_voice_and_a_legato_key_keeps_the_envelopes() {
        let fs = 48000.0;
        let mut melissa = Melissa::new(&state(&[(UNISON, 1.0), (AMP_DECAY, 0.0)]), fs);
        let held = (0.1 * fs) as usize;
        process(&mut melissa, held, BLOCK, &[(0, note(60, 100))]);
        let sustain = melissa.voices.iter().map(|voice| voice.amp.volts());
        assert!(sustain.clone().all(|volts| (volts - 3.0).abs() < 1e-6));
        process(
            &mut melissa,
            BLOCK,
            BLOCK,
            &[(0, note(55, 100)), (8, note(67, 100))],
        );
        assert_eq!(melissa.front.unison_cv, key_cv(55));
        assert!(
            melissa
                .front
                .slots
                .iter()
                .all(|slot| slot.gate && slot.sounding)
        );
        assert!(
            (melissa.voices.iter()).all(|voice| (voice.amp.volts() - 3.0).abs() < 1e-6),
            "a key with others held restarts no envelope"
        );
        process(&mut melissa, BLOCK, BLOCK, &[(0, note_off(55))]);
        assert_eq!(melissa.front.unison_cv, key_cv(60));
    }

    #[test]
    fn a_key_struck_again_attacks_from_where_its_voice_stands() {
        let fs = 48000.0;
        let mut melissa = Melissa::new(&state(&[]), fs);
        let events = [(0, note(60, 100)), (4800, note_off(60))];
        process(&mut melissa, 4800 + 480, BLOCK, &events);
        let standing = melissa.voices[0].amp.volts();
        assert!(standing > 1.0, "{standing}");
        process(&mut melissa, 1, 1, &[(0, note(60, 100))]);
        assert_eq!(melissa.front.slots[0].note, 60);
        assert!(
            melissa.voices[0].amp.volts() > standing,
            "rising from where it stood"
        );
    }

    #[test]
    fn a_released_voice_ends_at_exactly_zero() {
        let _guard = DenormalGuard::new();
        for fs in RATES {
            let mut melissa = Melissa::new(&state(&[]), fs);
            let off = (0.2 * fs) as usize;
            let events = [(0, note(69, 100)), (off, note_off(69))];
            let y = process(&mut melissa, off + (0.5 * fs) as usize, BLOCK, &events);
            let silent = silent_from(&y).expect("silent at the end");
            assert!(silent > off, "{fs} Hz: {silent}");
            assert!(silent < off + (0.2 * fs) as usize, "{fs} Hz: {silent}");
            assert!(melissa.front.slots.iter().all(|slot| !slot.sounding));
        }
    }

    /// The small-signal transfer from IN A's current to U474B, re `R_EQ` × U474B's gain, in dB.
    fn linear_db(corner_hz: f64, res: f64, hz: f64) -> f64 {
        let stage = -1.0 / (1.0 + Complex64::new(0.0, hz / corner_hz));
        let i_cr = 10.0 * res / R_RESONANCE;
        let k = PIN8_SHARE * BUFFER_GAIN * (Cem3320::transconductance(i_cr) * R_EQ - 1.0).max(0.0);
        let h = stage.powi(4) * VCF_BETA.powi(3);
        20.0 * (h / (1.0 + k * h)).norm().log10()
    }

    /// U474B's gain for a sine current of `level` into IN A at `hz`, re `R_EQ` × its gain, in
    /// dB, over the second half of at least 0.4 s; without the chip's noise.
    fn vcf_db(corner_hz: f64, res: f64, hz: f64, level: f64, rate: f64) -> f64 {
        let mut vcf = Vcf::new(rate, None);
        let len = ((12.0 / hz).max(0.4) * rate) as usize;
        let i_cr = 10.0 * res / R_RESONANCE;
        let phase = |n: usize| 2.0 * PI * hz * n as f64 / rate;
        let y: Vec<f64> = (0..len)
            .map(|n| vcf.tick(level * phase(n).sin(), corner_hz, i_cr))
            .collect();
        let tail = &y[len / 2..];
        let mean = tail.iter().sum::<f64>() / tail.len() as f64;
        let sum: Complex64 = (tail.iter().enumerate())
            .map(|(n, &y)| (y - mean) * Complex64::from_polar(1.0, -phase(len / 2 + n)))
            .sum();
        let gain = sum.norm() / tail.len() as f64 / (level / 2.0 * R_EQ * BUFFER_GAIN);
        20.0 * gain.log10()
    }

    #[test]
    fn small_signal_follows_the_linear_response_within_0_1_db_to_twice_the_corner() {
        for fs in RATES {
            for corner_hz in [100.0, 1000.0] {
                for res in [0.0, 0.5, 0.65] {
                    for ratio in [0.1, 0.5, 1.0, 2.0] {
                        let hz = corner_hz * ratio;
                        let db = vcf_db(corner_hz, res, hz, 1e-7, 4.0 * fs);
                        let off = db - linear_db(corner_hz, res, hz);
                        assert!(
                            off.abs() < 0.1,
                            "{fs} Hz, corner {corner_hz} × {ratio}, RES {res}: {off}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_pass_band_falls_by_the_loops_gain() {
        // 30 Hz at a 2 kHz corner, the model's
        for fs in RATES {
            for (res, expected) in [(0.3, -9.290), (0.5, -12.113), (0.69, -13.927)] {
                let db = vcf_db(2000.0, res, 30.0, 1e-8, 4.0 * fs);
                assert!((db - expected).abs() < 0.1, "{fs} Hz, RES {res}: {db}");
            }
        }
    }

    /// The VCF with nothing in but its noise: the pitch of U474B and its peak-to-peak over the
    /// last 0.2 s, no pitch below 0.05 Vpp.
    fn oscillation(corner_hz: f64, res: f64, seconds: f64, fs: f64) -> (Option<f64>, f64) {
        let rate = 4.0 * fs;
        let mut vcf = Vcf::new(rate, Some(VCF_SEED));
        let i_cr = 10.0 * res / R_RESONANCE;
        let y: Vec<f32> = (0..(seconds * rate) as usize)
            .map(|_| vcf.tick(0.0, corner_hz, i_cr) as f32)
            .collect();
        let tail = &y[y.len() - (0.2 * rate) as usize..];
        let top = tail.iter().fold(f32::MIN, |a, &b| a.max(b));
        let bottom = tail.iter().fold(f32::MAX, |a, &b| a.min(b));
        let pp = f64::from(top - bottom);
        let hz = (pp >= 0.05).then(|| period_frequency(tail, rate)).flatten();
        (hz, pp)
    }

    #[test]
    fn self_oscillation_starts_at_resonance_0_70_and_silence_stays_silent_below() {
        for fs in RATES {
            for (res, oscillates) in [(0.69, false), (0.71, true)] {
                let (hz, pp) = oscillation(1000.0, res, 1.5, fs);
                assert_eq!(hz.is_some(), oscillates, "{fs} Hz, RES {res}: {pp} Vpp");
            }
            for corner_hz in [100.0, 10e3] {
                let (hz, pp) = oscillation(corner_hz, 0.69, 1.0, fs);
                assert!(hz.is_none(), "{fs} Hz, corner {corner_hz}: {pp} Vpp");
            }
        }
    }

    #[test]
    fn at_resonance_1_the_sine_is_at_the_corner_from_1_to_10_khz_at_6_85_vpp() {
        for fs in RATES {
            for corner_hz in [1000.0, 3000.0, 10e3] {
                let (hz, pp) = oscillation(corner_hz, 1.0, 0.6, fs);
                let hz = hz.expect("oscillates");
                assert!(
                    (hz / corner_hz - 1.0).abs() < 1e-3,
                    "{fs} Hz, {corner_hz}: {hz}"
                );
                assert!((pp / 6.85 - 1.0).abs() < 0.05, "{fs} Hz, {corner_hz}: {pp}");
            }
        }
    }

    /// A lone voice's corner after 50 ms of the key, the FILT ENV at `envelope` volts.
    fn corner_hz(params: &[(usize, f32)], key: u8, envelope: f64, fs: f64) -> f64 {
        let melissa = Melissa::new(&state(params), fs);
        let c = &melissa.controls;
        let mut voice = Voice::new(fs, VCF_SEED);
        let silence = [0.0; 1 << OVERSAMPLE_LOG2];
        let e = env_octaves(envelope, c.env_amps);
        for _ in 0..(0.05 * fs) as usize {
            voice.tick(&melissa.blep, c, key_cv(key), e, &silence, fs);
        }
        let octaves = voice
            .cutoff
            .octaves
            .clamp(-SMR_RAIL_OCTAVES, SMR_RAIL_OCTAVES);
        CUTOFF_REF_HZ * octaves.exp2()
    }

    #[test]
    fn filt_ctf_0_half_and_1_give_8_2_261_6_and_8372_hz_and_u433b_holds_its_swing() {
        let fs = 48000.0;
        for (p, expected) in [
            (0.0, 8.175_798_915_643_707),
            (0.5, 261.625_565_300_598_6),
            (1.0, 8_372.018_089_619_156),
        ] {
            let off = cents(corner_hz(&[(CUTOFF, p)], 60, 0.0, fs), expected);
            assert!(off.abs() < 0.01, "{p}: {off}");
        }
        let top = corner_hz(&[(CUTOFF, 1.0), (ENV_AMOUNT, 1.0)], 60, 5.0, fs);
        assert!((top / 67_483.0 - 1.0).abs() < 1e-4, "{top}");
        // KEYBOARD on: the key's volts as octaves, through the voice's S/H
        let c5 = corner_hz(&[(CUTOFF, 0.5), (FILTER_KEYBOARD, 1.0)], 96, 0.0, fs);
        let off = cents(c5, 261.625_565_300_598_6 * 32.0);
        assert!(off.abs() < 0.01, "{off}");
    }

    #[test]
    fn test_4_20_self_oscillates_at_440_and_880_hz() {
        // FILT CV 2.000 V, UNISON with FILT KBD, the keyboard's A3 and A4
        let params = [(CUTOFF, 0.2), (UNISON, 1.0), (FILTER_KEYBOARD, 1.0)];
        for fs in RATES {
            for (key, expected) in [(81, 440.0), (93, 880.0)] {
                let (hz, _) = oscillation(corner_hz(&params, key, 0.0, fs), 1.0, 0.6, fs);
                let hz = hz.expect("oscillates");
                assert!((hz / expected - 1.0).abs() < 1e-3, "{fs} Hz, {key}: {hz}");
            }
        }
    }

    #[test]
    fn env_amount_gives_its_octaves_at_the_envelopes_peak() {
        for (p, expected) in [
            (0.05, 0.029_088),
            (0.1, 1.227_600),
            (0.25, 5.564_246),
            (0.5, 12.919_861),
            (1.0, 27.701_426),
        ] {
            let octaves = env_octaves(CEM3310_PEAK_V, controls(&[(ENV_AMOUNT, p)]).env_amps);
            assert!((octaves / expected - 1.0).abs() < 0.01, "{p}: {octaves}");
        }
    }

    /// OSC A's saw at C7 into a 20 kHz corner at RES 0.6, through the band limit at
    /// `2^factor_log2` times the rate and back, from 0.15 s on; without the chip's noise.
    fn c7_through_the_vcf(factor_log2: u32, fs: f64) -> Vec<f32> {
        let c = controls(&[]);
        let blep = BlepTable::new();
        let mut a = Cem3340::new();
        let increment = hz(c.a_cv(key_cv(96))) / fs;
        let (mut up, mut down) = (
            Oversampler::new(factor_log2, fs),
            Oversampler::new(factor_log2, fs),
        );
        let factor = up.factor();
        let mut vcf = Vcf::new(factor as f64 * fs, None);
        let mut band = crate::circuit::band_limit(fs);
        let i_cr = 10.0 * 0.6 / R_RESONANCE;
        let skip = (0.15 * fs) as usize;
        let mut high = [0.0; MAX_FACTOR];
        let y: Vec<f32> = (0..skip + 65536)
            .map(|_| {
                let saw = a.tick(&blep, increment, c.a_width, None).saw;
                let a_v =
                    (band.iter_mut()).fold(c.mixer.a_saw * f64::from(saw), |x, svf| svf.tick(x));
                up.up(a_v as f32, &mut high[..factor]);
                for x in &mut high[..factor] {
                    let amps = mix(&c.mixer, [f64::from(*x), 0.0]);
                    *x = vcf.tick(amps, 20e3, i_cr) as f32;
                }
                down.down(&high[..factor])
            })
            .collect();
        y[skip..].to_vec()
    }

    #[test]
    fn four_times_is_within_30_db_of_eight_and_aliases_80_db_down_on_c7s_saw() {
        for fs in RATES {
            let fundamental = hz(controls(&[]).a_cv(key_cv(96)));
            let (four, eight) = (c7_through_the_vcf(2, fs), c7_through_the_vcf(3, fs));
            let alias = alias_db(&four, fundamental, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
            // the harmonics' levels below 20 kHz: the resamplers' phases differ
            let level = |y: &[f32], m: f64| {
                let sum: Complex64 = (y.iter().enumerate())
                    .map(|(n, &y)| {
                        let phase = 2.0 * PI * m * fundamental * n as f64 / fs;
                        f64::from(y) * Complex64::from_polar(1.0, -phase)
                    })
                    .sum();
                sum.norm()
            };
            let harmonics = (1..).map(f64::from).take_while(|m| m * fundamental < 20e3);
            let (mut off, mut total) = (0.0, 0.0);
            for m in harmonics {
                let (l4, l8) = (level(&four, m), level(&eight, m));
                off += (l4 - l8).powi(2);
                total += l8 * l8;
            }
            let db = 10.0 * (off / total).log10();
            assert!(db <= -30.0, "{fs} Hz: {db}");
        }
    }

    #[test]
    fn no_nan_with_every_control_at_its_ends_and_six_keys_on_five_voices() {
        for fs in RATES {
            let mut melissa = Melissa::new(&state(&[]), fs);
            let mut events: Vec<(usize, EventKind)> = [0, 12, 127, 36, 96, 60]
                .iter()
                .enumerate()
                .map(|(i, &key)| (i, note(key, 100)))
                .collect();
            for block in 0..400 {
                let end = f32::from(u8::from(block % 2 == 0));
                for index in 0..PARAMS {
                    let index = u16::try_from(index).unwrap();
                    events.push((block * 64, EventKind::Param { index, value: end }));
                }
            }
            events.push((300 * 64, note_off(127)));
            let y = process(&mut melissa, 400 * 64, 64, &events);
            assert!(
                y.iter().all(|x| x.is_finite() && (x.abs() < 15.8)),
                "{fs} Hz"
            );
            assert!(y.iter().any(|&x| x != 0.0), "{fs} Hz: sounding");
        }
    }
}
