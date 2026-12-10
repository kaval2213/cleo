//! Clorinda: an 8-voice polyphonic synthesizer whose voice is a circuit model: two CEM3340s running
//! free, the second restarted by the first and raised by the filter envelope through a diode, each
//! filter's input node of resistors with one pink noise for the instrument, a CEM3320 at four
//! poles or one wired as a two-pole state variable, two CEM3310 envelopes and a CA3080 VCA a
//! voice; each voice panned, VOLUME on their sum. One LFO with its S/H, the Modulation Panel's
//! LFO and the two levers modulate every voice; each voice glides from its own last key. Voices
//! are given in rotation, a key struck again on the next voice too. The voices render in two groups of
//! four. The cited parts are the service manual's (third edition: the voice card 1520C, the upper
//! control board 1517C, the lower control board 1516C, the mother board 1519C) and the owner's
//! manual's.

use crate::circuit::{LowestKey, OVERSAMPLE_LOG2, Oversampled, Table, VT_25C, grounded_emitter};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::{
    BlepTable, CEM3310_PEAK_V, CORNER_LIMIT, Cem3310, Cem3310Rates, Cem3320, Cem3320Parts, Cem3340,
    Cem3340Out, Hiss, Noise, buffer, cell_floor, nodal, time,
};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit, VoiceGroup,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{FRAC_PI_4, LN_2, PI, TAU};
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

/// A rate knob shown as its segment's time constant.
const fn rate(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        unit: Some(Unit::Ms),
        shown: Some(|p| (1000.0 * envelope_tau_s(f64::from(p))) as f32),
        ..position(id, name, default)
    }
}

/// A FREQUENCY knob in half steps from OSC 1's middle, `steps` of them.
const fn frequency(
    id: &'static str,
    name: &'static str,
    min: f32,
    max: f32,
    steps: u16,
) -> ParamDesc {
    ParamDesc {
        min,
        max,
        default: 0.0,
        steps: Steps::Count(steps),
        unit: Some(Unit::Semitones),
        ..position(id, name, 0.0)
    }
}

/// Voice `voice`'s pan trim, −1 left to 1 right, from the factory's.
const fn pan(id: &'static str, name: &'static str, voice: usize) -> ParamDesc {
    ParamDesc {
        min: -1.0,
        unit: Some(Unit::Pan),
        shown: Some(|p| 100.0 * p),
        ..position(id, name, PAN0[voice] as f32)
    }
}

/// OSC 1 FREQUENCY's five positions, named as on the machine's panel.
const OSC1_OCTAVES: &[&str] = &[
    "clorinda-octave-0",
    "clorinda-octave-1",
    "clorinda-octave-2",
    "clorinda-octave-3",
    "clorinda-octave-4",
];
const WAVES: &[&str] = &["clorinda-wave-saw", "clorinda-wave-pulse"];
const LFO_WAVES: &[&str] = &[
    "clorinda-lfo-sine",
    "clorinda-lfo-square",
    "clorinda-lfo-sample-hold",
];
const PANEL_WAVES: &[&str] = &[
    "clorinda-panel-triangle",
    "clorinda-panel-saw",
    "clorinda-panel-square",
];

pub(crate) static CLORINDA: ModuleType = ModuleType {
    id: "clorinda",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        ParamDesc {
            steps: Steps::Labels(OSC1_OCTAVES),
            unit: None,
            ..frequency(
                "osc-1-frequency",
                "clorinda-osc-1-frequency",
                -24.0,
                24.0,
                5,
            )
        },
        switch("osc-1-wave", "clorinda-osc-1-wave", WAVES, 0.0),
        position("pulse-width", "clorinda-pulse-width", 0.0),
        button("sync", "clorinda-sync", 0.0),
        button("f-env", "clorinda-f-env", 0.0),
        frequency(
            "osc-2-frequency",
            "clorinda-osc-2-frequency",
            -24.0,
            36.0,
            61,
        ),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * detune_octaves(f64::from(p))) as f32),
            ..position("osc-2-detune", "clorinda-osc-2-detune", 0.5)
        },
        switch("osc-2-wave", "clorinda-osc-2-wave", WAVES, 0.0),
        button("filter-osc-1", "clorinda-filter-osc-1", 1.0),
        button("filter-osc-2-half", "clorinda-filter-osc-2-half", 0.0),
        button("filter-osc-2-full", "clorinda-filter-osc-2-full", 1.0),
        button("noise", "clorinda-noise", 0.0),
        position("modulation", "clorinda-modulation", 0.0),
        position("cutoff", "clorinda-cutoff", 1.0),
        position("resonance", "clorinda-resonance", 0.0),
        button("four-pole", "clorinda-four-pole", 1.0),
        button("track", "clorinda-track", 1.0),
        rate("filter-attack", "clorinda-filter-attack", 0.0),
        rate("filter-decay", "clorinda-filter-decay", 0.5),
        position("filter-sustain", "clorinda-filter-sustain", 1.0),
        rate("filter-release", "clorinda-filter-release", 0.3),
        rate("loudness-attack", "clorinda-loudness-attack", 0.0),
        rate("loudness-decay", "clorinda-loudness-decay", 0.5),
        position("loudness-sustain", "clorinda-loudness-sustain", 1.0),
        rate("loudness-release", "clorinda-loudness-release", 0.3),
        position("volume", "clorinda-volume", 1.0),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(|p| lfo_hz(f64::from(p)) as f32),
            ..position("lfo-rate", "clorinda-lfo-rate", 0.5)
        },
        switch("lfo-wave", "clorinda-lfo-wave", LFO_WAVES, 0.0),
        position("frequency-depth", "clorinda-frequency-depth", 0.0),
        button("frequency-osc-1", "clorinda-frequency-osc-1", 0.0),
        button("frequency-osc-2", "clorinda-frequency-osc-2", 0.0),
        button("frequency-filter", "clorinda-frequency-filter", 0.0),
        position("pulse-width-depth", "clorinda-pulse-width-depth", 0.0),
        button("pulse-width-osc-1", "clorinda-pulse-width-osc-1", 0.0),
        button("pulse-width-osc-2", "clorinda-pulse-width-osc-2", 0.0),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(|p| panel_hz(f64::from(p)) as f32),
            ..position("panel-rate", "clorinda-panel-rate", 0.5)
        },
        switch("panel-wave", "clorinda-panel-wave", PANEL_WAVES, 0.0),
        position("panel-depth", "clorinda-panel-depth", 0.0),
        button("panel-osc-1", "clorinda-panel-osc-1", 0.0),
        button("panel-osc-2", "clorinda-panel-osc-2", 0.0),
        position("modulation-lever", "clorinda-modulation-lever", 0.0),
        ParamDesc {
            min: -1.0,
            ..position("pitch-bend", "clorinda-pitch-bend", 0.0)
        },
        button("narrow", "clorinda-narrow", 0.0),
        button("osc-2-only", "clorinda-osc-2-only", 0.0),
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * glide_octave_s(f64::from(p))) as f32),
            ..position("portamento", "clorinda-portamento", 0.0)
        },
        switch(
            "portamento-mode",
            "clorinda-portamento-mode",
            &[
                "clorinda-portamento-linear",
                "clorinda-portamento-quantized",
            ],
            0.0,
        ),
        button("portamento-offset", "clorinda-portamento-offset", 1.0),
        button("unison", "clorinda-unison", 0.0),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * master_tune_octaves(f64::from(p))) as f32),
            ..position("master-tune", "clorinda-master-tune", 0.5)
        },
        pan("pan-1", "clorinda-pan-1", 0),
        pan("pan-2", "clorinda-pan-2", 1),
        pan("pan-3", "clorinda-pan-3", 2),
        pan("pan-4", "clorinda-pan-4", 3),
        pan("pan-5", "clorinda-pan-5", 4),
        pan("pan-6", "clorinda-pan-6", 5),
        pan("pan-7", "clorinda-pan-7", 6),
        pan("pan-8", "clorinda-pan-8", 7),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const OSC1_FREQUENCY: usize = 0;
const OSC1_WAVE: usize = 1;
const PULSE_WIDTH: usize = 2;
const SYNC: usize = 3;
const F_ENV: usize = 4;
const OSC2_FREQUENCY: usize = 5;
const DETUNE: usize = 6;
const OSC2_WAVE: usize = 7;
const FILTER_OSC1: usize = 8;
const OSC2_HALF: usize = 9;
const OSC2_FULL: usize = 10;
const NOISE: usize = 11;
const MODULATION: usize = 12;
const CUTOFF: usize = 13;
const RESONANCE: usize = 14;
const FOUR_POLE: usize = 15;
const TRACK: usize = 16;
/// The filter envelope's ATTACK, DECAY, SUSTAIN and RELEASE; the loudness envelope's from
/// `LOUDNESS_ENV`.
const FILTER_ENV: usize = 17;
const LOUDNESS_ENV: usize = 21;
const VOLUME: usize = 25;
const LFO_RATE: usize = 26;
const LFO_WAVE: usize = 27;
/// FREQUENCY DEPTH and its OSC 1, OSC 2 and FILTER switches.
const FM_DEPTH: usize = 28;
const FM_ON: [usize; 2] = [29, 30];
const FM_FILTER: usize = 31;
/// PULSE WIDTH DEPTH and its OSC 1 and OSC 2 switches.
const PWM_DEPTH: usize = 32;
const PWM_ON: [usize; 2] = [33, 34];
/// The Modulation Panel's RATE, wave, DEPTH, OSC 1 and OSC 2.
const PANEL_RATE: usize = 35;
const PANEL_WAVE: usize = 36;
const PANEL_DEPTH: usize = 37;
const PANEL_ON: [usize; 2] = [38, 39];
const LEVER: usize = 40;
const BEND: usize = 41;
const NARROW: usize = 42;
const OSC2_ONLY: usize = 43;
const PORTAMENTO: usize = 44;
const QUANTIZED: usize = 45;
const OFFSET: usize = 46;
const UNISON: usize = 47;
const MASTER_TUNE: usize = 48;
/// Voice 1's pan trim, the others' after it.
const PAN: usize = 49;
const PARAMS: usize = 57;

