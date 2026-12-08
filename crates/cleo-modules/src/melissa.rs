//! Melissa: a 5-voice polyphonic synthesizer whose voice is a circuit model: two CEM3340s running
//! free, the second able to reset the first, mixed by two CA3280 OTAs with one noise for the
//! instrument into a CEM3320 low pass, two CEM3310 envelopes and an OTA VCA a voice; in unison all
//! five voices on the lowest held key, gliding. Each voice's poly-mod sends its filter envelope and
//! its second oscillator into the first's pitch and width and the filter; the instrument's LFO and
//! second noise reach every voice alike through the MOD wheel. The cited sections are the technical manual's
//! (TM1000D, voice schematic SD431, theory 2-2 to 2-7) and the owner's manual's (revision 3.3).

use crate::circuit::{OVERSAMPLE_LOG2, Oversampled, Table, VT_25C, grounded_emitter};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::{
    BlepTable, CEM3310_PEAK_V, Cem3310, Cem3310Rates, Cem3320, Cem3320Parts, Cem3340, Cem3340Out,
    LATENCY, MAX_FACTOR, Noise, time,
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
            min: -FREQUENCY_SEMITONES as f32 / 2.0,
            max: FREQUENCY_SEMITONES as f32 / 2.0,
            steps: Steps::Count(FREQUENCY_SEMITONES as u16 + 1),
            unit: Some(Unit::Semitones),
            ..position("osc-a-frequency", "melissa-osc-a-frequency", 0.0)
        },
        button("osc-a-saw", "melissa-osc-a-saw", 1.0),
        button("osc-a-pulse", "melissa-osc-a-pulse", 0.0),
        button("osc-a-sync", "melissa-osc-a-sync", 0.0),
        position("osc-a-pulse-width", "melissa-osc-a-pulse-width", 0.5),
        position("osc-b-frequency", "melissa-osc-b-frequency", 0.5),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| 100.0 * p),
            ..position("osc-b-fine", "melissa-osc-b-fine", 0.0)
        },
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
        position("pmod-filter-env", "melissa-pmod-filter-env", 0.0),
        position("pmod-osc-b", "melissa-pmod-osc-b", 0.0),
        button("pmod-freq-a", "melissa-pmod-freq-a", 0.0),
        button("pmod-pw-a", "melissa-pmod-pw-a", 0.0),
        button("pmod-filter", "melissa-pmod-filter", 0.0),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(|p| lfo_hz(f64::from(p)) as f32),
            ..position("lfo-frequency", "melissa-lfo-frequency", 0.5)
        },
        button("lfo-saw", "melissa-lfo-saw", 0.0),
        button("lfo-triangle", "melissa-lfo-triangle", 1.0),
        button("lfo-square", "melissa-lfo-square", 0.0),
        position("wmod-source-mix", "melissa-wmod-source-mix", 0.0),
        button("wmod-freq-a", "melissa-wmod-freq-a", 0.0),
        button("wmod-freq-b", "melissa-wmod-freq-b", 0.0),
        button("wmod-pw-a", "melissa-wmod-pw-a", 0.0),
        button("wmod-pw-b", "melissa-wmod-pw-b", 0.0),
        button("wmod-filter", "melissa-wmod-filter", 0.0),
        ParamDesc {
            min: -1.0,
            ..position("pitch-wheel", "melissa-pitch-wheel", 0.0)
        },
        position("mod-wheel", "melissa-mod-wheel", 0.0),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * master_tune_octaves(f64::from(p))) as f32),
            ..position(
                "master-tune",
                "melissa-master-tune",
                MASTER_TUNE_ZERO as f32,
            )
        },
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
const PMOD_FILTER_ENV: usize = 31;
const PMOD_OSC_B: usize = 32;
const PMOD_FREQ_A: usize = 33;
const PMOD_PW_A: usize = 34;
const PMOD_FILTER: usize = 35;
const LFO_FREQUENCY: usize = 36;
const LFO_SAW: usize = 37;
const LFO_TRIANGLE: usize = 38;
const LFO_SQUARE: usize = 39;
const SOURCE_MIX: usize = 40;
const WMOD_FREQ_A: usize = 41;
const WMOD_FREQ_B: usize = 42;
const WMOD_PW_A: usize = 43;
const WMOD_PW_B: usize = 44;
const WMOD_FILTER: usize = 45;
const PITCH_WHEEL: usize = 46;
const MOD_WHEEL: usize = 47;
const MASTER_TUNE: usize = 48;
const PARAMS: usize = 49;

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

    fn module_controls(&self) -> &'static [&'static str] {
        &["master-tune"]
    }

    fn bend_semitones(&self) -> f32 {
        (12.0 * BEND_OCTAVES) as f32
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
const CV_MAX: f64 = 16384.0 * DAC_STEP_V;
/// The DAC's step, 1/128 semitone at a volt an octave.
const DAC_STEP_V: f64 = 0.000651;
/// TUNE leaves each oscillator at or below its reference within a DAC step (2-4, 2-13): the ten
/// oscillators, A / B a voice, at the ten points `(i + 0.5) / 10` of the step in a fixed shuffled
/// order, in cents.
const TUNE_CENTS: [[f64; 2]; VOICES] = {
    const STEP: f64 = -1200.0 * DAC_STEP_V;
    [
        [0.35 * STEP, 0.85 * STEP],
        [0.75 * STEP, 0.65 * STEP],
        [0.05 * STEP, 0.55 * STEP],
        [0.95 * STEP, 0.25 * STEP],
        [0.45 * STEP, 0.15 * STEP],
    ]
};
/// Each voice's oscillators' phases when the module starts, A / B.
const PHASE0: [[f64; 2]; VOICES] = [
    [0.020_731_032_576_865_926, 0.393_827_960_923_658_24],
    [0.380_228_601_876_579_6, 0.023_451_953_340_001_497],
    [0.238_211_738_645_251_14, 0.788_106_393_798_478_6],
    [0.617_595_381_829_667_9, 0.982_793_326_447_125_2],
    [0.861_111_879_144_784_4, 0.631_429_196_332_280_6],
];
/// MASTER TUNE's position the oscillators were tuned at: in tune.
const MASTER_TUNE_ZERO: f64 = 0.463_741_416_975_432_14;
/// FREQUENCY's four octaves of semitones (owner's 2-3), nine with LO FREQ on (2-4).
const FREQUENCY_SEMITONES: f64 = 48.0;
const LO_FREQ_SEMITONES: f64 = 108.0;
/// LO FREQ's offset through B SUM (R3105 200k from +15 V).
const LO_FREQ_OCTAVES: f64 = -7.5;

/// The pulse's top on R4295 10k, the CEM3340's `15 V − 0.3 V − 1.3 kΩ · I`.
const PULSE_TOP_V: f64 = 14.7 / 1.13;
/// Pin 5 from PW SUM through R4162 52.3k against R4163 100k; 5 V there for the whole period.
const PW_SUM_SHARE: f64 = 52.3e3 / 100e3;
const PIN5_FULL_V: f64 = 5.0;
/// U451's 5-V TRI REF as loaded: B's triangle shifted to `2 v − 4.54 V`.
const TRI_REF_V: f64 = 4.54;
/// A's saw through R4364 150k and its pulse through R4366 200k, each onto 330 Ω at its input.
const A_SAW_SHARE: f64 = 330.0 / (150e3 + 330.0);
const A_PULSE_SHARE: f64 = 330.0 / (200e3 + 330.0);
/// B's saw through R4241 onto R4370 at +; its pulse through R4250 and its shifted triangle
/// through R4285 onto R4371 at −. Into U428A, poly-mod's, the same values: R4243, R4251 and R4280
/// onto R4105, all at +.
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

/// U376's waves through U377's switches onto R3140 330 Ω at U378A's +: the triangle centred by
/// U380B to `2 v − 4.97 V` through R3131 160k, always loading; the square through R3132 200k, the
/// saw through R3133 160k.
const LFO_TRI_REF_V: f64 = 4.97;
const R_LFO_TRI: f64 = 160e3;
const R_LFO_SQUARE: f64 = 200e3;
const R_LFO_SAW: f64 = 160e3;
const R_LFO_GROUND: f64 = 330.0;
/// Q308's emitter, R3128 10k from +15 V and R3130 20k: 10 V through 6.67 kΩ less SOURCE MIX's CV.
const R_LFO_CONVERTER: f64 = 10e3 * 20e3 / 30e3;
/// Q307's R3116 from SOURCE MIX's CV.
const R_NOISE_CONVERTER: f64 = 8.2e3;
/// The second MM5837 (U375) into U374B: ±5 V (R3194's 50 µA into R3193 100k) a sign at
/// 192 kHz, or its density at another rate; C372's 159 Hz, then R3119 20k onto R3120 330 Ω at
/// U378B's +.
const WHEEL_NOISE_V: f64 = 15.0 / 300e3 * 100e3;
const WHEEL_NOISE_CLOCK_HZ: f64 = 192e3;
const WHEEL_NOISE_TAU_S: f64 = 100e3 * 0.01e-6;
const WHEEL_NOISE_SHARE: f64 = 330.0 / (20e3 + 330.0);
const WHEEL_NOISE_SEED: u32 = 3141592653;
/// The LM348s' swing on ±15 V: U374B, U374D (the W-MOD buffer), U431 (PMOD).
const RAIL_V: f64 = 13.5;
/// Both OTAs into R3113 10k and the MOD wheel's R2 100k; the wheel turns R2 by 0.098, as far as
/// the PITCH wheel turns R1 for 7 semitones through its deadband.
const WHEEL_OHMS: f64 = 10e3 * 100e3 / 110e3;
const WHEEL_TRAVEL: f64 = 0.098;
/// W-MOD's destinations, a volt of the bus: R3104 and R3103 182k into A SUM and B SUM (100k, in
/// octaves), R399 13.3k into FILT SUM CV (100k, octaves), R397 and R398 15k into the PW summers
/// (100k), then pin 5's share (volts there).
const W_FREQ: f64 = 100e3 / 182e3;
const W_FILTER: f64 = 100e3 / 13.3e3;
const W_PULSE_WIDTH: f64 = 100e3 / 15e3 * PW_SUM_SHARE;
/// A SUM's and B SUM's R363 and R360 100k with C364 and C362 0.01 µF (159 Hz); U367C's R378 100k
/// with C368 0.1 µF (15.9 Hz), the PITCH wheel's.
const MASTER_SUM_TAU_S: f64 = 100e3 * 0.01e-6;
const BEND_TAU_S: f64 = 100e3 * 0.1e-6;
/// The PITCH wheel's ends, linear.
const BEND_OCTAVES: f64 = 7.0 / 12.0;
/// U422A: the FILT ENV GEN through R445 22k, `I_d` through R446 120k from +15 V past its input
/// diodes, so it saturates above 2.53 V; `I_abc` from Q304's R326 3k, a fifth a voice. U428A's
/// from Q303's R320 5.6k.
const PMOD_ENV_FULL_V: f64 = 22e3 * (15.0 - 2.0 * 0.6) / 120e3;
const R_PMOD_ENV: f64 = 3e3;
const R_PMOD_OSC: f64 = 5.6e3;
/// Both OTAs' currents into R4108, then U431's follower.
const PMOD_OHMS: f64 = 30e3;
/// PMOD's destinations, a volt: R4357 301k into A's SUM (100k, octaves), R4172 30.1k into U432
/// against R4162 52.3k (volts at pin 5, inverted), R4181 54.9k into U433B (100k, octaves).
const PMOD_FREQ: f64 = 100e3 / 301e3;
const PMOD_PULSE_WIDTH: f64 = -52.3e3 / 30.1e3;
const PMOD_CUTOFF: f64 = 100e3 / 54.9e3;

/// A rate knob's segment time constant: `0.4432 ms · 10^(5.048 p)`.
/// MASTER TUNE's octaves on both master sums: R104's wiper at `p` (0 to 5 V, its source
/// resistance in series with R377 1M) into U367C (R378 100k), less the +5 V through R376 2.21M
/// that stood in for it while the oscillators were tuned.
fn master_tune_octaves(p: f64) -> f64 {
    100e3 * (5.0 * p / (1e6 + 100e3 * p * (1.0 - p)) - 5.0 / 2.21e6)
}

fn envelope_tau_s(p: f64) -> f64 {
    Cem3310::tau_s(RX_CX_S, EG_SCALE * 10.0 * (1.0 - p) + EG_OFFSET_V)
}

/// The glide's slew in volts (octaves) a second at GLIDE `p`.
fn glide_slew(p: f64) -> f64 {
    let base_v = 10.0 * p * GLIDE_DIVIDER;
    OTA_PEAK * (GLIDE_TAIL_A / (1.0 + exp(base_v / VT_25C))).min(GLIDE_MOST_A) / GLIDE_C
}

/// The pulse's high share at PULSE WIDTH `p` with `mod_v` more at pin 5.
fn pulse_width(p: f64, mod_v: f64) -> f64 {
    ((PW_SUM_SHARE * 10.0 * p + mod_v) / PIN5_FULL_V).clamp(0.0, 1.0)
}

/// U376's frequency by the CEM3340 sheet's law: SUM takes R3135 487k from +15 V and LFO FREQ's
/// `10 p` V through R3136 110k; the tempco pair R3107 30.1k and R3108 5.62k onto R3137 1.82k at
/// the converter; the reference current through R3138 2.21M from +15 V; C382 0.1 µF.
fn lfo_hz(p: f64) -> f64 {
    let amps = 15.0 / 487e3 + 10.0 * p / 110e3;
    let x = 22.0 * 1.82e3 / 5.62e3 * (1.0 - amps * 30.1e3 / 3.0);
    3.0 * (15.0 / 2.21e6) * exp(-x) / (2.0 * 15.0 * 0.1e-6)
}

/// An OTA without `I_d`: `0.82 I_abc tanh(v / 2 V_T)`.
fn ota(volts: f64, i_abc: f64) -> f64 {
    OTA_PEAK * i_abc * tanh(volts / (2.0 * VT_25C))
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

impl Mixer {
    /// The two OTAs' inputs for A's and B's waves.
    fn inputs(&self, a: &Cem3340Out, b: &Cem3340Out) -> [f64; 2] {
        let a_v = self.a_saw * f64::from(a.saw) + self.a_pulse * f64::from(a.pulse);
        let b_v = self.b_saw * f64::from(b.saw)
            - (self.b_triangle * f64::from(b.triangle)
                + self.b_offset
                + self.b_pulse * f64::from(b.pulse));
        [a_v, b_v]
    }

    /// C4164 settled on the waves at `widths`, A / B: OUT D's DC is `R_EQ β³` times IN A's mean
    /// current, which one period of each wave gives.
    // shortcut: sync and poly-mod are left out of the mean, so a smaller thump stays under them;
    // run the waves as the voice does if it is heard.
    fn settled_c4164_v(&self, blep: &BlepTable, widths: [f64; 2]) -> f64 {
        const PERIOD: usize = 128;
        let (mut a, mut b) = (Cem3340::new(), Cem3340::new());
        let increment = 1.0 / PERIOD as f64;
        let amps: f64 = (0..PERIOD + LATENCY)
            .map(|_| {
                let a = a.tick(blep, increment, widths[0], None);
                let b = b.tick(blep, increment, widths[1], None);
                mix(self, self.inputs(&a, &b))
            })
            .skip(LATENCY)
            .sum();
        VCF_PARTS.r_eq * VCF_PARTS.beta.powi(3) * amps / PERIOD as f64
    }
}

/// U378A's input per volt of each LFO wave switched on, and the triangle's offset.
struct LfoMix {
    triangle: f64,
    offset: f64,
    saw: f64,
    square: f64,
}

/// Poly-mod: U422A's and U428A's peak currents, U428A's input per volt of each of B's waves
/// switched on, and PMOD's gains into its three destinations, 0 with a switch off.
struct PolyMod {
    env_amps: f64,
    osc_amps: f64,
    saw: f64,
    triangle: f64,
    offset: f64,
    pulse: f64,
    freq_a: f64,
    pulse_width_a: f64,
    filter: f64,
}

impl PolyMod {
    /// PMOD's volts for the FILT ENV GEN at `filter_v` and B's waves.
    fn volts(&self, filter_v: f64, b: &Cem3340Out) -> f64 {
        let i_env = self.env_amps * (filter_v / PMOD_ENV_FULL_V).clamp(-1.0, 1.0);
        let b_v = self.saw * f64::from(b.saw)
            + self.triangle * f64::from(b.triangle)
            + self.offset
            + self.pulse * f64::from(b.pulse);
        (PMOD_OHMS * (i_env + ota(b_v, self.osc_amps))).clamp(-RAIL_V, RAIL_V)
    }
}

/// What the voices read, from the panel.
struct Controls {
    fs: f64,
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
    /// The PULSE WIDTH knobs.
    a_pulse_width: f64,
    b_pulse_width: f64,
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
    pmod: PolyMod,
    /// The LFO's frequency over `fs`.
    lfo_increment: f64,
    lfo: LfoMix,
    /// U378A's and U378B's `I_abc`.
    lfo_amps: f64,
    wheel_noise_amps: f64,
    /// W-MOD's gains into its five destinations, 0 with a switch off.
    w_freq_a: f64,
    w_freq_b: f64,
    w_pulse_width_a: f64,
    w_pulse_width_b: f64,
    w_filter: f64,
    /// MASTER TUNE's octaves.
    master_octaves: f64,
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
        let pmod_plus = b_minus + switch(B_SAW, 1.0 / R_B_SAW);
        let lfo_plus = 1.0 / R_LFO_GROUND
            + 1.0 / R_LFO_TRI
            + switch(LFO_SAW, 1.0 / R_LFO_SAW)
            + switch(LFO_SQUARE, 1.0 / R_LFO_SQUARE);
        let source_mix = 10.0 * f64::from(params[SOURCE_MIX]);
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
            fs,
            unison: on(UNISON),
            glide_step: glide_slew(f64::from(params[GLIDE])) / fs,
            a_octaves: (f64::from(params[A_FREQUENCY]).round() + FREQUENCY_SEMITONES / 2.0) / 12.0,
            b_octaves: semitones(params[B_FREQUENCY], b_steps),
            b_fine: f64::from(params[B_FINE]) / 12.0,
            b_lo: if lo { LO_FREQ_OCTAVES } else { 0.0 },
            b_keyboard: on(B_KEYBOARD),
            sync: on(SYNC),
            a_pulse_width: f64::from(params[A_PULSE_WIDTH]),
            b_pulse_width: f64::from(params[B_PULSE_WIDTH]),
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
            pmod: PolyMod {
                env_amps: OTA_PEAK
                    * grounded_emitter(10.0 * f64::from(params[PMOD_FILTER_ENV]), R_PMOD_ENV)
                    / VOICES as f64,
                osc_amps: grounded_emitter(10.0 * f64::from(params[PMOD_OSC_B]), R_PMOD_OSC)
                    / VOICES as f64,
                saw: switch(B_SAW, 1.0 / R_B_SAW / pmod_plus),
                triangle: switch(B_TRI, 2.0 / R_B_TRI / pmod_plus),
                offset: switch(B_TRI, -TRI_REF_V / R_B_TRI / pmod_plus),
                pulse: switch(B_PULSE, PULSE_TOP_V / R_B_PULSE / pmod_plus),
                freq_a: switch(PMOD_FREQ_A, PMOD_FREQ),
                pulse_width_a: switch(PMOD_PW_A, PMOD_PULSE_WIDTH),
                filter: switch(PMOD_FILTER, PMOD_CUTOFF),
            },
            lfo_increment: lfo_hz(f64::from(params[LFO_FREQUENCY])) / fs,
            lfo: LfoMix {
                triangle: switch(LFO_TRIANGLE, 2.0 / R_LFO_TRI / lfo_plus),
                offset: switch(LFO_TRIANGLE, -LFO_TRI_REF_V / R_LFO_TRI / lfo_plus),
                saw: switch(LFO_SAW, 1.0 / R_LFO_SAW / lfo_plus),
                square: switch(LFO_SQUARE, PULSE_TOP_V / R_LFO_SQUARE / lfo_plus),
            },
            lfo_amps: grounded_emitter(10.0 - source_mix, R_LFO_CONVERTER),
            wheel_noise_amps: grounded_emitter(source_mix, R_NOISE_CONVERTER),
            w_freq_a: switch(WMOD_FREQ_A, W_FREQ),
            w_freq_b: switch(WMOD_FREQ_B, W_FREQ),
            w_pulse_width_a: switch(WMOD_PW_A, W_PULSE_WIDTH),
            w_pulse_width_b: switch(WMOD_PW_B, W_PULSE_WIDTH),
            w_filter: switch(WMOD_FILTER, W_FILTER),
            master_octaves: master_tune_octaves(f64::from(params[MASTER_TUNE])),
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

/// The instrument's modulation for one sample, the same on every voice: A SUM's and B SUM's
/// octaves, the volts W-MOD adds at each pin 5 and its octaves on FILT SUM CV.
#[derive(Clone, Copy, Default)]
struct Shared {
    a_octaves: f64,
    b_octaves: f64,
    a_pin5_v: f64,
    b_pin5_v: f64,
    filter_octaves: f64,
}

/// The LFO, the second noise, the W-MOD bus with the MOD wheel, and the master sums with the
/// PITCH wheel's U367C.
struct Modulation {
    lfo: Cem3340,
    noise: Noise,
    /// C372's volts, at the circuit's rate, and a sign's volts there.
    noise_v: f64,
    noise_factor: f64,
    noise_sign_v: f64,
    /// The MOD wheel 0–1, the PITCH wheel −1 to 1.
    wheel: f64,
    bend: f64,
    /// U367C's octaves, and A SUM's and B SUM's.
    bent: f64,
    masters: [f64; 2],
    bend_factor: f64,
    master_factor: f64,
}

impl Modulation {
    /// Its wheels and MASTER TUNE settled where the panel sets them.
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let rate = f64::from(1 << OVERSAMPLE_LOG2) * fs;
        let pitch = f64::from(params[PITCH_WHEEL]);
        let bent = BEND_OCTAVES * pitch + master_tune_octaves(f64::from(params[MASTER_TUNE]));
        Self {
            lfo: Cem3340::new(),
            noise: Noise::new(WHEEL_NOISE_SEED),
            noise_v: 0.0,
            noise_factor: time::one_pole_factor(WHEEL_NOISE_TAU_S, rate),
            noise_sign_v: WHEEL_NOISE_V * (rate / WHEEL_NOISE_CLOCK_HZ).sqrt(),
            wheel: f64::from(params[MOD_WHEEL]),
            bend: pitch,
            bent,
            masters: [bent; 2],
            bend_factor: time::one_pole_factor(BEND_TAU_S, fs),
            master_factor: time::one_pole_factor(MASTER_SUM_TAU_S, fs),
        }
    }

    /// The W-MOD bus's volts one sample on: the LFO free running at `fs`, the noise one random
    /// sign a circuit sample through C372, at the same density at every rate: below C372's pole
    /// its level does not depend on the rate.
    fn wheel_mod(&mut self, blep: &BlepTable, c: &Controls) -> f64 {
        let lfo = self.lfo.tick(blep, c.lfo_increment, 0.5, None);
        let l = &c.lfo;
        let lfo_v = l.triangle * f64::from(lfo.triangle)
            + l.offset
            + l.saw * f64::from(lfo.saw)
            + l.square * f64::from(lfo.pulse);
        // shortcut: one random sign a circuit sample at a 192 kHz clock's density stands for the
        // 5837's register; upgrade if its clock is ever measured
        for _ in 0..1 << OVERSAMPLE_LOG2 {
            let sign = self.noise.next().expect("endless");
            let x = if sign < 0.0 {
                -self.noise_sign_v
            } else {
                self.noise_sign_v
            };
            self.noise_v += (x - self.noise_v) * self.noise_factor;
        }
        let noise_v = WHEEL_NOISE_SHARE * self.noise_v.clamp(-RAIL_V, RAIL_V);
        let amps = ota(lfo_v, c.lfo_amps) + ota(noise_v, c.wheel_noise_amps);
        (WHEEL_OHMS * amps * WHEEL_TRAVEL * self.wheel).clamp(-RAIL_V, RAIL_V)
    }

    fn tick(&mut self, blep: &BlepTable, c: &Controls) -> Shared {
        let w = self.wheel_mod(blep, c);
        self.bent += (BEND_OCTAVES * self.bend + c.master_octaves - self.bent) * self.bend_factor;
        let [a, b] = &mut self.masters;
        *a += (self.bent + c.w_freq_a * w - *a) * self.master_factor;
        *b += (self.bent + c.w_freq_b * w - *b) * self.master_factor;
        Shared {
            a_octaves: *a,
            b_octaves: *b,
            a_pin5_v: c.w_pulse_width_a * w,
            b_pin5_v: c.w_pulse_width_b * w,
            filter_octaves: c.w_filter * w,
        }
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
    /// Silent since it last sounded: its next sample starts C4164 settled.
    silent: bool,
    /// A's and B's tuning in octaves.
    tune: [f64; 2],
}

impl Voice {
    /// A voice with its chip noise's `seed`, its oscillators tuned `cents` off and starting at
    /// `phase`, A / B.
    fn new(fs: f64, seed: u32, cents: [f64; 2], phase: [f64; 2]) -> Self {
        let mixer = Oversampled::new(fs);
        let rate = mixer.rate(fs);
        Self {
            a: Cem3340::at_phase(phase[0]),
            b: Cem3340::at_phase(phase[1]),
            mixer,
            cutoff: CutoffCv::new(rate),
            vcf: Vcf::new(rate, Some(seed)),
            amp: Cem3310::new(),
            filter: Cem3310::new(),
            faded: false,
            silent: true,
            tune: cents.map(|c| c / 1200.0),
        }
    }

    /// The mixer OTAs' inputs and PMOD one sample on, for the keyboard's CV `k` and the FILT
    /// ENV GEN at `filter_v`: B first, then PMOD from its waves, then A, B's reset restarting it
    /// with SYNC.
    fn oscillators(
        &mut self,
        blep: &BlepTable,
        c: &Controls,
        k: f64,
        m: &Shared,
        filter_v: f64,
    ) -> ([f64; 2], f64) {
        let increment = |cv: f64| (hz(cv) / c.fs).min(0.5);
        let b_width = pulse_width(c.b_pulse_width, m.b_pin5_v);
        let b = self.b.tick(
            blep,
            increment(c.b_cv(k) + m.b_octaves + self.tune[1]),
            b_width,
            None,
        );
        let pmod = c.pmod.volts(filter_v, &b);
        let sync = self.b.wrap().filter(|_| c.sync);
        let a_width = pulse_width(c.a_pulse_width, m.a_pin5_v + c.pmod.pulse_width_a * pmod);
        let a_increment = increment(c.a_cv(k) + m.a_octaves + self.tune[0] + c.pmod.freq_a * pmod);
        let a = self.a.tick(blep, a_increment, a_width, sync);
        (c.mixer.inputs(&a, &b), pmod)
    }

    /// U474B's volts one sample on, for the keyboard's CV `k` and the FILT ENV GEN at
    /// `filter_v`: the oscillators, the mixer, the noise bus's values for the block's instants,
    /// the cutoff's CV and the VCF at the block's rate. FILT KBD's key goes through FILT SUM CV in
    /// UNISON (the glided key), else through the voice's FILT S/H.
    fn tick(
        &mut self,
        blep: &BlepTable,
        c: &Controls,
        k: f64,
        m: &Shared,
        filter_v: f64,
        noise: &[f64],
    ) -> f64 {
        if self.silent {
            let widths = [
                pulse_width(c.a_pulse_width, m.a_pin5_v),
                pulse_width(c.b_pulse_width, m.b_pin5_v),
            ];
            self.vcf.c4164_v = c.mixer.settled_c4164_v(blep, widths);
            self.silent = false;
        }
        let (inputs, pmod) = self.oscillators(blep, c, k, m, filter_v);
        let key = c.filter_tracking * k.clamp(0.0, CV_MAX);
        let (sum_v, held_v) = if c.unison {
            (c.cutoff_v + key, 0.0)
        } else {
            (c.cutoff_v, key)
        };
        let sum_v = sum_v + m.filter_octaves;
        let rest_v = held_v + env_octaves(filter_v, c.env_amps) + c.pmod.filter * pmod;
        let Self {
            mixer, cutoff, vcf, ..
        } = self;
        let mut noise = noise.iter();
        let out = mixer.tick(inputs, |inputs| {
            let amps = mix(&c.mixer, inputs) + noise.next().expect("a noise value an instant");
            vcf.tick(amps, cutoff.tick(sum_v, rest_v), c.i_cr)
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
    modulation: Modulation,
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
            voices: std::array::from_fn(|i| {
                Voice::new(fs, VCF_SEED + i as u32, TUNE_CENTS[i], PHASE0[i])
            }),
            glide_v: middle_c,
            noise: Noise::new(NOISE_SEED),
            modulation: Modulation::new(&params, fs),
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
        match index {
            PITCH_WHEEL => self.modulation.bend = f64::from(value),
            MOD_WHEEL => self.modulation.wheel = f64::from(value),
            _ => {}
        }
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let factor = 1 << OVERSAMPLE_LOG2;
        for i in frames {
            let c = &self.controls;
            let shared = self.modulation.tick(&self.blep, c);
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
                let v_in = voice.tick(&self.blep, c, k, &shared, filter, &noise[..factor]);
                let envelope = voice.amp.tick(slot.gate, &c.amp, c.sustain_v);
                if (!slot.gate) && (envelope < RELEASED_V) {
                    slot.sounding = false;
                    voice.silent = true;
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
                EventKind::Midi(Midi::PitchBend { value, .. }) => {
                    self.modulation.bend = ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
                }
                EventKind::Midi(Midi::Control {
                    controller: 1,
                    value,
                    ..
                }) => self.modulation.wheel = f64::from(value) / 127.0,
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
        let voice = Voice::new(fs, VCF_SEED, [0.0; 2], [0.0; 2]);
        voice_current(params, key, seconds, fs, voice)
    }

    /// `voice`'s mixer current in µA, as `current`'s.
    fn voice_current(
        params: &[(usize, f32)],
        key: u8,
        seconds: f64,
        fs: f64,
        mut voice: Voice,
    ) -> Vec<f32> {
        let melissa = Melissa::new(&state(params), fs);
        let c = &melissa.controls;
        (0..(seconds * fs) as usize)
            .map(|_| {
                let (inputs, _) =
                    voice.oscillators(&melissa.blep, c, key_cv(key), &Shared::default(), 0.0);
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

    /// OSC A FREQUENCY at the panel position `p`, 0 to 1.
    fn a_frequency(p: f32) -> (usize, f32) {
        (A_FREQUENCY, FREQUENCY_SEMITONES as f32 * (p - 0.5))
    }

    const A_ALONE: [(usize, f32); 0] = [];
    const B_ALONE: [(usize, f32); 4] = [(MIX_A, 0.0), (MIX_B, 1.0), (A_SAW, 0.0), (B_SAW, 1.0)];

    #[test]
    fn every_key_c0_to_c5_at_frequency_0_half_and_1_is_a_volt_an_octave_from_a4_at_440_hz() {
        for p in [0.0, 0.5, 1.0] {
            let c = controls(&[a_frequency(p), (B_FREQUENCY, p)]);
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
                    params.extend([a_frequency(p), (B_FREQUENCY, p), (B_FINE, fine)]);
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
        let c = controls(&[(A_FREQUENCY, 24.0)]);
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
                let fundamental = hz(controls(&[a_frequency(p)]).a_cv(key_cv(key)));
                let len = (40.0 * fs / fundamental).log2().ceil().exp2().max(65536.0);
                for (wave, &params) in waves.iter().enumerate() {
                    let mut params = params.to_vec();
                    params.extend([a_frequency(p), (B_FREQUENCY, p)]);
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
            let params = [(SYNC, 1.0), (A_FREQUENCY, 7.0)];
            let y = current(&params, 57, 0.11 + 65536.0 / fs, fs);
            let alias = alias_db(steady(&y, fs), 220.0, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    #[test]
    fn the_pulse_is_high_for_none_52_3_percent_and_all_of_the_period() {
        for (p, expected) in [(0.0, 0.0), (0.5, 0.523), (0.956, 1.0)] {
            let width = pulse_width(p, 0.0);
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

    #[test]
    fn a_voice_from_silence_starts_c4164_within_10_mv_of_where_a_second_of_its_waves_leaves_it() {
        let waves: [&[(usize, f32)]; 3] = [
            &[],
            &[(A_SAW, 0.0), (A_PULSE, 1.0), (A_PULSE_WIDTH, 0.3)],
            &[(MIX_A, 0.0), (MIX_B, 1.0), (B_TRI, 1.0)],
        ];
        for fs in RATES {
            for params in waves {
                let melissa = Melissa::new(&state(params), fs);
                let c = &melissa.controls;
                let mut voice = Voice::new(fs, VCF_SEED, [0.0; 2], [0.0; 2]);
                let silence = [0.0; 1 << OVERSAMPLE_LOG2];
                let tick = |voice: &mut Voice| {
                    voice.tick(
                        &melissa.blep,
                        c,
                        key_cv(48),
                        &Shared::default(),
                        0.0,
                        &silence,
                    );
                };
                tick(&mut voice);
                let first = voice.vcf.c4164_v;
                for _ in 0..fs as usize {
                    tick(&mut voice);
                }
                let settled = voice.vcf.c4164_v;
                assert!(settled.abs() > 0.05, "{fs} Hz {params:?}: {settled}");
                assert!(
                    (first - settled).abs() < 0.01,
                    "{fs} Hz {params:?}: {first} against {settled}"
                );
            }
        }
    }

    /// A lone voice's corner after 50 ms of the key, the FILT ENV at `envelope` volts.
    fn corner_hz(params: &[(usize, f32)], key: u8, envelope: f64, fs: f64) -> f64 {
        let melissa = Melissa::new(&state(params), fs);
        let c = &melissa.controls;
        let mut voice = Voice::new(fs, VCF_SEED, [0.0; 2], [0.0; 2]);
        let silence = [0.0; 1 << OVERSAMPLE_LOG2];
        for _ in 0..(0.05 * fs) as usize {
            let shared = Shared::default();
            voice.tick(&melissa.blep, c, key_cv(key), &shared, envelope, &silence);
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
                let width = pulse_width(c.a_pulse_width, 0.0);
                let saw = a.tick(&blep, increment, width, None).saw;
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
                for (index, desc) in MELISSA.params.iter().enumerate() {
                    let index = u16::try_from(index).unwrap();
                    let value = desc.min + end * (desc.max - desc.min);
                    events.push((block * 64, EventKind::Param { index, value }));
                }
                events.push((block * 64, wheel(127 * u8::from(block % 3 == 0))));
                events.push((block * 64, bend(16383 * u16::from(block % 5 < 2))));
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

    fn wheel(value: u8) -> EventKind {
        EventKind::Midi(Midi::Control {
            channel: 0,
            controller: 1,
            value,
        })
    }

    fn bend(value: u16) -> EventKind {
        EventKind::Midi(Midi::PitchBend { channel: 0, value })
    }

    /// The W-MOD bus at full wheel over `seconds`, after a second.
    fn bus(params: &[(usize, f32)], seconds: f64, fs: f64) -> Vec<f32> {
        let c = Controls::new(&state(params).params, false, fs);
        let blep = BlepTable::new();
        let mut modulation = Modulation::new(&MelissaState::default().params, fs);
        modulation.wheel = 1.0;
        let skip = fs as usize;
        (0..skip + (seconds * fs) as usize)
            .map(|_| modulation.wheel_mod(&blep, &c) as f32)
            .skip(skip)
            .collect()
    }

    fn span(y: &[f32]) -> (f64, f64) {
        let low = y.iter().fold(f32::MAX, |a, &b| a.min(b));
        let high = y.iter().fold(f32::MIN, |a, &b| a.max(b));
        (f64::from(low), f64::from(high))
    }

    fn mean(y: &[f32]) -> f64 {
        y.iter().map(|&x| f64::from(x)).sum::<f64>() / y.len() as f64
    }

    #[test]
    fn the_lfo_follows_the_sheets_law_from_0_049_to_32_8_hz() {
        for (p, expected) in [
            (0.0, 0.049_402_155),
            (0.5, 1.273_116_352),
            (1.0, 32.808_796_306),
        ] {
            let hz = lfo_hz(p);
            assert!((hz / expected - 1.0).abs() < 1e-3, "{p}: {hz}");
            for fs in RATES {
                let params = [(LFO_FREQUENCY, p as f32)];
                let measured = period_frequency(&bus(&params, 2.5 / hz, fs), fs).unwrap();
                assert!(
                    (measured / hz - 1.0).abs() < 1e-3,
                    "{p}, {fs} Hz: {measured}"
                );
            }
        }
    }

    #[test]
    fn source_mix_trades_the_lfos_current_for_the_noises() {
        for (p, lfo_ma, noise_ma) in [
            (0.0, 1.401, 0.0),
            (0.25, 1.027, 0.230),
            (0.5, 0.654, 0.532),
            (0.75, 0.282, 0.836),
            (1.0, 0.0, 1.140),
        ] {
            let c = controls(&[(SOURCE_MIX, p)]);
            for (amps, expected) in [(c.lfo_amps, lfo_ma), (c.wheel_noise_amps, noise_ma)] {
                let ma = 1e3 * amps;
                assert!((ma - expected).abs() <= 0.01 * expected, "{p}: {ma}");
            }
        }
    }

    #[test]
    fn the_full_wheel_swings_the_triangle_both_ways_and_the_saw_and_square_up() {
        let triangle_only = [(LFO_FREQUENCY, 0.6)];
        let saw_only = [(LFO_FREQUENCY, 0.6), (LFO_TRIANGLE, 0.0), (LFO_SAW, 1.0)];
        let square_only = [(LFO_FREQUENCY, 0.6), (LFO_TRIANGLE, 0.0), (LFO_SQUARE, 1.0)];
        for fs in RATES {
            let (low, high) = span(&bus(&triangle_only, 3.0, fs));
            assert!((low / -0.201 - 1.0).abs() < 0.01, "{fs} Hz: {low}");
            assert!((high / 0.203 - 1.0).abs() < 0.01, "{fs} Hz: {high}");
            for (params, top) in [(&saw_only, 0.418), (&square_only, 0.433)] {
                let (low, high) = span(&bus(params, 3.0, fs));
                assert!((high / top - 1.0).abs() < 0.01, "{fs} Hz: {high}");
                // only the band limit's ripple below 0
                assert!(low > -0.1 * top, "{fs} Hz: {low}");
            }
        }
    }

    #[test]
    fn the_wheel_noise_has_its_rms_and_no_mean() {
        for fs in RATES {
            // the model's 0.0700 V is a draw of 4 s; 0.0666 V the long run's (0.0671 V linear,
            // less the OTA's compression)
            let y = bus(&[(SOURCE_MIX, 1.0)], 10.0, fs);
            let rms = std(&y);
            assert!((rms / 0.0666 - 1.0).abs() < 0.05, "{fs} Hz: {rms}");
            assert!(mean(&y).abs() < 0.01, "{fs} Hz: {}", mean(&y));
        }
    }

    #[test]
    fn wheel_mods_destinations_take_the_buses_volts_at_their_resistors() {
        let c = controls(&[
            (WMOD_FREQ_A, 1.0),
            (WMOD_FREQ_B, 1.0),
            (WMOD_PW_A, 1.0),
            (WMOD_PW_B, 1.0),
            (WMOD_FILTER, 1.0),
        ]);
        let round = |x: f64, digits: i32| (x * 10_f64.powi(digits)).round();
        for gain in [c.w_freq_a, c.w_freq_b] {
            assert_eq!(round(gain, 3), 549.0, "{gain}");
        }
        assert_eq!(round(c.w_filter, 2), 752.0, "{}", c.w_filter);
        for gain in [c.w_pulse_width_a, c.w_pulse_width_b] {
            assert_eq!(round(gain, 2), 349.0, "{gain}");
        }
        let off = controls(&[]);
        let gains = [
            off.w_freq_a,
            off.w_freq_b,
            off.w_pulse_width_a,
            off.w_pulse_width_b,
            off.w_filter,
        ];
        assert_eq!(gains, [0.0; 5]);
    }

    #[test]
    fn the_pitch_wheel_bends_both_oscillators_7_semitones_through_15_9_hz() {
        for fs in RATES {
            let c = Controls::new(&state(&[]).params, false, fs);
            let blep = BlepTable::new();
            for end in [-1.0, 1.0] {
                let mut modulation = Modulation::new(&MelissaState::default().params, fs);
                modulation.bend = end;
                let tau = (BEND_TAU_S * fs).round() as usize;
                for _ in 0..tau {
                    modulation.tick(&blep, &c);
                }
                let share = modulation.bent / (end * BEND_OCTAVES);
                assert!(
                    (share / (1.0 - (-1.0_f64).exp()) - 1.0).abs() < 0.01,
                    "{share}"
                );
                let mut shared = Shared::default();
                for _ in 0..fs as usize {
                    shared = modulation.tick(&blep, &c);
                }
                for octaves in [shared.a_octaves, shared.b_octaves] {
                    let off = 1200.0 * (octaves - end * 7.0 / 12.0);
                    assert!(off.abs() < 0.01, "{fs} Hz, {end}: {off} cents");
                }
                assert_eq!(shared.filter_octaves, 0.0, "never the filter");
            }
        }
        let mut melissa = Melissa::new(&state(&[]), 48000.0);
        process(&mut melissa, BLOCK, BLOCK, &[(0, bend(0))]);
        assert_eq!(melissa.modulation.bend, -1.0);
    }

    const B_OFF: Cem3340Out = Cem3340Out {
        saw: 0.0,
        triangle: 0.0,
        pulse: 0.0,
    };

    #[test]
    fn pmod_from_the_filter_envelope_saturates_above_2_53_v() {
        assert!((PMOD_ENV_FULL_V - 2.53).abs() < 1e-9);
        let all = [(PMOD_FREQ_A, 1.0), (PMOD_PW_A, 1.0), (PMOD_FILTER, 1.0)];
        for (p, volts, semitones, octaves, width) in [
            (0.05, 0.010_732, 0.04, 0.02, -0.004),
            (0.1, 0.657_298, 2.62, 1.20, -0.228),
            (0.2, 2.245_517, 8.95, 4.09, -0.780),
            (0.4, 5.487_853, 21.88, 10.00, -1.907),
            (1.0, 13.5, 53.82, 24.59, -4.691),
        ] {
            let mut params = all.to_vec();
            params.push((PMOD_FILTER_ENV, p));
            let c = controls(&params);
            let pmod = c.pmod.volts(CEM3310_PEAK_V, &B_OFF);
            assert!((pmod / volts - 1.0).abs() < 0.01, "{p}: {pmod}");
            let near = |x: f64, expected: f64| (x - expected).abs() <= 0.005;
            assert!(near(12.0 * c.pmod.freq_a * pmod, semitones), "{p}");
            assert!(near(c.pmod.filter * pmod, octaves), "{p}");
            assert!(
                near(c.pmod.pulse_width_a * pmod / PIN5_FULL_V, width),
                "{p}"
            );
            assert_eq!(
                c.pmod.volts(PMOD_ENV_FULL_V, &B_OFF),
                pmod.min(RAIL_V),
                "{p}"
            );
        }
        let c = controls(&[(PMOD_FILTER_ENV, 0.2)]);
        let half = c.pmod.volts(PMOD_ENV_FULL_V / 2.0, &B_OFF);
        assert!((half / c.pmod.volts(CEM3310_PEAK_V, &B_OFF) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn pmod_from_osc_b_spans_its_switched_on_waves() {
        for fs in RATES {
            for (wave, low, high) in [
                (B_SAW, -0.278, 3.528),
                (B_TRI, -1.563, 1.871),
                (B_PULSE, -0.291, 3.471),
            ] {
                let params = [(wave, 1.0), (PMOD_OSC_B, 1.0)];
                let c = Controls::new(&state(&params).params, false, fs);
                let blep = BlepTable::new();
                let mut b = Cem3340::new();
                let increment = hz(c.b_cv(key_cv(57))) / fs;
                let y: Vec<f32> = (0..fs as usize)
                    .map(|_| {
                        let out = b.tick(&blep, increment, pulse_width(c.b_pulse_width, 0.0), None);
                        c.pmod.volts(0.0, &out) as f32
                    })
                    .skip(4000)
                    .collect();
                let (min, max) = span(&y);
                assert!(
                    (max / high - 1.0).abs() < 0.01,
                    "{fs} Hz, wave {wave}: {max}"
                );
                // below the saw's and the pulse's 0 V only the band limit's ripple, which
                // depends on the rate
                let within = if wave == B_TRI { 0.01 } else { 0.05 };
                assert!(
                    (min / low - 1.0).abs() < within,
                    "{fs} Hz, wave {wave}: {min}"
                );
            }
        }
    }

    #[test]
    fn pmod_into_pw_a_narrows_the_pulse() {
        let c = controls(&[(PMOD_PW_A, 1.0)]);
        let narrowed = pulse_width(0.5, c.pmod.pulse_width_a);
        assert!((narrowed - (0.523 - 0.348)).abs() < 1e-3, "{narrowed}");
    }

    #[test]
    fn a_synced_under_full_poly_mod_aliases_at_most_78_db_down() {
        let params = [
            (SYNC, 1.0),
            (B_TRI, 1.0),
            (PMOD_OSC_B, 1.0),
            (PMOD_FREQ_A, 1.0),
        ];
        for fs in RATES {
            for waves in [&[][..], &[(A_SAW, 0.0), (A_PULSE, 1.0)][..]] {
                let mut params = params.to_vec();
                params.extend(waves);
                let y = current(&params, 57, 0.11 + 65536.0 / fs, fs);
                let alias = alias_db(steady(&y, fs), 220.0, fs);
                assert!(alias <= -78.0, "{fs} Hz, {waves:?}: {alias}");
            }
        }
    }

    #[test]
    fn the_wheel_at_0_poly_mod_off_and_the_bend_centred_leave_the_voice_as_it_was() {
        let voice = [
            (B_PULSE, 1.0),
            (MIX_B, 0.7),
            (SYNC, 1.0),
            (MIX_NOISE, 0.3),
            (CUTOFF, 0.6),
            (RESONANCE, 0.5),
            (ENV_AMOUNT, 0.3),
        ];
        let mut moved = voice.to_vec();
        moved.extend([
            (PMOD_FILTER_ENV, 1.0),
            (PMOD_OSC_B, 1.0),
            (LFO_FREQUENCY, 1.0),
            (LFO_SAW, 1.0),
            (LFO_SQUARE, 1.0),
            (SOURCE_MIX, 0.5),
            (WMOD_FREQ_A, 1.0),
            (WMOD_FREQ_B, 1.0),
            (WMOD_PW_A, 1.0),
            (WMOD_PW_B, 1.0),
            (WMOD_FILTER, 1.0),
        ]);
        for fs in RATES {
            let events = [
                (0, note(48, 100)),
                (100, note(55, 100)),
                (2000, wheel(0)),
                (2000, bend(8192)),
                (9000, note_off(55)),
            ];
            let mut plain = Melissa::new(&state(&voice), fs);
            let mut modulated = Melissa::new(&state(&moved), fs);
            let expected = process(&mut plain, 24000, BLOCK, &events);
            let y = process(&mut modulated, 24000, BLOCK, &events);
            assert!(y == expected, "{fs} Hz");
        }
    }

    #[test]
    fn master_tune_spans_its_five_points_and_is_in_tune_where_the_oscillators_were_tuned() {
        for (p, expected) in [
            (0.0, -271.493),
            (0.25, -124.254),
            (0.5, 21.190),
            (0.75, 170.225),
            (1.0, 328.507),
        ] {
            let cents = 1200.0 * master_tune_octaves(p);
            assert!((cents - expected).abs() < 0.01, "{p}: {cents}");
        }
        assert!(master_tune_octaves(MASTER_TUNE_ZERO).abs() < 1e-9);
        let state = MelissaState::default();
        assert_eq!(
            state.module_controls(),
            ["master-tune"],
            "no preset holds it"
        );
        assert_eq!(state.params[MASTER_TUNE], MASTER_TUNE_ZERO as f32);
    }

    #[test]
    fn master_tune_moves_both_oscillators() {
        let fs = 48000.0;
        let c = Controls::new(&state(&[(MASTER_TUNE, 1.0)]).params, false, fs);
        let blep = BlepTable::new();
        let mut modulation = Modulation::new(&MelissaState::default().params, fs);
        for _ in 0..(BEND_TAU_S * fs * 20.0) as usize {
            modulation.tick(&blep, &c);
        }
        let shared = modulation.tick(&blep, &c);
        for octaves in [shared.a_octaves, shared.b_octaves] {
            assert!(
                (octaves - master_tune_octaves(1.0)).abs() < 1e-9,
                "{octaves}"
            );
        }
    }

    #[test]
    fn each_oscillator_sits_its_offset_below_the_formula() {
        let mut offsets: Vec<f64> = TUNE_CENTS.iter().flatten().copied().collect();
        assert!(
            (offsets.iter()).all(|&c| (c > -1200.0 * DAC_STEP_V) && (c <= 0.0)),
            "{offsets:?}"
        );
        offsets.sort_by(f64::total_cmp);
        offsets.dedup();
        assert_eq!(offsets.len(), 2 * VOICES, "ten different offsets");
        for fs in RATES {
            for (i, (tune, phase)) in TUNE_CENTS.iter().zip(PHASE0).enumerate() {
                for (osc, waves, offset) in
                    [("A", &A_ALONE[..], tune[0]), ("B", &B_ALONE[..], tune[1])]
                {
                    let voice = Voice::new(fs, VCF_SEED, *tune, phase);
                    let y = voice_current(waves, 69, 2.1, fs, voice);
                    let expected = 440.0 * (offset / 1200.0).exp2();
                    let off = cents(saw_hz(steady(&y, fs), fs), expected);
                    assert!(off.abs() < 0.01, "voice {i} {osc} at {fs} Hz: {off}");
                }
            }
        }
    }

    #[test]
    fn unison_sounds_five_spread_voices_and_without_the_spread_five_equal_ones() {
        let fs = 48000.0;
        let mut melissa = Melissa::new(&state(&[(UNISON, 1.0), (MIX_B, 1.0), (B_SAW, 1.0)]), fs);
        process(&mut melissa, 4800, BLOCK, &[(0, note(48, 100))]);
        assert!(melissa.front.slots.iter().all(|slot| slot.sounding));
        for (voice, cents) in melissa.voices.iter().zip(TUNE_CENTS) {
            assert_eq!(voice.tune, cents.map(|c| c / 1200.0));
        }
        melissa.voices = std::array::from_fn(|_| Voice::new(fs, VCF_SEED, [0.0; 2], [0.0; 2]));
        process(&mut melissa, 4800, BLOCK, &[(0, note(55, 100))]);
        let c = &melissa.controls;
        let shared = Shared::default();
        let noise = [0.0; 1 << OVERSAMPLE_LOG2];
        let k = melissa.glide_v;
        let blep = &melissa.blep;
        let outputs: Vec<f64> = (melissa.voices.iter_mut())
            .map(|voice| voice.tick(blep, c, k, &shared, 1.0, &noise))
            .collect();
        assert_eq!(outputs, vec![outputs[0]; VOICES]);
        assert!(outputs[0] != 0.0);
    }

    #[test]
    fn frequency_moves_in_semitones_and_every_other_knob_is_continuous() {
        for (index, desc) in MELISSA.params.iter().enumerate() {
            match index {
                A_FREQUENCY => assert!(matches!(desc.steps, Steps::Count(49))),
                _ if desc.unit.is_none() => assert!(matches!(desc.steps, Steps::Count(2))),
                _ => assert!(matches!(desc.steps, Steps::Continuous), "{}", desc.id),
            }
        }
        for lo in [0.0, 1.0] {
            let b = |p: f32| controls(&[(LO_FREQ, lo), (B_FREQUENCY, p)]).b_octaves;
            assert_eq!(b(0.3), b(0.3 + 1e-4), "within a semitone");
            let semitones = 12.0 * b(0.3);
            assert_eq!(semitones, semitones.round());
        }
        assert_eq!(controls(&[(A_FREQUENCY, 7.4)]).a_octaves, 31.0 / 12.0);
        let fine = |p: f32| controls(&[(B_FINE, p)]).b_fine;
        assert_ne!(fine(0.3), fine(0.3 + 1e-4));
    }

    #[test]
    fn the_wheel_controls_set_what_midi_sets() {
        let fs = 48000.0;
        let mut melissa = Melissa::new(&state(&[(PITCH_WHEEL, -0.5), (MOD_WHEEL, 0.25)]), fs);
        assert_eq!(
            (melissa.modulation.bend, melissa.modulation.wheel),
            (-0.5, 0.25)
        );
        let index = u16::try_from(PITCH_WHEEL).unwrap();
        process(
            &mut melissa,
            BLOCK,
            BLOCK,
            &[
                (0, bend(16383)),
                (8, EventKind::Param { index, value: 0.75 }),
            ],
        );
        assert_eq!(melissa.modulation.bend, 0.75, "the last wins");
        assert_eq!(MelissaState::default().bend_semitones(), 7.0);
    }
}
