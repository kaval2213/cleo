//! Rinaldo: an 8-voice polyphonic synthesizer whose voice is a circuit model: two saw cores
//! running free, the second restarted by the first and bending its pitch, their waves mixed by two
//! OTAs with one noise for the instrument, an OTA high pass, the IR3109 low pass at 24 or 12 dB,
//! two IR3R01 envelopes and an OTA VCA a voice; one LFO with its delay, the bender and the touch
//! pad's LFO for the instrument, portamento a voice; first note priority, nothing stolen. The
//! voices render in two groups of four. The cited parts are the service notes' (module board
//! p. 12, module controller p. 11, bender board p. 18, interface board p. 15, adjustments
//! pp. 25-29) and the owner's manual's.

use crate::circuit::{
    Ir3r01, Ir3r01Rates, LowestKey, Oversampled, Table, grounded_emitter, taper_a,
};
use crate::erminia::{R_SHUNT, R_STAGE, STAGE_WEIGHT};
use crate::note_block::{NotePattern, NotePlayer, Play};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::nodal::VT;
use cleo_dsp::{Blep, BlepTable, Cem3340, FirstNode, Ir3109, Noise, Wave, time};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit, VoiceGroup,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::cmp::Reverse;
use std::f64::consts::{LN_2, TAU};
use std::ops::Range;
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

const fn button(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        steps: Steps::Count(2),
        unit: None,
        ..position(id, name, default)
    }
}

/// A time slider shown as its time.
const fn time_slider(
    id: &'static str,
    name: &'static str,
    default: f32,
    shown: fn(f32) -> f32,
) -> ParamDesc {
    ParamDesc {
        unit: Some(Unit::Ms),
        shown: Some(shown),
        ..position(id, name, default)
    }
}

pub(crate) static RINALDO: ModuleType = ModuleType {
    id: "rinaldo",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        switch(
            "vco-1-range",
            "rinaldo-vco-1-range",
            &[
                "rinaldo-range-16",
                "rinaldo-range-8",
                "rinaldo-range-4",
                "rinaldo-range-2",
            ],
            1.0,
        ),
        switch(
            "vco-1-wave",
            "rinaldo-vco-1-wave",
            &[
                "rinaldo-wave-triangle",
                "rinaldo-wave-saw",
                "rinaldo-wave-pulse",
                "rinaldo-wave-square",
            ],
            1.0,
        ),
        position("cross-mod", "rinaldo-cross-mod", 0.0),
        button("sync", "rinaldo-sync", 0.0),
        ParamDesc {
            max: VCO2_SEMITONES as f32,
            steps: Steps::Count(VCO2_SEMITONES as u16 + 1),
            unit: Some(Unit::Semitones),
            ..position("vco-2-range", "rinaldo-vco-2-range", 12.0)
        },
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (FINE_CENTS * (2.0 * f64::from(p) - 1.0)) as f32),
            ..position("vco-2-fine", "rinaldo-vco-2-fine", 0.5)
        },
        button("vco-2-low-freq", "rinaldo-vco-2-low-freq", 0.0),
        switch(
            "vco-2-wave",
            "rinaldo-vco-2-wave",
            &[
                "rinaldo-wave-sine",
                "rinaldo-wave-saw",
                "rinaldo-wave-pulse",
                "rinaldo-wave-noise",
            ],
            1.0,
        ),
        position("pwm", "rinaldo-pwm", 0.0),
        switch(
            "pwm-mode",
            "rinaldo-pwm-mode",
            &[
                "rinaldo-pwm-mode-lfo",
                "rinaldo-pwm-mode-manual",
                "rinaldo-pwm-mode-env-1",
            ],
            1.0,
        ),
        position("vco-mod-env", "rinaldo-vco-mod-env", 0.0),
        switch(
            "vco-mod",
            "rinaldo-vco-mod",
            &[
                "rinaldo-vco-mod-vco-1",
                "rinaldo-vco-mod-both",
                "rinaldo-vco-mod-vco-2",
            ],
            1.0,
        ),
        position("source-mix", "rinaldo-source-mix", 0.0),
        time_slider("env-1-attack", "rinaldo-env-1-attack", 0.0, attack_ms),
        time_slider("env-1-decay", "rinaldo-env-1-decay", 0.5, fall_ms),
        position("env-1-sustain", "rinaldo-env-1-sustain", 0.7),
        time_slider("env-1-release", "rinaldo-env-1-release", 0.3, fall_ms),
        button("env-1-key-follow", "rinaldo-env-1-key-follow", 0.0),
        switch(
            "env-1-polarity",
            "rinaldo-env-1-polarity",
            &["rinaldo-polarity-plus", "rinaldo-polarity-minus"],
            0.0,
        ),
        time_slider("env-2-attack", "rinaldo-env-2-attack", 0.0, attack_ms),
        time_slider("env-2-decay", "rinaldo-env-2-decay", 0.5, fall_ms),
        position("env-2-sustain", "rinaldo-env-2-sustain", 0.7),
        time_slider("env-2-release", "rinaldo-env-2-release", 0.3, fall_ms),
        button("env-2-key-follow", "rinaldo-env-2-key-follow", 0.0),
        position("vca-level", "rinaldo-vca-level", 1.0),
        position("hpf-cutoff", "rinaldo-hpf-cutoff", 0.0),
        position("vcf-cutoff", "rinaldo-vcf-cutoff", 1.0),
        position("vcf-res", "rinaldo-vcf-res", 0.0),
        switch(
            "vcf-slope",
            "rinaldo-vcf-slope",
            &["rinaldo-slope-24", "rinaldo-slope-12"],
            0.0,
        ),
        position("vcf-env-mod", "rinaldo-vcf-env-mod", 0.0),
        switch(
            "vcf-env",
            "rinaldo-vcf-env",
            &["rinaldo-vcf-env-1", "rinaldo-vcf-env-2"],
            0.0,
        ),
        position("vcf-key-follow", "rinaldo-vcf-key-follow", 0.0),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(|p| sweep(p, LFO_HZ) as f32),
            ..position("lfo-rate", "rinaldo-lfo-rate", 0.5)
        },
        time_slider("lfo-delay", "rinaldo-lfo-delay", 0.0, |p| {
            (1000.0 * sweep(p, DELAY_S)) as f32
        }),
        switch(
            "lfo-wave",
            "rinaldo-lfo-wave",
            &[
                "rinaldo-wave-sine",
                "rinaldo-wave-saw",
                "rinaldo-wave-square",
                "rinaldo-wave-random",
            ],
            0.0,
        ),
        position("vco-lfo-mod", "rinaldo-vco-lfo-mod", 0.0),
        position("vcf-lfo-mod", "rinaldo-vcf-lfo-mod", 0.0),
        switch(
            "vca-lfo-mod",
            "rinaldo-vca-lfo-mod",
            &[
                "rinaldo-vca-lfo-mod-0",
                "rinaldo-vca-lfo-mod-1",
                "rinaldo-vca-lfo-mod-2",
                "rinaldo-vca-lfo-mod-3",
            ],
            0.0,
        ),
        position("bender-vco", "rinaldo-bender-vco", 0.0),
        button("bender-vco-1", "rinaldo-bender-vco-1", 1.0),
        button("bender-vco-2", "rinaldo-bender-vco-2", 1.0),
        position("bender-vcf", "rinaldo-bender-vcf", 0.0),
        button("bender-vcf-on", "rinaldo-bender-vcf-on", 1.0),
        time_slider("rise-time", "rinaldo-rise-time", 0.0, |p| {
            (1000.0 * rise_tau_s(p)) as f32
        }),
        position("lfo-mod-vco", "rinaldo-lfo-mod-vco", 0.0),
        button("lfo-mod-vco-on", "rinaldo-lfo-mod-vco-on", 1.0),
        position("lfo-mod-vcf", "rinaldo-lfo-mod-vcf", 0.0),
        button("lfo-mod-vcf-on", "rinaldo-lfo-mod-vcf-on", 1.0),
        time_slider("portamento", "rinaldo-portamento", 0.5, |p| {
            (1000.0 * glide_octave_s(p)) as f32
        }),
        button("portamento-on", "rinaldo-portamento-on", 0.0),
        switch(
            "assign-mode",
            "rinaldo-assign-mode",
            &[
                "rinaldo-assign-solo",
                "rinaldo-assign-unison",
                "rinaldo-assign-poly-1",
                "rinaldo-assign-poly-2",
            ],
            2.0,
        ),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * master_tune_octaves(p)) as f32),
            ..position("master-tune", "rinaldo-master-tune", 0.5)
        },
        ParamDesc {
            min: -1.0,
            ..position("bender", "rinaldo-bender", 0.0)
        },
        button("touch-pad", "rinaldo-touch-pad", 0.0),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const VCO1_RANGE: usize = 0;
const VCO1_WAVE: usize = 1;
const CROSS_MOD: usize = 2;
const SYNC: usize = 3;
const VCO2_RANGE: usize = 4;
const VCO2_FINE: usize = 5;
const LOW_FREQ: usize = 6;
const VCO2_WAVE: usize = 7;
const PWM: usize = 8;
const PWM_MODE: usize = 9;
const VCO_MOD_ENV: usize = 10;
const VCO_MOD: usize = 11;
const SOURCE_MIX: usize = 12;
/// ENV-1's ATTACK, DECAY, SUSTAIN, RELEASE and KEY FOLLOW; ENV-2's from `ENV_2`.
const ENV_1: usize = 13;
const POLARITY: usize = 18;
const ENV_2: usize = 19;
const VCA_LEVEL: usize = 24;
const HPF_CUTOFF: usize = 25;
const VCF_CUTOFF: usize = 26;
const VCF_RES: usize = 27;
const VCF_SLOPE: usize = 28;
const VCF_ENV_MOD: usize = 29;
const VCF_ENV: usize = 30;
const VCF_KEY_FOLLOW: usize = 31;
const LFO_RATE: usize = 32;
const LFO_DELAY: usize = 33;
const LFO_WAVE: usize = 34;
const VCO_LFO_MOD: usize = 35;
const VCF_LFO_MOD: usize = 36;
const VCA_LFO_MOD: usize = 37;
const BENDER_VCO: usize = 38;
/// BENDER VCO-1's and VCO-2's switches.
const BENDER_VCO_ON: [usize; 2] = [39, 40];
const BENDER_VCF: usize = 41;
const BENDER_VCF_ON: usize = 42;
const RISE_TIME: usize = 43;
const LFO_MOD_VCO: usize = 44;
const LFO_MOD_VCO_ON: usize = 45;
const LFO_MOD_VCF: usize = 46;
const LFO_MOD_VCF_ON: usize = 47;
const PORTAMENTO: usize = 48;
const PORTAMENTO_ON: usize = 49;
const ASSIGN_MODE: usize = 50;
const MASTER_TUNE: usize = 51;
const BENDER: usize = 52;
const TOUCH_PAD: usize = 53;
const PARAMS: usize = 54;