/// An envelope's controls from its first.
const ATTACK: usize = 0;
const DECAY: usize = 1;
const SUSTAIN: usize = 2;
const RELEASE: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClorindaState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for ClorindaState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| CLORINDA.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for ClorindaState {
    fn module_type(&self) -> &'static ModuleType {
        &CLORINDA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Clorinda::new(self, setup.fs, setup.max_block))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Clorinda(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Clorinda(NotePattern::default()))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &[
            "master-tune",
            "pan-1",
            "pan-2",
            "pan-3",
            "pan-4",
            "pan-5",
            "pan-6",
            "pan-7",
            "pan-8",
        ]
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Clorinda(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const VOICES: usize = 8;
/// The voices one worker renders.
const GROUP_VOICES: usize = 4;
/// The circuit's instants a sample.
const FACTOR: usize = 1 << OVERSAMPLE_LOG2;

/// Every oscillator's 0 V, KEYCV's C0 (MIDI 36): A4 at 440 Hz with OSC 1 FREQUENCY at its middle.
const C0_HZ: f64 = 16.351_597_831_287_414;
const KEY_C0: f64 = 36.0;
/// KEYCV's span, C0–C5 at 0–5 V: a key above MIDI 100 holds at E5's CV.
const KEY_TOP_V: f64 = 64.0 / 12.0;
/// FREQUENCY's middle: both oscillators two octaves above KEYCV.
const MIDDLE_OCTAVES: f64 = 2.0;
/// Each voice's OSC 1 / OSC 2 phase when the module starts.
const PHASE0: [[f64; 2]; VOICES] = [
    [0.160_242_830_374_768_05, 0.572_229_495_472_083_9],
    [0.377_135_553_961_47, 0.322_935_179_873_142_35],
    [0.686_613_888_166_323_2, 0.972_232_033_348_54],
    [0.966_830_246_101_788_5, 0.671_298_422_316_053_4],
    [0.830_101_565_820_962_2, 0.459_711_839_660_803_1],
    [0.317_077_560_258_067_55, 0.542_556_228_317_219_1],
    [0.601_223_376_006_596_8, 0.913_027_189_972_372_4],
    [0.408_457_361_488_140_27, 0.550_915_964_896_735_6],
];
/// An FTA (FTB) code: a 12-bit DAC step (KEYCV's C5 is code 3840 at 5 V) through R15 (R34) 750k
/// into pin 15's 100k, 0.208 cent.
const FT_OCTAVES: f64 = 5.0 / 3840.0 * 100e3 / 750e3;
/// Where Auto-Tune's rounding to the nearest FT code leaves each voice's OSC 1 / OSC 2: point `i`
/// of the sixteen `(i + 0.5) / 16` of a code, in a fixed shuffled order.
const FT_POINT: [[u8; 2]; VOICES] = [
    [4, 10],
    [7, 2],
    [13, 6],
    [0, 11],
    [5, 9],
    [8, 14],
    [3, 1],
    [15, 12],
];
/// The cores' increment at most, past any pitch the keys reach.
const MOST_INCREMENT: f64 = 0.5;

/// A knob's S/H CV at full.
const KNOB_V: f64 = 5.0;
/// UDETUNE through R62 10M into U158C's 100k: 10 mV a volt at 1 V an octave; the firmware's dead
/// zone about 12 o'clock, where the LED goes out.
const DETUNE_GAIN: f64 = 100e3 / 10e6;
const DETUNE_DEAD: f64 = 0.025;

/// U151 (R86 47.5k over R84 100k) on the PULSE WIDTH CV and the PWM line through R88 and R89;
/// pin 5 halves it with INIT PW's 5 V (R9 and R8 22k), 50 % at 5 V.
const PW_GAIN: f64 = 1.0 + 47.5e3 / 100e3;
const PW_TRIM_V: f64 = 5.0;
/// Pin 4's open emitter into R3 7.5k + R4 10k, `V_CC − 0.3 V − 1.3 kΩ · I`, tapped at R4.
const PULSE_TOP_V: f64 = 14.7 / (1.0 + 1.3 / 17.5) * 10e3 / 17.5e3;

/// The mixer's resistors into the 4-pole's / 2-pole's summing node: OSC 1 through R48 / R49, N2
/// through R51 / R50, the noise through R52 / R53. N2 is OSC 2 through R44, with HALF loaded by
/// R54 to ground.
const G_OSC1: [f64; 2] = [1.0 / 220e3, 1.0 / 470e3];
const G_N2: [f64; 2] = [1.0 / 150e3, 1.0 / 330e3];
const G_OSC2: f64 = 1.0 / 51e3;
const G_HALF: f64 = 1.0 / 27e3;
const G_NOISE: f64 = 1.0 / 330e3;

/// C15 and C14 15 µF into each filter's summing node: their corner, 0.13 Hz.
const COUPLING_TAU_S: f64 = 1.0 / (TAU * 0.13);
/// U6, the 4-pole: `R_F` 100k with the cell's reflected 1 MΩ, `R_C` 91k, `R_B` 82k.
const R_EQ: f64 = 100e3 * 1e6 / 1.1e6;
const U6_PARTS: Cem3320Parts = Cem3320Parts {
    r_eq: R_EQ,
    beta: R_EQ / 91e3,
    knee_v: VT_25C * R_EQ * (1.0 / 100e3 + 1.0 / 91e3 + 1.0 / 82e3),
};
/// Pin 8's impedance, the sheet's nominal; U6's pin 10 reaches it through C18 15 µF and R62 51k.
const PIN8_OHMS: f64 = 3.6e3;
const U6_LOOP: f64 = PIN8_OHMS / (51e3 + PIN8_OHMS);
const C18_TAU_S: f64 = (51e3 + PIN8_OHMS) * 15e-6;
/// U5, the 2-pole: stage 1 sums the node's current, pin 15 through R70, P through R58 + T10 and
/// the resonance cell's current; stage 2 integrates pin 7 through R65, stage 3 pin 6 through R83,
/// both on the cells' 1 MΩ; P is pin 6 through C21 into R58 + T10, R66 onto pin 8, and R56 onto
/// R69 into D3 and D4 with C19 across them, then R57 into stage 2's node.
const R70: f64 = 91e3;
const R_INTEGRATOR: f64 = 100e3;
const R_CELL: f64 = 1e6;
const PIN8_SHARE: f64 = PIN8_OHMS / (220e3 + PIN8_OHMS);
const DIODE_SHARE: f64 = 18e3 / (75e3 + 18e3);
const R_DIODES: f64 = 75e3 * 18e3 / 93e3 + 100e3;
const C19: f64 = 100e-12;
const C21_TAU_S: f64 = 57.5e3 * 15e-6;
/// The cells' diodes' knees seen through stage 2's node (R65, R57) and stage 3's (R83).
const KNEE2_V: f64 = VT_25C * R_INTEGRATOR * (1.0 / R_INTEGRATOR + 1.0 / 100e3);
const KNEE3_V: f64 = VT_25C;
/// R58 + T10, RES ADJ set 2 % above the onset at C3 with RESONANCE full; the integrators' unity
/// frequency over the cutoff that puts that ring on the cutoff. Both from the small-signal
/// system's eigenvalues.
const R_RES_ADJ: f64 = 458_346.248_353_789_27;
const U5_SCALE: f64 = 1.006_132_774_778_440_3;
/// Newton's iterations at most, the step under which it stops and the largest step, in volts.
const ITERATIONS: usize = 40;
const TOLERANCE: f64 = 1e-10;
const STEP_LIMIT: f64 = 1.0;

/// The pink bus: a pole each octave from 2.5 Hz, a zero half an octave above each, at the
/// circuit's rate; its rms from 20 Hz to 20 kHz.
const PINK_SECTIONS: usize = 15;
const PINK_LOWEST_HZ: f64 = 2.5;
const NOISE_RMS_V: f64 = 1.4;
const NOISE_SEED: u32 = 2463534242;
/// The filters' own noise: voice `k`'s seed is this plus `k`.
const CHIP_SEED: u32 = 5;
const BAND_HZ: [f64; 2] = [20.0, 20e3];

/// The CEM3310s' `R_X C_X` (R93, R106 24k; C29, C34 0.047 µF); a rate knob's S/H CV inverted onto
/// the rate pin by U137 or U139 (4.87k over 100k).
const RX_CX_S: f64 = 24e3 * 0.047e-6;
const RATE_GAIN: f64 = -4.87e3 / 100e3;
/// A released voice is free below this loudness envelope.
const RELEASED_V: f64 = 1e-3;

/// F-ENV: U12 takes the filter envelope through R108 47k onto R105 1k, its `I_abc` from
/// MODULATION's CV through R100 into Q4, its current into R107; D1 onto R38 and through R27 + T9
/// into OSC 2's pin 15, 1 V an octave on 100k.
const K_FENV: f64 = 1e3 / 48e3;
const R_VCFM: f64 = 47e3;
const R_FENV_OUT: f64 = 100e3;
const R_D1: f64 = 4.7e3;
const PIN15_OHMS: f64 = 100e3;
/// D1, a 1N4148 ("check").
const DIODE_IS: f64 = 2.52e-9;
const DIODE_N: f64 = 1.752;

/// The VCA: U8 takes the filter's output through C28 0.1 µF and R77 100k onto R101 330 Ω, its
/// `I_abc` from the loudness envelope through R109 24k into Q3, its current into U9 with R110
/// 150k and C32 100 pF.
const K_VCA: f64 = 330.0 / (100e3 + 330.0);
const R_AMP: f64 = 24e3;
const C28_HZ: f64 = 1.0 / (TAU * (100e3 + 330.0) * 0.1e-6);
const R_OUT: f64 = 150e3;
const OUT_POLE_HZ: f64 = 1.0 / (TAU * R_OUT * 100e-12);

/// The VOLUME pot (50k from 3.3k off +15 V) at full, less D1's drop into the CEM3360.
const VOLUME_TOP_V: f64 = 15.0 * 50e3 / 53.3e3;
const VOLUME_DIODE_V: f64 = 0.6;
/// The volts on the mother board that the output's full scale is.
const FULL_SCALE_V: f64 = 10.0;

/// The pan trims as they leave the factory: voices 1–4 left, 5–8 right.
const PAN0: [f64; VOICES] = [-1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0];

/// MASTER TUNE on the pot board: a 50k LIN pot between 220k to +15 V and 220k to −15 V; its wiper
/// through two antiparallel 1N4148s onto MTUNE, which drives four 100k inputs of virtual grounds.
const MT_ARM: f64 = 220e3;
const MT_POT: f64 = 50e3;
const MT_LOAD: f64 = 100e3 / 4.0;

/// The LFO: U157A integrates U150's `±V / 300k` on C40 between U157B's turning points, its 13.5 V
/// swing through R47 10k against R48 47k; ULFOSQ is U157B through D8 and R69 10k onto R70 4.7k
/// while the triangle falls.
const LFO_SWING_V: f64 = 13.5;
const LFO_PEAK_V: f64 = LFO_SWING_V * 10e3 / 47e3;
const LFO_SQUARE_V: f64 = (LFO_SWING_V - 0.6) * 4.7e3 / 14.7e3;
/// RATE's CV through R97 34.8k onto R93 1k with R94 68k + T5 from −15 V, into Q3 and Q4's
/// exponential; 0.1 Hz at RATE 0 by T5.
const LFO_RATE_SHARE: f64 = (1.0 / 34.8e3) / (1.0 / 34.8e3 + 1.0 / 1e3 + 1.0 / 118e3);
const LFO_HZ_0: f64 = 0.1;
/// The S/H's source: U150 (R98 68k over R91 100k, C36 0.001 µF) on the noise bus.
const SH_GAIN: f64 = -68e3 / 100e3;
const SH_TAU_S: f64 = 68e3 * 1e-9;
/// U152 and U154: the LFO through R72 (R73) 100k onto 3.3k, `I_abc` from the DEPTH knob through
/// 22k into Q5 (Q7), the output into R43 (R68) 22k in parallel with each destination switched on:
/// R52, R51 806k for the oscillators, R38 100k for the filter, R89 or R77 200k for a width.
const K_LFO_OTA: f64 = 3.3e3 / (100e3 + 3.3e3);
const R_OTA: f64 = 22e3;
const R_FM_OSC: f64 = 806e3;
const R_FM_FILTER: f64 = 100e3;
const R_PW_DEST: f64 = 200e3;
/// The oscillators take the frequency line through U158A's R54 (U158D's R55) 100k over 806k,
/// inverted against FREQUENCY's.
const FM_OSC_GAIN: f64 = -100e3 / R_FM_OSC;
/// The Modulation Panel: RATE's P2 50k over R51 300 Ω, its least share, 20 Hz at full; its
/// waves ±1.35 V; DEPTH's wiper through R12 390k and the lever's through R11 82k onto U7B's +
/// input with R1 100k, U7B's 11 and U11's 100k over 511k onto the bend lines.
const PANEL_FLOOR: f64 = 300.0 / 50.3e3;
const PANEL_HZ_TOP: f64 = 20.0;
const PANEL_PEAK_V: f64 = 1.35;
const PANEL_GAIN: f64 = 11.0 * 100e3 / 511e3;
const PANEL_G: [f64; 3] = [1.0 / 390e3, 1.0 / 82e3, 1.0 / 100e3];
/// The bend lines at the PITCH BEND lever's ends, NARROW's whole step.
const BEND_NARROW: f64 = 2.0 / 12.0;
/// Portamento: an octave in a second at PORTAMENTO 10, `2^10` times faster at 0; OFFSET spreads
/// the voices' rates ±10 %.
const GLIDE_OCTAVE_S: f64 = 1.0;
const GLIDE_SPAN: f64 = 10.0;
const GLIDE_OFFSET: f64 = 0.1;

/// The LFO's rate at RATE `p`, `0.1 Hz · 2^(7.78 p)`.
fn lfo_hz(p: f64) -> f64 {
    LFO_HZ_0 * exp(LFO_RATE_SHARE * KNOB_V * p / VT_25C)
}

/// The Modulation Panel's rate at RATE `p`, linear in the wiper.
fn panel_hz(p: f64) -> f64 {
    PANEL_HZ_TOP * (PANEL_FLOOR + (1.0 - PANEL_FLOOR) * p)
}

/// Portamento's time an octave at PORTAMENTO `p`.
fn glide_octave_s(p: f64) -> f64 {
    GLIDE_OCTAVE_S * exp(-LN_2 * GLIDE_SPAN * (1.0 - p))
}

/// U152's or U154's volts a unit of its tanh at DEPTH `p`, `g_dest` the destinations switched on.
fn lfo_ota_volts(p: f64, g_dest: f64) -> f64 {
    converter(p, R_OTA) / (1.0 / R_OTA + g_dest)
}

/// A rate knob's segment time constant, `1.128 ms · 10^(4.058 p)`.
fn envelope_tau_s(p: f64) -> f64 {
    Cem3310::tau_s(RX_CX_S, RATE_GAIN * KNOB_V * p)
}

/// DETUNE's octaves: ±30 cents at the ends, linear, exactly 0 within the dead zone.
fn detune_octaves(p: f64) -> f64 {
    let x = p - 0.5;
    let beyond = (x.abs() - DETUNE_DEAD).max(0.0).copysign(x);
    DETUNE_GAIN * KNOB_V * beyond * 0.5 / (0.5 - DETUNE_DEAD)
}

/// KEYCV, the voice's DAC, for a MIDI key.
fn key_cv(key: f64) -> f64 {
    ((key - KEY_C0) / 12.0).clamp(0.0, KEY_TOP_V)
}

/// The pulse's high share at PULSE WIDTH `p` with the PWM line at `m` volts.
fn pulse_width(p: f64, m: f64) -> f64 {
    let pin5_v = f64::midpoint(PW_GAIN * (KNOB_V * p + m) / 2.0, PW_TRIM_V);
    (pin5_v / 5.0).clamp(0.0, 1.0)
}

/// VOLUME's gain: linear in the pot's volts less D1's, 1 at full.
fn volume_gain(p: f64) -> f64 {
    ((VOLUME_TOP_V * p - VOLUME_DIODE_V) / (VOLUME_TOP_V - VOLUME_DIODE_V)).clamp(0.0, 1.0)
}

/// Pin 9's currents, U6's and U5's, at RESONANCE `p`: E7 `5 (1 − p)` V into U5's through R85
/// 33k less 5 V through R82 330k, and into U10 (R86, R88 100k, R84 90.9k to −5 V), whose
/// `5.5 V − E7` reaches U6's through R87 100k.
fn res_currents(p: f64) -> [f64; 2] {
    let e7 = KNOB_V * (1.0 - p);
    [
        ((5.0 * 100e3 / 90.9e3 - e7) / 100e3).max(0.0),
        (e7 / 33e3 - 5.0 / 330e3).max(0.0),
    ]
}

/// Voice `voice`'s oscillator `osc` off 1 V an octave, in octaves, as Auto-Tune leaves it.
fn ft_residual(voice: usize, osc: usize) -> f64 {
    FT_OCTAVES * ((f64::from(FT_POINT[voice][osc]) + 0.5) / 16.0 - 0.5)
}

/// MTUNE's octaves at MASTER TUNE `p`: the wiper's Thevenin source through the diodes, whose
/// voltage `u` solves `r · 2 I_s sinh(u / n V_T) + u = |v|` by Newton from `|v|` down (the
/// residual is convex and rising), into the four loads.
fn master_tune_octaves(p: f64) -> f64 {
    const ITERATIONS: usize = 100;
    let (a, b) = (MT_ARM + MT_POT * p, MT_ARM + MT_POT * (1.0 - p));
    let v = 15.0 * (a - b) / (a + b);
    let r = a * b / (a + b) + MT_LOAD;
    let n_vt = DIODE_N * VT_25C;
    let mut u = v.abs();
    for _ in 0..ITERATIONS {
        let (e, e_inv) = (exp(u / n_vt), exp(-u / n_vt));
        let residual = r * DIODE_IS * (e - e_inv) + u - v.abs();
        u -= residual / (r * DIODE_IS * (e + e_inv) / n_vt + 1.0);
    }
    v.signum() * (v.abs() - u) / r * MT_LOAD
}

/// A pan trim's left and right gains, the sine law, exact at the ends.
fn pan_gains(pan: f64) -> [f64; 2] {
    [
        ((1.0 - pan) * FRAC_PI_4).sin(),
        ((1.0 + pan) * FRAC_PI_4).sin(),
    ]
}

/// D1's drop at most: above `n V_T ln(1 + 15 V / (R38 I_s))`, 0.636 V, its current at most.
const D1_MOST_V: f64 = 0.65;

/// D1's cathode for `volts` at its anode and `load_ohms` from the cathode to ground: Newton on
/// the diode's current, which falls with the cathode and is convex in it, so from below the root
/// it never passes it. It starts at the higher of `start`, if that is below, and `D1_MOST_V`
/// under the anode, which always is; 0 for no positive `volts`, D1 blocking.
fn after_d1(volts: f64, load_ohms: f64, start: f64) -> f64 {
    const ITERATIONS: usize = 100;
    // Newton stops after a step under this, in volts
    const TOLERANCE: f64 = 1e-13;
    let nvt = DIODE_N * VT_25C;
    let surplus = |u: f64| {
        let current = DIODE_IS * exp((volts - u) / nvt);
        (
            current - DIODE_IS - u / load_ohms,
            -current / nvt - 1.0 / load_ohms,
        )
    };
    if volts <= 0.0 {
        return 0.0;
    }
    let start = start.clamp(0.0, volts);
    let below = if surplus(start).0 >= 0.0 { start } else { 0.0 };
    let mut u = below.max(volts - D1_MOST_V);
    for _ in 0..ITERATIONS {
        let (f, slope) = surplus(u);
        let step = -f / slope;
        u += step;
        if step.abs() < TOLERANCE {
            break;
        }
    }
    u
}

/// U12's output for the filter envelope at `envelope_v`, at `amps` of its full current.
fn ota_volts(envelope_v: f64, amps: f64) -> f64 {
    R_FENV_OUT * amps * tanh(K_FENV * envelope_v / (2.0 * VT_25C))
}

/// A converter's current at its knob `p`, `5 p` V through `ohms`.
fn converter(p: f64, ohms: f64) -> f64 {
    grounded_emitter(KNOB_V * p, ohms, VT_25C)
}

/// R27 + T9, set so full MODULATION at the 5 V sustain moves OSC 2 exactly an octave.
static R_FENV_SUM: LazyLock<f64> = LazyLock::new(|| {
    let u = ota_volts(CEM3310_PEAK_V, converter(1.0, R_VCFM));
    let mut r_sum = 1e6;
    for _ in 0..40 {
        let load = R_D1 * r_sum / (R_D1 + r_sum);
        r_sum = PIN15_OHMS * after_d1(u, load, u);
    }
    r_sum
});

/// U8's `I_abc` at the loudness envelope's volts, through Q3.
static VCA_AMPS: LazyLock<Table> = LazyLock::new(|| {
    Table::new(
        |volts| grounded_emitter(volts, R_AMP, VT_25C),
        0.0,
        6.5,
        6501,
    )
});

/// What the voices read, from the panel.
struct Controls {
    fs: f64,
    /// Each oscillator's octaves above KEYCV, MASTER TUNE in both, DETUNE in OSC 2's.
    octaves: [f64; 2],
    /// Each oscillator's wave the pulse rather than the saw.
    pulse: [bool; 2],
    /// PULSE WIDTH's position.
    pulse_width: f64,
    sync: bool,
    f_env: bool,
    /// U12's `I_abc`.
    modulation_amps: f64,
    /// D1's load and F-ENV's octaves a volt at its cathode.
    d1_load: f64,
    f_env_gain: f64,
    /// Each oscillator's conductance into the 4-pole's / 2-pole's node, 0 with it off.
    gains: [[f64; 2]; 2],
    /// The noise bus's conductance into each node, 0 with NOISE off.
    noise_gain: f64,
    /// FREQUENCY's octaves above C0 with MASTER TUNE's under TRACK, KEYCV's share in the cutoff
    /// (1 with TRACK, else 0), the 4-POLE switch, pin 9's currents (U6's, U5's).
    cutoff_octaves: f64,
    key_share: f64,
    four_pole: bool,
    i_cr: [f64; 2],
    filter_rates: Cem3310Rates,
    filter_sustain_v: f64,
    loudness_rates: Cem3310Rates,
    loudness_sustain_v: f64,
    glide: Glide,
    /// Each voice's left and right gains.
    pan: [[f64; 2]; VOICES],
}

/// Portamento: its semitones a sample, OFFSET's spread of the voices' rates (0 off), QUANTIZED.
struct Glide {
    step: f64,
    offset: f64,
    quantized: bool,
}

impl Controls {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let p = |index: usize| f64::from(params[index]);
        let on = |index: usize| params[index] >= 0.5;
        let osc2_g = if on(OSC2_FULL) {
            Some(0.0)
        } else if on(OSC2_HALF) {
            Some(G_HALF)
        } else {
            None
        };
        let n2 = osc2_g.map_or(0.0, |half| G_OSC2 / (G_OSC2 + G_N2[0] + G_N2[1] + half));
        let osc1_on = if on(FILTER_OSC1) { 1.0 } else { 0.0 };
        let envelope = |first: usize| {
            let tau = |index: usize| envelope_tau_s(p(first + index));
            Cem3310Rates::new(tau(ATTACK), tau(DECAY), tau(RELEASE), fs)
        };
        let r_sum = *R_FENV_SUM;
        let master = master_tune_octaves(p(MASTER_TUNE));
        let key_share = if on(TRACK) { 1.0 } else { 0.0 };
        let middle = MIDDLE_OCTAVES + master;
        Self {
            fs,
            octaves: [
                middle + (p(OSC1_FREQUENCY) / 12.0).round(),
                middle + p(OSC2_FREQUENCY).round() / 12.0 + detune_octaves(p(DETUNE)),
            ],
            pulse: [on(OSC1_WAVE), on(OSC2_WAVE)],
            pulse_width: p(PULSE_WIDTH),
            sync: on(SYNC),
            f_env: on(F_ENV),
            modulation_amps: converter(p(MODULATION), R_VCFM),
            d1_load: R_D1 * r_sum / (R_D1 + r_sum),
            f_env_gain: PIN15_OHMS / r_sum,
            gains: [G_OSC1.map(|g| osc1_on * g), G_N2.map(|g| n2 * g)],
            noise_gain: if on(NOISE) { G_NOISE } else { 0.0 },
            cutoff_octaves: KNOB_V * p(CUTOFF) + key_share * master,
            key_share,
            four_pole: on(FOUR_POLE),
            i_cr: res_currents(p(RESONANCE)),
            filter_rates: envelope(FILTER_ENV),
            filter_sustain_v: CEM3310_PEAK_V * p(FILTER_ENV + SUSTAIN),
            loudness_rates: envelope(LOUDNESS_ENV),
            loudness_sustain_v: CEM3310_PEAK_V * p(LOUDNESS_ENV + SUSTAIN),
            glide: Glide {
                step: 12.0 / (glide_octave_s(p(PORTAMENTO)) * fs),
                offset: if on(OFFSET) { GLIDE_OFFSET } else { 0.0 },
                quantized: on(QUANTIZED),
            },
            pan: std::array::from_fn(|voice| pan_gains(p(PAN + voice))),
        }
    }

    /// The pulse's high share with the PWM line at `m` volts.
    fn width(&self, m: f64) -> f64 {
        pulse_width(self.pulse_width, m)
    }

    /// An oscillator's frequency over the rate at `octaves` above KEYCV's 0 V.
    fn increment(&self, octaves: f64) -> f64 {
        (C0_HZ * exp(LN_2 * octaves) / self.fs).min(MOST_INCREMENT)
    }

    /// The 4053's output for oscillator `osc`: the saw, or the pulse at R4's tap.
    fn wave(&self, osc: usize, out: &Cem3340Out) -> f64 {
        if self.pulse[osc] {
            PULSE_TOP_V * f64::from(out.pulse)
        } else {
            f64::from(out.saw)
        }
    }

    /// The oscillators' currents into the 4-pole's and the 2-pole's node for their 4053 outputs.
    fn node_amps(&self, v1: f64, v2: f64) -> [f64; 2] {
        let [osc1, osc2] = self.gains;
        [0, 1].map(|node| osc1[node] * v1 + osc2[node] * v2)
    }

    /// The selected filter's node current, without the noise.
    fn selected_amps(&self, v1: f64, v2: f64) -> f64 {
        self.node_amps(v1, v2)[usize::from(!self.four_pole)]
    }

    /// The selected filter's coupling settled: its node's mean current over a period of each
    /// wave.
    // shortcut: a synced OSC 2's saw is taken at its free mean, so a smaller thump stays under
    // SYNC; run the cores as the voice does if it is heard.
    fn settled_amps(&self) -> f64 {
        let mean = |osc: usize| {
            if self.pulse[osc] {
                PULSE_TOP_V * self.width(0.0)
            } else {
                5.0
            }
        };
        self.selected_amps(mean(0), mean(1))
    }

    /// U11A's cutoff: FREQUENCY, KEYCV at `key_v` with TRACK, U11B's `envelope_v` and the LFO
    /// line's `lfo_v` on VCFF, each 1 V an octave from C0.
    fn cutoff_hz(&self, key_v: f64, envelope_v: f64, lfo_v: f64) -> f64 {
        let octaves = self.cutoff_octaves + self.key_share * key_v + envelope_v + lfo_v;
        C0_HZ * exp(LN_2 * octaves)
    }
}

/// One first-order pole and zero, `(1 + s / zero) / (1 + s / pole)`, by the bilinear transform
/// prewarped at each corner.
#[derive(Clone, Copy, Debug)]
struct PoleZero {
    b0: f64,
    b1: f64,
    a1: f64,
    x1: f64,
    y1: f64,
}

impl PoleZero {
    fn new(pole_hz: f64, zero_hz: f64, rate: f64) -> Self {
        let warped = |hz: f64| (std::f64::consts::PI * hz / rate).tan();
        let (wp, wz) = (warped(pole_hz), warped(zero_hz));
        let a0 = 1.0 + 1.0 / wp;
        Self {
            b0: (1.0 + 1.0 / wz) / a0,
            b1: (1.0 - 1.0 / wz) / a0,
            a1: (1.0 - 1.0 / wp) / a0,
            x1: 0.0,
            y1: 0.0,
        }
    }

    fn tick(&mut self, x: f64) -> f64 {
        self.y1 = self.b0 * x + self.b1 * self.x1 - self.a1 * self.y1;
        self.x1 = x;
        self.y1
    }

    /// The gain's square at `hz`.
    fn power(&self, hz: f64, rate: f64) -> f64 {
        let (sin, cos) = (TAU * hz / rate).sin_cos();
        let norm = |c0: f64, c1: f64| (c0 + c1 * cos).powi(2) + (c1 * sin).powi(2);
        norm(self.b0, self.b1) / norm(1.0, self.a1)
    }
}

/// The instrument's noise bus at the circuit's rate: white through the −3 dB an octave network,
/// `NOISE_RMS_V` over the audio band.
struct NoiseBus {
    uniform: Noise,
    sections: [PoleZero; PINK_SECTIONS],
    /// The white's σ for the bus's rms.
    scale: f64,
}

impl NoiseBus {
    fn new(rate: f64) -> Self {
        let sections = std::array::from_fn(|k| {
            let pole_hz = PINK_LOWEST_HZ * f64::from(1_u32 << k);
            PoleZero::new(pole_hz, std::f64::consts::SQRT_2 * pole_hz, rate)
        });
        Self {
            uniform: Noise::new(NOISE_SEED),
            scale: NOISE_RMS_V / Self::band_rms(&sections, rate),
            sections,
        }
    }

    /// The network's rms over the audio band for white of σ 1 at `rate`.
    fn band_rms(sections: &[PoleZero], rate: f64) -> f64 {
        const POINTS: usize = 4000;
        let [low, high] = BAND_HZ;
        let density = |hz: f64| {
            let power: f64 = sections.iter().map(|s| s.power(hz, rate)).product();
            // the white's one-sided density, 2 σ² / rate, a log-spaced point's width
            power * 2.0 / rate * hz
        };
        let step = (high / low).ln() / POINTS as f64;
        let integral: f64 = (0..POINTS)
            .map(|k| {
                let at = |k: usize| density(low * exp(step * k as f64));
                f64::midpoint(at(k), at(k + 1)) * step
            })
            .sum();
        integral.sqrt()
    }

    /// The bus's volts one instant on.
    fn tick(&mut self) -> f64 {
        // shortcut: four uniforms' sum stands for a Gaussian, as Rinaldo's, exact on every
        // platform; upgrade if a test needs its tails
        let sum: f64 = (self.uniform.by_ref().take(4)).map(f64::from).sum();
        let white = self.scale * 0.75_f64.sqrt() * sum;
        (self.sections.iter_mut()).fold(white, |x, section| section.tick(x))
    }
}

/// U6: the CEM3320 at four poles, pin 10 back through C18 onto pin 8.
struct FourPole {
    chip: Cem3320,
    /// C18's charge as pin 10's volts it follows.
    c18_v: f64,
    c18_factor: f64,
}

impl FourPole {
    fn new(rate: f64, seed: Option<u32>) -> Self {
        Self {
            chip: Cem3320::new(U6_PARTS, rate, seed),
            c18_v: 0.0,
            c18_factor: time::one_pole_factor(C18_TAU_S, rate),
        }
    }

    fn rest(&mut self) {
        self.chip.rest();
        self.c18_v = 0.0;
    }

    /// Pin 10's volts one instant on, `amps` into stage A's node; C18 is the last instant's in
    /// the loop.
    fn tick(&mut self, amps: f64, corner_hz: f64, i_cr: f64) -> f64 {
        let out = (self.chip).tick(corner_hz, amps, i_cr, U6_LOOP, -U6_LOOP * self.c18_v);
        self.c18_v += (out - self.c18_v) * self.c18_factor;
        out
    }
}

/// U5: the CEM3320's stages as a state variable filter, its band pass limited by D3 and D4.
struct TwoPole {
    rate: f64,
    /// C20's and C24's volts and D3's.
    x: [f64; 3],
    /// Their slopes at the last instant, the trapezoid's history.
    slopes: [f64; 3],
    /// C21's charge as pin 6's volts it follows.
    c21_v: f64,
    c21_factor: f64,
    hiss: Option<Hiss>,
}

impl TwoPole {
    fn new(rate: f64, seed: Option<u32>) -> Self {
        Self {
            rate,
            x: [0.0; 3],
            slopes: [0.0; 3],
            c21_v: 0.0,
            c21_factor: time::one_pole_factor(C21_TAU_S, rate),
            hiss: seed.map(|seed| Hiss::new(seed, R_EQ)),
        }
    }

    const fn rest(&mut self) {
        self.x = [0.0; 3];
        self.slopes = [0.0; 3];
        self.c21_v = 0.0;
    }

    /// Pin 15's volts one instant on, `amps` into stage 1's node, `i_cr` into pin 9; C21 is the
    /// last instant's. The integrators trapezoidal, prewarped at their corner, C19 trapezoidal;
    /// Newton from the last instant's solution.
    fn tick(&mut self, amps: f64, corner_hz: f64, i_cr: f64) -> f64 {
        let hz = (U5_SCALE * corner_hz).min(CORNER_LIMIT * self.rate);
        let omega = TAU * hz;
        let g = (PI * hz / self.rate).tan();
        let steps = [g / omega, g / omega, 0.5 / self.rate];
        let i_node = amps + (self.hiss.as_mut()).map_or(0.0, Hiss::amps);
        let gm = (Cem3320::transconductance(i_cr) - 1.0 / R_EQ).max(0.0) * PIN8_SHARE;
        let c21_v = self.c21_v;
        let nvt = DIODE_N * VT_25C;
        // the three states' slopes, C20's and C24's over their `ω`, and their Jacobian; and pin 6
        let slopes = |[c2, c3, diode_v]: [f64; 3]| {
            let ((b2, db2), (b3, db3)) = (buffer(c2), buffer(c3));
            let p = b2 - c21_v;
            let (fed, d_fed) = if i_cr > 0.0 {
                let t = tanh(gm * p / i_cr);
                (-i_cr * t, -gm * (1.0 - t * t))
            } else {
                (0.0, 0.0)
            };
            let (b1, db1) = buffer(-R_EQ * (i_node + b3 / R70 + p / R_RES_ADJ + fed));
            let (db1_2, db1_3) = (
                -db1 * R_EQ * (1.0 / R_RES_ADJ + d_fed) * db2,
                -db1 * R_EQ / R70 * db3,
            );
            let branch = (DIODE_SHARE * p - diode_v) / R_DIODES;
            let cell = R_INTEGRATOR / R_CELL;
            let (l2, dl2) = cell_floor(
                b1 + cell * b2 + R_INTEGRATOR * branch,
                R_INTEGRATOR,
                KNEE2_V,
            );
            let (l3, dl3) = cell_floor(b2 + cell * b3, R_INTEGRATOR, KNEE3_V);
            let e = exp((diode_v / nvt).clamp(-40.0, 40.0));
            let (diodes, d_diodes) = (DIODE_IS * (e - 1.0 / e), DIODE_IS * (e + 1.0 / e) / nvt);
            let rates = [-l2, -l3, (branch - diodes) / C19];
            let jacobian = [
                [
                    -dl2 * (db1_2 + cell * db2 + R_INTEGRATOR * DIODE_SHARE * db2 / R_DIODES),
                    -dl2 * db1_3,
                    dl2 * R_INTEGRATOR / R_DIODES,
                ],
                [-dl3 * db2, -dl3 * cell * db3, 0.0],
                [
                    DIODE_SHARE * db2 / (R_DIODES * C19),
                    0.0,
                    -(1.0 / R_DIODES + d_diodes) / C19,
                ],
            ];
            (rates, jacobian, b2, b3)
        };
        let weights = [omega, omega, 1.0];
        let start: [f64; 3] = std::array::from_fn(|k| self.x[k] + steps[k] * self.slopes[k]);
        nodal::dense_newton(&mut self.x, &[STEP_LIMIT; 3], TOLERANCE, ITERATIONS, |x| {
            let (rates, jacobian, ..) = slopes(*x);
            let half: [f64; 3] = std::array::from_fn(|k| steps[k] * weights[k]);
            let residual = std::array::from_fn(|k| x[k] - start[k] - half[k] * rates[k]);
            let jacobian = std::array::from_fn(|row| {
                std::array::from_fn(|k| {
                    f64::from(u8::from(row == k)) - half[row] * jacobian[row][k]
                })
            });
            (residual, jacobian)
        });
        let (rates, _, b2, b3) = slopes(self.x);
        self.slopes = std::array::from_fn(|k| weights[k] * rates[k]);
        self.c21_v += (b2 - c21_v) * self.c21_factor;
        b3
    }
}

struct Voice {
    osc1: Cem3340,
    osc2: Cem3340,
    /// The selected filter's node current, band-limited and up at the circuit's rate.
    vca_in: Oversampled<1>,
    /// The selected node's coupling's charge as the amperes it follows.
    coupling_amps: f64,
    coupling_factor: f64,
    four: FourPole,
    two: TwoPole,
    /// The filter that runs, U6 rather than U5.
    four_pole: bool,
    /// C28's charge as the volts it follows, U9's pole as the amperes it follows.
    c28_v: f64,
    c28_factor: f64,
    pole_amps: f64,
    pole_factor: f64,
    filter_env: Cem3310,
    loudness_env: Cem3310,
    /// D1's cathode at the last sample, Newton's start.
    d1_v: f64,
    key: u8,
    /// The glided key, `None` before the voice's first note; its place in OFFSET's spread, −1
    /// to 1.
    glided: Option<f64>,
    spread: f64,
    sounding: bool,
    /// Its note faded out since the last start.
    faded: bool,
    /// OSC 1's and OSC 2's octaves off 1 V an octave.
    residual: [f64; 2],
}

impl Voice {
    /// Voice `index`, its filters' noise from `seed`.
    fn new(c: &Controls, index: usize, seed: Option<u32>) -> Self {
        let vca_in = Oversampled::new(c.fs);
        let rate = vca_in.rate(c.fs);
        let factor = |hz: f64| 1.0 - exp(-TAU * hz / rate);
        Self {
            osc1: Cem3340::at_phase(PHASE0[index][0]),
            osc2: Cem3340::at_phase(PHASE0[index][1]),
            vca_in,
            coupling_amps: 0.0,
            coupling_factor: time::one_pole_factor(COUPLING_TAU_S, rate),
            four: FourPole::new(rate, seed),
            two: TwoPole::new(rate, seed),
            four_pole: c.four_pole,
            c28_v: 0.0,
            c28_factor: factor(C28_HZ),
            pole_amps: 0.0,
            pole_factor: factor(OUT_POLE_HZ),
            filter_env: Cem3310::new(),
            loudness_env: Cem3310::new(),
            d1_v: 0.0,
            key: 60,
            glided: None,
            spread: (index as f64 - 3.5) / 3.5,
            sounding: false,
            faded: false,
            residual: [0, 1].map(|osc| ft_residual(index, osc)),
        }
    }

    /// Its note starts: both envelopes attack from where they stand, from 0 after a fade; a
    /// voice from silence starts its filter at rest, its coupling settled and C28 empty.
    fn start(&mut self, c: &Controls, key: u8) {
        if !self.sounding {
            self.select(c);
            // shortcut: C28 starts empty, so the filter's own DC (up to 0.13 V at RES 0, the
            // resonance cell saturating on a narrow pulse) passes for its 10 ms; run the filter
            // ahead of the note if it is heard.
            self.c28_v = 0.0;
        }
        if self.faded {
            self.filter_env = Cem3310::new();
            self.loudness_env = Cem3310::new();
            self.faded = false;
        }
        self.filter_env.trigger();
        self.loudness_env.trigger();
        (self.key, self.sounding) = (key, true);
    }

    /// The 4053's choice: the selected filter from rest, its node's coupling settled.
    fn select(&mut self, c: &Controls) {
        self.four_pole = c.four_pole;
        if c.four_pole {
            self.four.rest();
        } else {
            self.two.rest();
        }
        self.coupling_amps = c.settled_amps();
    }

    /// F-ENV's octaves on OSC 2 for U11B's `u` volts.
    fn f_env_octaves(&mut self, c: &Controls, u: f64) -> f64 {
        self.d1_v = after_d1(u, c.d1_load, self.d1_v);
        c.f_env_gain * self.d1_v
    }