/// An envelope's controls from its first.
const ATTACK: usize = 0;
const DECAY: usize = 1;
const SUSTAIN: usize = 2;
const RELEASE: usize = 3;
const KEY_FOLLOW: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RinaldoState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for RinaldoState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| RINALDO.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for RinaldoState {
    fn module_type(&self) -> &'static ModuleType {
        &RINALDO
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Rinaldo::new(self, setup.fs, setup.max_block))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &["master-tune"]
    }

    fn bend_semitones(&self) -> f32 {
        12.0 * self.params[BENDER_VCO]
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Rinaldo(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Rinaldo(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Rinaldo(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const VOICES: usize = 8;
/// The voices one worker renders.
const GROUP_VOICES: usize = 4;

/// KCV 1 V (Kn0, the keyboard's C0 at 16'): A4 at 440 Hz at 8' and MIDI 69.
const HZ_1V: f64 = 32.703_195_662_574_83;
/// The MIDI key of the keyboard's C0.
const KEY_C0: f64 = 36.0;
/// The DAC's span (p. 30: 14 bits over 0–10 V).
const KCV_MAX: f64 = 10.0;
/// VCO-2 RANGE in half steps, 16' to 2'.
const VCO2_SEMITONES: f64 = 36.0;
/// VCO-2 FINE TUNE's ends (p. 1).
const FINE_CENTS: f64 = 50.0;
/// LOW FREQ: +13 V through R12 and R11 (200k) into IC7B (R8 47k) on VCO-2's MOD line.
const LOW_FREQ_OCTAVES: f64 = -13.0 / 200e3 * 47e3;
/// The cores' increment at most, past any pitch the keys reach.
const MOST_INCREMENT: f64 = 0.45;
/// Each voice's VCO-1 / VCO-2 phase when the module starts.
const PHASE0: [[f64; 2]; VOICES] = [
    [0.903_171_810_914_860_4, 0.067_678_282_361_633_1],
    [0.672_730_814_100_364_2, 0.472_544_705_979_236_6],
    [0.677_427_776_939_813_5, 0.039_658_054_614_621_02],
    [0.051_210_913_850_156_3, 0.176_530_139_281_332_8],
    [0.978_669_658_510_388_1, 0.302_158_423_337_282_95],
    [0.590_278_021_553_985_9, 0.983_830_484_053_933],
    [0.705_085_840_789_839_6, 0.210_033_765_552_999_95],
    [0.424_391_357_989_077, 0.103_742_874_845_201_17],
];
/// The DAC's step (p. 30: 14 bits over 0–10 V).
const DAC_LSB: f64 = 10.0 / 16384.0;
/// Compu-tune (p. 30) measures each VCO and corrects its offset and scale to the DAC's step: each
/// voice's VCO-1 / VCO-2 hidden offset in volts and scale in octaves a volt, fixed.
const TUNE_OFFSET: [[f64; 2]; VOICES] = [
    [0.704_153_031_613_569_6, 0.661_668_720_802_474_1],
    [0.068_993_236_232_022_47, 0.702_801_647_109_718_8],
    [0.318_962_214_114_225_9, 0.450_095_674_210_357_23],
    [0.980_614_533_402_473_5, 0.064_432_096_718_452_07],
    [0.183_681_153_929_141_86, 0.108_321_202_816_695_66],
    [0.848_610_194_830_977_8, 0.699_338_336_172_682_3],
    [0.244_674_957_326_251_33, 0.129_272_129_029_866_3],
    [0.708_013_726_328_176, 0.192_653_859_692_769_6],
];
const TUNE_SCALE: [[f64; 2]; VOICES] = [
    [0.995_652_147_748_429_4, 1.004_120_393_005_68],
    [0.991_303_791_955_789, 0.996_189_817_158_52],
    [1.000_128_367_982_142_4, 1.002_613_154_995_023_7],
    [0.997_980_404_064_299_2, 1.009_857_156_427_054_9],
    [1.005_360_012_099_236_3, 0.990_104_119_216_139_2],
    [0.996_605_195_965_409_6, 0.990_401_531_543_492_8],
    [1.006_843_319_769_496, 0.992_208_498_186_595_3],
    [0.997_281_999_339_617_1, 1.005_890_782_478_649_2],
];
/// MASTER TUNE's ends (p. 1).
const MASTER_CENTS: f64 = 50.0;

/// The saw, triangle, pulse and square's top; the sine's peak.
const TOP_V: f64 = 10.0;
const SINE_V: f64 = 5.0;
/// The OTAs' input dividers: the level OTAs IC8A and IC15A (100k onto 470 Ω), CROSS MOD's IC18A
/// (R102A onto R104A), VCO MOD ENV's IC22A (R123A onto R121A), the VCA's IC28A (R161A onto R162A)
/// and IC34A (R188A onto R187A).
const K_LEVEL: f64 = 470.0 / (100e3 + 470.0);
const K_XMOD: f64 = 330.0 / (100e3 + 330.0);
const K_ENV_MOD: f64 = 330.0 / (180e3 + 330.0);
const K_VCA: f64 = 470.0 / (100e3 + 470.0);
/// A slider's CV from the module controller's S/H (p. 11, TP2).
const SLIDER_V: f64 = 5.0;
/// The converters' 2SC1815 ("check").
const BETA: f64 = 200.0;
/// Their base resistors: R43A and R92A with VR13A and VR15A (SOURCE MIX), R105A with VR11A
/// (CROSS MOD), R119A with VR9A (VCO MOD ENV), R114A with VR12A (PWM), R189A with VR18A (the VCA).
const R_LEVEL: f64 = 22e3 + 5e3;
const R_XMOD: f64 = 18e3 + 11e3;
const R_ENV_MOD: f64 = 22e3 + 5e3;
const R_PWM: f64 = 22e3 + 5e3;
const R_VCA: f64 = 56e3 + 23.5e3;
/// Para. 10: 10 V into CROSS MOD at 5 shifts VCO-1 three octaves; para. 8: ENV-1 at 10 V with
/// VCO MOD ENV at 10 shifts three.
const XMOD_OCTAVES: f64 = 3.0;
const ENV_MOD_OCTAVES: f64 = 3.0;
/// Para. 11: PWM full leaves a 30 µs space at C4.
const PWM_SWING: f64 = 0.5 - 30e-6 * 261.625_565_300_598_6;
/// IC2A: R18 150k from −15 V over R17 68k, R17 over R19 47k inverting; IC2B: R20 10k onto R21
/// 1M, then `1 + R23 / R24`.
const MIX_1_V: f64 = 15.0 * 68e3 / 150e3;
const MIX_1_GAIN: f64 = 68e3 / 47e3;
const MIX_2_GAIN: f64 = (1.0 + 22e3 / 47e3) * 1e6 / (1e6 + 10e3);

/// The junction's noise on the bus before the module's gain of 2: dense peaks 10 Vpp at IC14's
/// X3, its σ a sixth of them.
const NOISE_SIGMA_V: f64 = 10.0 / 6.0 / 2.0;
const NOISE_SEED: u32 = 2463534242;
/// IC4's pink: R32 220k with C2 0.01 µF over R34 10k; at the white's density at this rate.
const PINK_TAU_S: f64 = 220e3 * 0.01e-6;
const PINK_GAIN: f64 = 220e3 / 10e3;
const PINK_RATE: f64 = 44100.0;
/// C1 into R2 100k, then D20 and D19's clamp, then IC14's X3 at twice.
const BUS_TAU_S: f64 = 1e-6 * 100e3;
const BUS_CLAMP_V: [f64; 2] = [-5.6, 10.6];
const BUS_GAIN: f64 = 2.0;

/// C52A into R161A; the mix's DC is removed before the HPF at the same corner.
const C52A_TAU_S: f64 = 1e-6 * 100e3;

/// The HPF's corner at HPF CUTOFF full (no source gives it).
const HPF_TOP_HZ: f64 = 1000.0;
/// IC26A's input divider, R141A 150k onto R142A 470 Ω.
const K_HPF: f64 = 470.0 / (150e3 + 470.0);
/// TR18A's base resistor R140A, and R132A 1M's bias, read as from −15 V ("check": the drawing's
/// arrow reads +15 V, which would never turn the HPF off).
const R_HPF: f64 = 22e3;
const HPF_BIAS_A: f64 = 15.6e-6;

/// The VCF's input resistor R145A into stage 1's node.
const R_VCF_IN: f64 = 150e3;
const G_FIRST: f64 = 1.0 / R_VCF_IN + 1.0 / R_STAGE + 1.0 / R_SHUNT;
/// IC25A's + input, TR19A's source through R137A 150k onto R138A 10k, then R136A 100k onto R134A
/// 1.5k; its − input, pin 15 through R135 100k onto R133A 1.5k.
const K_RES_PLUS: f64 = 10e3 / 160e3 * 1.5e3 / (150e3 * 10e3 / 160e3 + 100e3 + 1.5e3);
const K_RES_MINUS: f64 = 1.5e3 / (100e3 + 1.5e3);
/// R131A and VR14A (10k B at its middle) into TR17A.
const R_RES: f64 = 15e3 + 5e3;
/// IC25A's `I_abc` at RES full, putting the onset of self-oscillation at RES 0.9.
const RES_MAX_A: f64 = 233.0e-6;
/// Para. 14: CUTOFF 0 to 10 oscillates at 50 Hz to 25 kHz on C2, `log2(500)` octaves; para. 16:
/// CUTOFF 4 at 442 Hz, the stages' corner `F_442_HZ`.
const CUTOFF_OCTAVES: f64 = 8.965_784_284_662_087;
const CUTOFF_AT_442: f64 = 0.4;
const F_442_HZ: f64 = 499.26;
/// KEY FOLLOW: the key's CV, 0 V at C2 (MIDI 60), through R168A 68k onto R176A 470 Ω into IC31A,
/// its `I_abc` through R167A and VR16A; para. 13: at 7.5 the corner moves two octaves C2 to C4.
const K_KF: f64 = 470.0 / (68e3 + 470.0);
const R_KF: f64 = 22e3 + 5e3;
const KF_CENTRE: f64 = 60.0;
const KF_REF: f32 = 0.75;
/// ENV MOD: the envelope through R178A 150k onto R175A 470 Ω into IC32A, its `I_abc` through R182A
/// and VR21A; para. 15: ENV MOD 10 moves 500 Hz to 32 kHz for the envelope's 10 V.
const K_VCF_ENV: f64 = 470.0 / (150e3 + 470.0);
const R_VCF_ENV: f64 = 18e3 + 5e3;
const VCF_ENV_OCTAVES: f64 = 6.0;
/// TP-6's volts for IC28A's tanh at ±5 V in (para. 18's 3 Vpp through the open VCF).
const VCA_OUT_V: f64 = 3.0185;
const ENV_PEAK_V: f64 = 10.0;
/// A released voice is free below this ENV-2.
const RELEASED_V: f64 = 1e-3;
/// The volts at TP-6 that the output's full scale is.
const FULL_SCALE_V: f64 = 5.0;

/// Para. 20: ATTACK 1.2 ms to 6 s to the peak, DECAY and RELEASE 1.2 ms to 12 s to −60 dB.
const ATTACK_S: [f64; 2] = [1.2e-3, 6.0];
const FALL_S: [f64; 2] = [1.2e-3, 12.0];
/// KEY FOLLOW: IC38A's key CV through R208A 27k against R211A 56k over the 7.5 V ramp, a duty of
/// 1 at the top key C5.
const KF_SLOPE: f64 = 0.675 / 7.5;
const KF_TOP: f64 = 96.0;
const KF_LEAST_DUTY: f64 = 0.05;

/// p. 1: RATE 0.05–40 Hz, exponential as the TR11/TR12 pair ("check" its scale).
const LFO_HZ: [f64; 2] = [0.05, 40.0];
/// IC7A's thresholds, ±13 V through R64 33k onto R58 15k; IC6A's waves ±5 V.
const LFO_TRIANGLE_V: f64 = 13.0 * 15e3 / (33e3 + 15e3);
const LFO_V: f64 = 5.0;
/// IC7B's input: R56 100k onto R49 15k with D9 and D10 to ground, the 1S2473 as a 1N4148
/// ("check").
const R_SINE: f64 = 100e3;
const R_SINE_GROUND: f64 = 15e3;
const DIODE_IS: f64 = 2.52e-9;
const DIODE_N: f64 = 1.752;
/// RANDOM: the S/H's white noise once a period, clipped at the waves' peak ("check" its level).
const RANDOM_SIGMA_V: f64 = LFO_V / 3.0;
const RANDOM_SEED: u32 = 13;
/// p. 1: DELAY TIME 0–4 s, C20's ramp to 10 V ("check"), into TR23 through R145 100k.
const DELAY_S: [f64; 2] = [4e-3, 4.0];
const DELAY_TOP_V: f64 = 10.0;
const R_DELAY: f64 = 100e3;
/// VCO LFO MOD: R125 270k onto R127 1k into IC14, its `I_abc` through VR6 (10k B at its middle);
/// para. 22: ±1 octave at 10.
const K_VCO_LFO: f64 = 1e3 / (270e3 + 1e3);
const R_VCO_LFO: f64 = 5e3;
const VCO_LFO_OCTAVES: f64 = 1.0;
/// VCF LFO MOD: R134 330k onto R132 1k into IC15, its `I_abc` through VR7 (22k B at its middle);
/// para. 23's depth at 10.
const K_VCF_LFO: f64 = 1e3 / (330e3 + 1e3);
const R_VCF_LFO: f64 = 11e3;
const VCF_LFO_OCTAVES: f64 = 3.825;
/// VCA LFO MOD: IC13B's `OFFSET − GAIN λ` (R117 820k from −15 V, "check" the rail, and R119
/// 220k, against R118 120k); the LEVEL line's volts a volt of it at 0–3, IC12's R110 330 Ω over
/// the paths TR18–TR20 leave (R111 47k + 180k; R112, R113 47k + 470k) against R109 330 Ω over
/// R108 100k.
const VCA_LFO_OFFSET_V: f64 = 15.0 * 120e3 / 820e3;
const VCA_LFO_GAIN: f64 = 120e3 / 220e3;
const VCA_LFO_SHARE: [f64; 4] = [
    0.0,
    (100e3 + 330.0) / 517e3,
    (100e3 + 330.0) / 227e3,
    (100e3 + 330.0) * (1.0 / 227e3 + 2.0 / 517e3),
];
/// LFO SEND through R4 330k onto R16 1k into TR2's pair; its full tail, R14 100k from +15 V
/// ("check" TR1's base), times IC5's 100k; to VCO MOD through R96, R3 220k (R93, R15 47k), to the
/// VCF CUTOFF line through R103 100k (R104 47k), whose scale is CUTOFF's.
const K_SEND: f64 = 1e3 / (330e3 + 1e3);
const SEND_V: f64 = 15.0 - 0.6 - 0.6;
const SEND_VCO: f64 = 47e3 / 220e3;
const SEND_VCF: f64 = 47e3 / 100e3 * CUTOFF_OCTAVES / SLIDER_V;
/// The touch pad's C5 2.2 µF: through R35 3.3k and RISE TIME (500k A) pressed, R36 100 Ω released.
const RISE_C: f64 = 2.2e-6;
const RISE_R: f64 = 3.3e3;
const RISE_POT: f64 = 500e3;
const FALL_TAU_S: f64 = 100.0 * RISE_C;
/// The BENDER's bus at the lever's end for an octave at VCO BEND 10 (R95, R5 56k against R93,
/// R15 47k), onto the cutoff line through IC4 and IC11B (100k against R104 47k).
const BEND_VCF_OCTAVES: f64 = 56e3 / 47e3 * 47e3 / 100e3 * CUTOFF_OCTAVES / SLIDER_V;
/// Portamento: PORT VR between ±15 V ("check" its rails) through IC30 (R76 100k, R75 33k) and R74
/// 27k onto the posistor R67 560 Ω, the pin 9 octaves of rate it spans; an octave a second at 10.
const GLIDE_SPAN: f64 = 2.0 * 15.0 * 33e3 / 100e3 * 560.0 / (27e3 + 560.0) / (VT * LN_2);
const GLIDE_OCTAVE_S: f64 = 1.0;

fn sweep(p: f32, [low, high]: [f64; 2]) -> f64 {
    low * (high / low).powf(f64::from(p))
}

/// What compu-tune leaves of voice `voice`'s VCO `vco` at the DAC's KCV `kcv`, in octaves: the
/// corrected KCV's rounding to the DAC's step, through the VCO's own scale.
fn tune_residual(kcv: f64, voice: usize, vco: usize) -> f64 {
    let step = TUNE_SCALE[voice][vco] * DAC_LSB;
    let x = (kcv + TUNE_OFFSET[voice][vco]) / step;
    (x.round_ties_even() - x) * step
}

fn master_tune_octaves(p: f32) -> f64 {
    MASTER_CENTS * (2.0 * f64::from(p) - 1.0) / 1200.0
}

fn attack_ms(p: f32) -> f32 {
    (1000.0 * sweep(p, ATTACK_S)) as f32
}

fn fall_ms(p: f32) -> f32 {
    (1000.0 * sweep(p, FALL_S)) as f32
}

/// The touch pad's rise time constant at RISE TIME `p`.
fn rise_tau_s(p: f32) -> f64 {
    (RISE_R + RISE_POT * taper_a(f64::from(p))) * RISE_C
}

/// Portamento's time an octave at PORTAMENTO `p`.
fn glide_octave_s(p: f32) -> f64 {
    GLIDE_OCTAVE_S * exp(-LN_2 * GLIDE_SPAN * (1.0 - f64::from(p)))
}

/// Every envelope time's stretch with KEY FOLLOW on: 1 over the share of the ramp the key's CV is
/// above.
fn key_follow(key: f64) -> f64 {
    let duty = 1.0 - KF_SLOPE * (KF_TOP - key) / 12.0;
    1.0 / duty.clamp(KF_LEAST_DUTY, 1.0)
}

/// A converter's current for `volts` through `ohms` into its 2SC1815.
fn converter(volts: f64, ohms: f64) -> f64 {
    grounded_emitter(volts, ohms / BETA, VT)
}

/// A slider `p` through its converter, against the slider at full: dead below about 0.12.
fn slider(p: f32, ohms: f64) -> f64 {
    converter(SLIDER_V * f64::from(p), ohms) / converter(SLIDER_V, ohms)
}

/// A BA662's output a unit of its input's tanh, against its output for `full_v` through `k`.
fn per_tanh(k: f64, full_v: f64) -> f64 {
    1.0 / tanh(k * full_v / (2.0 * VT))
}

/// The VCA's gain at ENV-2's volts: TR25A's current over the one at the peak.
static VCA_GAIN: LazyLock<Table> = LazyLock::new(|| {
    let gain = |volts: f64| converter(volts, R_VCA) / converter(ENV_PEAK_V, R_VCA);
    Table::new(gain, 0.0, ENV_PEAK_V, 10001)
});

/// The LFO's level at C20's volts: TR23's current over the one at the ramp's top.
static DELAY_LEVEL: LazyLock<Table> = LazyLock::new(|| {
    let level = |volts: f64| converter(volts, R_DELAY) / converter(DELAY_TOP_V, R_DELAY);
    Table::new(level, 0.0, DELAY_TOP_V, 10001)
});

/// The output a unit of IC28A's tanh at ENV-2's peak for the LEVEL line at `level_v`, through
/// IC34A.
fn vca_scale(level_v: f64) -> f64 {
    VCA_OUT_V * per_tanh(K_VCA, TOP_V / 2.0) * tanh(K_VCA * level_v / (2.0 * VT))
        / tanh(K_VCA * SLIDER_V / (2.0 * VT))
        / FULL_SCALE_V
}

/// What each VCO's WAVE FORM picks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Triangle,
    Saw,
    Pulse,
    Square,
    Sine,
    Noise,
}

const VCO1_SHAPES: [Shape; 4] = [Shape::Triangle, Shape::Saw, Shape::Pulse, Shape::Square];
const VCO2_SHAPES: [Shape; 4] = [Shape::Sine, Shape::Saw, Shape::Pulse, Shape::Noise];

impl Shape {
    /// The volts at `phase` without band limit, the pulse high below `width`.
    fn naive(self, phase: f64, width: f64, noise_v: f64) -> f64 {
        match self {
            Self::Triangle => 2.0 * TOP_V * phase.min(1.0 - phase),
            Self::Saw => TOP_V * phase,
            Self::Pulse if phase < width => TOP_V,
            Self::Square if phase < 0.5 => TOP_V,
            Self::Pulse | Self::Square => 0.0,
            Self::Sine => -SINE_V * (TAU * phase).cos(),
            Self::Noise => noise_v,
        }
    }
}

/// What the voices read, from the panel.
struct Controls {
    fs: f64,
    /// VCO-1's RANGE in octaves above 16'.
    vco1_octaves: f64,
    shapes: [Shape; 2],
    /// CROSS MOD's octaves a unit of IC18A's tanh.
    xmod: f64,
    sync: bool,
    /// VCO-2's RANGE in octaves above 16', FINE TUNE's octaves.
    vco2_octaves: f64,
    fine_octaves: f64,
    low: bool,
    /// MASTER TUNE's octaves on every VCO.
    master_octaves: f64,
    /// The pulse's swing from the square a unit of the PWM source, and the source's index.
    pwm: f64,
    pwm_mode: usize,
    /// VCO MOD ENV's octaves a unit of IC22A's tanh, and its share into each VCO.
    env_mod: f64,
    env_mod_to: [f64; 2],
    /// Each level OTA's volts at TP-4 a unit of its tanh.
    levels: [f64; 2],
    /// The HPF's corner, 0 with it off.
    hpf_hz: f64,
    /// The VCF's corner at the key's and the envelope's 0 V, KEY FOLLOW's and ENV MOD's octaves a
    /// unit of their OTAs' tanh, ENV MOD's envelope: 0 ENV-1, 1 ENV-2.
    cutoff_hz: f64,
    key_follow_octaves: f64,
    env_octaves: f64,
    vcf_env: usize,
    /// IC25A's `I_abc`.
    res_a: f64,
    /// Pin 7's 12 dB in place of pin 15's 24 dB.
    slope_12: bool,
    /// Each envelope's attack, decay and release in seconds, its sustain's share of the peak,
    /// its KEY FOLLOW.
    times: [[f64; 3]; 2],
    sustains: [f64; 2],
    key_follow: [bool; 2],
    /// ENV-1's sign.
    polarity: f64,
}

impl Controls {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let on = |index: usize| params[index] >= 0.5;
        let pick = |index: usize| params[index].round() as usize;
        let mix_v = SLIDER_V * f64::from(params[SOURCE_MIX]);
        let mix_1 = converter((MIX_1_V - MIX_1_GAIN * mix_v).max(0.0), R_LEVEL)
            / converter(MIX_1_V, R_LEVEL);
        let mix_2 =
            converter(MIX_2_GAIN * mix_v, R_LEVEL) / converter(MIX_2_GAIN * SLIDER_V, R_LEVEL);
        let level = TOP_V * per_tanh(K_LEVEL, TOP_V);
        let hpf_on =
            |p: f32| (converter(SLIDER_V * f64::from(p), R_HPF) - BETA * HPF_BIAS_A).max(0.0);
        let envelope = |first: usize| {
            [
                sweep(params[first + ATTACK], ATTACK_S),
                sweep(params[first + DECAY], FALL_S),
                sweep(params[first + RELEASE], FALL_S),
            ]
        };
        Self {
            fs,
            vco1_octaves: f64::from(params[VCO1_RANGE].round()),
            shapes: [VCO1_SHAPES[pick(VCO1_WAVE)], VCO2_SHAPES[pick(VCO2_WAVE)]],
            xmod: XMOD_OCTAVES * per_tanh(K_XMOD, TOP_V) * slider(params[CROSS_MOD], R_XMOD)
                / slider(0.5, R_XMOD),
            sync: on(SYNC),
            vco2_octaves: f64::from(params[VCO2_RANGE].round()) / 12.0,
            fine_octaves: FINE_CENTS * (2.0 * f64::from(params[VCO2_FINE]) - 1.0) / 1200.0,
            low: on(LOW_FREQ),
            master_octaves: master_tune_octaves(params[MASTER_TUNE]),
            pwm: PWM_SWING * slider(params[PWM], R_PWM),
            pwm_mode: pick(PWM_MODE),
            env_mod: ENV_MOD_OCTAVES
                * per_tanh(K_ENV_MOD, ENV_PEAK_V)
                * slider(params[VCO_MOD_ENV], R_ENV_MOD),
            env_mod_to: match pick(VCO_MOD) {
                0 => [1.0, 0.0],
                1 => [1.0, 1.0],
                _ => [0.0, 1.0],
            },
            levels: [level * mix_1, level * mix_2],
            hpf_hz: HPF_TOP_HZ * hpf_on(params[HPF_CUTOFF]) / hpf_on(1.0),
            cutoff_hz: F_442_HZ
                * exp(LN_2 * CUTOFF_OCTAVES * (f64::from(params[VCF_CUTOFF]) - CUTOFF_AT_442)),
            key_follow_octaves: 2.0 * per_tanh(K_KF, 2.0) * slider(params[VCF_KEY_FOLLOW], R_KF)
                / slider(KF_REF, R_KF),
            env_octaves: VCF_ENV_OCTAVES
                * per_tanh(K_VCF_ENV, ENV_PEAK_V)
                * slider(params[VCF_ENV_MOD], R_VCF_ENV),
            vcf_env: pick(VCF_ENV),
            res_a: RES_MAX_A * slider(params[VCF_RES], R_RES),
            slope_12: on(VCF_SLOPE),
            times: [envelope(ENV_1), envelope(ENV_2)],
            sustains: [ENV_1, ENV_2].map(|first| f64::from(params[first + SUSTAIN])),
            key_follow: [ENV_1, ENV_2].map(|first| on(first + KEY_FOLLOW)),
            polarity: if on(POLARITY) { -1.0 } else { 1.0 },
        }
    }

    /// VCO-1's KCV for a MIDI key, glided: the CPU's DAC, 1 V at Kn0, a twelfth of a volt a key.
    fn kcv1(&self, key: f64) -> f64 {
        (1.0 + (key - KEY_C0) / 12.0 + self.vco1_octaves).clamp(0.0, KCV_MAX)
    }

    /// VCO-2's from the DAC: the key left out at LOW FREQ.
    fn dac2(&self, key: f64) -> f64 {
        let k = if self.low { 0.0 } else { (key - KEY_C0) / 12.0 };
        (1.0 + k + self.vco2_octaves).clamp(0.0, KCV_MAX)
    }

    /// VCO-2's: the DAC's with LOW FREQ's TR1 and FINE TUNE on its MOD line.
    fn kcv2(&self, key: f64) -> f64 {
        let low = if self.low { LOW_FREQ_OCTAVES } else { 0.0 };
        self.dac2(key) + self.fine_octaves + low
    }

    /// Each VCO's octaves past its KCV for voice `voice` on `key`: compu-tune's residual at the
    /// key's own KCV (a glide moves from one compu-tuned value to the next) and MASTER TUNE.
    fn tuning(&self, voice: usize, key: u8) -> [f64; 2] {
        let key = f64::from(key);
        let tune = |vco: usize, kcv: f64| tune_residual(kcv, voice, vco) + self.master_octaves;
        [tune(0, self.kcv1(key)), tune(1, self.dac2(key))]
    }

    /// The VCF's corner for a voice on the glided `key` with ENV MOD's envelope at `env_v` and the
    /// cutoff line's `line_octaves`; the chip holds it below its ceiling.
    fn corner_hz(&self, key: f64, env_v: f64, line_octaves: f64) -> f64 {
        let key_v = (key - KF_CENTRE) / 12.0;
        let octaves = self.key_follow_octaves * tanh(K_KF * key_v / (2.0 * VT))
            + self.env_octaves * tanh(K_VCF_ENV * env_v / (2.0 * VT))
            + line_octaves;
        self.cutoff_hz * exp(LN_2 * octaves)
    }

    /// The pulse's high share for ENV-1 at `env1_v` and the delayed LFO at `lfo_v`.
    fn pulse_width(&self, env1_v: f64, lfo_v: f64) -> f64 {
        let source = match self.pwm_mode {
            0 => lfo_v / LFO_V,
            1 => 1.0,
            _ => env1_v / ENV_PEAK_V,
        };
        (0.5 + self.pwm * source).clamp(0.0, 1.0)
    }

    /// Both envelopes' rates for a voice on the glided `key`; `cut`, POLY 2's, at RELEASE 0.
    fn rates(&self, key: f64, cut: bool) -> [Ir3r01Rates; 2] {
        std::array::from_fn(|i| {
            let stretch = if self.key_follow[i] {
                key_follow(key)
            } else {
                1.0
            };
            let [attack, decay, release] = self.times[i];
            let release = if cut { FALL_S[0] } else { release };
            let [attack, decay, release] = [attack, decay, release].map(|s| s * stretch);
            Ir3r01Rates::new(attack, decay, release, self.sustains[i], self.fs)
        })
    }

    /// The mix's mean over a period of both waves at `width`, where the charge that removes its
    /// DC settles.
    // shortcut: CROSS MOD and SYNC are left out of the mean, so a smaller thump stays under them;
    // run the cores as the voice does if it is heard.
    fn settled_mix_v(&self, width: f64) -> f64 {
        const POINTS: usize = 256;
        let sum: f64 = (0..POINTS)
            .map(|i| {
                let phase = (i as f64 + 0.5) / POINTS as f64;
                (self.levels.iter().zip(self.shapes))
                    .map(|(level, shape)| {
                        level * tanh(K_LEVEL * shape.naive(phase, width, 0.0) / (2.0 * VT))
                    })
                    .sum::<f64>()
            })
            .sum();
        sum / POINTS as f64
    }
}

/// A saw core and the waves its converters make, each band-limited at its events: the
/// CEM3340's saw, triangle and pulse on its phase, and one more, VCO-1's square or VCO-2's sine.
struct Core {
    cem: Cem3340,
    extra: Blep,
    extra_wave: Wave,
}

impl Core {
    const fn new(phase: f64, extra_wave: Wave) -> Self {
        Self {
            cem: Cem3340::at_phase(phase),
            extra: Blep::at_phase(phase),
            extra_wave,
        }
    }

    /// The next sample of the wave `shape` in volts: every wave starts its period low but the
    /// square and the pulse, high below `width`; `sync` restarts the period as
    /// [`Cem3340::tick`]'s.
    fn tick(
        &mut self,
        table: &BlepTable,
        increment: f64,
        width: f64,
        sync: Option<f64>,
        shape: Shape,
        noise_v: f64,
    ) -> f64 {
        let out = self.cem.tick(table, increment, 1.0 - width, sync);
        let extra = f64::from(self.extra.tick(table, increment, self.extra_wave, sync));
        match shape {
            Shape::Triangle => 2.0 * f64::from(out.triangle),
            Shape::Saw => f64::from(out.saw),
            Shape::Pulse => TOP_V * (1.0 - f64::from(out.pulse)),
            Shape::Square => TOP_V * (extra + 1.0) / 2.0,
            Shape::Sine => SINE_V * extra,
            Shape::Noise => noise_v,
        }
    }
}

/// IC26A integrating into TR19A's gate, C45A from the mix `x` to the follower's `v`:
/// `C (v̇ − ẋ) = −I tanh(K_HPF v / 2 V_T)`, a one-pole high pass at `I K_HPF / (2π · 2 V_T C)`.
/// Trapezoidal, Newton on C45A's volts.
#[derive(Default)]
struct Hpf {
    /// C45A's volts, `v − x`, and their slope at the last sample.
    c45a_v: f64,
    slope: f64,
}

impl Hpf {
    const ITERATIONS: usize = 20;
    /// Newton stops after a step under this, in volts.
    const TOLERANCE: f64 = 1e-9;

    /// `v` for `x` at `rate` with the corner at `hz`; off at 0 Hz, the mix unchanged.
    fn tick(&mut self, x: f64, hz: f64, rate: f64) -> f64 {
        if hz == 0.0 {
            *self = Self::default();
            return x;
        }
        // C45A's slope at the OTA's full current, I / C
        let full_slope = TAU * hz * 2.0 * VT / K_HPF;
        let half_step = 0.5 / rate;
        let start = self.c45a_v + half_step * self.slope;
        let g = half_step * full_slope;
        let mut u = self.c45a_v;
        for _ in 0..Self::ITERATIONS {
            let t = tanh(K_HPF * (u + x) / (2.0 * VT));
            let step = (u - start + g * t) / (1.0 + g * (1.0 - t * t) * K_HPF / (2.0 * VT));
            u -= step;
            if step.abs() < Self::TOLERANCE {
                break;
            }
        }
        self.slope = -full_slope * tanh(K_HPF * (u + x) / (2.0 * VT));
        self.c45a_v = u;
        u + x
    }
}

/// IC27A's stage 1 node: TR19A's source `v_in` through R145A, stage 1's own buffer, and IC25A's
/// `res_a tanh((K_RES_PLUS v_in − K_RES_MINUS v4) / 2 V_T)`.
fn first_node(v_in: f64, res_a: f64, v1: f64, v4: f64) -> FirstNode {
    let resonance = tanh((K_RES_PLUS * v_in - K_RES_MINUS * v4) / (2.0 * VT));
    FirstNode {
        volts: (v_in / R_VCF_IN + v1 / R_STAGE + res_a * resonance) / G_FIRST,
        d_v1: 1.0 / (R_STAGE * G_FIRST),
        d_v4: -res_a * (1.0 - resonance * resonance) * K_RES_MINUS / (2.0 * VT * G_FIRST),
    }
}

struct Voice {
    /// A–H: its start phases and compu-tune's residuals.
    index: usize,
    vco1: Core,
    vco2: Core,
    /// VCO-2's wave at the last sample's end, for CROSS MOD.
    vco2_v: f64,
    mixer: Oversampled<2>,
    /// The charge removing the mix's DC, and C52A's, as the volts each follows.
    mix_dc_v: f64,
    c52a_v: f64,
    c52a_factor: f64,
    hpf: Hpf,
    vcf: Ir3109,
    env1: Ir3r01,
    env2: Ir3r01,
    rates: [Ir3r01Rates; 2],
    key: u8,
    /// The key the KCVs and both KEY FOLLOWs take, slewing to `key`; `None` before the first
    /// note, which does not slide.
    glided: Option<f64>,
    /// Its last gate: `Cut` is down with POLY 2's cut release until its next note.
    gate: Gate,
    sounding: bool,
    /// Silent since it last sounded: its next sample starts the DC removal settled.
    silent: bool,
}

impl Voice {
    fn new(c: &Controls, index: usize) -> Self {
        let mixer = Oversampled::new(c.fs);
        let rate = mixer.rate(c.fs);
        let phase = PHASE0[index];
        Self {
            index,
            vco1: Core::new(phase[0], Wave::Pulse(0.5)),
            vco2: Core::new(phase[1], Wave::Sine),
            vco2_v: 0.0,
            mixer,
            mix_dc_v: 0.0,
            c52a_v: 0.0,
            c52a_factor: time::one_pole_factor(C52A_TAU_S, rate),
            hpf: Hpf::default(),
            vcf: Ir3109::new(STAGE_WEIGHT, rate),
            env1: Ir3r01::default(),
            env2: Ir3r01::default(),
            rates: c.rates(60.0, false),
            key: 60,
            glided: None,
            gate: Gate::Off,
            sounding: false,
            silent: true,
        }
    }

    /// Its key down: the envelopes attack from where they stand; `retrigger` for a voice whose
    /// gate was already up.
    fn start(&mut self, c: &Controls, key: u8, retrigger: bool) {
        (self.key, self.sounding) = (key, true);
        self.gate = Gate::On { key, retrigger };
        self.rates = c.rates(*self.glided.get_or_insert(f64::from(key)), false);
        if retrigger {
            self.env1.retrigger();
            self.env2.retrigger();
        }
    }

    /// IC28A's tanh one sample on, on the glided `key`, for the envelopes at `envs` (ENV-1 with
    /// its polarity, ENV-2) and the instrument's `s`: VCO-1 bent by VCO-2's last wave, VCO-2
    /// restarted by VCO-1's reset with SYNC, both waves through their level OTAs, the mix's DC
    /// removed, the HPF, the VCF, then C52A, at the block's rate; the VCF's corner at `fs`.
    fn mixed(
        &mut self,
        table: &BlepTable,
        c: &Controls,
        key: f64,
        envs: [f64; 2],
        s: &Shared,
    ) -> f64 {
        let env1_v = envs[0];
        let noise_v = s.noise_v;
        let width = c.pulse_width(env1_v, s.lfo_v);
        if self.silent {
            self.mix_dc_v = c.settled_mix_v(width);
            self.silent = false;
        }
        let mod_octaves = c.env_mod * tanh(K_ENV_MOD * env1_v / (2.0 * VT)) + s.vco_lfo_octaves;
        let xmod_octaves = c.xmod * tanh(K_XMOD * self.vco2_v / (2.0 * VT));
        let increment = |kcv: f64| (HZ_1V * exp(LN_2 * (kcv - 1.0)) / c.fs).min(MOST_INCREMENT);
        let [shape1, shape2] = c.shapes;
        let [tune1, tune2] = c.tuning(self.index, self.key);
        let kcv1 = c.kcv1(key) + tune1 + c.env_mod_to[0] * mod_octaves + s.vco_octaves[0];
        let kcv1 = kcv1 + xmod_octaves;
        let x1 = (self.vco1).tick(table, increment(kcv1), width, None, shape1, noise_v);
        let sync = self.vco1.cem.wrap().filter(|_| c.sync);
        let kcv2 = c.kcv2(key) + tune2 + c.env_mod_to[1] * mod_octaves + s.vco_octaves[1];
        let x2 = (self.vco2).tick(table, increment(kcv2), width, sync, shape2, noise_v);
        self.vco2_v = shape2.naive(self.vco2.cem.phase(), width, noise_v);
        let [level1, level2] = c.levels;
        let corner_hz = c.corner_hz(key, envs[c.vcf_env], s.cutoff_octaves);
        let Self {
            mixer,
            mix_dc_v,
            c52a_v,
            c52a_factor,
            hpf,
            vcf,
            ..
        } = self;
        let rate = mixer.rate(c.fs);
        let out = mixer.tick([x1, x2], |[x1, x2]| {
            let mix =
                level1 * tanh(K_LEVEL * x1 / (2.0 * VT)) + level2 * tanh(K_LEVEL * x2 / (2.0 * VT));
            *mix_dc_v += (mix - *mix_dc_v) * *c52a_factor;
            let v_in = hpf.tick(mix - *mix_dc_v, c.hpf_hz, rate);
            let v4 = vcf.tick(corner_hz, |v1, v4| first_node(v_in, c.res_a, v1, v4));
            let v = if c.slope_12 { vcf.second() } else { v4 };
            *c52a_v += (v - *c52a_v) * *c52a_factor;
            tanh(K_VCA * (v - *c52a_v) / (2.0 * VT))
        });
        f64::from(out)
    }

    /// The glided key one portamento step on toward `key`, the envelopes' rates following it.
    fn glide(&mut self, c: &Controls, step: f64) -> f64 {
        let target = f64::from(self.key);
        let glided = self.glided.get_or_insert(target);
        let moved = (target - *glided).clamp(-step, step);
        if moved == 0.0 {
            return *glided;
        }
        *glided += moved;
        let key = *glided;
        if c.key_follow.contains(&true) {
            self.rates = c.rates(key, self.gate == Gate::Cut);
        }
        key
    }

    /// The output one sample on, over its full scale; a released voice below `RELEASED_V` of
    /// ENV-2 is free and gives exactly 0.0.
    fn tick(&mut self, table: &BlepTable, c: &Controls, s: &Shared) -> f64 {
        let key = self.glide(c, s.glide_step);
        let up = matches!(self.gate, Gate::On { .. });
        let env1_v = c.polarity * ENV_PEAK_V * self.env1.tick(&self.rates[0], up);
        let env2_v = ENV_PEAK_V * self.env2.tick(&self.rates[1], up);
        let y = self.mixed(table, c, key, [env1_v, env2_v], s);
        if (!up) && (env2_v < RELEASED_V) {
            self.sounding = false;
            self.silent = true;
            return 0.0;
        }
        s.vca * VCA_GAIN.at(env2_v).0 * y
    }
}

/// The module controller's noise generator, one for the eight voices: the junction's white, or at
/// LOW FREQ IC4's pink, AC coupled and clamped on the bus, twice at IC14's X3.
struct NoiseBus {
    uniform: Noise,
    pink: f64,
    pink_factor: f64,
    /// The white's density at this rate against `PINK_RATE`'s, for the pink's level.
    pink_density: f64,
    /// C1's charge as the volts it follows.
    c1_v: f64,
    c1_factor: f64,
}

impl NoiseBus {
    fn new(fs: f64) -> Self {
        Self {
            uniform: Noise::new(NOISE_SEED),
            pink: 0.0,
            pink_factor: time::one_pole_factor(PINK_TAU_S, fs),
            pink_density: (fs / PINK_RATE).sqrt(),
            c1_v: 0.0,
            c1_factor: time::one_pole_factor(BUS_TAU_S, fs),
        }
    }

    /// The bus's volts one sample on.
    fn tick(&mut self, low: bool) -> f64 {
        // shortcut: four uniforms' sum stands for a Gaussian, as Gradasso's, exact on every
        // platform; upgrade if a test needs its tails
        let sum: f64 = (self.uniform.by_ref().take(4)).map(f64::from).sum();
        let white = NOISE_SIGMA_V * 0.75_f64.sqrt() * sum;
        self.pink += (self.pink_density * white - self.pink) * self.pink_factor;
        let x = if low { PINK_GAIN * self.pink } else { white };
        self.c1_v += (x - self.c1_v) * self.c1_factor;
        BUS_GAIN * (x - self.c1_v).clamp(BUS_CLAMP_V[0], BUS_CLAMP_V[1])
    }
}

/// What the instrument gives every voice a frame.
#[derive(Clone, Copy, Debug, Default)]
struct Shared {
    noise_v: f64,
    /// The delayed LFO, PWM's source.
    lfo_v: f64,
    /// VCO LFO MOD's octaves, through the VCO MOD switch with VCO MOD ENV's.
    vco_lfo_octaves: f64,
    /// The performance LFO MOD's and the BENDER's octaves on each VCO.
    vco_octaves: [f64; 2],
    /// The VCF CUTOFF line's octaves: VCF LFO MOD, the performance LFO MOD, the BENDER.
    cutoff_octaves: f64,
    /// The output a unit of IC28A's tanh at ENV-2's peak, at the LEVEL line.
    vca: f64,
    /// Portamento's semitones a sample, infinite without it.
    glide_step: f64,
}

/// What the instrument's LFO, performance section and portamento read, from the panel.
struct Performance {
    lfo_increment: f64,
    lfo_wave: usize,
    /// C20's volts a sample.
    delay_step: f64,
    /// VCO and VCF LFO MOD's octaves a unit of IC14's and IC15's tanh.
    vco_lfo: f64,
    vcf_lfo: f64,
    /// LEVEL's volts and VCA LFO MOD's share of IC13B.
    level_v: f64,
    vca_lfo_share: f64,
    /// The BENDER's octaves at the lever's end on each VCO and on the cutoff line.
    bend_vco: [f64; 2],
    bend_vcf: f64,
    /// C5's factors a sample, the touch pad pressed and released.
    rise_factor: f64,
    fall_factor: f64,
    /// The performance LFO MOD's octaves a unit of TR2's tanh at the full tail.
    send_vco: f64,
    send_vcf: f64,
    glide_step: f64,
    low: bool,
}

impl Performance {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let on = |index: usize| params[index] >= 0.5;
        let depth = |switch: usize, slider: usize| {
            if on(switch) {
                f64::from(params[slider])
            } else {
                0.0
            }
        };
        Self {
            lfo_increment: sweep(params[LFO_RATE], LFO_HZ) / fs,
            lfo_wave: params[LFO_WAVE].round() as usize,
            delay_step: DELAY_TOP_V / (sweep(params[LFO_DELAY], DELAY_S) * fs),
            vco_lfo: VCO_LFO_OCTAVES
                * per_tanh(K_VCO_LFO, LFO_V)
                * slider(params[VCO_LFO_MOD], R_VCO_LFO),
            vcf_lfo: VCF_LFO_OCTAVES
                * per_tanh(K_VCF_LFO, LFO_V)
                * slider(params[VCF_LFO_MOD], R_VCF_LFO),
            level_v: SLIDER_V * f64::from(params[VCA_LEVEL]),
            vca_lfo_share: VCA_LFO_SHARE[params[VCA_LFO_MOD].round() as usize],
            bend_vco: BENDER_VCO_ON.map(|switch| depth(switch, BENDER_VCO)),
            bend_vcf: BEND_VCF_OCTAVES * depth(BENDER_VCF_ON, BENDER_VCF),
            rise_factor: time::one_pole_factor(rise_tau_s(params[RISE_TIME]), fs),
            fall_factor: time::one_pole_factor(FALL_TAU_S, fs),
            send_vco: SEND_V * SEND_VCO * depth(LFO_MOD_VCO_ON, LFO_MOD_VCO),
            send_vcf: SEND_V * SEND_VCF * depth(LFO_MOD_VCF_ON, LFO_MOD_VCF),
            glide_step: if on(PORTAMENTO_ON) {
                12.0 / (glide_octave_s(params[PORTAMENTO]) * fs)
            } else {
                f64::INFINITY
            },
            low: on(LOW_FREQ),
        }
    }

    /// The LEVEL line's volts for the delayed LFO at `lfo_v`, IC12 taken as linear.
    fn level_line_v(&self, lfo_v: f64) -> f64 {
        (self.level_v - self.vca_lfo_share * (VCA_LFO_OFFSET_V - VCA_LFO_GAIN * lfo_v)).max(0.0)
    }
}

/// The module controller's LFO from a fixed phase: IC8 charging C8 between IC7A's thresholds, the
/// triangle rising from its bottom; its waves after IC6A.
struct Lfo {
    phase: f64,
    /// IC7B's input at the last sample, Newton's start.
    sine_v: f64,
    /// IC6A's sine a volt of IC7B's input.
    sine_gain: f64,
    random: Noise,
    held_v: f64,
}

impl Lfo {
    const ITERATIONS: usize = 60;
    /// Newton stops after a step under this, in volts.
    const TOLERANCE: f64 = 1e-12;

    fn new() -> Self {
        let mut random = Noise::new(RANDOM_SEED);
        let held_v = Self::gaussian(&mut random);
        let mut top_v = 0.0;
        Self::shape(LFO_TRIANGLE_V, &mut top_v);
        Self {
            phase: 0.0,
            sine_v: 0.0,
            sine_gain: LFO_V / top_v,
            random,
            held_v,
        }
    }

    /// The S/H's sample, clipped at the waves' peak.
    fn gaussian(random: &mut Noise) -> f64 {
        // shortcut: four uniforms' sum stands for a Gaussian, as the noise bus's; it is clipped
        // at 3 σ anyway
        let sum: f64 = random.take(4).map(f64::from).sum();
        (RANDOM_SIGMA_V * 0.75_f64.sqrt() * sum).clamp(-LFO_V, LFO_V)
    }

    /// IC7B's input for the triangle at `triangle_v`: R56 onto R49 with the two diodes, by Newton
    /// from `v`.
    fn shape(triangle_v: f64, v: &mut f64) {
        let nvt = DIODE_N * VT;
        for _ in 0..Self::ITERATIONS {
            let (up, down) = (exp(*v / nvt), exp(-*v / nvt));
            let f = (*v - triangle_v) / R_SINE + *v / R_SINE_GROUND + DIODE_IS * (up - down);
            let slope = 1.0 / R_SINE + 1.0 / R_SINE_GROUND + DIODE_IS * (up + down) / nvt;
            let step = f / slope;
            *v -= step;
            if step.abs() < Self::TOLERANCE {
                break;
            }
        }
    }

    /// The wave `wave` (sine, falling sawtooth at twice the rate, square, random) one sample on.
    fn tick(&mut self, increment: f64, wave: usize) -> f64 {
        self.phase += increment;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.held_v = Self::gaussian(&mut self.random);
        }
        let rising = self.phase < 0.5;
        let triangle_v = if rising {
            LFO_TRIANGLE_V * (4.0 * self.phase - 1.0)
        } else {
            LFO_TRIANGLE_V * (3.0 - 4.0 * self.phase)
        };
        match wave {
            0 => {
                Self::shape(triangle_v, &mut self.sine_v);
                -self.sine_gain * self.sine_v
            }
            1 if rising => -LFO_V * triangle_v / LFO_TRIANGLE_V,
            1 => LFO_V * triangle_v / LFO_TRIANGLE_V,
            2 if rising => -LFO_V,
            2 => LFO_V,
            _ => self.held_v,
        }
    }
}

/// The instrument's sources for every voice: the noise bus, the LFO and its delay, the touch
/// pad's tail, the BENDER and the portamento pedal.
struct Instrument {
    params: [f32; PARAMS],
    fs: f64,
    performance: Performance,
    noise: NoiseBus,
    lfo: Lfo,
    /// C20's volts, `None` before the first key.
    ramp_v: Option<f64>,
    /// C5's charge as a share of the full tail, and the touch pad, from its control or CC 1,
    /// the last wins.
    tail: f64,
    pressed: bool,
    /// The BENDER lever −1 … 1, from its control or MIDI pitch bend, the last wins.
    bend: f64,
    /// The portamento pedal down.
    glide_defeated: bool,
}

impl Instrument {
    fn new(params: [f32; PARAMS], fs: f64) -> Self {
        Self {
            params,
            fs,
            performance: Performance::new(&params, fs),
            noise: NoiseBus::new(fs),
            lfo: Lfo::new(),
            ramp_v: None,
            tail: 0.0,
            pressed: params[TOUCH_PAD] >= 0.5,
            bend: f64::from(params[BENDER]),
            glide_defeated: false,
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        self.performance = Performance::new(&self.params, self.fs);
        match index {
            BENDER => self.bend = f64::from(value),
            TOUCH_PAD => self.pressed = value >= 0.5,
            _ => {}
        }
    }

    /// A key pressed with none held: C20's ramp starts over.
    fn restart_delay(&mut self) {
        self.ramp_v = Some(0.0);
    }

    fn tick(&mut self) -> Shared {
        let p = &self.performance;
        let wave_v = self.lfo.tick(p.lfo_increment, p.lfo_wave);
        let level = self.ramp_v.as_mut().map_or(0.0, |ramp_v| {
            let level = DELAY_LEVEL.at(*ramp_v).0;
            *ramp_v = (*ramp_v + p.delay_step).min(DELAY_TOP_V);
            level
        });
        let lfo_v = level * wave_v;
        let (target, factor) = if self.pressed {
            (1.0, p.rise_factor)
        } else {
            (0.0, p.fall_factor)
        };
        self.tail += (target - self.tail) * factor;
        let send = self.tail * tanh(K_SEND * wave_v / (2.0 * VT));
        let ota = |k: f64| tanh(k * lfo_v / (2.0 * VT));
        Shared {
            noise_v: self.noise.tick(p.low),
            lfo_v,
            vco_lfo_octaves: p.vco_lfo * ota(K_VCO_LFO),
            vco_octaves: p.bend_vco.map(|bend| p.send_vco * send + bend * self.bend),
            cutoff_octaves: p.vcf_lfo * ota(K_VCF_LFO) + p.send_vcf * send + p.bend_vcf * self.bend,
            vca: vca_scale(p.level_line_v(lfo_v)),
            glide_step: if self.glide_defeated {
                f64::INFINITY
            } else {
                p.glide_step
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gate {
    On {
        key: u8,
        retrigger: bool,
    },
    Off,
    /// POLY 2: its release at RELEASE 0 until its next note; a voice the pedal holds is not cut,
    /// as a piano's dampers.
    Cut,
}

/// ASSIGN MODE, in the switch's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Solo,
    Unison,
    Poly1,
    Poly2,
}

impl Mode {
    fn new(value: f32) -> Self {
        match value.round() as i32 {
            ..=0 => Self::Solo,
            1 => Self::Unison,
            2 => Self::Poly1,
            _ => Self::Poly2,
        }
    }
}

/// UNISON's voices for the `index`th of `keys` keys held, the earlier keys one more.
const fn unison_share(keys: usize, index: usize) -> usize {
    VOICES / keys + ((index < VOICES % keys) as usize)
}

/// The assign modes. POLY 1, POLY 2 and UNISON give first note priority: a key takes a free voice,
/// its own last voice first, else the one played earliest; with every voice held it does not
/// sound, and nothing is stolen. POLY 2 cuts the release of every other free voice that sounded;
/// UNISON shares the voices among the keys held, moving voices from the keys above their share;
/// SOLO is voice A on the lowest key held, single triggered. The HOLD pedal keeps released keys'
/// voices sounding; when no voice is free, those are taken in the order played.
struct Assigner {
    mode: Mode,
    /// Each voice's last key, `None` before its first.
    keys: [Option<u8>; VOICES],
    /// Its key down.
    held: [bool; VOICES],
    /// Its key up and the pedal holding it.
    sustained: [bool; VOICES],
    /// When it was last taken, A to H first.
    played: [u64; VOICES],
    taken: u64,
    pedal: bool,
    /// The keys down that took voices, in the order pressed; at most one a voice.
    down: Vec<u8>,
    /// SOLO's keys down.
    lowest: LowestKey,
}

impl Assigner {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            keys: [None; VOICES],
            held: [false; VOICES],
            sustained: [false; VOICES],
            played: std::array::from_fn(|voice| voice as u64),
            taken: VOICES as u64,
            pedal: false,
            down: Vec::with_capacity(VOICES),
            lowest: LowestKey::default(),
        }
    }

    /// The key takes the voice; a voice whose gate is up retriggers.
    fn take(&mut self, voice: usize, key: u8, cue: &mut impl FnMut(usize, Gate)) {
        let retrigger = self.held[voice] || self.sustained[voice];
        self.keys[voice] = Some(key);
        (self.held[voice], self.sustained[voice]) = (true, false);
        self.played[voice] = self.taken;
        self.taken += 1;
        cue(voice, Gate::On { key, retrigger });
    }

    fn press(&mut self, key: u8, cue: &mut impl FnMut(usize, Gate)) {
        if self.mode == Mode::Solo {
            let retrigger = self.lowest.press(key) && self.sustained[0];
            let key = self.lowest.lowest().expect("the key pressed is down");
            self.keys[0] = Some(key);
            (self.held[0], self.sustained[0]) = (true, false);
            cue(0, Gate::On { key, retrigger });
            return;
        }
        if self.down.contains(&key) {
            return;
        }
        let mut order: [usize; VOICES] = std::array::from_fn(|voice| voice);
        order.sort_by_key(|&voice| {
            (
                self.held[voice],
                self.keys[voice] != Some(key),
                self.sustained[voice],
                self.played[voice],
            )
        });
        let free = &order[..order.iter().filter(|&&voice| !self.held[voice]).count()];
        let keys = self.down.len() + 1;
        let share = match self.mode {
            Mode::Unison if keys > VOICES => return,
            Mode::Unison => unison_share(keys, keys - 1),
            _ if free.is_empty() => return,
            _ => 1,
        };
        if self.mode == Mode::Poly2 {
            for &voice in &free[1..] {
                if self.keys[voice].is_some() {
                    cue(voice, Gate::Cut);
                }
            }
        }
        let from_free = share.min(free.len());
        for &voice in &free[..from_free] {
            self.take(voice, key, cue);
        }
        let mut left = share - from_free;
        for index in (0..self.down.len()).rev() {
            let other = self.down[index];
            let is_its = |voice: usize| self.held[voice] && (self.keys[voice] == Some(other));
            let mut its: [usize; VOICES] = std::array::from_fn(|voice| voice);
            its.sort_by_key(|&voice| (!is_its(voice), Reverse(self.played[voice])));
            let count = (0..VOICES).filter(|&voice| is_its(voice)).count();
            let moved = count.saturating_sub(unison_share(keys, index)).min(left);
            for &voice in &its[..moved] {
                self.take(voice, key, cue);
            }
            left -= moved;
        }
        self.down.push(key);
    }

    fn release_voice(&mut self, voice: usize, cue: &mut impl FnMut(usize, Gate)) {
        if !self.held[voice] {
            return;
        }
        self.held[voice] = false;
        self.sustained[voice] = self.pedal;
        if !self.pedal {
            cue(voice, Gate::Off);
        }
    }

    fn release(&mut self, key: u8, cue: &mut impl FnMut(usize, Gate)) {
        if self.mode == Mode::Solo {
            self.lowest.release(key);
            match self.lowest.lowest() {
                Some(key) => {
                    self.keys[0] = Some(key);
                    cue(
                        0,
                        Gate::On {
                            key,
                            retrigger: false,
                        },
                    );
                }
                None => self.release_voice(0, cue),
            }
            return;
        }
        self.down.retain(|&down| down != key);
        for voice in 0..VOICES {
            if self.keys[voice] == Some(key) {
                self.release_voice(voice, cue);
            }
        }
    }

    fn play(&mut self, play: Play, cue: &mut impl FnMut(usize, Gate)) {
        match play {
            Play::On { key, .. } => self.press(key, cue),
            Play::Off { key } => self.release(key, cue),
        }
    }

    fn set_pedal(&mut self, down: bool, cue: &mut impl FnMut(usize, Gate)) {
        self.pedal = down;
        if !down {
            self.release_sustained(cue);
        }
    }

    fn release_sustained(&mut self, cue: &mut impl FnMut(usize, Gate)) {
        for (voice, sustained) in self.sustained.iter_mut().enumerate() {
            if *sustained {
                *sustained = false;
                cue(voice, Gate::Off);
            }
        }
    }

    fn release_all(&mut self, cue: &mut impl FnMut(usize, Gate)) {
        for (voice, held) in self.held.iter_mut().enumerate() {
            if *held {
                *held = false;
                cue(voice, Gate::Off);
            }
        }
        self.release_sustained(cue);
        self.down.clear();
        self.lowest.clear();
    }

    /// A new mode releases every voice.
    fn set_mode(&mut self, mode: Mode, cue: &mut impl FnMut(usize, Gate)) {
        if mode != self.mode {
            self.release_all(cue);
            self.mode = mode;
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Cue {
    Gate { voice: usize, gate: Gate },
    Param { index: usize, value: f32 },
}

/// Four voices rendering the block's cues into their mono bus.
struct Group {
    table: BlepTable,
    params: [f32; PARAMS],
    controls: Controls,
    voices: [Voice; GROUP_VOICES],
    /// The block's gates and parameters at their frames, in order; at most a block's frames.
    cues: Vec<(usize, Cue)>,
    /// The instrument's sources for the block, a frame each.
    shared: Vec<Shared>,
    bus: Vec<f32>,
}

impl Group {
    fn new(params: [f32; PARAMS], first_voice: usize, fs: f64, max_block: usize) -> Self {
        let controls = Controls::new(&params, fs);
        Self {
            table: BlepTable::new(),
            voices: std::array::from_fn(|i| Voice::new(&controls, first_voice + i)),
            params,
            controls,
            cues: Vec::with_capacity(max_block),
            shared: vec![Shared::default(); max_block],
            bus: vec![0.0; max_block],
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
            Cue::Gate {
                voice,
                gate: Gate::On { key, retrigger },
            } => self.voices[voice].start(&self.controls, key, retrigger),
            Cue::Gate {
                voice,
                gate: Gate::Off,
            } => self.voices[voice].gate = Gate::Off,
            Cue::Gate {
                voice,
                gate: Gate::Cut,
            } => {
                let voice = &mut self.voices[voice];
                if voice.gate == Gate::Off {
                    voice.gate = Gate::Cut;
                    let key = voice.glided.unwrap_or(f64::from(voice.key));
                    voice.rates = self.controls.rates(key, true);
                }
            }
            Cue::Param { index, value } => {
                self.params[index] = value;
                self.controls = Controls::new(&self.params, self.controls.fs);
                for voice in &mut self.voices {
                    let key = voice.glided.unwrap_or(f64::from(voice.key));
                    voice.rates = self.controls.rates(key, voice.gate == Gate::Cut);
                }
            }
        }
    }

    fn run(&mut self, frames: Range<usize>) {
        for frame in frames {
            let (table, c, s) = (&self.table, &self.controls, &self.shared[frame]);
            let sum: f64 = (self.voices.iter_mut())
                .filter(|voice| voice.sounding)
                .map(|voice| voice.tick(table, c, s))
                .sum();
            self.bus[frame] = sum as f32;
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
        .expect("Rinaldo's own groups")
}

struct Rinaldo {
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    assigner: Assigner,
    instrument: Instrument,
    /// The instrument's sources for the block, a frame each.
    shared: Vec<Shared>,
    /// Two `Group`s, voices A–D and E–H.
    groups: Vec<Box<dyn VoiceGroup>>,
}

impl Rinaldo {
    fn new(state: &RinaldoState, fs: f64, max_block: usize) -> Self {
        let groups = (0..VOICES / GROUP_VOICES)
            .map(|group| {
                let group = Group::new(state.params, group * GROUP_VOICES, fs, max_block);
                Box::new(group) as Box<dyn VoiceGroup>
            })
            .collect();
        Self {
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            assigner: Assigner::new(Mode::new(state.params[ASSIGN_MODE])),
            instrument: Instrument::new(state.params, fs),
            shared: vec![Shared::default(); max_block],
            groups,
        }
    }

    fn fill_shared(&mut self, frames: Range<usize>) {
        for s in &mut self.shared[frames] {
            *s = self.instrument.tick();
        }
    }

    /// An event on the voices at `frame`; velocity, cutoff and balance are not heard.
    fn event(&mut self, frame: usize, kind: EventKind) {
        let Self {
            player,
            patterns,
            assigner,
            instrument,
            groups,
            ..
        } = self;
        let none_held = !assigner.held.contains(&true);
        let mut cue = |voice: usize, gate: Gate| {
            if none_held && matches!(gate, Gate::On { .. }) {
                instrument.restart_delay();
            }
            let group = group_mut(&mut groups[voice / GROUP_VOICES]);
            let voice = voice % GROUP_VOICES;
            group.cue(frame, Cue::Gate { voice, gate });
        };
        match kind {
            EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => {
                let play = Play::On {
                    key,
                    velocity,
                    cutoff: 64,
                    balance: 64,
                };
                assigner.play(play, &mut cue);
            }
            EventKind::Midi(Midi::NoteOff { key, .. }) => {
                assigner.play(Play::Off { key }, &mut cue);
            }
            EventKind::Midi(Midi::Control {
                controller: 64,
                value,
                ..
            }) => assigner.set_pedal(value >= 64, &mut cue),
            EventKind::Midi(Midi::Control {
                controller: 1,
                value,
                ..
            }) => instrument.pressed = value >= 64,
            EventKind::Midi(Midi::Control {
                controller: 65,
                value,
                ..
            }) => instrument.glide_defeated = value >= 64,
            EventKind::Midi(Midi::PitchBend { value, .. }) => {
                instrument.bend = ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
            }
            EventKind::Param { index, value } => {
                let index = usize::from(index);
                if index == ASSIGN_MODE {
                    assigner.set_mode(Mode::new(value), &mut cue);
                }
                self.instrument.set_param(index, value);
                for group in &mut self.groups {
                    group_mut(group).cue(frame, Cue::Param { index, value });
                }
            }
            EventKind::Step {
                sixteenth,
                sequence: false,
                ..
            } => {
                let pattern = &patterns[usize::from(player.playing())];
                player.step(pattern, sixteenth, &mut |play| {
                    assigner.play(play, &mut cue);
                });
            }
            EventKind::Pattern { index, since } => {
                player.pattern(index, since, &mut |play| assigner.play(play, &mut cue));
            }
            EventKind::Chord(chord) => player.chord(chord),
            EventKind::Play | EventKind::Stop => {
                player.end_all(&mut |_| {});
                assigner.release_all(&mut cue);
            }
            EventKind::Midi(_) | EventKind::Step { .. } => {}
        }
    }
}

impl Module for Rinaldo {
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

    /// Hands each group the instrument's sources for the block and its gates and parameters at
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

    /// The groups' buses summed onto both outputs.
    fn end(&mut self, block: &mut Block<'_>) {
        let frames = block.frames();
        for output in &mut block.outputs {
            output.fill(0.0);
        }
        for group in &self.groups {
            let group = (group.as_ref() as &dyn Any)
                .downcast_ref::<Group>()
                .expect("Rinaldo's own groups");
            for output in &mut block.outputs {
                for (y, x) in output.iter_mut().zip(&group.bus[..frames]) {
                    *y += x;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::{BLOCK, note, note_off, process};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};
    use cleo_dsp::{DenormalGuard, LATENCY};
    use cleo_engine::{Command, Engine, EngineSetup, NodeId};
    use realfft::num_complex::Complex64;
    use std::time::Instant;

    fn state(params: &[(usize, f32)]) -> RinaldoState {
        let mut state = RinaldoState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn controls(params: &[(usize, f32)], fs: f64) -> Controls {
        Controls::new(&state(params).params, fs)
    }

    fn hz(kcv: f64) -> f64 {
        HZ_1V * (kcv - 1.0).exp2()
    }

    /// Voice A's VCO-1 on `key`: the formula plus compu-tune's residual.
    fn vco1_hz(c: &Controls, key: u8) -> f64 {
        hz(c.kcv1(f64::from(key)) + c.tuning(0, key)[0])
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    /// The instrument's sources with nothing moving, the noise bus at `noise_v`.
    fn still(noise_v: f64) -> Shared {
        Shared {
            noise_v,
            vca: vca_scale(SLIDER_V),
            glide_step: f64::INFINITY,
            ..Shared::default()
        }
    }

    /// Voice A's IC28A tanh on `key` for `seconds`, ENV-1 at 0, the noise bus running.
    fn mixed(c: &Controls, key: u8, seconds: f64) -> Vec<f32> {
        mixed_on(c, 0, key, seconds)
    }

    fn mixed_on(c: &Controls, index: usize, key: u8, seconds: f64) -> Vec<f32> {
        let table = BlepTable::new();
        let mut voice = Voice::new(c, index);
        voice.start(c, key, false);
        let mut noise = NoiseBus::new(c.fs);
        let key = f64::from(key);
        (0..(seconds * c.fs) as usize)
            .map(|_| voice.mixed(&table, c, key, [0.0; 2], &still(noise.tick(c.low))) as f32)
            .collect()
    }

    /// From 0.1 s on, past the band limit's and the decimator's settling.
    fn steady(signal: &[f32], fs: f64) -> &[f32] {
        &signal[(0.1 * fs) as usize..]
    }

    fn mean(signal: &[f32]) -> f64 {
        signal.iter().map(|&x| f64::from(x)).sum::<f64>() / signal.len() as f64
    }

    fn rms(signal: &[f32]) -> f64 {
        let mean = mean(signal);
        let power = signal.iter().map(|&x| (f64::from(x) - mean).powi(2));
        (power.sum::<f64>() / signal.len() as f64).sqrt()
    }

    /// A saw's pitch from its falls.
    fn saw_hz(signal: &[f32], fs: f64) -> f64 {
        let inverted: Vec<f32> = signal.iter().map(|&x| -x).collect();
        period_frequency(&inverted, fs).unwrap()
    }

    const VCO2_ALONE: (usize, f32) = (SOURCE_MIX, 1.0);

    #[test]
    fn every_key_c0_to_c5_at_every_range_of_both_vcos_is_a_volt_an_octave_from_a4_at_440_hz() {
        for range in 0..4 {
            let c = controls(
                &[
                    (VCO1_RANGE, range as f32),
                    (VCO2_RANGE, 12.0 * range as f32),
                ],
                48000.0,
            );
            for key in 36..=96 {
                let expected =
                    440.0 * ((f64::from(key) - 69.0) / 12.0 + f64::from(range) - 1.0).exp2();
                for kcv in [c.kcv1(f64::from(key)), c.kcv2(f64::from(key))] {
                    let off = cents(hz(kcv), expected);
                    assert!(off.abs() < 0.01, "key {key} at range {range}: {off}");
                }
            }
        }
        for (fine, expected) in [(0.0, -50.0), (1.0, 50.0)] {
            let c = controls(&[(VCO2_FINE, fine)], 48000.0);
            let off = cents(hz(c.kcv2(69.0)), 440.0) - expected;
            assert!(off.abs() < 0.1, "FINE TUNE {fine}: {off}");
        }
    }

    #[test]
    fn low_freq_gives_3_93_and_31_5_hz_whatever_the_key_and_the_dac_clamps_the_kcv() {
        for (semitones, expected) in [(0.0, 3.935), (36.0, 31.48)] {
            let c = controls(&[(LOW_FREQ, 1.0), (VCO2_RANGE, semitones)], 48000.0);
            for key in [36.0, 96.0] {
                let low = hz(c.kcv2(key));
                assert!((low / expected - 1.0).abs() < 1e-3, "{semitones}: {low}");
            }
        }
        let c = controls(&[(VCO1_RANGE, 3.0)], 48000.0);
        assert_eq!(c.kcv1(127.0), KCV_MAX);
        assert!((hz(c.kcv1(127.0)) / 16_744.0 - 1.0).abs() < 1e-4);
        let c = controls(&[(VCO1_RANGE, 0.0)], 48000.0);
        assert_eq!(c.kcv1(0.0), 0.0, "the bottom");
    }

    #[test]
    fn both_vcos_sound_their_pitch() {
        for fs in RATES {
            for (key, range, expected) in [
                (36, 0.0, HZ_1V),
                (69, 1.0, 440.0),
                (96, 3.0, 8_372.018_089_619_156),
            ] {
                let c1 = controls(&[(VCO1_RANGE, range)], fs);
                let c2 = controls(&[(VCO2_RANGE, 12.0 * range), VCO2_ALONE], fs);
                for (vco, (name, c)) in [("VCO-1", c1), ("VCO-2", c2)].into_iter().enumerate() {
                    let y = mixed(&c, key, 4.1);
                    let expected = expected * c.tuning(0, key)[vco].exp2();
                    let off = cents(saw_hz(steady(&y, fs), fs), expected);
                    assert!(off.abs() < 0.01, "{name} key {key}, {fs} Hz: {off}");
                }
            }
        }
    }

    #[test]
    fn each_wave_through_the_mixer_aliases_at_most_80_db_down_from_c0_at_16_to_c7_at_2() {
        for fs in RATES {
            for (key, range) in [(36, 0.0), (60, 1.0), (69, 1.0), (84, 3.0), (96, 3.0)] {
                let mut waves: Vec<Controls> = (0..4)
                    .map(|wave| controls(&[(VCO1_RANGE, range), (VCO1_WAVE, wave as f32)], fs))
                    .collect();
                // the pulse at 10 %
                waves[2].pwm = -0.4;
                waves.push(controls(
                    &[(VCO2_RANGE, 12.0 * range), (VCO2_WAVE, 0.0), VCO2_ALONE],
                    fs,
                ));
                let fundamental = vco1_hz(&waves[0], key);
                let len = (40.0 * fs / fundamental).log2().ceil().exp2().max(65536.0);
                for (wave, c) in waves.iter().enumerate() {
                    let y = mixed(c, key, 0.11 + len / fs);
                    let alias = alias_db(steady(&y, fs), fundamental, fs);
                    assert!(alias <= -80.0, "{fs} Hz, key {key}, wave {wave}: {alias}");
                }
            }
        }
    }

    #[test]
    fn synced_vco_2_stays_80_db_down_off_vco_1s_harmonics() {
        for fs in RATES {
            for wave in [0.0, 1.0] {
                for ratio in [1.5, 2.37, 3.9_f64] {
                    let mut c = controls(&[(SYNC, 1.0), (VCO2_WAVE, wave), VCO2_ALONE], fs);
                    c.vco2_octaves = 1.0 + ratio.log2();
                    let y = mixed(&c, 57, 0.11 + 65536.0 / fs);
                    let alias = alias_db(steady(&y, fs), vco1_hz(&c, 57), fs);
                    assert!(alias <= -80.0, "{fs} Hz, wave {wave}, {ratio}: {alias}");
                }
            }
        }
    }

    #[test]
    fn the_pulse_is_high_for_50_70_57_and_99_22_percent_at_pwm_0_half_and_1() {
        let fs = 48000.0;
        for (p, expected) in [(0.0, 0.5), (0.5, 0.705_67), (1.0, 0.992_15)] {
            let c = controls(&[(PWM, p)], fs);
            let width = c.pulse_width(0.0, 0.0);
            assert!((width - expected).abs() < 1e-3, "{p}: {width}");
            let table = BlepTable::new();
            let mut core = Core::new(0.0, Wave::Pulse(0.5));
            let increment = 220.0 / fs;
            let pulse: Vec<f32> = (0..(fs as usize))
                .map(|_| core.tick(&table, increment, width, None, Shape::Pulse, 0.0) as f32)
                .collect();
            let high = mean(&pulse[LATENCY..LATENCY + 48000 / 220 * 220]) / TOP_V;
            assert!((high - expected).abs() < 1e-3, "{p}: measured {high}");
        }
        let c = controls(&[(PWM, 1.0), (PWM_MODE, 2.0)], fs);
        assert_eq!(c.pulse_width(0.0, LFO_V), 0.5, "ENV-1 at 0");
        assert!(
            (c.pulse_width(-ENV_PEAK_V, 0.0) - 0.007_85).abs() < 1e-4,
            "ENV-1 inverted"
        );
        let c = controls(&[(PWM, 1.0), (PWM_MODE, 0.0)], fs);
        assert_eq!(c.pulse_width(0.0, 0.0), 0.5, "the LFO at 0");
        assert!(
            (c.pulse_width(ENV_PEAK_V, -LFO_V) - 0.007_85).abs() < 1e-4,
            "the LFO at its bottom"
        );
    }

    #[test]
    fn cross_mod_at_5_and_vco_mod_env_at_10_shift_three_octaves_for_10_v() {
        let c = controls(&[(CROSS_MOD, 0.5), (VCO_MOD_ENV, 1.0)], 48000.0);
        let xmod = c.xmod * tanh(K_XMOD * TOP_V / (2.0 * VT));
        let env = c.env_mod * tanh(K_ENV_MOD * ENV_PEAK_V / (2.0 * VT));
        assert!((xmod / 3.0 - 1.0).abs() < 1e-3, "CROSS MOD {xmod}");
        assert!((env / 3.0 - 1.0).abs() < 1e-3, "VCO MOD ENV {env}");
        for (p, expected) in [(0.25, 0.944), (1.0, 7.174)] {
            let c = controls(&[(CROSS_MOD, p)], 48000.0);
            let xmod = c.xmod * tanh(K_XMOD * TOP_V / (2.0 * VT));
            assert!((xmod - expected).abs() < 2e-3, "CROSS MOD {p}: {xmod}");
        }
    }

    #[test]
    fn vco_2s_sine_at_cross_mod_0_3_raises_vco_1s_mean_frequency_113_5_cents() {
        let fs = 48000.0;
        // VCO-2 a fifth over VCO-1's 220 Hz, unrelated in phase
        let c = controls(
            &[(CROSS_MOD, 0.3), (VCO2_WAVE, 0.0), (VCO2_RANGE, 19.0)],
            fs,
        );
        let table = BlepTable::new();
        let mut voice = Voice::new(&c, 0);
        voice.start(&c, 57, false);
        let samples = 20 * fs as usize;
        let wraps = (0..samples)
            .filter(|_| {
                voice.mixed(&table, &c, 57.0, [0.0; 2], &still(0.0));
                voice.vco1.cem.wrap().is_some()
            })
            .count();
        let raised = cents(wraps as f64 * fs / samples as f64, 220.0);
        assert!((raised - 113.5).abs() < 2.0, "{raised}");
    }

    #[test]
    fn source_mix_trades_vco_1_for_vco_2() {
        let full = controls(&[], 48000.0).levels[0];
        let db = |level: f64| 20.0 * (level / full).log10();
        for (m, expected) in [
            (0.25, [-3.068, -15.386]),
            (0.5, [-7.836, -7.028]),
            (0.75, [-19.006, -2.826]),
        ] {
            let levels = controls(&[(SOURCE_MIX, m)], 48000.0).levels;
            for (level, expected) in levels.into_iter().zip(expected) {
                assert!((db(level) - expected).abs() < 0.1, "{m}: {}", db(level));
            }
        }
        let levels = controls(&[(SOURCE_MIX, 1.0)], 48000.0).levels;
        assert_eq!(levels, [0.0, full]);
    }

    /// The bus's power from `low` to `high` Hz.
    fn band_power(bus: &[f64], fs: f64, low: f64, high: f64) -> f64 {
        let mut input = bus.to_vec();
        let fft = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(input.len());
        let mut spectrum = fft.make_output_vec();
        fft.process(&mut input, &mut spectrum).unwrap();
        let hz = fs / bus.len() as f64;
        let bins = (low / hz) as usize..(high / hz) as usize;
        let count = bins.len() as f64;
        spectrum[bins]
            .iter()
            .map(realfft::num_complex::Complex::norm_sqr)
            .sum::<f64>()
            / count
    }

    #[test]
    fn the_white_and_pink_noise_have_their_rms_and_slopes() {
        for fs in RATES {
            // the networks' levels, less C1's share; the model's draw gave 1.665 and 2.657 V
            for (low, expected_rms, expected_db) in [(false, 1.666, 0.0), (true, 2.614, -18.84)] {
                let mut noise = NoiseBus::new(fs);
                let bus: Vec<f64> = (0..(16.0 * fs) as usize).map(|_| noise.tick(low)).collect();
                let as_f32: Vec<f32> = bus.iter().map(|&x| x as f32).collect();
                let level = rms(&as_f32);
                assert!(
                    (level / expected_rms - 1.0).abs() < 0.02,
                    "{fs} Hz {low}: {level}"
                );
                let db = 10.0
                    * (band_power(&bus, fs, 1000.0, 2000.0) / band_power(&bus, fs, 100.0, 200.0))
                        .log10();
                assert!((db - expected_db).abs() < 1.0, "{fs} Hz {low}: {db} dB");
            }
        }
    }

    /// Samples from the gate's rise to the peak.
    fn attack_samples(rates: &Ir3r01Rates) -> u32 {
        let mut envelope = Ir3r01::default();
        (1..u32::MAX)
            .find(|_| envelope.tick(rates, true) >= 1.0)
            .unwrap()
    }

    #[test]
    fn the_envelopes_take_their_times_sustain_and_attack_from_where_they_stand() {
        for (p, attack, fall) in [
            (0.0, 1.2e-3, 1.2e-3),
            (0.5, 0.084_853, 0.12),
            (1.0, 6.0, 12.0),
        ] {
            assert!(
                (sweep(p, ATTACK_S) / attack - 1.0).abs() < 0.01,
                "attack {p}"
            );
            assert!((sweep(p, FALL_S) / fall - 1.0).abs() < 0.01, "fall {p}");
        }
        for fs in RATES {
            let c = controls(&[(ENV_1 + ATTACK, 0.5), (ENV_1 + SUSTAIN, 0.4)], fs);
            let rates = c.rates(60.0, false)[0];
            let peak = f64::from(attack_samples(&rates)) / fs;
            assert!((peak / 0.084_853 - 1.0).abs() < 0.01, "{fs} Hz: {peak}");
            let mut envelope = Ir3r01::default();
            for _ in 0..(3.0 * fs) as usize {
                envelope.tick(&rates, true);
            }
            assert!((ENV_PEAK_V * envelope.tick(&rates, true) - 4.0).abs() < 1e-6);
            for _ in 0..(0.005 * fs) as usize {
                envelope.tick(&rates, false);
            }
            let standing = envelope.tick(&rates, false);
            assert!((0.01..0.4).contains(&standing), "{standing}");
            assert!(
                envelope.tick(&rates, true) > standing,
                "rising from where it stood"
            );
        }
    }

    #[test]
    fn key_follow_stretches_every_time_by_1_818_at_c0_1_370_at_c2_and_1_at_c5() {
        for (key, expected) in [
            (36.0, 1.818_18),
            (60.0, 1.369_86),
            (96.0, 1.0),
            (108.0, 1.0),
        ] {
            assert!((key_follow(key) - expected).abs() < 1e-4, "{key}");
        }
        let fs = 48000.0;
        let c = controls(&[(ENV_2 + ATTACK, 0.5), (ENV_2 + KEY_FOLLOW, 1.0)], fs);
        let ratio = f64::from(attack_samples(&c.rates(36.0, false)[1]))
            / f64::from(attack_samples(&c.rates(96.0, false)[1]));
        assert!((ratio / 1.818_18 - 1.0).abs() < 0.01, "{ratio}");
        assert_eq!(
            attack_samples(&c.rates(36.0, false)[0]),
            attack_samples(&c.rates(96.0, false)[0]),
            "ENV-1's off"
        );
    }

    #[test]
    fn the_vca_follows_env_2_through_its_converter_and_level_through_ic34a() {
        for (sustain, expected) in [(0.1, -28.488), (0.2, -16.962), (0.5, -6.699)] {
            let db = 20.0 * VCA_GAIN.at(ENV_PEAK_V * sustain).0.log10();
            assert!((db - expected).abs() < 0.1, "SUSTAIN {sustain}: {db}");
        }
        assert_eq!(VCA_GAIN.at(ENV_PEAK_V).0, 1.0);
        let full = vca_scale(SLIDER_V);
        for (level, expected) in [(0.25, -11.512), (0.5, -5.601)] {
            let db = 20.0 * (vca_scale(SLIDER_V * level) / full).log10();
            assert!((db - expected).abs() < 0.1, "LEVEL {level}: {db}");
        }
    }

    /// Para. 18's 3.00 Vpp at TP-6 is the model's, through linear-phase resampling, 1.428 V rms;
    /// `Oversampler`'s phase near 20 kHz raises the square's peaks, so the test takes its RMS.
    #[test]
    fn para_18s_square_on_c2_through_the_open_vcf_is_1_428_v_rms_at_tp_6() {
        for fs in RATES {
            let c = controls(&[(VCO1_WAVE, 3.0)], fs);
            let y = mixed(&c, 60, 0.55);
            let level = rms(&y[(0.3 * fs) as usize..]) * vca_scale(SLIDER_V) * FULL_SCALE_V;
            assert!((level / 1.428 - 1.0).abs() < 0.01, "{fs} Hz: {level}");
        }
    }

    #[test]
    fn a_voice_from_silence_starts_its_dc_removal_settled_on_its_waves() {
        type Filter = &'static [(usize, f32)];
        let fs = 48000.0;
        let cases: [(f32, f32, Filter); 6] = [
            (1.0, 0.0, &[]),
            (2.0, 0.7, &[]),
            (3.0, 0.0, &[]),
            (2.0, 0.7, &[(VCF_CUTOFF, 0.5), (VCF_RES, 0.85)]),
            (
                2.0,
                0.7,
                &[(VCF_CUTOFF, 0.5), (VCF_RES, 0.85), (VCF_SLOPE, 1.0)],
            ),
            (2.0, 0.7, &[(HPF_CUTOFF, 0.5)]),
        ];
        for (wave, pwm, filter) in cases {
            let mut params = vec![(VCO1_WAVE, wave), (PWM, pwm)];
            params.extend_from_slice(filter);
            let c = controls(&params, fs);
            let y = mixed(&c, 57, 1.1);
            let window = (0.1 * fs) as usize;
            let start = mean(&y[..window]);
            let settled = mean(&y[(fs as usize)..(fs as usize) + window]);
            assert!(
                (start - settled).abs() < 0.01,
                "wave {wave}, {filter:?}: {start} against {settled}"
            );
        }
    }

    /// The VCF's tap, pin 7 or pin 15, for `v_in` at `rate`.
    fn vcf_tap(vcf: &mut Ir3109, v_in: f64, corner_hz: f64, res_a: f64, slope_12: bool) -> f64 {
        let v4 = vcf.tick(corner_hz, |v1, v4| first_node(v_in, res_a, v1, v4));
        if slope_12 { vcf.second() } else { v4 }
    }

    /// The VCF's gain in dB from TR19A's source to the tap at 1 mV.
    fn vcf_db(corner_hz: f64, res: f32, slope_12: bool, hz: f64, rate: f64) -> f64 {
        let res_a = RES_MAX_A * slider(res, R_RES);
        let mut vcf = Ir3109::new(STAGE_WEIGHT, rate);
        let len = (rate * (12.0 / hz).max(0.08)) as usize;
        let mut sum = Complex64::new(0.0, 0.0);
        for n in 0..len {
            let phase = TAU * hz * n as f64 / rate;
            let y = vcf_tap(&mut vcf, 1e-3 * phase.sin(), corner_hz, res_a, slope_12);
            if n >= len / 2 {
                sum += y * Complex64::from_polar(1.0, -phase);
            }
        }
        20.0 * (2.0 * sum.norm() / (len - len / 2) as f64 / 1e-3).log10()
    }

    /// The circuit's small-signal transfer function to the tap, in dB.
    fn linear_db(corner_hz: f64, res: f32, slope_12: bool, hz: f64) -> f64 {
        let s = Complex64::new(0.0, TAU * hz);
        let omega = TAU * corner_hz;
        let stage = -omega / (s + omega);
        let first_weight = 1.0 / (R_STAGE * G_FIRST);
        // stage 1's output per ampere into its node
        let first = -(omega / STAGE_WEIGHT) / (s + omega * first_weight / STAGE_WEIGHT) / G_FIRST;
        let g_res = RES_MAX_A * slider(res, R_RES) / (2.0 * VT);
        let v1 = first * (1.0 / R_VCF_IN + g_res * K_RES_PLUS)
            / (1.0 + stage.powi(3) * first * g_res * K_RES_MINUS);
        let taps = if slope_12 { 1 } else { 3 };
        20.0 * (v1 * stage.powi(taps)).norm().log10()
    }

    #[test]
    fn the_vcfs_response_at_1_mv_is_the_linear_function_within_0_1_db_at_both_slopes() {
        for fs in RATES {
            let rate = 4.0 * fs;
            for (corner_hz, ratios) in [
                (100.0, &[0.1, 0.5, 1.0, 2.0, 4.0][..]),
                (1000.0, &[0.1, 0.5, 1.0, 2.0, 4.0]),
                (10e3, &[0.1, 0.5]),
            ] {
                for slope_12 in [false, true] {
                    for res in [0.0, 0.5] {
                        for &ratio in ratios {
                            let hz = corner_hz * ratio;
                            let off = vcf_db(corner_hz, res, slope_12, hz, rate)
                                - linear_db(corner_hz, res, slope_12, hz);
                            assert!(
                                off.abs() < 0.1,
                                "{fs} Hz, corner {corner_hz} × {ratio}, 12 dB {slope_12}, RES {res}: {off}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_pass_band_falls_from_6_9_db_to_17_3_db_toward_self_oscillation() {
        for fs in RATES {
            for (res, expected) in [(0.0, -6.96), (0.5, -14.2), (0.9, -17.3)] {
                let db = vcf_db(1000.0, res, false, 30.0, 4.0 * fs);
                assert!((db - expected).abs() < 0.1, "{fs} Hz, {res}: {db}");
            }
        }
    }

    /// The VCF kicked by a 10 mV step and left alone: the tap's pitch, none below 0.01 Vpp, and
    /// its peak-to-peak, over the last 0.2 s.
    fn oscillation(
        corner_hz: f64,
        res: f32,
        slope_12: bool,
        seconds: f64,
        fs: f64,
    ) -> (Option<f64>, f64) {
        let rate = 4.0 * fs;
        let res_a = RES_MAX_A * slider(res, R_RES);
        let mut vcf = Ir3109::new(STAGE_WEIGHT, rate);
        let y: Vec<f32> = (0..(seconds * rate) as usize)
            .map(|n| {
                let v_in = if n < 10 { 0.0 } else { 0.01 };
                vcf_tap(&mut vcf, v_in, corner_hz, res_a, slope_12) as f32
            })
            .collect();
        let tail = &y[y.len() - (0.2 * rate) as usize..];
        let top = tail.iter().fold(f32::MIN, |a, &b| a.max(b));
        let bottom = tail.iter().fold(f32::MAX, |a, &b| a.min(b));
        let pp = f64::from(top - bottom);
        let hz = (pp >= 0.01).then(|| period_frequency(tail, rate)).flatten();
        (hz, pp)
    }

    #[test]
    fn self_oscillation_starts_at_res_0_9_at_both_slopes_and_silence_stays_silent_below() {
        for fs in RATES {
            for slope_12 in [false, true] {
                for (res, oscillates) in [(0.89, false), (0.91, true)] {
                    let (hz, pp) = oscillation(1000.0, res, slope_12, 1.5, fs);
                    assert_eq!(
                        hz.is_some(),
                        oscillates,
                        "{fs} Hz, 12 dB {slope_12}, {res}: {hz:?}, {pp} Vpp"
                    );
                }
            }
            let mut vcf = Ir3109::new(STAGE_WEIGHT, 4.0 * fs);
            let res_a = RES_MAX_A * slider(0.89, R_RES);
            assert!(
                (0..1000).all(|_| vcf_tap(&mut vcf, 0.0, 1000.0, res_a, false) == 0.0),
                "{fs} Hz: silence in, silence out"
            );
        }
    }

    #[test]
    fn the_adjustments_and_full_res_oscillate_at_their_pitches_and_levels() {
        let corner = |params: &[(usize, f32)], key: f64, env_v: f64| {
            controls(params, 48000.0).corner_hz(key, env_v, 0.0)
        };
        let para_15 = (0.4 + (500.0_f64 / 442.0).log2() / CUTOFF_OCTAVES) as f32;
        // the corner, the self-oscillation and its Vpp at 24 dB and 12 dB
        let cases = [
            (corner(&[(VCF_CUTOFF, 0.0)], 60.0, 0.0), 36.8, None),
            (corner(&[(VCF_CUTOFF, 1.0)], 60.0, 0.0), 18.5e3, None),
            (corner(&[(VCF_CUTOFF, 0.4)], 60.0, 0.0), 442.1, None),
            (
                corner(&[(VCF_CUTOFF, 0.2), (VCF_KEY_FOLLOW, 0.75)], 60.0, 0.0),
                127.6,
                None,
            ),
            (
                corner(&[(VCF_CUTOFF, 0.2), (VCF_KEY_FOLLOW, 0.75)], 84.0, 0.0),
                510.2,
                None,
            ),
            (
                corner(
                    &[(VCF_CUTOFF, para_15), (VCF_ENV_MOD, 1.0)],
                    60.0,
                    ENV_PEAK_V,
                ),
                32.4e3,
                None,
            ),
            (100.0, 89.0, Some([4.95, 9.38])),
            (1000.0, 885.0, Some([4.95, 9.38])),
            (10e3, 8870.0, Some([4.95, 9.38])),
        ];
        for fs in RATES {
            for (corner_hz, pitch, vpp) in cases {
                for (slope_12, vpp) in [false, true].into_iter().zip(vpp.unwrap_or_default()) {
                    let (hz, pp) = oscillation(corner_hz, 1.0, slope_12, 2.0, fs);
                    let hz = hz.expect("oscillates");
                    // the table's rate is 4 × 44100 Hz; at 4 × 48000 Hz the 32.4 kHz ring locks
                    // onto six circuit samples, 32 kHz
                    let tolerance = if pitch > 20e3 { 0.013 } else { 0.01 };
                    assert!(
                        (hz / pitch - 1.0).abs() < tolerance,
                        "{fs} Hz, {corner_hz}: {hz}"
                    );
                    if vpp > 0.0 {
                        assert!(
                            (pp / vpp - 1.0).abs() < 0.03,
                            "{fs} Hz, {corner_hz}: {pp} Vpp"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn key_follow_at_7_5_moves_two_octaves_c2_to_c4_and_env_mod_six_octaves_for_10_v() {
        let c = controls(&[(VCF_KEY_FOLLOW, 0.75), (VCF_ENV_MOD, 1.0)], 48000.0);
        let key_cents = 1200.0 * (c.corner_hz(84.0, 0.0, 0.0) / c.corner_hz(60.0, 0.0, 0.0)).log2();
        assert!((key_cents - 2400.0).abs() < 1.0, "{key_cents}");
        let env = (c.corner_hz(60.0, ENV_PEAK_V, 0.0) / c.corner_hz(60.0, 0.0, 0.0)).log2();
        assert!((env / 6.0 - 1.0).abs() < 0.01, "{env}");
        let env2 = controls(&[(VCF_ENV_MOD, 1.0), (VCF_ENV, 1.0)], 48000.0);
        assert_eq!([c.vcf_env, env2.vcf_env], [0, 1], "the selector");
    }

    #[test]
    fn the_hpf_is_off_below_0_205_then_linear_to_1_khz() {
        let fs = 48000.0;
        let rate = 4.0 * fs;
        for p in [0.0, 0.2] {
            let c = controls(&[(HPF_CUTOFF, p)], fs);
            assert_eq!(c.hpf_hz, 0.0, "{p}");
            let mut hpf = Hpf::default();
            assert_eq!(
                hpf.tick(0.25, c.hpf_hz, rate),
                0.25,
                "{p}: the mix unchanged"
            );
        }
        assert!(controls(&[(HPF_CUTOFF, 0.21)], fs).hpf_hz > 0.0);
        for (p, corner_hz, at_100_db) in [
            (0.25, 53.8, -1.1),
            (0.5, 366.0, -11.6),
            (0.75, 682.4, -16.8),
            (1.0, 1000.0, -20.0),
        ] {
            let hz = controls(&[(HPF_CUTOFF, p)], fs).hpf_hz;
            assert!((hz / corner_hz - 1.0).abs() < 0.01, "{p}: {hz}");
            for fs in RATES {
                let rate = 4.0 * fs;
                let db = |x_hz: f64| {
                    let mut hpf = Hpf::default();
                    let len = (0.5 * rate) as usize;
                    let y: Vec<f32> = (0..len)
                        .map(|n| {
                            hpf.tick(0.5 * (TAU * x_hz * n as f64 / rate).sin(), hz, rate) as f32
                        })
                        .collect();
                    let tail = &y[len / 2..];
                    let top = tail.iter().fold(f32::MIN, |a, &b| a.max(b));
                    let bottom = tail.iter().fold(f32::MAX, |a, &b| a.min(b));
                    20.0 * f64::from(top - bottom).log10()
                };
                let at_corner = db(hz);
                assert!((at_corner + 3.01).abs() < 0.1, "{fs} Hz, {p}: {at_corner}");
                let at_100 = db(100.0);
                assert!((at_100 - at_100_db).abs() < 0.1, "{fs} Hz, {p}: {at_100}");
            }
        }
    }

    #[test]
    fn c7s_saw_at_2_through_a_22_4_khz_corner_at_res_0_8_aliases_at_most_80_db_down() {
        let cutoff = (0.4 + (22.4e3 / F_442_HZ).log2() / CUTOFF_OCTAVES) as f32;
        for fs in RATES {
            let c = controls(
                &[(VCO1_RANGE, 3.0), (VCF_CUTOFF, cutoff), (VCF_RES, 0.8)],
                fs,
            );
            let fundamental = vco1_hz(&c, 96);
            let y = mixed(&c, 96, 0.11 + 65536.0 / fs);
            let alias = alias_db(steady(&y, fs), fundamental, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    /// The samples where the LFO's `wave` jumps up by more than its peak.
    fn jumps(wave: usize, increment: f64, len: usize) -> Vec<usize> {
        let mut lfo = Lfo::new();
        let mut last = lfo.tick(increment, wave);
        (1..len)
            .filter(|_| {
                let x = lfo.tick(increment, wave);
                let up = x - last > LFO_V;
                last = x;
                up
            })
            .collect()
    }

    #[test]
    fn the_lfo_runs_at_0_05_1_414_and_40_hz_and_its_sawtooth_at_twice() {
        for fs in RATES {
            for (p, expected) in [
                (0.0, 0.05_f64),
                (0.5, std::f64::consts::SQRT_2),
                (1.0, 40.0),
            ] {
                let increment = sweep(p, LFO_HZ) / fs;
                let len = (fs * (2.2 / expected).max(4.0)) as usize;
                for (wave, times) in [(2, 1.0), (1, 2.0)] {
                    let jumps = jumps(wave, increment, len);
                    let span = (jumps[jumps.len() - 1] - jumps[0]) as f64;
                    let hz = (jumps.len() - 1) as f64 * fs / span;
                    assert!(
                        (hz / (times * expected) - 1.0).abs() < 1e-3,
                        "{fs} Hz, RATE {p}, wave {wave}: {hz}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_lfo_sine_peaks_at_5_v_with_its_third_harmonic_at_minus_33_8_db_and_no_even_ones() {
        for fs in RATES {
            let n = fs as usize;
            let mut lfo = Lfo::new();
            let sine: Vec<f64> = (0..n).map(|_| lfo.tick(40.0 / fs, 0)).collect();
            let peak = sine.iter().fold(0.0_f64, |a, &b| a.max(b.abs()));
            assert!((peak - LFO_V).abs() < 0.01, "{fs} Hz: {peak}");
            let mut input: Vec<f64> = (sine.iter().enumerate())
                .map(|(i, x)| x * (0.5 - 0.5 * (TAU * i as f64 / n as f64).cos()))
                .collect();
            let fft = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(n);
            let mut spectrum = fft.make_output_vec();
            fft.process(&mut input, &mut spectrum).unwrap();
            let harmonic = |m: usize| {
                (spectrum[40 * m - 2..=40 * m + 2].iter()).fold(0.0_f64, |a, b| a.max(b.norm()))
            };
            let db = |m: usize| 20.0 * (harmonic(m) / harmonic(1)).log10();
            assert!((db(3) + 33.76).abs() < 1.0, "{fs} Hz: {}", db(3));
            for m in [2, 4, 6] {
                assert!(db(m) < -100.0, "{fs} Hz, harmonic {m}: {}", db(m));
            }
        }
    }

    #[test]
    fn the_delay_is_full_in_4_s_at_10_and_only_a_key_with_none_held_restarts_it() {
        for fs in RATES {
            let state = state(&[(LFO_WAVE, 2.0), (LFO_DELAY, 1.0)]);
            let mut rinaldo = Rinaldo::new(&state, fs, BLOCK);
            // the square's level
            let level = |rinaldo: &mut Rinaldo| rinaldo.instrument.tick().lfo_v.abs() / LFO_V;
            assert!(
                (0..fs as usize).all(|_| level(&mut rinaldo) == 0.0),
                "{fs} Hz: no LFO before the first key"
            );
            rinaldo.event(0, note(60, 100));
            let levels: Vec<f64> = (0..(4.1 * fs) as usize)
                .map(|_| level(&mut rinaldo))
                .collect();
            for (share, expected) in [(0.01, 0.281_565), (0.5, 2.138_889), (1.0 - 1e-9, 4.0)] {
                let at = levels.iter().position(|&x| x >= share).unwrap() as f64 / fs;
                assert!(
                    (at / expected - 1.0).abs() < 0.01,
                    "{fs} Hz, {share}: {at} s"
                );
            }
            rinaldo.event(0, note(62, 100));
            assert!(
                level(&mut rinaldo) > 0.999,
                "{fs} Hz: a key with another held"
            );
            rinaldo.event(0, note_off(60));
            rinaldo.event(0, note_off(62));
            assert!(level(&mut rinaldo) > 0.999, "{fs} Hz: a release leaves it");
            rinaldo.event(0, note(64, 100));
            assert_eq!(level(&mut rinaldo), 0.0, "{fs} Hz: a key with none held");
        }
    }

    #[test]
    fn the_lfo_depths_the_level_line_and_the_bender_reach_their_points() {
        let performance =
            |params: &[(usize, f32)]| Performance::new(&state(params).params, 48000.0);
        let at_peak = |depth: f64, k: f64| depth * tanh(k * LFO_V / (2.0 * VT));
        for (p, expected) in [(0.25, 0.122_713), (0.5, 0.412_001), (1.0, 1.0)] {
            let octaves = at_peak(performance(&[(VCO_LFO_MOD, p)]).vco_lfo, K_VCO_LFO);
            assert!(
                (octaves / expected - 1.0).abs() < 1e-3,
                "VCO LFO MOD {p}: {octaves}"
            );
        }
        for (p, expected) in [(0.5, 1.586_512), (1.0, 3.825)] {
            let octaves = at_peak(performance(&[(VCF_LFO_MOD, p)]).vcf_lfo, K_VCF_LFO);
            assert!(
                (octaves / expected - 1.0).abs() < 1e-3,
                "VCF LFO MOD {p}: {octaves}"
            );
        }
        let full = performance(&[(LFO_MOD_VCO, 1.0), (LFO_MOD_VCF, 1.0)]);
        let vco = at_peak(full.send_vco, K_SEND);
        let vcf = at_peak(full.send_vcf, K_SEND);
        assert!(
            (vco / 0.837_698 - 1.0).abs() < 1e-3,
            "the pad's VCO depth {vco}"
        );
        assert!(
            (vcf / 3.304_674 - 1.0).abs() < 1e-3,
            "the pad's VCF depth {vcf}"
        );
        let off = performance(&[
            (LFO_MOD_VCO, 1.0),
            (LFO_MOD_VCO_ON, 0.0),
            (LFO_MOD_VCF, 1.0),
            (LFO_MOD_VCF_ON, 0.0),
        ]);
        assert_eq!([off.send_vco, off.send_vcf], [0.0; 2], "switched off");
        // VCA LFO MOD 1, 2, 3 at LEVEL 10, the LFO at -5, 0, +5 V: the line over 5 V, the VCA's dB
        for (position, line, db) in [
            (1.0, [0.808_950, 0.914_802, 1.020_654], [-1.7, -0.7, 0.2]),
            (2.0, [0.564_878, 0.805_959, 1.047_040], [-4.6, -1.7, 0.3]),
            (3.0, [0.182_778, 0.635_563, 1.088_348], [-14.2, -3.6, 0.6]),
        ] {
            let p = performance(&[(VCA_LFO_MOD, position)]);
            for ((lfo_v, line), db) in [-LFO_V, 0.0, LFO_V].into_iter().zip(line).zip(db) {
                let line_v = p.level_line_v(lfo_v);
                assert!(
                    (line_v / SLIDER_V - line).abs() < 1e-3,
                    "{position}, {lfo_v}"
                );
                let gain = 20.0 * (vca_scale(line_v) / vca_scale(SLIDER_V)).log10();
                assert!((gain - db).abs() < 0.06, "{position}, {lfo_v}: {gain} dB");
            }
        }
        assert_eq!(
            performance(&[]).level_line_v(LFO_V),
            SLIDER_V,
            "VCA LFO MOD 0"
        );
        let bender = performance(&[(BENDER_VCO, 1.0), (BENDER_VCF, 1.0)]);
        assert_eq!(bender.bend_vco, [1.0; 2], "an octave at VCO BEND 10");
        assert!(
            (bender.bend_vcf / 1.004_168 - 1.0).abs() < 1e-3,
            "{}",
            bender.bend_vcf
        );
        let one = performance(&[(BENDER_VCO, 0.5), (BENDER_VCO_ON[0], 0.0)]);
        assert_eq!(one.bend_vco, [0.0, 0.5], "VCO-2 alone at 5");
    }

    #[test]
    fn rise_time_charges_the_pad_at_7_3_172_and_1107_ms_and_its_release_ends_within_2_ms() {
        for fs in RATES {
            for (p, tau_ms) in [(0.0, 7.26), (0.5, 172.26), (1.0, 1107.26)] {
                let mut instrument = Instrument::new(state(&[(RISE_TIME, p)]).params, fs);
                instrument.pressed = true;
                let samples = (1..u32::MAX)
                    .find(|_| {
                        instrument.tick();
                        instrument.tail >= 1.0 - (-1.0_f64).exp()
                    })
                    .unwrap();
                let ms = 1000.0 * f64::from(samples) / fs;
                assert!((ms / tau_ms - 1.0).abs() < 0.01, "{fs} Hz, {p}: {ms} ms");
                for _ in 0..(4.0 * fs * tau_ms / 1000.0) as usize {
                    instrument.tick();
                }
                let full = instrument.tail;
                instrument.pressed = false;
                for _ in 0..(0.002 * fs) as usize {
                    instrument.tick();
                }
                assert!(instrument.tail < 0.01 * full, "{fs} Hz, {p}: released");
            }
        }
    }

    #[test]
    fn the_bender_at_vco_bend_10_bends_an_octave_on_the_vcos_switched_to_it() {
        let low = [(
            0,
            EventKind::Midi(Midi::PitchBend {
                channel: 0,
                value: 0,
            }),
        )];
        for fs in RATES {
            let cases: [(&[(usize, f32)], f64); 3] = [
                (&[(BENDER_VCO, 1.0)], 220.0),
                (
                    &[(BENDER_VCO, 1.0), (BENDER_VCO_ON[1], 0.0), VCO2_ALONE],
                    440.0,
                ),
                (&[(BENDER_VCO, 0.5), VCO2_ALONE], 440.0 * 0.5_f64.sqrt()),
            ];
            for (params, expected) in cases {
                let mut rinaldo = Rinaldo::new(&state(params), fs, BLOCK);
                let events = [low[0], (0, note(69, 100))];
                let y = process(&mut rinaldo, (4.2 * fs) as usize, BLOCK, &events);
                let off = cents(saw_hz(steady(&y, fs), fs), expected);
                assert!(off.abs() < 0.1, "{fs} Hz, {params:?}: {off}");
            }
        }
    }

    #[test]
    fn portamento_slews_an_octave_in_0_42_20_4_and_1000_ms_from_each_voices_last_key() {
        let glide = |p: f32, fs: f64| {
            let params = state(&[(PORTAMENTO, p), (PORTAMENTO_ON, 1.0)]).params;
            Performance::new(&params, fs).glide_step
        };
        for fs in RATES {
            for (p, expected) in [(0.0, 0.417_235e-3), (0.5, 20.426_33e-3), (1.0, 1.0)] {
                let octave_s = 12.0 / (glide(p, fs) * fs);
                assert!(
                    (octave_s / expected - 1.0).abs() < 0.01,
                    "{fs} Hz, {p}: {octave_s}"
                );
            }
            let step = glide(0.5, fs);
            let c = controls(&[], fs);
            let mut voice = Voice::new(&c, 0);
            voice.start(&c, 48, false);
            assert_eq!(
                voice.glide(&c, step),
                48.0,
                "a voice's first note does not slide"
            );
            voice.start(&c, 60, false);
            let octave = (1..usize::MAX)
                .find(|_| voice.glide(&c, step) >= 60.0)
                .unwrap();
            voice.start(&c, 84, false);
            let k = octave / 2;
            let glided: Vec<f64> = (0..k).map(|_| voice.glide(&c, step)).collect();
            assert!(
                (glided[k - 1] - (60.0 + k as f64 * step)).abs() < 1e-9,
                "a constant rate"
            );
            let two = k
                + (1..usize::MAX)
                    .find(|_| voice.glide(&c, step) >= 84.0)
                    .unwrap();
            let ratio = two as f64 / octave as f64;
            assert!(
                (ratio / 2.0 - 1.0).abs() < 0.01,
                "{fs} Hz: two octaves {ratio}"
            );
        }
        let fs = 48000.0;
        let mut instrument =
            Instrument::new(state(&[(PORTAMENTO, 1.0), (PORTAMENTO_ON, 1.0)]).params, fs);
        assert!(instrument.tick().glide_step.is_finite());
        instrument.glide_defeated = true;
        assert_eq!(
            instrument.tick().glide_step,
            f64::INFINITY,
            "the pedal down: no slide"
        );
        let off = Instrument::new(state(&[(PORTAMENTO, 1.0)]).params, fs).tick();
        assert_eq!(off.glide_step, f64::INFINITY, "the switch off");
    }

    #[test]
    fn both_key_follows_take_the_glided_key() {
        let fs = 48000.0;
        let c = controls(&[(ENV_1 + KEY_FOLLOW, 1.0), (ENV_2 + KEY_FOLLOW, 1.0)], fs);
        let mut voice = Voice::new(&c, 0);
        voice.start(&c, 36, false);
        voice.start(&c, 96, false);
        assert_eq!(
            voice.rates,
            c.rates(36.0, false),
            "the start's key is where it glides from"
        );
        let step = 12.0 / (0.1 * fs);
        let key = (0..1000).map(|_| voice.glide(&c, step)).last().unwrap();
        assert!((key - (36.0 + 1000.0 * step)).abs() < 1e-9, "{key}");
        assert_eq!(voice.rates, c.rates(key, false));
        assert_ne!(voice.rates, c.rates(96.0, false));
    }

    /// Para. 23: VCO-1's square on C4, CUTOFF 10, RES 0, the LFO's square at VCF LFO MOD 10 trims
    /// the low half's peak-to-peak at TP-6 to half the high half's. The model's 0.5 is through
    /// linear-phase resampling, 0.400 in RMS; `Oversampler`'s phase near 20 kHz raises the open
    /// half's peaks, so the test takes the RMS, as para. 18's.
    #[test]
    fn para_23s_vcf_lfo_mod_at_10_gives_the_low_half_0_400_of_the_high_halfs_rms() {
        for fs in RATES {
            let c = controls(&[(VCO1_WAVE, 3.0)], fs);
            let depth = Performance::new(&state(&[(VCF_LFO_MOD, 1.0)]).params, fs).vcf_lfo;
            let level = |lfo_v: f64| {
                let s = Shared {
                    cutoff_octaves: depth * tanh(K_VCF_LFO * lfo_v / (2.0 * VT)),
                    ..still(0.0)
                };
                let table = BlepTable::new();
                let mut voice = Voice::new(&c, 0);
                voice.start(&c, 84, false);
                let y: Vec<f32> = (0..(0.3 * fs) as usize)
                    .map(|_| voice.mixed(&table, &c, 84.0, [0.0; 2], &s) as f32)
                    .collect();
                rms(&y[(0.15 * fs) as usize..])
            };
            let ratio = level(-LFO_V) / level(LFO_V);
            assert!((ratio / 0.400_2 - 1.0).abs() < 0.01, "{fs} Hz: {ratio}");
        }
    }

    /// The cues a key pressed gives.
    fn press(assigner: &mut Assigner, key: u8) -> Vec<(usize, Gate)> {
        let mut cues = Vec::new();
        assigner.press(key, &mut |voice, gate| cues.push((voice, gate)));
        cues
    }

    /// The voices a key takes.
    fn pressed(assigner: &mut Assigner, key: u8) -> Vec<usize> {
        (press(assigner, key).into_iter())
            .filter(|(_, gate)| matches!(gate, Gate::On { .. }))
            .map(|(voice, _)| voice)
            .collect()
    }

    /// The cues a key released gives.
    fn released(assigner: &mut Assigner, key: u8) -> Vec<(usize, Gate)> {
        let mut cues = Vec::new();
        assigner.release(key, &mut |voice, gate| cues.push((voice, gate)));
        cues
    }

    fn release(assigner: &mut Assigner, key: u8) -> Vec<usize> {
        (released(assigner, key).into_iter())
            .map(|(voice, gate)| {
                assert_eq!(gate, Gate::Off);
                voice
            })
            .collect()
    }

    const fn on(key: u8, retrigger: bool) -> Gate {
        Gate::On { key, retrigger }
    }

    #[test]
    fn poly_1_takes_free_voices_in_the_order_played_and_steals_none() {
        let mut v = Assigner::new(Mode::Poly1);
        let voices: Vec<_> = (60..68).map(|key| pressed(&mut v, key)).collect();
        assert_eq!(
            voices,
            (0..8).map(|voice| vec![voice]).collect::<Vec<_>>(),
            "eight keys take A-H in order"
        );
        assert_eq!(
            pressed(&mut v, 70),
            [],
            "a ninth key with eight held does not sound"
        );
        release(&mut v, 62);
        release(&mut v, 60);
        assert_eq!(
            pressed(&mut v, 71),
            [0],
            "the order played: key 60 before key 62"
        );
        assert_eq!(pressed(&mut v, 72), [2], "then key 62");
        assert_eq!(
            pressed(&mut v, 71),
            [],
            "a held key struck again takes no second voice"
        );
        release(&mut v, 61);
        release(&mut v, 63);
        assert_eq!(
            pressed(&mut v, 63),
            [3],
            "a key struck again takes its own voice"
        );
    }

    #[test]
    fn poly_2_cuts_the_free_voices_that_sounded_but_not_the_last_chord() {
        let mut v = Assigner::new(Mode::Poly2);
        assert_eq!(press(&mut v, 60), [(0, on(60, false))]);
        assert_eq!(press(&mut v, 64), [(1, on(64, false))], "A is held");
        release(&mut v, 60);
        release(&mut v, 64);
        assert_eq!(
            press(&mut v, 67),
            [(0, Gate::Cut), (1, Gate::Cut), (2, on(67, false))],
            "a new key on the unused voice C cuts the releases of A and B"
        );
    }

    #[test]
    fn unison_shares_the_eight_voices_among_the_keys_held() {
        let mut v = Assigner::new(Mode::Unison);
        assert_eq!(pressed(&mut v, 48), (0..8).collect::<Vec<_>>(), "one key");
        assert_eq!(
            press(&mut v, 55),
            [7, 6, 5, 4].map(|voice| (voice, on(55, true))),
            "a second key takes four, the latest first, retriggered"
        );
        assert_eq!(pressed(&mut v, 60).len(), 2, "three keys share 3, 3, 2");
        let count = |v: &Assigner, key: u8| v.keys.iter().filter(|&&k| k == Some(key)).count();
        assert_eq!(
            [48, 55, 60].map(|key| count(&v, key)),
            [3, 3, 2],
            "the earlier keys keep the odd voices"
        );
        release(&mut v, 55);
        assert_eq!(pressed(&mut v, 62).len(), 2);
        assert_eq!(
            v.held.iter().filter(|&&held| !held).count(),
            1,
            "a new key takes free voices up to its share, 2 of 3"
        );
        for key in 63..68 {
            pressed(&mut v, key);
        }
        assert_eq!(pressed(&mut v, 68), [], "a ninth key does not sound");
        let mut keys: Vec<u8> = v.keys.iter().map(|key| key.unwrap()).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [48, 60, 62, 63, 64, 65, 66, 67],
            "eight keys a voice each"
        );
    }

    #[test]
    fn solo_sounds_the_lowest_key_held_on_voice_a_single_triggered() {
        let mut v = Assigner::new(Mode::Solo);
        assert_eq!(press(&mut v, 60), [(0, on(60, false))]);
        assert_eq!(press(&mut v, 55), [(0, on(55, false))], "the lower key");
        assert_eq!(press(&mut v, 67), [(0, on(55, false))], "still the lowest");
        assert_eq!(
            released(&mut v, 55),
            [(0, on(60, false))],
            "falls back to the lowest still held, the gate up"
        );
        assert_eq!(released(&mut v, 60), [(0, on(67, false))]);
        assert_eq!(released(&mut v, 67), [(0, Gate::Off)], "all keys up");
        assert!(!v.held[0]);
    }

    #[test]
    fn the_hold_pedal_sustains_released_keys_and_gives_them_up_in_the_order_played() {
        let mut v = Assigner::new(Mode::Poly1);
        let mut off = Vec::new();
        v.set_pedal(true, &mut |voice, _| off.push(voice));
        for key in 60..66 {
            pressed(&mut v, key);
        }
        assert_eq!(release(&mut v, 61), [] as [usize; 0], "held by the pedal");
        assert_eq!(release(&mut v, 60), [] as [usize; 0]);
        assert_eq!(
            pressed(&mut v, 70),
            [6],
            "a free voice before a sustained one"
        );
        assert_eq!(pressed(&mut v, 71), [7]);
        assert_eq!(
            press(&mut v, 72),
            [(0, on(72, true))],
            "then the earliest sustained, retriggered"
        );
        assert_eq!(pressed(&mut v, 61), [1], "a key's own sustained voice");
        release(&mut v, 62);
        v.set_pedal(false, &mut |voice, _| off.push(voice));
        assert_eq!(off, [2], "the pedal up releases what it held");
    }

    #[test]
    fn poly_2s_cut_release_ends_below_1_mv_within_2_ms_of_the_next_key() {
        let _guard = DenormalGuard::new();
        for fs in RATES {
            for release in [0.6, 1.0] {
                for (mode, cut) in [(3.0, true), (2.0, false)] {
                    let mut rinaldo = Rinaldo::new(
                        &state(&[
                            (ENV_2 + ATTACK, 0.0),
                            (ENV_2 + DECAY, 0.5),
                            (ENV_2 + SUSTAIN, 0.7),
                            (ENV_2 + RELEASE, release),
                            (ASSIGN_MODE, mode),
                        ]),
                        fs,
                        BLOCK,
                    );
                    let next = (0.5 * fs) as usize;
                    let events = [
                        (0, note(60, 100)),
                        ((0.3 * fs) as usize, note_off(60)),
                        (next, note(64, 100)),
                    ];
                    process(&mut rinaldo, next + (0.002 * fs) as usize, BLOCK, &events);
                    let a = &group_mut(&mut rinaldo.groups[0]).voices[0];
                    assert_eq!(a.sounding, !cut, "{fs} Hz, RELEASE {release}, mode {mode}");
                }
            }
        }
    }

    #[test]
    fn a_ninth_note_is_not_heard_and_a_released_voice_ends_at_exactly_zero() {
        let _guard = DenormalGuard::new();
        for fs in RATES {
            let mut rinaldo = Rinaldo::new(&state(&[]), fs, BLOCK);
            let off = (0.2 * fs) as usize;
            let mut events: Vec<_> = (60..69).map(|key| (0, note(key, 100))).collect();
            events.extend((60..69).map(|key| (off, note_off(key))));
            let y = process(&mut rinaldo, off + (0.5 * fs) as usize, BLOCK, &events);
            let silent = silent_from(&y).expect("silent at the end");
            assert!(silent > off, "{fs} Hz: {silent}");
            assert!(silent < off + (0.2 * fs) as usize, "{fs} Hz: {silent}");
            let groups = rinaldo.groups.iter_mut().map(group_mut);
            let keys: Vec<u8> = groups
                .flat_map(|group| group.voices.iter().map(|voice| voice.key))
                .collect();
            assert_eq!(keys, (60..68).collect::<Vec<_>>(), "key 68 took no voice");
        }
    }

    #[test]
    fn no_nan_with_every_control_at_its_ends_and_every_assign_mode_under_nine_keys() {
        for fs in RATES {
            let top = controls(&[(VCF_CUTOFF, 1.0), (VCF_ENV_MOD, 1.0)], fs);
            assert!(
                top.corner_hz(60.0, ENV_PEAK_V, 0.0) > 0.3 * 4.0 * fs,
                "the corner at its ceiling"
            );
            let mut rinaldo = Rinaldo::new(&state(&[]), fs, 64);
            let mut events: Vec<(usize, EventKind)> = [0, 12, 127, 36, 96, 60, 72, 84, 48]
                .iter()
                .enumerate()
                .map(|(i, &key)| (i, note(key, 100)))
                .collect();
            for block in 0..400 {
                let end = f32::from(u8::from(block % 2 == 0));
                for (index, desc) in RINALDO.params.iter().enumerate() {
                    if index == ASSIGN_MODE {
                        continue;
                    }
                    let index = u16::try_from(index).unwrap();
                    let value = desc.min + end * (desc.max - desc.min);
                    events.push((block * 64, EventKind::Param { index, value }));
                }
            }
            for block in (0..400).step_by(50) {
                let index = u16::try_from(ASSIGN_MODE).unwrap();
                let value = (block / 50 % 4) as f32;
                events.push((block * 64, EventKind::Param { index, value }));
                events.extend([60, 48, 72, 36].map(|key| (block * 64 + 1, note(key, 100))));
            }
            for block in (0..400).step_by(3) {
                let up = block % 2 == 0;
                let value = u8::from(up) * 127;
                events.extend([
                    (block * 64, midi(1, value)),
                    (block * 64, midi(65, value)),
                    (
                        block * 64,
                        EventKind::Midi(Midi::PitchBend {
                            channel: 0,
                            value: if up { 16383 } else { 0 },
                        }),
                    ),
                ]);
            }
            events.push((300 * 64, note_off(127)));
            let y = process(&mut rinaldo, 400 * 64, 64, &events);
            assert!(
                y.iter().all(|x| x.is_finite() && (x.abs() < 15.8)),
                "{fs} Hz"
            );
            assert!(y.iter().any(|&x| x != 0.0), "{fs} Hz: sounding");
        }
    }

    #[test]
    fn compu_tune_leaves_each_vco_within_half_a_dac_step_and_its_pitch_at_the_formula_plus_it() {
        let c = controls(&[], 48000.0);
        let mut worst: f64 = 0.0;
        for (voice, scales) in TUNE_SCALE.iter().enumerate() {
            for (vco, &scale) in scales.iter().enumerate() {
                for kn in 0..=108 {
                    let residual = tune_residual(1.0 + f64::from(kn) / 12.0, voice, vco);
                    assert!(
                        residual.abs() <= 0.5 * DAC_LSB * scale,
                        "{voice} {vco} Kn{kn}"
                    );
                    worst = worst.max(1200.0 * residual.abs());
                }
            }
        }
        assert!((worst - 0.368).abs() < 0.001, "the model's worst: {worst}");
        let at_c4 = [
            [0.043, -0.248],
            [-0.088, 0.335],
            [-0.205, -0.025],
            [0.181, -0.123],
            [0.001, -0.253],
            [-0.017, -0.011],
            [-0.153, 0.344],
            [0.268, -0.012],
        ];
        for (voice, expected) in at_c4.iter().enumerate() {
            let tuning = c.tuning(voice, 60).map(|octaves| 1200.0 * octaves);
            for (cents, expected) in tuning.iter().zip(expected) {
                assert!((cents - expected).abs() < 0.0005, "{voice}: {tuning:?}");
            }
        }
        for fs in RATES {
            for master in [0.0, 1.0] {
                let c1 = controls(&[(MASTER_TUNE, master)], fs);
                let c2 = controls(&[(MASTER_TUNE, master), VCO2_ALONE], fs);
                for voice in 0..VOICES {
                    for (vco, c) in [&c1, &c2].into_iter().enumerate() {
                        let y = mixed_on(c, voice, 69, 2.1);
                        let kcv = [c.kcv1(69.0), c.dac2(69.0)][vco];
                        let residual = tune_residual(kcv, voice, vco);
                        let expected = 440.0 * (residual + master_tune_octaves(master)).exp2();
                        let off = cents(saw_hz(steady(&y, fs), fs), expected);
                        assert!(off.abs() < 0.01, "{fs} Hz, {voice} {vco} {master}: {off}");
                    }
                }
            }
        }
    }

    #[test]
    fn master_tune_spans_50_cents_either_way_from_440_hz_and_no_preset_holds_it() {
        for (p, expected) in [(0.0, -50.0), (0.5, 0.0), (1.0, 50.0)] {
            let cents = 1200.0 * master_tune_octaves(p);
            assert!((cents - expected).abs() < 1e-12, "{p}: {cents}");
        }
        let state = RinaldoState::default();
        assert_eq!(state.module_controls(), ["master-tune"]);
        assert_eq!(state.params[MASTER_TUNE], 0.5);
    }

    #[test]
    fn unisons_level_at_two_and_four_keys_is_the_models_against_one() {
        let level = |keys: &[u8], fs: f64| {
            let params = [
                (ASSIGN_MODE, 1.0),
                (ENV_2 + ATTACK, 0.0),
                (ENV_2 + DECAY, 0.5),
                (ENV_2 + SUSTAIN, 1.0),
            ];
            let mut rinaldo = Rinaldo::new(&state(&params), fs, BLOCK);
            let events: Vec<_> = keys.iter().map(|&key| (0, note(key, 100))).collect();
            let y = process(&mut rinaldo, (1.5 * fs) as usize, BLOCK, &events);
            rms(&y[(0.2 * fs) as usize..])
        };
        for fs in RATES {
            let one = level(&[48], fs);
            for (keys, expected) in [(&[48, 55][..], -1.5), (&[48, 55, 60, 64][..], 0.0)] {
                let db = 20.0 * (level(keys, fs) / one).log10();
                assert!((db - expected).abs() < 0.5, "{fs} Hz, {keys:?}: {db}");
            }
        }
    }

    #[test]
    fn the_bender_and_the_touch_pad_controls_set_what_midi_sets() {
        let fs = 48000.0;
        let mut rinaldo = Rinaldo::new(&state(&[(BENDER, -0.5), (TOUCH_PAD, 1.0)]), fs, BLOCK);
        assert_eq!(
            (rinaldo.instrument.bend, rinaldo.instrument.pressed),
            (-0.5, true)
        );
        let param = |index: usize, value: f32| EventKind::Param {
            index: u16::try_from(index).unwrap(),
            value,
        };
        let bend = EventKind::Midi(Midi::PitchBend {
            channel: 0,
            value: 12288,
        });
        process(&mut rinaldo, BLOCK, BLOCK, &[(0, bend), (0, midi(1, 0))]);
        assert_eq!(
            (rinaldo.instrument.bend, rinaldo.instrument.pressed),
            (0.5, false)
        );
        let events = [(0, param(BENDER, 1.0)), (0, param(TOUCH_PAD, 1.0))];
        process(&mut rinaldo, BLOCK, BLOCK, &events);
        assert_eq!(
            (rinaldo.instrument.bend, rinaldo.instrument.pressed),
            (1.0, true)
        );
    }

    #[test]
    fn vco_2s_range_moves_in_half_steps_and_every_other_control_is_continuous() {
        for (index, desc) in RINALDO.params.iter().enumerate() {
            match index {
                VCO2_RANGE => assert!(matches!(desc.steps, Steps::Count(37))),
                _ if desc.unit.is_none() => {
                    assert!(matches!(desc.steps, Steps::Labels(_) | Steps::Count(2)));
                }
                _ => assert!(matches!(desc.steps, Steps::Continuous), "{}", desc.id),
            }
        }
        let range = |p: f32| controls(&[(VCO2_RANGE, p)], 48000.0).vco2_octaves;
        assert_eq!(range(7.3), range(7.3 + 1e-4), "within a half step");
        assert_eq!(range(7.3), 7.0 / 12.0);
        let fine = |p: f32| controls(&[(VCO2_FINE, p)], 48000.0).fine_octaves;
        assert_ne!(fine(0.3), fine(0.3 + 1e-4));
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
        let state = state(&[(VCO2_WAVE, 3.0), (SOURCE_MIX, 0.5)]);
        remote.add_node(
            NodeId(0),
            &RINALDO,
            Box::new(Rinaldo::new(&state, 48000.0, BLOCK)),
        );
        let mut master = Vec::new();
        for block in 0..blocks {
            match block {
                1 => (60..68).for_each(|key| {
                    remote.send(Command::Midi {
                        node: NodeId(0),
                        midi: note_midi(key, 100),
                    });
                }),
                50 => (60..68).for_each(|key| {
                    remote.send(Command::Midi {
                        node: NodeId(0),
                        midi: note_midi(key, 0),
                    });
                }),
                _ => {}
            }
            let mut out = vec![vec![0.0; BLOCK]; 2];
            let mut slices: Vec<&mut [f32]> = out.iter_mut().map(Vec::as_mut_slice).collect();
            engine.process(&[], &mut slices, BLOCK, Instant::now());
            master.extend(out.concat());
        }
        master
    }

    fn midi(controller: u8, value: u8) -> EventKind {
        EventKind::Midi(Midi::Control {
            channel: 0,
            controller,
            value,
        })
    }

    fn note_midi(key: u8, velocity: u8) -> Midi {
        Midi::NoteOn {
            channel: 0,
            key,
            velocity,
        }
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