    /// The key portamento has reached, one sample on: a constant rate from the voice's last key,
    /// rounded to half steps with QUANTIZED; the voice's first note does not slide.
    fn glide(&mut self, g: &Glide) -> f64 {
        let target = f64::from(self.key);
        let glided = self.glided.get_or_insert(target);
        let step = g.step * (1.0 + g.offset * self.spread);
        *glided += (target - *glided).clamp(-step, step);
        if g.quantized { glided.round() } else { *glided }
    }

    /// U9's volts one sample on, the noise bus at `noise_v` for the sample's instants and the
    /// instrument's modulation `lines`: the oscillators, the mixer, the selected filter and the
    /// VCA at the circuit's rate, the cutoff held over the sample. A released voice below
    /// `RELEASED_V` of its loudness envelope is free and gives exactly 0.0.
    fn tick(
        &mut self,
        table: &BlepTable,
        c: &Controls,
        gate: bool,
        noise_v: &[f64],
        lines: &Lines,
    ) -> f64 {
        if c.four_pole != self.four_pole {
            self.select(c);
        }
        let filter_v = self
            .filter_env
            .tick(gate, &c.filter_rates, c.filter_sustain_v);
        let loudness_v = (self.loudness_env).tick(gate, &c.loudness_rates, c.loudness_sustain_v);
        let u = ota_volts(filter_v, c.modulation_amps);
        let e = if c.f_env {
            self.f_env_octaves(c, u)
        } else {
            0.0
        };
        let key_v = key_cv(self.glide(&c.glide));
        let [octaves1, octaves2] = c.octaves;
        let [residual1, residual2] = self.residual;
        let [shift1, shift2] = lines.octaves;
        let [width1, width2] = lines.pwm_v.map(|m| c.width(m));
        let increment1 = c.increment(key_v + octaves1 + residual1 + shift1);
        let out1 = (self.osc1).tick(table, increment1, width1, None);
        let sync = self.osc1.wrap().filter(|_| c.sync);
        let increment2 = c.increment(key_v + octaves2 + residual2 + e + shift2);
        let out2 = (self.osc2).tick(table, increment2, width2, sync);
        let amps = c.selected_amps(c.wave(0, &out1), c.wave(1, &out2));
        let corner_hz = c.cutoff_hz(key_v, u, lines.cutoff_v);
        let i_cr = c.i_cr[usize::from(!c.four_pole)];
        let i_abc = VCA_AMPS.at(loudness_v).0;
        let Self {
            vca_in,
            coupling_amps,
            coupling_factor,
            four,
            two,
            c28_v,
            c28_factor,
            pole_amps,
            pole_factor,
            ..
        } = self;
        let mut noise_v = noise_v.iter();
        let y = vca_in.tick([amps], |[amps]| {
            let noise = noise_v.next().expect("a noise value an instant");
            let coupled = amps + c.noise_gain * noise - *coupling_amps;
            *coupling_amps += coupled * *coupling_factor;
            let v = if c.four_pole {
                four.tick(coupled, corner_hz, i_cr)
            } else {
                two.tick(coupled, corner_hz, i_cr)
            };
            *c28_v += (v - *c28_v) * *c28_factor;
            let amps = i_abc * tanh(K_VCA * (v - *c28_v) / (2.0 * VT_25C));
            *pole_amps += (amps - *pole_amps) * *pole_factor;
            -R_OUT * *pole_amps
        });
        if (!gate) && (loudness_v < RELEASED_V) {
            self.sounding = false;
            return 0.0;
        }
        f64::from(y)
    }
}

/// What a voice does at a frame: its note starts, the share of its level, its gate.
#[derive(Clone, Copy, Debug, Default)]
struct VoiceTurn {
    start: bool,
    key: u8,
    share: f32,
    gate: bool,
}

/// What the instrument gives the voices a frame.
#[derive(Clone, Copy, Debug, Default)]
struct Frame {
    /// The noise bus at the frame's instants.
    noise_v: [f64; FACTOR],
    lines: Lines,
    turns: [VoiceTurn; VOICES],
}

/// The instrument's modulation at a sample: each oscillator's octaves (the frequency line, the
/// Modulation Panel, the bend), the frequency line's volts on VCFF and the PWM line's on each
/// width.
#[derive(Clone, Copy, Debug, Default)]
struct Lines {
    octaves: [f64; 2],
    cutoff_v: f64,
    pwm_v: [f64; 2],
}

/// A phase `increment` on, in 0 … 1.
fn advance(phase: f64, increment: f64) -> f64 {
    let phase = phase + increment;
    if phase >= 1.0 { phase - 1.0 } else { phase }
}

/// A triangle of `peak_v` at `phase`, from its bottom.
fn triangle(peak_v: f64, phase: f64) -> f64 {
    peak_v * (1.0 - 4.0 * (phase - 0.5).abs())
}

/// What the LFO, the Modulation Panel and the bend read, from the panel.
struct Modulation {
    lfo_increment: f64,
    /// SINE, SQUARE or S/H.
    lfo_wave: usize,
    /// U152's and U154's volts a unit of their tanh.
    fm_v: f64,
    pwm_v: f64,
    /// The frequency line's share on each oscillator and on VCFF, and the PWM line's on each
    /// width, 0 with the destination off.
    fm_osc: [f64; 2],
    fm_filter: f64,
    pwm_on: [f64; 2],
    panel_increment: f64,
    /// The triangle, the saw or the square.
    panel_wave: usize,
    /// DEPTH's octaves a volt of the panel's wave, and the lever's at its full.
    depth_gain: f64,
    lever_gain: f64,
    panel_on: [f64; 2],
    /// The bend's octaves at the lever's end on each oscillator.
    bend_octaves: [f64; 2],
}

impl Modulation {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let p = |index: usize| f64::from(params[index]);
        let on = |index: usize| if params[index] >= 0.5 { 1.0 } else { 0.0 };
        let fm_g = (on(FM_ON[0]) + on(FM_ON[1])) / R_FM_OSC + on(FM_FILTER) / R_FM_FILTER;
        let pwm_g = (on(PWM_ON[0]) + on(PWM_ON[1])) / R_PW_DEST;
        let panel_gain = |g: f64| PANEL_GAIN * g / PANEL_G.iter().sum::<f64>();
        let bend = if on(NARROW) > 0.0 { BEND_NARROW } else { 1.0 };
        Self {
            lfo_increment: lfo_hz(p(LFO_RATE)) / fs,
            lfo_wave: params[LFO_WAVE].round() as usize,
            fm_v: lfo_ota_volts(p(FM_DEPTH), fm_g),
            pwm_v: lfo_ota_volts(p(PWM_DEPTH), pwm_g),
            fm_osc: FM_ON.map(|index| FM_OSC_GAIN * on(index)),
            fm_filter: on(FM_FILTER),
            pwm_on: PWM_ON.map(on),
            panel_increment: panel_hz(p(PANEL_RATE)) / fs,
            panel_wave: params[PANEL_WAVE].round() as usize,
            depth_gain: panel_gain(PANEL_G[0] * p(PANEL_DEPTH)),
            lever_gain: panel_gain(PANEL_G[1]),
            panel_on: PANEL_ON.map(on),
            bend_octaves: [bend * (1.0 - on(OSC2_ONLY)), bend],
        }
    }
}

/// The instrument's LFO with its S/H, the Modulation Panel's LFO and the two levers, each free
/// running from its bottom.
struct Modulator {
    params: [f32; PARAMS],
    fs: f64,
    modulation: Modulation,
    lfo_phase: f64,
    /// U150's output as the volts it follows at the circuit's rate, and U148's held volts.
    sh_source_v: f64,
    sh_factor: f64,
    held_v: f64,
    panel_phase: f64,
    /// The MODULATION lever 0 … 1 and the PITCH BEND lever −1 … 1, each from its control or
    /// MIDI, the last wins.
    lever: f64,
    bend: f64,
}

impl Modulator {
    fn new(params: [f32; PARAMS], fs: f64) -> Self {
        Self {
            params,
            fs,
            modulation: Modulation::new(&params, fs),
            lfo_phase: 0.0,
            sh_source_v: 0.0,
            sh_factor: time::one_pole_factor(SH_TAU_S, FACTOR as f64 * fs),
            held_v: 0.0,
            panel_phase: 0.0,
            lever: f64::from(params[LEVER]),
            bend: f64::from(params[BEND]),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        self.modulation = Modulation::new(&self.params, self.fs);
        match index {
            LEVER => self.lever = f64::from(value),
            BEND => self.bend = f64::from(value),
            _ => {}
        }
    }

    /// The LFO's volts at U153's output one sample on, the noise bus at `noise_v` for the
    /// sample's instants; the S/H takes U150's output at the square's rise.
    fn lfo(&mut self, noise_v: &[f64; FACTOR]) -> f64 {
        let m = &self.modulation;
        for &v in noise_v {
            self.sh_source_v += (SH_GAIN * v - self.sh_source_v) * self.sh_factor;
        }
        let was_falling = self.lfo_phase >= 0.5;
        self.lfo_phase = advance(self.lfo_phase, m.lfo_increment);
        let falling = self.lfo_phase >= 0.5;
        if falling && (!was_falling) {
            self.held_v = self.sh_source_v;
        }
        match m.lfo_wave {
            0 => triangle(LFO_PEAK_V, self.lfo_phase),
            1 if falling => LFO_SQUARE_V,
            1 => 0.0,
            _ => self.held_v,
        }
    }

    /// The Modulation Panel's octaves on a bend line one sample on.
    fn panel(&mut self) -> f64 {
        let m = &self.modulation;
        self.panel_phase = advance(self.panel_phase, m.panel_increment);
        let phase = self.panel_phase;
        let wave_v = match m.panel_wave {
            0 => triangle(PANEL_PEAK_V, phase),
            1 => PANEL_PEAK_V * (2.0 * (2.0 * phase).fract() - 1.0),
            _ if phase < 0.5 => PANEL_PEAK_V,
            _ => -PANEL_PEAK_V,
        };
        (m.depth_gain + m.lever_gain * self.lever) * wave_v
    }

    /// The lines one sample on, the noise bus at `noise_v` for the sample's instants.
    fn tick(&mut self, noise_v: &[f64; FACTOR]) -> Lines {
        let shaped = tanh(K_LFO_OTA * self.lfo(noise_v) / (2.0 * VT_25C));
        let panel = self.panel();
        let m = &self.modulation;
        let (fm_v, pwm_v) = (m.fm_v * shaped, m.pwm_v * shaped);
        Lines {
            octaves: std::array::from_fn(|k| {
                m.fm_osc[k] * fm_v + m.panel_on[k] * panel + m.bend_octaves[k] * self.bend
            }),
            cutoff_v: m.fm_filter * fm_v,
            pwm_v: m.pwm_on.map(|on| on * pwm_v),
        }
    }
}

/// The keys on the voices: the rotation, the HOLD footswitch holding released keys' voices.
struct Front {
    policy: VoicePolicy,
    slots: [Slot<u8>; VOICES],
    /// The voice after the last one taken.
    next: usize,
    /// The keys held, a bit each.
    down: u128,
    pedal: bool,
    /// UNISON's keys; `None` in poly.
    unison: Option<LowestKey>,
    /// The key all eight voices play in UNISON.
    unison_key: u8,
}

impl Front {
    fn new(fs: f64, unison: bool) -> Self {
        Self {
            policy: VoicePolicy::new(fs),
            slots: std::array::from_fn(|_| Slot::new(60)),
            next: 0,
            down: 0,
            pedal: false,
            unison: unison.then(LowestKey::default),
            unison_key: 60,
        }
    }

    /// A key on the voices; velocity, cutoff and balance are not heard. A key struck again is a
    /// new key; the footswitch's voices are given up, in the order taken, before a held one is
    /// stolen. In UNISON all eight play the lowest held key and only a key struck with none held
    /// starts them.
    fn play(&mut self, play: Play) {
        match (play, self.unison.as_mut()) {
            (Play::On { key, .. }, Some(keys)) => {
                self.down |= 1 << key;
                let triggers = keys.press(key);
                self.unison_key = keys.lowest().expect("the key just pressed");
                if triggers {
                    for voice in 0..VOICES {
                        self.policy.take(&mut self.slots, voice, key, false);
                    }
                }
            }
            (Play::Off { key }, Some(keys)) => {
                self.down &= !(1 << key);
                keys.release(key);
                match keys.lowest() {
                    Some(lowest) => self.unison_key = lowest,
                    None if !self.pedal => VoicePolicy::release_all(&mut self.slots),
                    None => {}
                }
            }
            (Play::On { key, .. }, None) => {
                self.down |= 1 << key;
                let down = self.down;
                let key_up = |&note: &u8| down & (1 << note) == 0;
                (self.policy).note_on_cyclic(&mut self.slots, &mut self.next, key_up, key);
            }
            (Play::Off { key }, None) => {
                self.down &= !(1 << key);
                if !self.pedal {
                    VoicePolicy::release(&mut self.slots, |&note| note == key);
                }
            }
        }
    }

    fn set_pedal(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            let held = self.down;
            if self.unison.is_some() {
                if held == 0 {
                    VoicePolicy::release_all(&mut self.slots);
                }
            } else {
                VoicePolicy::release(&mut self.slots, |&note| held & (1 << note) == 0);
            }
        }
    }

    /// UNISON switched under held keys sends their notes to their release.
    fn set_unison(&mut self, on: bool) {
        if on != self.unison.is_some() {
            self.release_all();
            self.unison = on.then(LowestKey::default);
        }
    }

    fn release_all(&mut self) {
        self.down = 0;
        if let Some(keys) = self.unison.as_mut() {
            keys.clear();
        }
        VoicePolicy::release_all(&mut self.slots);
    }

    fn tick(&mut self) -> [VoiceTurn; VOICES] {
        std::array::from_fn(|voice| {
            let slot = &mut self.slots[voice];
            let (start, share) = match self.policy.tick(slot) {
                Turn::Start => (true, 1.0),
                Turn::Sound(share) => (false, share),
            };
            VoiceTurn {
                start,
                key: if self.unison.is_some() {
                    self.unison_key
                } else {
                    slot.note
                },
                share,
                gate: slot.gate,
            }
        })
    }
}

/// Four voices rendering the block's frames into their stereo bus.
struct Group {
    table: BlepTable,
    params: [f32; PARAMS],
    controls: Controls,
    /// Its first voice's index.
    first: usize,
    voices: [Voice; GROUP_VOICES],
    /// The block's parameters at their frames, in order; at most a block's frames.
    cues: Vec<(usize, usize, f32)>,
    frames: Vec<Frame>,
    bus: [Vec<f32>; 2],
}

impl Group {
    fn new(params: [f32; PARAMS], first: usize, fs: f64, max_block: usize) -> Self {
        let controls = Controls::new(&params, fs);
        Self {
            table: BlepTable::new(),
            voices: std::array::from_fn(|i| {
                let index = first + i;
                Voice::new(&controls, index, Some(CHIP_SEED + index as u32))
            }),
            params,
            controls,
            first,
            cues: Vec::with_capacity(max_block),
            frames: vec![Frame::default(); max_block],
            bus: [vec![0.0; max_block], vec![0.0; max_block]],
        }
    }

    /// A cue past the room makes the block's cues so far take effect at its start, in order.
    fn cue(&mut self, frame: usize, index: usize, value: f32) {
        if self.cues.len() == self.cues.capacity() {
            for i in 0..self.cues.len() {
                let (_, index, value) = self.cues[i];
                self.params[index] = value;
            }
            self.cues.clear();
            self.controls = Controls::new(&self.params, self.controls.fs);
        }
        self.cues.push((frame, index, value));
    }

    fn run(&mut self, frames: Range<usize>) {
        for frame in frames {
            let Frame {
                noise_v,
                lines,
                turns,
            } = &self.frames[frame];
            let mut sum = [0.0; 2];
            for (i, voice) in self.voices.iter_mut().enumerate() {
                let turn = turns[self.first + i];
                if turn.start {
                    voice.start(&self.controls, turn.key);
                }
                voice.key = turn.key;
                if !voice.sounding {
                    continue;
                }
                voice.faded |= turn.share < 1.0;
                let y = voice.tick(&self.table, &self.controls, turn.gate, noise_v, lines);
                let y = f64::from(turn.share) * y;
                let [left, right] = self.controls.pan[self.first + i];
                sum[0] += left * y;
                sum[1] += right * y;
            }
            self.bus[0][frame] = sum[0] as f32;
            self.bus[1][frame] = sum[1] as f32;
        }
    }
}

impl VoiceGroup for Group {
    fn render(&mut self, frames: usize) {
        let mut start = 0;
        for i in 0..self.cues.len() {
            let (frame, index, value) = self.cues[i];
            self.run(start..frame);
            start = frame;
            self.params[index] = value;
            self.controls = Controls::new(&self.params, self.controls.fs);
        }
        self.cues.clear();
        self.run(start..frames);
    }
}

fn group_mut(group: &mut Box<dyn VoiceGroup>) -> &mut Group {
    (group.as_mut() as &mut dyn Any)
        .downcast_mut()
        .expect("Clorinda's own groups")
}

struct Clorinda {
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    front: Front,
    noise: NoiseBus,
    modulator: Modulator,
    /// VOLUME's gain over the full scale.
    volume: f64,
    /// The block's frames for the voices.
    frames: Vec<Frame>,
    /// Two `Group`s, voices 1–4 and 5–8.
    groups: Vec<Box<dyn VoiceGroup>>,
}

impl Clorinda {
    fn new(state: &ClorindaState, fs: f64, max_block: usize) -> Self {
        let groups = (0..VOICES / GROUP_VOICES)
            .map(|group| {
                let group = Group::new(state.params, group * GROUP_VOICES, fs, max_block);
                Box::new(group) as Box<dyn VoiceGroup>
            })
            .collect();
        Self {
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            front: Front::new(fs, state.params[UNISON] >= 0.5),
            noise: NoiseBus::new(FACTOR as f64 * fs),
            modulator: Modulator::new(state.params, fs),
            volume: volume_gain(f64::from(state.params[VOLUME])) / FULL_SCALE_V,
            frames: vec![Frame::default(); max_block],
            groups,
        }
    }

    fn fill(&mut self, frames: Range<usize>) {
        for frame in &mut self.frames[frames] {
            frame.noise_v = std::array::from_fn(|_| self.noise.tick());
            frame.lines = self.modulator.tick(&frame.noise_v);
            frame.turns = self.front.tick();
        }
    }

    fn event(&mut self, frame: usize, kind: EventKind) {
        let Self {
            player,
            patterns,
            front,
            modulator,
            ..
        } = self;
        let mut on_voices = |play: Play| front.play(play);
        match kind {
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
            }) => front.set_pedal(value >= 64),
            EventKind::Midi(Midi::Control {
                controller: 1,
                value,
                ..
            }) => modulator.lever = f64::from(value) / 127.0,
            EventKind::Midi(Midi::PitchBend { value, .. }) => {
                modulator.bend = ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
            }
            EventKind::Param { index, value } => {
                let index = usize::from(index);
                modulator.set_param(index, value);
                if index == UNISON {
                    front.set_unison(value >= 0.5);
                }
                if index == VOLUME {
                    self.volume = volume_gain(f64::from(value)) / FULL_SCALE_V;
                }
                for group in &mut self.groups {
                    group_mut(group).cue(frame, index, value);
                }
            }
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
            EventKind::Play | EventKind::Stop => {
                player.end_all(&mut |_| {});
                front.release_all();
            }
            EventKind::Midi(_) | EventKind::Step { .. } => {}
        }
    }
}

impl Module for Clorinda {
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

    /// Hands each group the block's frames and its parameters at their frames.
    fn begin(&mut self, block: &mut Block<'_>) {
        let frames = block.frames();
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.fill(start..event.frame);
            start = event.frame;
            self.event(event.frame, event.kind);
        }
        self.fill(start..frames);
        for group in &mut self.groups {
            group_mut(group).frames[..frames].copy_from_slice(&self.frames[..frames]);
        }
    }

    /// The groups' buses summed through VOLUME onto the outputs.
    fn end(&mut self, block: &mut Block<'_>) {
        let frames = block.frames();
        for output in &mut block.outputs {
            output.fill(0.0);
        }
        for group in &self.groups {
            let group = (group.as_ref() as &dyn Any)
                .downcast_ref::<Group>()
                .expect("Clorinda's own groups");
            for (output, bus) in block.outputs.iter_mut().zip(&group.bus) {
                for (y, x) in output.iter_mut().zip(&bus[..frames]) {
                    *y += (self.volume * f64::from(*x)) as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::{BLOCK, note, note_off, process_stereo};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};
    use cleo_dsp::{DenormalGuard, LATENCY, MAX_FACTOR, Oversampler};
    use cleo_engine::{Command, Engine, EngineSetup, NodeId};
    use realfft::num_complex::Complex64;
    use std::time::Instant;

    fn state(params: &[(usize, f32)]) -> ClorindaState {
        let mut state = ClorindaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn controls(params: &[(usize, f32)], fs: f64) -> Controls {
        Controls::new(&state(params).params, fs)
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    /// Oscillator `osc`'s frequency on `key` with nothing moving it.
    fn osc_hz(c: &Controls, osc: usize, key: f64) -> f64 {
        C0_HZ * (key_cv(key) + c.octaves[osc]).exp2()
    }

    /// U9's volts of voice `index` held on `key` for `seconds`, the noise bus running.
    fn held(c: &Controls, index: usize, key: u8, seconds: f64) -> Vec<f32> {
        held_voice(c, Voice::new(c, index, None), key, seconds)
    }

    fn held_voice(c: &Controls, mut voice: Voice, key: u8, seconds: f64) -> Vec<f32> {
        let table = BlepTable::new();
        voice.start(c, key);
        let mut noise = NoiseBus::new(FACTOR as f64 * c.fs);
        (0..(seconds * c.fs) as usize)
            .map(|_| {
                let noise_v: [f64; FACTOR] = std::array::from_fn(|_| noise.tick());
                voice.tick(&table, c, true, &noise_v, &Lines::default()) as f32
            })
            .collect()
    }

    /// From 0.1 s on, past C28's, the band limit's and the envelope's settling.
    fn steady(signal: &[f32], fs: f64) -> &[f32] {
        &signal[(0.1 * fs) as usize..]
    }

    fn mean(signal: &[f32]) -> f64 {
        signal.iter().map(|&x| f64::from(x)).sum::<f64>() / signal.len() as f64
    }

    fn ac_rms(signal: &[f64]) -> f64 {
        let mean = signal.iter().sum::<f64>() / signal.len() as f64;
        let power = signal.iter().map(|&x| (x - mean).powi(2));
        (power.sum::<f64>() / signal.len() as f64).sqrt()
    }

    const OSC1_ALONE: [(usize, f32); 1] = [(OSC2_FULL, 0.0)];
    const OSC2_ALONE: [(usize, f32); 1] = [(FILTER_OSC1, 0.0)];

    #[test]
    fn every_key_c0_to_c5_at_frequency_0_half_and_1_of_both_oscillators_is_a_volt_an_octave() {
        for p in [0.0, 0.5, 1.0_f32] {
            let c = controls(
                &[
                    (OSC1_FREQUENCY, -24.0 + 48.0 * p),
                    (OSC2_FREQUENCY, -24.0 + 60.0 * p),
                ],
                48000.0,
            );
            for key in 36..=96 {
                let key = f64::from(key);
                let octaves1 = (4.0 * f64::from(p)).round() - 2.0;
                let half_steps2 = (60.0 * f64::from(p)).round() - 24.0;
                let expected = [
                    440.0 * ((key - 69.0) / 12.0 + octaves1).exp2(),
                    440.0 * ((key - 69.0 + half_steps2) / 12.0).exp2(),
                ];
                for (osc, expected) in expected.into_iter().enumerate() {
                    let off = cents(osc_hz(&c, osc, key), expected);
                    assert!(off.abs() < 0.01, "OSC {} key {key} at {p}: {off}", osc + 1);
                }
            }
        }
        assert_eq!(key_cv(100.0), KEY_TOP_V, "E5's CV");
        assert_eq!(key_cv(127.0), KEY_TOP_V, "held at E5's CV");
        assert_eq!(key_cv(12.0), 0.0, "held at C0's");
    }

    #[test]
    fn each_residual_is_within_half_an_ft_code_and_the_sixteen_are_its_points() {
        let mut points: Vec<f64> = (0..VOICES)
            .flat_map(|voice| [0, 1].map(|osc| ft_residual(voice, osc) / FT_OCTAVES + 0.5))
            .collect();
        points.sort_by(f64::total_cmp);
        for (i, point) in points.into_iter().enumerate() {
            assert!(
                (16.0 * point - (i as f64 + 0.5)).abs() < 1e-12,
                "{i}: {point}"
            );
        }
        let cents = |voice, osc| 1200.0 * ft_residual(voice, osc);
        assert!((1200.0 * FT_OCTAVES - 0.208_333).abs() < 1e-6);
        assert!((cents(0, 0) + 0.046).abs() < 5e-4, "voice 1's OSC 1");
        assert!((cents(7, 0) - 0.098).abs() < 5e-4, "voice 8's OSC 1");
        assert!((cents(5, 1) - 0.085).abs() < 5e-4, "voice 6's OSC 2");
    }

    /// Voice 8 sounds the formula plus its residuals, voice 1 with them zeroed the formula.
    #[test]
    fn both_oscillators_sound_their_pitch() {
        for fs in RATES {
            for (key, semitones, expected) in [
                (36, -24.0, C0_HZ),
                (69, 0.0, 440.0),
                (96, 24.0, 8_372.018_089_619_156),
            ] {
                let c1 = controls(&[(OSC1_FREQUENCY, semitones), OSC1_ALONE[0]], fs);
                let c2 = controls(&[(OSC2_FREQUENCY, semitones), OSC2_ALONE[0]], fs);
                for (osc, c) in [c1, c2].iter().enumerate() {
                    let exact = Voice {
                        residual: [0.0; 2],
                        ..Voice::new(c, 0, None)
                    };
                    for (index, voice) in [(0, exact), (7, Voice::new(c, 7, None))] {
                        let residual = voice.residual[osc];
                        let y = held_voice(c, voice, key, 4.1);
                        let hz = period_frequency(steady(&y, fs), fs).unwrap();
                        let off = cents(hz, expected * residual.exp2());
                        let at = format!("voice {} OSC {} key {key}, {fs} Hz", index + 1, osc + 1);
                        assert!(off.abs() < 0.01, "{at}: {off}");
                    }
                }
            }
        }
    }

    #[test]
    fn master_tune_spans_240_cents_with_its_dead_zone_and_moves_the_cutoff_with_track_only() {
        for (p, expected) in [
            (0.0, -239.6),
            (0.25, -90.9),
            (0.45, -1.8),
            (0.55, 1.8),
            (0.75, 90.9),
            (1.0, 239.6),
        ] {
            let cents = 1200.0 * master_tune_octaves(p);
            assert!((cents - expected).abs() < 0.1, "{p}: {cents}");
        }
        assert_eq!(master_tune_octaves(0.5), 0.0);
        for p in [0.0, 0.1, 0.3, 0.45, 0.49] {
            let sum = master_tune_octaves(p) + master_tune_octaves(1.0 - p);
            assert!(sum.abs() < 1e-12, "{p}: {sum}");
        }
        for i in 0..=100 {
            let p = 0.45 + 0.001 * f64::from(i);
            let cents = 1200.0 * master_tune_octaves(p);
            assert!(cents.abs() <= 2.0, "{p}: {cents}");
        }
        let fs = 48000.0;
        let tune = master_tune_octaves(1.0);
        for track in [0.0, 1.0] {
            let at = |p: f32| controls(&[(MASTER_TUNE, p), (TRACK, track)], fs);
            let (centre, top) = (at(0.5), at(1.0));
            for osc in 0..2 {
                assert_eq!(
                    top.octaves[osc],
                    centre.octaves[osc] + tune,
                    "OSC {}",
                    osc + 1
                );
            }
            let moved = (top.cutoff_hz(1.0, 0.0, 0.0) / centre.cutoff_hz(1.0, 0.0, 0.0)).log2();
            assert!(
                (moved - f64::from(track) * tune).abs() < 1e-12,
                "TRACK {track}: {moved}"
            );
        }
        let state = ClorindaState::default();
        let module_controls = state.module_controls();
        assert_eq!(module_controls[0], "master-tune", "no preset holds it");
        assert_eq!(state.params[MASTER_TUNE], 0.5);
        for voice in 0..VOICES {
            assert_eq!(module_controls[1 + voice], format!("pan-{}", voice + 1));
            assert_eq!(state.params[PAN + voice], PAN0[voice] as f32);
        }
        assert_eq!(module_controls.len(), 1 + VOICES);
    }

    /// The model's level on C2 at the defaults (OSC 2 on OSC 1's pitch, the 4-pole open with
    /// TRACK), every oscillator at its residual and start phase: 5.748 against 1.399 V rms.
    #[test]
    fn unisons_level_on_one_key_is_the_models_against_one_voice() {
        let _guard = DenormalGuard::new();
        for fs in RATES {
            let level = |unison: f32| {
                let start = (0.5 * fs) as usize;
                let events = [(0, note(48, 100))];
                let [left, right] = render_module(&[(UNISON, unison)], fs, 1.5, &events);
                let sum = (left.iter().zip(&right)).map(|(&l, &r)| f64::from(l) + f64::from(r));
                let power = sum.skip(start).map(|x| x * x).sum::<f64>();
                power / (left.len() - start) as f64
            };
            let db = 10.0 * (level(1.0) / level(0.0)).log10();
            assert!((db - 12.28).abs() < 0.5, "{fs} Hz: {db}");
        }
    }

    #[test]
    fn detune_spans_30_cents_either_way_and_is_exactly_0_in_its_dead_zone() {
        for (p, expected) in [
            (0.0, -30.0),
            (0.25, -14.210_526),
            (0.75, 14.210_526),
            (1.0, 30.0),
        ] {
            let off = 1200.0 * detune_octaves(p) - expected;
            assert!(off.abs() < 0.01, "{p}: {off}");
        }
        for p in [0.4751, 0.48, 0.5, 0.52, 0.5249] {
            assert_eq!(detune_octaves(p), 0.0, "{p}");
        }
        let c = controls(&[(DETUNE, 1.0)], 48000.0);
        let off = cents(osc_hz(&c, 1, 69.0), 440.0) - 30.0;
        assert!(off.abs() < 0.01, "on OSC 2: {off}");
        assert_eq!(c.octaves[0], MIDDLE_OCTAVES, "OSC 1 left alone");
    }

    #[test]
    fn each_wave_through_the_voice_aliases_at_most_80_db_down_from_c0_to_c9() {
        for fs in RATES {
            for (key, semitones) in [(36, -24.0), (60, 0.0), (69, 0.0), (96, 0.0), (96, 24.0)] {
                let len = (40.0 * fs
                    / osc_hz(&controls(&[(OSC1_FREQUENCY, semitones)], fs), 0, 96.0))
                .max(1.0);
                let fundamental = osc_hz(
                    &controls(&[(OSC1_FREQUENCY, semitones)], fs),
                    0,
                    f64::from(key),
                );
                let len = (40.0 * fs / fundamental)
                    .log2()
                    .ceil()
                    .exp2()
                    .max(65536.0)
                    .max(len);
                for (wave, width) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] {
                    let params = [
                        (OSC1_FREQUENCY, semitones),
                        (OSC1_WAVE, wave),
                        (PULSE_WIDTH, width),
                        OSC1_ALONE[0],
                    ];
                    let y = held(&controls(&params, fs), 0, key, 0.11 + len / fs);
                    let alias = alias_db(steady(&y, fs), fundamental, fs);
                    assert!(
                        alias <= -80.0,
                        "{fs} Hz, key {key} {semitones}, wave {wave} {width}: {alias}"
                    );
                }
            }
        }
    }

    #[test]
    fn synced_osc_2_stays_80_db_down_off_osc_1s_harmonics_with_osc_1_off() {
        for fs in RATES {
            for wave in [0.0, 1.0] {
                for ratio in [1.5, 2.37, 3.9_f64] {
                    let mut c = controls(&[(SYNC, 1.0), (OSC2_WAVE, wave), OSC2_ALONE[0]], fs);
                    c.octaves[1] = c.octaves[0] + ratio.log2();
                    let y = held(&c, 0, 57, 0.11 + 65536.0 / fs);
                    let alias = alias_db(steady(&y, fs), osc_hz(&c, 0, 57.0), fs);
                    assert!(alias <= -80.0, "{fs} Hz, wave {wave}, {ratio}: {alias}");
                }
            }
        }
    }

    #[test]
    fn the_pulse_is_high_for_50_68_4_and_86_9_percent_at_pulse_width_0_half_and_1() {
        let fs = 48000.0;
        for (p, expected) in [(0.0, 0.5), (0.5, 0.684_375), (1.0, 0.868_75)] {
            let c = controls(&[(PULSE_WIDTH, p)], fs);
            assert!(
                (c.width(0.0) - expected).abs() < 1e-12,
                "{p}: {}",
                c.width(0.0)
            );
            let table = BlepTable::new();
            let mut core = Cem3340::new();
            let increment = 220.0 / fs;
            let pulse: Vec<f32> = (0..(fs as usize))
                .map(|_| core.tick(&table, increment, c.width(0.0), None).pulse)
                .collect();
            let high = mean(&pulse[LATENCY..LATENCY + 48000 / 220 * 220]);
            assert!((high - expected).abs() < 1e-3, "{p}: measured {high}");
        }
    }

    /// Each oscillator's currents into the two nodes at A3, the saw or the 50 % pulse.
    fn node_rms(params: &[(usize, f32)], osc: usize, pulse: bool) -> [f64; 2] {
        let fs = 48000.0;
        let c = controls(params, fs);
        let table = BlepTable::new();
        let mut core = Cem3340::new();
        let period = 48000.0 / 220.0;
        let amps: Vec<[f64; 2]> = (0..(fs as usize))
            .map(|_| core.tick(&table, 220.0 / fs, 0.5, None))
            .skip(LATENCY)
            .take((100.0 * period) as usize)
            .map(|out| {
                let v = if pulse {
                    PULSE_TOP_V * f64::from(out.pulse)
                } else {
                    f64::from(out.saw)
                };
                if osc == 0 {
                    c.node_amps(v, 0.0)
                } else {
                    c.node_amps(0.0, v)
                }
            })
            .collect();
        [0, 1].map(|node| ac_rms(&amps.iter().map(|a| a[node]).collect::<Vec<_>>()))
    }

    #[test]
    fn the_mixers_currents_into_each_node_and_half_7_10_db_under_full() {
        let half = [(OSC2_FULL, 0.0), (OSC2_HALF, 1.0)];
        for (name, amps, expected) in [
            ("OSC 1 saw", node_rms(&[], 0, false), [13.07, 6.12]),
            ("OSC 1 pulse", node_rms(&[], 0, true), [17.73, 8.30]),
            ("OSC 2 saw FULL", node_rms(&[], 1, false), [12.83, 5.83]),
            ("OSC 2 saw HALF", node_rms(&half, 1, false), [5.67, 2.58]),
        ] {
            for (amps, expected) in amps.into_iter().zip(expected) {
                let micro = 1e6 * amps;
                assert!((micro / expected - 1.0).abs() < 0.005, "{name}: {micro}");
            }
        }
        let n2 = |params: &[(usize, f32)]| controls(params, 48000.0).gains[1][0];
        let db = 20.0 * (n2(&half) / n2(&[])).log10();
        assert!((db + 7.10).abs() < 0.01, "HALF: {db}");
        assert_eq!(n2(&[(OSC2_HALF, 1.0)]), n2(&[]), "HALF and FULL sound FULL");
        assert_eq!(n2(&[(OSC2_FULL, 0.0)]), 0.0, "OSC 2 off");
        assert_eq!(
            controls(&OSC2_ALONE, 48000.0).gains[0],
            [0.0; 2],
            "OSC 1 off"
        );
        let noise = controls(&[(NOISE, 1.0)], 48000.0).noise_gain * NOISE_RMS_V;
        assert!((1e6 * noise / 4.24 - 1.0).abs() < 0.005, "NOISE: {noise}");
    }

    /// The power from `low` to `high` Hz of `signal` at `rate`.
    fn band_power(signal: &[f64], rate: f64, low: f64, high: f64) -> f64 {
        let mut input = signal.to_vec();
        let fft = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(input.len());
        let mut spectrum = fft.make_output_vec();
        fft.process(&mut input, &mut spectrum).unwrap();
        let hz = rate / signal.len() as f64;
        let bins = (low / hz).ceil() as usize..=(high / hz) as usize;
        let n = signal.len() as f64;
        // a one-sided bin's share of the mean square
        bins.map(|k| 2.0 * spectrum[k].norm_sqr() / (n * n)).sum()
    }

    #[test]
    fn the_pink_bus_falls_3_db_an_octave_and_is_1_4_v_rms_over_the_audio_band() {
        for fs in RATES {
            let rate = FACTOR as f64 * fs;
            let mut bus = NoiseBus::new(rate);
            let db = |hz: f64| {
                let power: f64 = bus.sections.iter().map(|s| s.power(hz, rate)).product();
                10.0 * power.log10()
            };
            for k in 0..10 {
                let hz = 20.0 * f64::from(1_u32 << k);
                let slope = db(2.0 * hz) - db(hz);
                assert!((slope + 3.0).abs() < 0.15, "{fs} Hz, {hz} Hz: {slope}");
            }
            let n = 1 << (22 + u32::from(fs > 50000.0));
            let samples: Vec<f64> = (0..n).map(|_| bus.tick()).collect();
            let rms = band_power(&samples, rate, BAND_HZ[0], BAND_HZ[1]).sqrt();
            assert!((rms / NOISE_RMS_V - 1.0).abs() < 0.01, "{fs} Hz: {rms}");
        }
    }

    #[test]
    fn the_envelopes_time_constants_peak_and_decay() {
        for (p, expected) in [
            (0.0, 1.128e-3),
            (0.25, 0.011_665_2),
            (0.5, 0.120_635_7),
            (0.75, 1.247_553),
            (1.0, 12.901_566),
        ] {
            let tau = envelope_tau_s(p);
            assert!((tau / expected - 1.0).abs() < 1e-3, "{p}: {tau}");
        }
        for fs in RATES {
            let params = [
                (LOUDNESS_ENV + ATTACK, 0.5),
                (LOUDNESS_ENV + DECAY, 0.5),
                (LOUDNESS_ENV + SUSTAIN, 0.0),
            ];
            let c = controls(&params, fs);
            let tau = envelope_tau_s(0.5);
            let mut envelope = Cem3310::new();
            let volts: Vec<f64> = (0..(2.0 * fs) as usize)
                .map(|_| envelope.tick(true, &c.loudness_rates, c.loudness_sustain_v))
                .collect();
            let peak = volts.iter().position(|&v| v >= CEM3310_PEAK_V).unwrap();
            let peak_s = peak as f64 / fs;
            let expected = tau * (6.5_f64 / 1.5).ln();
            assert!(
                (peak_s - expected).abs() <= 1.0 / fs,
                "{fs} Hz: peak {peak_s}"
            );
            let fallen = (peak..volts.len())
                .find(|&i| volts[i] < CEM3310_PEAK_V / std::f64::consts::E)
                .unwrap();
            let decay_s = (fallen - peak) as f64 / fs;
            assert!(
                (decay_s - tau).abs() <= 1.0 / fs,
                "{fs} Hz: decay {decay_s}"
            );
        }
    }

    fn f_env(voice: &mut Voice, c: &Controls, envelope_v: f64) -> f64 {
        voice.f_env_octaves(c, ota_volts(envelope_v, c.modulation_amps))
    }

    #[test]
    fn f_env_moves_osc_2_an_octave_at_full_modulation_and_the_5_v_peak_past_d1s_threshold() {
        let octaves = |envelope_v: f64, modulation: f32| {
            let c = controls(&[(MODULATION, modulation), (F_ENV, 1.0)], 48000.0);
            f_env(&mut Voice::new(&c, 0, None), &c, envelope_v)
        };
        for (modulation, expected) in [
            (0.2, 0.057_078),
            (0.3, 0.168_415),
            (0.5, 0.402_388),
            (0.75, 0.700_155),
        ] {
            let e = octaves(5.0, modulation);
            assert!((e - expected).abs() < 1e-3, "MODULATION {modulation}: {e}");
        }
        for (envelope_v, expected) in [
            (0.25, 0.055_639),
            (0.5, 0.159_819),
            (1.0, 0.360_296),
            (2.5, 0.780_780),
        ] {
            let e = octaves(envelope_v, 1.0);
            assert!((e - expected).abs() < 1e-3, "{envelope_v} V: {e}");
        }
        assert!((octaves(5.0, 1.0) - 1.0).abs() < 1e-9, "full");
        assert!(
            (*R_FENV_SUM / 845.5e3 - 1.0).abs() < 1e-4,
            "{}",
            *R_FENV_SUM
        );
        assert_eq!(octaves(-5.0, 1.0), 0.0, "D1 blocks");
        let drop = DIODE_N * VT_25C * (15.0 / (R_D1 * DIODE_IS)).ln_1p();
        assert!(drop < D1_MOST_V, "{drop}");
        let c = controls(&[(MODULATION, 1.0), (F_ENV, 1.0)], 48000.0);
        let mut voice = Voice::new(&c, 0, None);
        for envelope_v in [5.0, 0.1, 2.5, 0.0, 4.0] {
            let warm = f_env(&mut voice, &c, envelope_v);
            let cold = f_env(&mut Voice::new(&c, 0, None), &c, envelope_v);
            assert!(
                (warm - cold).abs() < 1e-12,
                "{envelope_v} V: {warm} against {cold}"
            );
        }
    }

    #[test]
    fn the_vca_follows_the_loudness_envelope_through_q3_and_aliases_100_db_down_at_a3() {
        let full = VCA_AMPS.at(CEM3310_PEAK_V).0;
        for (sustain, expected) in [
            (0.5, -7.215_566),
            (0.2, -19.767_462),
            (0.1, -44.803_668),
            (0.05, -120.759_196),
        ] {
            let db = 20.0 * (VCA_AMPS.at(CEM3310_PEAK_V * sustain).0 / full).log10();
            assert!((db - expected).abs() < 0.1, "SUSTAIN {sustain}: {db}");
        }
        for fs in RATES {
            let c = controls(&OSC1_ALONE, fs);
            let y = held(&c, 0, 57, 0.11 + 65536.0 / fs);
            let alias = alias_db(steady(&y, fs), osc_hz(&c, 0, 57.0), fs);
            assert!(alias <= -100.0, "{fs} Hz: {alias}");
        }
    }

    #[test]
    fn volume_is_linear_past_d1_0_478_at_half_and_0_below_0_043() {
        for (p, expected) in [(0.05, 0.007_687_8), (0.5, 0.477_730), (1.0, 1.0)] {
            let gain = volume_gain(p);
            assert!((gain - expected).abs() < 1e-5, "{p}: {gain}");
        }
        assert_eq!(volume_gain(0.042), 0.0);
        assert_eq!(volume_gain(0.0), 0.0);
    }

    /// The voice the key takes.
    fn press(front: &mut Front, key: u8) -> usize {
        front.play(Play::On {
            key,
            velocity: 100,
            cutoff: 64,
            balance: 64,
        });
        (front.next + VOICES - 1) % VOICES
    }

    fn release(front: &mut Front, key: u8) {
        front.play(Play::Off { key });
    }

    /// The voices whose notes wait for a fade, the steals: at a fade's second sample.
    fn fading(front: &mut Front) -> Vec<usize> {
        front.tick();
        let turns = front.tick();
        (0..VOICES)
            .filter(|&voice| turns[voice].share < 1.0)
            .collect()
    }

    fn settle(front: &mut Front) {
        for _ in 0..100 {
            front.tick();
        }
    }

    #[test]
    fn keys_take_the_voices_in_rotation_and_a_ninth_steals_the_oldest_held() {
        let mut front = Front::new(48000.0, false);
        let keys: Vec<usize> = [60, 62, 64].map(|key| press(&mut front, key)).to_vec();
        assert_eq!(keys, [0, 1, 2], "in turn");
        release(&mut front, 60);
        assert_eq!(press(&mut front, 65), 3, "on past a released voice");
        for key in [67, 69, 71, 72] {
            press(&mut front, key);
        }
        assert_eq!(press(&mut front, 74), 0, "round to the released voice 1");
        settle(&mut front);
        assert_eq!(press(&mut front, 76), 1, "62's voice, the oldest held");
        assert_eq!(fading(&mut front), [1], "stolen with a fade");
        settle(&mut front);
        release(&mut front, 64);
        release(&mut front, 67);
        assert_eq!(press(&mut front, 77), 2, "released voices first, in turn");
        assert_eq!(fading(&mut front), [], "none stolen");
        let mut front = Front::new(48000.0, false);
        for expected in 0..=VOICES {
            assert_eq!(press(&mut front, 60), expected % VOICES, "struck again");
            settle(&mut front);
            release(&mut front, 60);
        }
    }

    #[test]
    fn unison_plays_the_lowest_held_key_on_all_eight_with_a_single_trigger() {
        let starts = |turns: &[VoiceTurn; VOICES]| turns.iter().filter(|t| t.start).count();
        let keys = |turns: &[VoiceTurn; VOICES]| turns.map(|t| t.key);
        let gates = |turns: &[VoiceTurn; VOICES]| turns.map(|t| t.gate);
        let mut front = Front::new(48000.0, true);
        press(&mut front, 60);
        let turns = front.tick();
        assert_eq!(starts(&turns), VOICES, "all eight start");
        assert_eq!(keys(&turns), [60; VOICES]);
        settle(&mut front);
        press(&mut front, 55);
        let turns = front.tick();
        assert_eq!(
            (starts(&turns), keys(&turns)),
            (0, [55; VOICES]),
            "lower, no retrigger"
        );
        press(&mut front, 64);
        assert_eq!(keys(&front.tick()), [55; VOICES], "the lowest has priority");
        release(&mut front, 55);
        let turns = front.tick();
        assert_eq!(
            (starts(&turns), keys(&turns)),
            (0, [60; VOICES]),
            "falls back"
        );
        release(&mut front, 60);
        release(&mut front, 64);
        let turns = front.tick();
        assert_eq!(
            gates(&turns),
            [false; VOICES],
            "the gate falls with the last key"
        );
        assert_eq!(keys(&turns), [64; VOICES], "its pitch kept");
        front.set_pedal(true);
        press(&mut front, 48);
        assert_eq!(
            starts(&front.tick()),
            VOICES,
            "a key with none held retriggers"
        );
        release(&mut front, 48);
        assert_eq!(gates(&front.tick()), [true; VOICES], "the pedal holds");
        front.set_pedal(false);
        assert_eq!(gates(&front.tick()), [false; VOICES]);
        press(&mut front, 50);
        front.tick();
        front.set_unison(false);
        assert_eq!(
            gates(&front.tick()),
            [false; VOICES],
            "switched off: released"
        );
        press(&mut front, 50);
        press(&mut front, 52);
        front.set_unison(true);
        assert_eq!(
            gates(&front.tick()),
            [false; VOICES],
            "switched on: released"
        );
        press(&mut front, 62);
        let turns = front.tick();
        assert_eq!(
            (starts(&turns), keys(&turns)),
            (VOICES, [62; VOICES]),
            "held keys forgotten"
        );
    }

    #[test]
    fn the_hold_footswitch_keeps_released_voices_and_gives_them_up_before_held_ones() {
        let mut front = Front::new(48000.0, false);
        front.set_pedal(true);
        for key in 60..64 {
            press(&mut front, key);
            settle(&mut front);
            release(&mut front, key);
        }
        settle(&mut front);
        let turns = front.tick();
        assert!(turns[..4].iter().all(|turn| turn.gate), "held by the pedal");
        for key in 64..68 {
            assert_eq!(press(&mut front, key), usize::from(key - 60), "past them");
        }
        settle(&mut front);
        assert_eq!(press(&mut front, 70), 0, "the oldest the pedal holds");
        assert_eq!(fading(&mut front), [], "at once");
        settle(&mut front);
        front.set_pedal(false);
        let turns = front.tick();
        let gates: Vec<bool> = turns.iter().map(|turn| turn.gate).collect();
        assert_eq!(gates, [true, false, false, false, true, true, true, true]);
        assert_eq!(press(&mut front, 72), 1, "released voices first again");
    }

    /// Both outputs of the module for `seconds` with the events.
    fn render_module(
        params: &[(usize, f32)],
        fs: f64,
        seconds: f64,
        events: &[(usize, EventKind)],
    ) -> [Vec<f32>; 2] {
        let mut clorinda = Clorinda::new(&state(params), fs, BLOCK);
        process_stereo(&mut clorinda, (seconds * fs) as usize, BLOCK, events)
    }

    #[test]
    fn a_released_voice_ends_at_exactly_zero_and_velocity_is_not_heard() {
        let _guard = DenormalGuard::new();
        for fs in RATES {
            let off = (0.3 * fs) as usize;
            let loud = render_module(&[], fs, 0.8, &[(0, note(60, 127)), (off, note_off(60))]);
            let soft = render_module(&[], fs, 0.8, &[(0, note(60, 1)), (off, note_off(60))]);
            assert_eq!(loud, soft, "{fs} Hz: velocity");
            let silent = silent_from(&loud[0]).expect("silent at the end");
            assert!(silent > off, "{fs} Hz: {silent}");
            assert!(silent < off + (0.25 * fs) as usize, "{fs} Hz: {silent}");
            assert!(
                loud[1].iter().all(|&x| x == 0.0),
                "voice 1 on the left only"
            );
        }
    }

    #[test]
    fn the_factory_pan_puts_voices_1_to_4_left_and_5_to_8_right_and_the_centre_3_01_db_down() {
        let c = controls(&[], 48000.0);
        for (index, gains) in c.pan.into_iter().enumerate() {
            let expected = if index < 4 { [1.0, 0.0] } else { [0.0, 1.0] };
            assert_eq!(gains, expected, "voice {}", index + 1);
        }
        let c = controls(&[(PAN + 2, 0.0)], 48000.0);
        for gain in c.pan[2] {
            let db = 20.0 * gain.log10();
            assert!((db + 3.01).abs() < 0.01, "{db}");
        }
        let fs = 48000.0;
        let events: Vec<_> = (0..5)
            .map(|i| (i * 2000, note(60 + i as u8, 100)))
            .collect();
        let [left, right] = render_module(&[], fs, 0.2, &events);
        assert!(
            right[..8000].iter().all(|&x| x == 0.0),
            "four voices on the left"
        );
        assert!(
            right[8100..].iter().any(|&x| x != 0.0),
            "the fifth on the right"
        );
        assert!(left.iter().any(|&x| x != 0.0));
    }

    #[test]
    fn a_voice_from_silence_starts_its_coupling_settled_on_its_waves() {
        let fs = 48000.0;
        for params in [
            &[OSC1_ALONE[0]][..],
            &[(OSC1_WAVE, 1.0), (PULSE_WIDTH, 0.7), OSC1_ALONE[0]],
            &[(OSC2_WAVE, 1.0), (PULSE_WIDTH, 0.3)],
            &[(OSC2_HALF, 1.0), (OSC2_FULL, 0.0)],
        ] {
            let y = held(&controls(params, fs), 0, 57, 0.6);
            // 22 periods of A3 from past C28's 10 ms, and 0.5 s on
            let periods = |from: usize| mean(&y[from..from + 4800]);
            let (start, settled) = (periods(1000), periods(24000));
            assert!(
                (start - settled).abs() < 0.01,
                "{params:?}: {start} against {settled}"
            );
        }
    }

    #[test]
    fn resonance_currents_cutoff_and_modulations_octaves_at_the_listed_points() {
        for (p, expected) in [
            (0.0, [5.005_501e-6, 136.363_636e-6]),
            (0.5, [30.005_501e-6, 60.606_061e-6]),
            (0.9, [50.005_501e-6, 0.0]),
            (1.0, [55.005_501e-6, 0.0]),
        ] {
            for (amps, expected) in res_currents(p).into_iter().zip(expected) {
                assert!(
                    (amps - expected).abs() <= 1e-3 * expected,
                    "RES {p}: {amps}"
                );
            }
        }
        let fs = 48000.0;
        for (p, track, expected) in [
            (0.0, 0.0, 16.351_598),
            (0.5, 0.0, 92.498_606),
            (1.0, 0.0, 523.251_131),
            (0.0, 1.0, 130.812_783),
            (1.0, 1.0, 4_186.009_045),
        ] {
            let c = controls(&[(CUTOFF, p), (TRACK, track)], fs);
            let hz = c.cutoff_hz(key_cv(72.0), 0.0, 0.0);
            assert!(
                (hz / expected - 1.0).abs() < 1e-3,
                "FREQUENCY {p}, TRACK {track}: {hz}"
            );
        }
        for (modulation, expected) in [
            (0.1, 0.070_939),
            (0.25, 1.452_737),
            (0.5, 3.968_436),
            (0.75, 6.511_060),
            (1.0, 9.062_371),
        ] {
            let c = controls(&[(MODULATION, modulation), (CUTOFF, 0.0)], fs);
            let u = ota_volts(CEM3310_PEAK_V, c.modulation_amps);
            let octaves = (c.cutoff_hz(0.0, u, 0.0) / C0_HZ).log2();
            assert!(
                (octaves / expected - 1.0).abs() < 0.01,
                "MODULATION {modulation}: {octaves}"
            );
        }
    }

    /// The selected filter at `rate`, its noise from `seed`: pin 10's or pin 15's volts for an
    /// instant's node current, the corner and RESONANCE.
    fn filter(four_pole: bool, rate: f64, seed: Option<u32>) -> impl FnMut(f64, f64, f64) -> f64 {
        let (mut four, mut two) = (FourPole::new(rate, seed), TwoPole::new(rate, seed));
        move |amps, corner_hz, res| {
            let i_cr = res_currents(res)[usize::from(!four_pole)];
            if four_pole {
                four.tick(amps, corner_hz, i_cr)
            } else {
                two.tick(amps, corner_hz, i_cr)
            }
        }
    }

    fn det3(m: [[Complex64; 3]; 3]) -> Complex64 {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    /// The small-signal transfer from the node's current to the filter's output, re `R_EQ`, dB:
    /// U6's four stages in their loop, U5's state variable with C19's branch (D3 and D4 at rest)
    /// and C21.
    fn linear_db(four_pole: bool, corner_hz: f64, res: f64, hz: f64) -> f64 {
        let [i_cr4, i_cr2] = res_currents(res);
        let gain = if four_pole {
            let stage = -1.0 / (1.0 + Complex64::new(0.0, hz / corner_hz));
            let k = U6_LOOP * (Cem3320::transconductance(i_cr4) * R_EQ - 1.0).max(0.0);
            let h = stage.powi(4) * U6_PARTS.beta.powi(3);
            (h / (1.0 + k * h)).norm()
        } else {
            let w = TAU * U5_SCALE * corner_hz;
            let q = (Cem3320::transconductance(i_cr2) - 1.0 / R_EQ).max(0.0) * PIN8_SHARE;
            let cell = R_INTEGRATOR / R_CELL;
            let g_d = 2.0 * DIODE_IS / (DIODE_N * VT_25C);
            let k1 = -R_EQ * (1.0 / R_RES_ADJ - q);
            let s = Complex64::new(0.0, TAU * hz);
            // P, pin 6 through C21
            let p = s / (s + 1.0 / C21_TAU_S);
            let a = [
                [
                    -w * ((k1 + R_INTEGRATOR * DIODE_SHARE / R_DIODES) * p + cell),
                    (w * R_EQ / R70).into(),
                    (w * R_INTEGRATOR / R_DIODES).into(),
                ],
                [(-w).into(), (-w * cell).into(), 0.0.into()],
                [
                    DIODE_SHARE / (R_DIODES * C19) * p,
                    0.0.into(),
                    (-(1.0 / R_DIODES + g_d) / C19).into(),
                ],
            ];
            let m: [[Complex64; 3]; 3] = std::array::from_fn(|row| {
                std::array::from_fn(|k| f64::from(u8::from(row == k)) * s - a[row][k])
            });
            let b = [Complex64::from(w * R_EQ), 0.0.into(), 0.0.into()];
            let mut m1 = m;
            for row in 0..3 {
                m1[row][1] = b[row];
            }
            (det3(m1) / det3(m)).norm() / R_EQ
        };
        20.0 * gain.log10()
    }

    /// The filter's gain for a sine current of `level` at `hz`, re `R_EQ`, dB, over the second
    /// half of `seconds`; without the chip's noise.
    fn filter_db(
        four_pole: bool,
        corner_hz: f64,
        res: f64,
        [hz, level, seconds]: [f64; 3],
        rate: f64,
    ) -> f64 {
        let mut filter = filter(four_pole, rate, None);
        let len = (seconds * rate) as usize;
        let phase = |n: usize| TAU * hz * n as f64 / rate;
        let y: Vec<f64> = (0..len)
            .map(|n| filter(level * phase(n).sin(), corner_hz, res))
            .collect();
        let tail = &y[len / 2..];
        let mean = tail.iter().sum::<f64>() / tail.len() as f64;
        let sum: Complex64 = (tail.iter().enumerate())
            .map(|(n, &y)| (y - mean) * Complex64::from_polar(1.0, -phase(len / 2 + n)))
            .sum();
        20.0 * (sum.norm() / tail.len() as f64 / (level / 2.0 * R_EQ)).log10()
    }

    #[test]
    fn small_signal_follows_the_linear_responses_within_0_1_db_to_twice_the_corner() {
        for fs in RATES {
            for four_pole in [true, false] {
                for corner_hz in [100.0, 1000.0_f64] {
                    for res in [0.0, 0.5, 0.9] {
                        for (ratio, at_peak) in
                            [(0.1, false), (0.5, false), (1.0, true), (2.0, false)]
                        {
                            let hz = corner_hz * ratio;
                            // the peaks at RES 0.9 settle in about 0.5 s (4-pole) and 8 s
                            // (2-pole, Q about 300) at 100 Hz; there 10 nA drives D3 and D4 to
                            // their n V_T, 1 nA does not
                            let [level, seconds] = match (four_pole, (res >= 0.9) && at_peak) {
                                (true, true) => [1e-8, 100.0 / hz],
                                (false, true) => [1e-9, 800.0 / hz],
                                (_, false) => [1e-8, (40.0 / hz).max(0.3)],
                            };
                            let db = filter_db(
                                four_pole,
                                corner_hz,
                                res,
                                [hz, level, seconds],
                                4.0 * fs,
                            );
                            let off = db - linear_db(four_pole, corner_hz, res, hz);
                            assert!(
                                off.abs() < 0.1,
                                "{fs} Hz, 4-pole {four_pole}, corner {corner_hz} × {ratio}, \
                                 RES {res}: {db} off by {off}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The filter with nothing in but the chip's noise: its pitch and peak-to-peak over the last 0.2 s of `seconds`, no pitch below 0.05 Vpp.
    fn ringing(
        four_pole: bool,
        corner_hz: f64,
        res: f64,
        seconds: f64,
        fs: f64,
    ) -> (Option<f64>, f64) {
        let rate = 4.0 * fs;
        let mut filter = filter(four_pole, rate, Some(CHIP_SEED));
        let y: Vec<f32> = (0..(seconds * rate) as usize)
            .map(|_| filter(0.0, corner_hz, res) as f32)
            .collect();
        let tail = &y[y.len() - (0.2 * rate) as usize..];
        let top = tail.iter().fold(f32::MIN, |a, &b| a.max(b));
        let bottom = tail.iter().fold(f32::MAX, |a, &b| a.min(b));
        let pp = f64::from(top - bottom);
        let hz = (pp >= 0.05).then(|| period_frequency(tail, rate)).flatten();
        (hz, pp)
    }

    #[test]
    fn the_4_pole_oscillates_from_resonance_0_986_at_its_corner_from_1_to_18_khz() {
        for fs in RATES {
            for (res, oscillates) in [(0.981, false), (0.991, true)] {
                let (hz, pp) = ringing(true, 1000.0, res, 1.5, fs);
                assert_eq!(hz.is_some(), oscillates, "{fs} Hz, RES {res}: {pp} Vpp");
            }
            for corner_hz in [1000.0, 10e3, 18e3] {
                let (hz, pp) = ringing(true, corner_hz, 1.0, 1.0, fs);
                let hz = hz.unwrap_or_else(|| panic!("{fs} Hz, {corner_hz}: {pp} Vpp"));
                assert!(
                    (hz / corner_hz - 1.0).abs() < 1e-3,
                    "{fs} Hz, {corner_hz}: {hz}"
                );
            }
        }
    }

    #[test]
    fn the_2_pole_never_oscillates_at_resonance_1_from_30_hz_to_18_khz() {
        for fs in RATES {
            for corner_hz in [30.0, 130.81, 1000.0, 10e3, 18e3] {
                let (_, pp) = ringing(false, corner_hz, 1.0, (60.0 / corner_hz).max(1.0), fs);
                assert!(pp < 0.01, "{fs} Hz, {corner_hz}: {pp} Vpp");
            }
        }
    }

    #[test]
    fn both_filters_ring_at_c3_at_the_calibrations_setting() {
        for fs in RATES {
            let rate = 4.0 * fs;
            let c = controls(&[(CUTOFF, 0.0), (TRACK, 1.0)], fs);
            let corner_hz = c.cutoff_hz(key_cv(72.0), 0.0, 0.0);
            for four_pole in [true, false] {
                // the free ring after a 1 ms kick, from 0.3 s to 1.3 s
                let mut filter = filter(four_pole, rate, None);
                let kick = (1e-3 * rate) as usize;
                let y: Vec<f32> = (0..(1.3 * rate) as usize)
                    .map(|n| filter(if n < kick { 1e-6 } else { 0.0 }, corner_hz, 1.0) as f32)
                    .collect();
                let hz = period_frequency(&y[(0.3 * rate) as usize..], rate)
                    .unwrap_or_else(|| panic!("{fs} Hz, 4-pole {four_pole}: no ring"));
                assert!(
                    (hz / 130.81 - 1.0).abs() < 5e-3,
                    "{fs} Hz, 4-pole {four_pole}: {hz}"
                );
            }
        }
    }

    #[test]
    fn the_2_poles_diodes_hold_a_10_ua_sine_at_its_corner_below_12_vpp() {
        for fs in RATES {
            let rate = 4.0 * fs;
            let mut filter = filter(false, rate, None);
            let y: Vec<f64> = (0..(0.3 * rate) as usize)
                .map(|n| filter(1e-5 * (TAU * 1000.0 * n as f64 / rate).sin(), 1000.0, 1.0))
                .collect();
            let tail = &y[(0.1 * rate) as usize..];
            let pp = tail.iter().fold(f64::MIN, |a, &b| a.max(b))
                - tail.iter().fold(f64::MAX, |a, &b| a.min(b));
            assert!((pp > 5.0) && (pp < 12.0), "{fs} Hz: {pp} Vpp");
        }
    }

    #[test]
    fn resonance_lowers_the_4_pole_and_raises_the_2_pole() {
        for fs in RATES {
            // a 1 kHz corner on A3
            let cutoff = ((1000.0 / C0_HZ).log2() - key_cv(57.0)) / KNOB_V;
            for four_pole in [1.0, 0.0] {
                let levels: Vec<f64> = [0.0, 0.5, 0.9, 1.0]
                    .iter()
                    .map(|&res| {
                        let params = [
                            OSC1_ALONE[0],
                            (CUTOFF, cutoff as f32),
                            (RESONANCE, res),
                            (FOUR_POLE, four_pole),
                        ];
                        let y = held(&controls(&params, fs), 0, 57, 0.6);
                        let y: Vec<f64> = steady(&y, fs).iter().map(|&y| f64::from(y)).collect();
                        ac_rms(&y)
                    })
                    .collect();
                let order = if four_pole > 0.5 {
                    levels.windows(2).all(|w| w[1] < w[0])
                } else {
                    (levels[1] > levels[0])
                        && (levels[2] > levels[1])
                        && (levels[3].to_bits() == levels[2].to_bits())
                };
                assert!(order, "{fs} Hz, 4-pole {four_pole}: {levels:?}");
            }
        }
    }

    /// C7's saw through the filter at a 20 kHz corner and RES 0.6 at `1 << factor_log2` times
    /// the rate.
    fn c7_through_the_filter(four_pole: bool, factor_log2: u32, fs: f64) -> Vec<f32> {
        let c = controls(&OSC1_ALONE, fs);
        let table = BlepTable::new();
        let mut osc = Cem3340::new();
        let increment = c.increment(key_cv(96.0) + c.octaves[0]);
        let (mut up, mut down) = (
            Oversampler::new(factor_log2, fs),
            Oversampler::new(factor_log2, fs),
        );
        let factor = up.factor();
        let mut filter = filter(four_pole, factor as f64 * fs, None);
        let mut band = crate::circuit::band_limit(fs);
        let g = G_OSC1[usize::from(!four_pole)];
        let skip = (0.15 * fs) as usize;
        let mut high = [0.0; MAX_FACTOR];
        let y: Vec<f32> = (0..skip + 65536)
            .map(|_| {
                let saw = f64::from(osc.tick(&table, increment, 0.5, None).saw);
                let x = (band.iter_mut()).fold(saw, |x, svf| svf.tick(x));
                up.up(x as f32, &mut high[..factor]);
                for x in &mut high[..factor] {
                    *x = filter(g * (f64::from(*x) - 5.0), 20e3, 0.6) as f32;
                }
                down.down(&high[..factor])
            })
            .collect();
        y[skip..].to_vec()
    }

    #[test]
    fn four_times_is_within_30_db_of_eight_and_aliases_80_db_down_on_c7s_saw() {
        for fs in RATES {
            let c = controls(&OSC1_ALONE, fs);
            let fundamental = osc_hz(&c, 0, 96.0);
            for four_pole in [true, false] {
                let four = c7_through_the_filter(four_pole, 2, fs);
                let eight = c7_through_the_filter(four_pole, 3, fs);
                let alias = alias_db(&four, fundamental, fs);
                assert!(alias <= -80.0, "{fs} Hz, 4-pole {four_pole}: {alias}");
                // the harmonics' levels below 20 kHz: the resamplers' phases differ
                let level = |y: &[f32], m: f64| {
                    let sum: Complex64 = (y.iter().enumerate())
                        .map(|(n, &y)| {
                            let phase = TAU * m * fundamental * n as f64 / fs;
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
                assert!(db <= -30.0, "{fs} Hz, 4-pole {four_pole}: {db}");
            }
        }
    }

    /// The modulator on `params` for `seconds`, the noise bus running: `each` of its samples.
    fn modulate<T>(
        params: &[(usize, f32)],
        fs: f64,
        seconds: f64,
        mut each: impl FnMut(&mut Modulator, &[f64; FACTOR]) -> T,
    ) -> Vec<T> {
        let mut modulator = Modulator::new(state(params).params, fs);
        let mut noise = NoiseBus::new(FACTOR as f64 * fs);
        (0..(seconds * fs) as usize)
            .map(|_| {
                let noise_v = std::array::from_fn(|_| noise.tick());
                each(&mut modulator, &noise_v)
            })
            .collect()
    }

    fn lines(params: &[(usize, f32)], fs: f64, seconds: f64) -> Vec<Lines> {
        modulate(params, fs, seconds, Modulator::tick)
    }

    fn within(value: f64, expected: f64, share: f64) -> bool {
        (value / expected - 1.0).abs() < share
    }

    #[test]
    fn the_lfos_rate_triangle_and_square_and_its_third_harmonic_through_the_ota() {
        const POINTS: usize = 48000;
        for (p, expected) in [(0.0, 0.1), (0.5, 1.480_571), (1.0, 21.920_907)] {
            assert!(within(lfo_hz(p), expected, 1e-3), "RATE {p}: {}", lfo_hz(p));
        }
        assert!(within(LFO_PEAK_V, 2.872, 1e-3), "{LFO_PEAK_V}");
        assert!((LFO_SQUARE_V - 4.12).abs() < 0.005, "{LFO_SQUARE_V}");
        for fs in RATES {
            let triangle = modulate(&[], fs, 20.0, |m, noise_v| m.lfo(noise_v) as f32);
            let hz = period_frequency(&triangle, fs).expect("a period");
            assert!(within(hz, lfo_hz(0.5), 1e-3), "{fs} Hz: {hz}");
            for (extreme, expected) in [
                (
                    triangle.iter().copied().fold(f32::MIN, f32::max),
                    LFO_PEAK_V,
                ),
                (
                    triangle.iter().copied().fold(f32::MAX, f32::min),
                    -LFO_PEAK_V,
                ),
            ] {
                assert!(within(f64::from(extreme), expected, 1e-3), "{extreme}");
            }
            let square = modulate(&[(LFO_WAVE, 1.0)], fs, 2.0, Modulator::lfo);
            assert!(square.iter().all(|&v| (v == 0.0) || (v == LFO_SQUARE_V)));
            assert!(square.contains(&0.0) && square.contains(&LFO_SQUARE_V));
        }
        let harmonic = |k: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for i in 0..POINTS {
                let phase = i as f64 / POINTS as f64;
                let y = tanh(K_LFO_OTA * triangle(LFO_PEAK_V, phase) / (2.0 * VT_25C));
                re += y * (TAU * k * phase).cos();
                im += y * (TAU * k * phase).sin();
            }
            re.hypot(im)
        };
        let db = 20.0 * (harmonic(3.0) / harmonic(1.0)).log10();
        assert!((db + 26.8).abs() < 0.5, "{db}");
    }

    #[test]
    fn frequency_depths_peaks_at_the_listed_points_and_the_square_lowers_the_pitch() {
        let fs = 48000.0;
        let peaks = |depth: f32, dests: [f32; 3], wave: f32| {
            let params = [
                (FM_DEPTH, depth),
                (FM_ON[0], dests[0]),
                (FM_ON[1], dests[1]),
                (FM_FILTER, dests[2]),
                (LFO_WAVE, wave),
            ];
            let all = lines(&params, fs, 1.0);
            let range = |f: &dyn Fn(&Lines) -> f64| {
                let values = all.iter().map(f);
                values.fold([f64::MAX, f64::MIN], |[low, high], v| {
                    [low.min(v), high.max(v)]
                })
            };
            (range(&|l| l.octaves[0]), range(&|l| l.cutoff_v))
        };
        for (dests, expected) in [
            ([1.0, 0.0, 0.0], [0.078_555, 0.218_258, 0.501_220]),
            ([1.0, 1.0, 0.0], [0.076_522, 0.212_609, 0.488_248]),
            ([1.0, 1.0, 1.0], [0.063_314, 0.175_911, 0.403_974]),
        ] {
            for (depth, expected) in [0.25, 0.5, 1.0].into_iter().zip(expected) {
                let ([low, _], _) = peaks(depth, dests, 0.0);
                assert!(within(-low, expected, 1e-3), "{dests:?} {depth}: {low}");
            }
        }
        for (depth, expected) in [0.25, 0.5, 1.0]
            .into_iter()
            .zip([0.533_142, 1.481_289, 3.401_726])
        {
            let (_, [_, high]) = peaks(depth, [0.0, 0.0, 1.0], 0.0);
            assert!(within(high, expected, 1e-3), "FILTER {depth}: {high}");
        }
        let (_, [_, high]) = peaks(1.0, [1.0, 1.0, 1.0], 0.0);
        assert!(within(high, 3.256_030, 1e-3), "all three: {high}");
        let (pitch, cutoff) = peaks(1.0, [1.0, 0.0, 1.0], 1.0);
        assert_eq!(pitch[1], 0.0, "the square only lowers the pitch");
        assert_eq!(cutoff[0], 0.0, "and only raises the cutoff");
        let ([low, _], _) = peaks(1.0, [1.0, 0.0, 0.0], 1.0);
        assert!(within(-low, 0.523_994, 1e-3), "{low}");
    }

    #[test]
    fn pulse_width_depth_swings_the_widths_it_reaches() {
        let fs = 48000.0;
        for (osc2, expected) in [
            (0.0, [[0.224_261, 0.775_739], [0.408_636, 0.960_114]]),
            (1.0, [[0.249_123, 0.750_877], [0.433_498, 0.935_252]]),
        ] {
            for (pulse_width, [low, high]) in [0.0, 0.5].into_iter().zip(expected) {
                let params = [
                    (PWM_DEPTH, 1.0),
                    (PWM_ON[0], 1.0),
                    (PWM_ON[1], osc2),
                    (PULSE_WIDTH, pulse_width),
                ];
                let c = controls(&params, fs);
                let widths: Vec<_> = (lines(&params, fs, 1.0).iter())
                    .map(|l| c.width(l.pwm_v[0]))
                    .collect();
                let least = widths.iter().copied().fold(f64::MAX, f64::min);
                let most = widths.iter().copied().fold(f64::MIN, f64::max);
                assert!((least - low).abs() < 1e-3, "{params:?}: {least}");
                assert!((most - high).abs() < 1e-3, "{params:?}: {most}");
            }
        }
        let alone = lines(&[(PWM_DEPTH, 1.0), (PWM_ON[0], 1.0)], fs, 0.5);
        assert!(alone.iter().all(|l| l.pwm_v[1] == 0.0), "OSC 2 off");
    }

    /// Over 1000 steps: 100 leave the estimate of σ some 7 % loose.
    #[test]
    fn the_sample_and_hold_changes_only_at_the_squares_rise() {
        for fs in RATES {
            let held = modulate(
                &[(LFO_WAVE, 2.0), (LFO_RATE, 1.0)],
                fs,
                46.0,
                |m, noise_v| {
                    let was = m.lfo_phase;
                    (m.lfo(noise_v), (was < 0.5) && (m.lfo_phase >= 0.5))
                },
            );
            let mut steps = Vec::new();
            for pair in held.windows(2) {
                let ((before, _), (after, rise)) = (pair[0], pair[1]);
                assert!(
                    rise || (after.to_bits() == before.to_bits()),
                    "{fs} Hz: off the rise"
                );
                if rise {
                    steps.push(after);
                }
            }
            assert!(steps.len() >= 1000, "{fs} Hz: {}", steps.len());
            let mean = steps.iter().sum::<f64>() / steps.len() as f64;
            let sigma =
                (steps.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / steps.len() as f64).sqrt();
            assert!(within(sigma, 1.057, 0.1), "{fs} Hz: {sigma}");
        }
    }

    #[test]
    fn the_modulation_panels_rate_waves_and_peaks() {
        for (p, expected) in [(0.0, 0.119_284), (0.5, 10.059_642), (1.0, 20.0)] {
            assert!(
                within(panel_hz(p), expected, 1e-3),
                "RATE {p}: {}",
                panel_hz(p)
            );
        }
        for fs in RATES {
            let wave = |panel_wave: f32| {
                let params = [(PANEL_DEPTH, 1.0), (PANEL_WAVE, panel_wave)];
                let y = modulate(&params, fs, 4.0, |m, _| m.panel() as f32);
                period_frequency(&y, fs).expect("a period")
            };
            let (triangle, saw) = (wave(0.0), wave(1.0));
            assert!(within(triangle, panel_hz(0.5), 1e-3), "{fs} Hz: {triangle}");
            assert!(
                within(saw, 2.0 * panel_hz(0.5), 1e-3),
                "{fs} Hz: the saw {saw}"
            );
            for (params, expected) in [
                (&[(PANEL_DEPTH, 0.5)][..], 0.150_478),
                (&[(PANEL_DEPTH, 1.0)], 0.300_957),
                (&[(LEVER, 0.5)], 0.715_690),
                (&[(LEVER, 1.0)], 1.431_379),
                (&[(PANEL_DEPTH, 1.0), (LEVER, 1.0)], 1.732_336),
            ] {
                let params = [params, &[(PANEL_RATE, 0.0)]].concat();
                let y = modulate(&params, fs, 5.0, |m, _| m.panel());
                let peak = y.iter().copied().fold(f64::MIN, f64::max);
                assert!(within(peak, expected, 1e-3), "{fs} Hz {params:?}: {peak}");
            }
        }
    }

    #[test]
    fn the_bend_reaches_an_octave_or_a_whole_step_and_osc_2_only_leaves_osc_1() {
        let fs = 48000.0;
        for (narrow, end) in [(0.0, 1.0), (1.0, 2.0 / 12.0)] {
            for bend in [-1.0, 1.0] {
                for (only, osc1) in [(0.0, bend * end), (1.0, 0.0)] {
                    let params = [(BEND, bend as f32), (NARROW, narrow), (OSC2_ONLY, only)];
                    let [l1, l2] = lines(&params, fs, 0.01)[0].octaves;
                    assert!((1200.0 * (l1 - osc1)).abs() < 0.01, "{params:?}: {l1}");
                    assert!(
                        (1200.0 * (l2 - bend * end)).abs() < 0.01,
                        "{params:?}: {l2}"
                    );
                }
            }
        }
        let mut clorinda = Clorinda::new(&state(&[]), fs, BLOCK);
        clorinda.event(
            0,
            EventKind::Midi(Midi::PitchBend {
                channel: 0,
                value: 0,
            }),
        );
        clorinda.event(0, midi(1, 127));
        assert_eq!(clorinda.modulator.bend, -1.0);
        assert_eq!(clorinda.modulator.lever, 1.0);
        clorinda.event(
            0,
            EventKind::Param {
                index: BEND as u16,
                value: 0.5,
            },
        );
        assert_eq!(clorinda.modulator.bend, 0.5, "the last wins");
    }

    /// Voice `index`'s glided key from `from` on to `to`, sample by sample until it stands.
    fn glide_path(params: &[(usize, f32)], index: usize, from: u8, to: u8) -> Vec<f64> {
        let c = controls(params, 48000.0);
        let mut voice = Voice::new(&c, index, None);
        voice.key = from;
        assert_eq!(
            voice.glide(&c.glide),
            f64::from(from),
            "the first note does not slide"
        );
        voice.key = to;
        let mut path = vec![voice.glide(&c.glide)];
        while voice.glided != Some(f64::from(to)) {
            path.push(voice.glide(&c.glide));
        }
        path
    }

    #[test]
    fn portamento_glides_an_octave_in_its_time_quantized_in_half_steps_and_offset_by_voice() {
        let fs = 48000.0;
        for (p, expected_s) in [(0.0, 0.000_977), (0.5, 0.031_25), (1.0, 1.0)] {
            let params = [(PORTAMENTO, p), (OFFSET, 0.0)];
            let path = glide_path(&params, 0, 48, 60);
            let seconds = 12.0 * 10.0 / ((path[9] - 48.0) * fs);
            assert!(
                within(seconds, expected_s, 0.01),
                "PORTAMENTO {p}: {seconds}"
            );
            let samples = path.len() as f64;
            assert!(
                within(samples / fs, expected_s, 0.01) || (p == 0.0),
                "{samples}"
            );
            let two = glide_path(&params, 0, 36, 60).len() as f64;
            assert!(
                within(two, 2.0 * samples, 0.01),
                "PORTAMENTO {p}: {two} against {samples}"
            );
        }
        let quantized = glide_path(&[(PORTAMENTO, 1.0), (QUANTIZED, 1.0)], 0, 48, 60);
        let mut pitches: Vec<_> = quantized.iter().map(|&k| k as i64).collect();
        pitches.dedup();
        assert_eq!(pitches.len(), 13, "C2 to C3 in half steps");
        assert!(quantized.iter().all(|k| k.fract() == 0.0));
        for (index, expected_s) in [(0, 1.111), (7, 0.909)] {
            let path = glide_path(&[(PORTAMENTO, 1.0)], index, 48, 60);
            let seconds = path.len() as f64 / fs;
            assert!(
                within(seconds, expected_s, 0.01),
                "voice {}: {seconds}",
                index + 1
            );
        }
    }

    #[test]
    fn modulation_at_zero_depth_with_every_destination_on_renders_bit_for_bit_as_without() {
        let fs = 48000.0;
        let events: Vec<_> = (0..8)
            .map(|i| (i * 100, note(48 + 3 * i as u8, 100)))
            .collect();
        let off = render_module(&[(NOISE, 1.0)], fs, 0.3, &events);
        let routed = [
            (NOISE, 1.0),
            (LFO_RATE, 1.0),
            (LFO_WAVE, 1.0),
            (FM_ON[0], 1.0),
            (FM_ON[1], 1.0),
            (FM_FILTER, 1.0),
            (PWM_ON[0], 1.0),
            (PWM_ON[1], 1.0),
            (PANEL_RATE, 1.0),
            (PANEL_WAVE, 2.0),
            (PANEL_ON[0], 1.0),
            (PANEL_ON[1], 1.0),
            (NARROW, 1.0),
        ];
        assert_eq!(off, render_module(&routed, fs, 0.3, &events));
        let moved = render_module(&[(NOISE, 1.0), (BEND, 0.01)], fs, 0.3, &events);
        assert_ne!(off, moved, "the bend reaches the voices");
    }

    fn midi(controller: u8, value: u8) -> EventKind {
        EventKind::Midi(Midi::Control {
            channel: 0,
            controller,
            value,
        })
    }

    #[test]
    fn no_nan_with_every_control_at_its_ends_under_nine_keys_and_the_footswitch() {
        for fs in RATES {
            let mut events: Vec<(usize, EventKind)> = [0, 12, 127, 36, 96, 60, 72, 84, 48]
                .iter()
                .enumerate()
                .map(|(i, &key)| (i, note(key, 100)))
                .collect();
            for block in 0..400 {
                let end = f32::from(u8::from(block % 2 == 0));
                for (index, desc) in CLORINDA.params.iter().enumerate() {
                    // every other pan against the rest, so both sides sound
                    let against = (PAN..PARAMS).contains(&index) && ((index - PAN) % 2 == 1);
                    let end = if against { 1.0 - end } else { end };
                    let index = u16::try_from(index).unwrap();
                    let value = desc.min + end * (desc.max - desc.min);
                    events.push((block * 64, EventKind::Param { index, value }));
                }
            }
            for block in (0..400).step_by(7) {
                let end = u8::from(block % 2 == 0);
                events.push((block * 64, midi(64, end * 127)));
                events.push((block * 64, midi(1, end * 127)));
                let value = u16::from(end) * 16383;
                events.push((
                    block * 64,
                    EventKind::Midi(Midi::PitchBend { channel: 0, value }),
                ));
                events.push((block * 64 + 1, note(40 + (block % 50) as u8, 100)));
                events.push((block * 64 + 30, note_off(40 + (block % 50) as u8)));
            }
            events.sort_by_key(|&(frame, _)| frame);
            let mut clorinda = Clorinda::new(&state(&[]), fs, 64);
            let [left, right] = process_stereo(&mut clorinda, 400 * 64, 64, &events);
            for y in [&left, &right] {
                assert!(
                    y.iter().all(|x| x.is_finite() && (x.abs() < 15.85)),
                    "{fs} Hz"
                );
                assert!(y.iter().any(|&x| x != 0.0), "{fs} Hz: sounding");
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
        let state = state(&[(NOISE, 1.0), (SYNC, 1.0), (F_ENV, 1.0), (MODULATION, 0.7)]);
        remote.add_node(
            NodeId(0),
            &CLORINDA,
            Box::new(Clorinda::new(&state, 48000.0, BLOCK)),
        );
        let mut master = Vec::new();
        for block in 0..blocks {
            let velocity = match block {
                1 => 100,
                50 => 0,
                _ => {
                    let mut out = vec![vec![0.0; BLOCK]; 2];
                    let mut slices: Vec<&mut [f32]> =
                        out.iter_mut().map(Vec::as_mut_slice).collect();
                    engine.process(&[], &mut slices, BLOCK, Instant::now());
                    master.extend(out.concat());
                    continue;
                }
            };
            for key in 60..68 {
                remote.send(Command::Midi {
                    node: NodeId(0),
                    midi: Midi::NoteOn {
                        channel: 0,
                        key,
                        velocity,
                    },
                });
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
