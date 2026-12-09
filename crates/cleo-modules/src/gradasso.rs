//! Gradasso: a monophonic synthesizer whose voice is a circuit model: three saw-core oscillators
//! with their triangle, shark tooth or reverse saw, saw and three rectangles; a passive mixer with
//! white or pink noise onto the filter's input pair, whose `tanh` is the overload; the transistor
//! ladder with its buffer and EMPHASIS's loop; two contour generators on 10 µF; a VCA linear in the
//! loudness contour; the keyboard's lowest key with single trigger and its RC glide; the
//! modulation mix of oscillator 3 and noise through the MODULATION wheel into the oscillators and
//! the filter, and the PITCH wheel. The parts are the R. A. Moog drawings': the oscillator board
//! 100-90, the waveform switching 1448, the keyboard circuit 1436, the contour generator 1437, the
//! random signal generator 1431, the VCF and audio mixer 1446, the dual VCA 1445, the modulation
//! mix amplifier 1444 and the left-hand controller 1443.

use crate::circuit::{LowestKey, Oversampled, VT_25C, high_pass, taper_a};
use crate::rabicano::{Analog, Section};
use crate::rodomonte::{NOTES, RodomontePattern, STEPS};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::math::tanh;
use cleo_dsp::{BlepTable, Cem3340, Cem3340Out, Noise, solve_ladder, time};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{LN_2, PI, TAU};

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

/// An on and off switch.
const fn button(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        steps: Steps::Count(2),
        unit: None,
        ..position(id, name, default)
    }
}

/// A rheostat shown as the time constant `tau_s` gives it.
const fn time_knob(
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

const RANGE_LABELS: &[&str] = &[
    "gradasso-range-lo",
    "gradasso-range-32",
    "gradasso-range-16",
    "gradasso-range-8",
    "gradasso-range-4",
    "gradasso-range-2",
];
const WAVEFORM_LABELS: &[&str] = &[
    "gradasso-waveform-triangle",
    "gradasso-waveform-shark-tooth",
    "gradasso-waveform-saw",
    "gradasso-waveform-square",
    "gradasso-waveform-wide",
    "gradasso-waveform-narrow",
];
const OSC3_WAVEFORM_LABELS: &[&str] = &[
    "gradasso-waveform-triangle",
    "gradasso-waveform-reverse-saw",
    "gradasso-waveform-saw",
    "gradasso-waveform-square",
    "gradasso-waveform-wide",
    "gradasso-waveform-narrow",
];

pub(crate) static GRADASSO: ModuleType = ModuleType {
    id: "gradasso",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        switch("osc1-range", "gradasso-osc1-range", RANGE_LABELS, 3.0),
        switch(
            "osc1-waveform",
            "gradasso-osc1-waveform",
            WAVEFORM_LABELS,
            2.0,
        ),
        switch("osc2-range", "gradasso-osc2-range", RANGE_LABELS, 3.0),
        position("osc2-frequency", "gradasso-osc2-frequency", 0.5),
        switch(
            "osc2-waveform",
            "gradasso-osc2-waveform",
            WAVEFORM_LABELS,
            2.0,
        ),
        switch("osc3-range", "gradasso-osc3-range", RANGE_LABELS, 3.0),
        position("osc3-frequency", "gradasso-osc3-frequency", 0.5),
        switch(
            "osc3-waveform",
            "gradasso-osc3-waveform",
            OSC3_WAVEFORM_LABELS,
            2.0,
        ),
        button("osc3-keyboard", "gradasso-osc3-keyboard", 1.0),
        position("mix-osc1", "gradasso-mix-osc1", 1.0),
        button("mix-osc1-on", "gradasso-mix-osc1-on", 1.0),
        position("mix-osc2", "gradasso-mix-osc2", 1.0),
        button("mix-osc2-on", "gradasso-mix-osc2-on", 0.0),
        position("mix-osc3", "gradasso-mix-osc3", 1.0),
        button("mix-osc3-on", "gradasso-mix-osc3-on", 0.0),
        position("mix-noise", "gradasso-mix-noise", 1.0),
        button("mix-noise-on", "gradasso-mix-noise-on", 0.0),
        switch(
            "noise",
            "gradasso-noise",
            &["gradasso-noise-white", "gradasso-noise-pink"],
            0.0,
        ),
        time_knob("filter-attack", "gradasso-filter-attack", 0.0, |p| {
            (1000.0 * attack_tau_s(p)) as f32
        }),
        time_knob("filter-decay", "gradasso-filter-decay", 0.5, |p| {
            (1000.0 * decay_tau_s(p)) as f32
        }),
        position("filter-sustain", "gradasso-filter-sustain", 0.7),
        time_knob("loudness-attack", "gradasso-loudness-attack", 0.0, |p| {
            (1000.0 * attack_tau_s(p)) as f32
        }),
        time_knob("loudness-decay", "gradasso-loudness-decay", 0.5, |p| {
            (1000.0 * decay_tau_s(p)) as f32
        }),
        position("loudness-sustain", "gradasso-loudness-sustain", 0.7),
        button("decay", "gradasso-decay", 1.0),
        time_knob("glide", "gradasso-glide", 0.0, |p| {
            (1000.0 * glide_tau_s(p)) as f32
        }),
        button("glide-on", "gradasso-glide-on", 0.0),
        position("cutoff", "gradasso-cutoff", 1.0),
        position("emphasis", "gradasso-emphasis", 0.0),
        position("contour-amount", "gradasso-contour-amount", 0.0),
        button("keyboard-1", "gradasso-keyboard-1", 0.0),
        button("keyboard-2", "gradasso-keyboard-2", 0.0),
        position("mod-mix", "gradasso-mod-mix", 0.0),
        button("osc-mod", "gradasso-osc-mod", 0.0),
        button("filter-mod", "gradasso-filter-mod", 0.0),
        ParamDesc {
            min: -1.0,
            ..position("pitch-wheel", "gradasso-pitch-wheel", 0.0)
        },
        position("mod-wheel", "gradasso-mod-wheel", 0.0),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * tune_octaves(f64::from(p))) as f32),
            ..position("tune", "gradasso-tune", 0.5)
        },
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const OSC1_RANGE: usize = 0;
const OSC1_WAVEFORM: usize = 1;
const OSC2_RANGE: usize = 2;
const OSC2_FREQUENCY: usize = 3;
const OSC2_WAVEFORM: usize = 4;
const OSC3_RANGE: usize = 5;
const OSC3_FREQUENCY: usize = 6;
const OSC3_WAVEFORM: usize = 7;
const OSC3_KEYBOARD: usize = 8;
const MIX_OSC1: usize = 9;
const MIX_OSC2: usize = 11;
const MIX_OSC3: usize = 13;
const MIX_NOISE: usize = 15;
const NOISE: usize = 17;
const FILTER_ATTACK: usize = 18;
const LOUDNESS_ATTACK: usize = 21;
const DECAY: usize = 24;
const GLIDE: usize = 25;
const GLIDE_ON: usize = 26;
const CUTOFF: usize = 27;
const EMPHASIS: usize = 28;
const CONTOUR_AMOUNT: usize = 29;
const KEYBOARD_1: usize = 30;
const KEYBOARD_2: usize = 31;
const MOD_MIX: usize = 32;
const OSC_MOD: usize = 33;
const FILTER_MOD: usize = 34;
const PITCH_WHEEL: usize = 35;
const MOD_WHEEL: usize = 36;
const TUNE: usize = 37;
const PARAMS: usize = 38;

/// Each oscillator's RANGE and WAVEFORM.
const RANGES: [usize; 3] = [OSC1_RANGE, OSC2_RANGE, OSC3_RANGE];
const WAVEFORMS: [usize; 3] = [OSC1_WAVEFORM, OSC2_WAVEFORM, OSC3_WAVEFORM];
/// The mixer's VOLUMEs, each followed by its switch: the three oscillators and the noise.
const VOLUMES: [usize; 4] = [MIX_OSC1, MIX_OSC2, MIX_OSC3, MIX_NOISE];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradassoState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<RodomontePattern>,
}

impl Default for GradassoState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| GRADASSO.params[i].default),
            patterns: vec![RodomontePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for GradassoState {
    fn module_type(&self) -> &'static ModuleType {
        &GRADASSO
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Gradasso::new(self, setup.fs))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &["tune"]
    }

    fn bend_semitones(&self) -> f32 {
        BEND_SEMITONES as f32
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Gradasso(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Gradasso(RodomontePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Gradasso(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

// The pitch (100-90): each summer adds the keyboard's CV at 1 V an octave, RANGE and the knobs
// into the exponential pair, whose trims make the tracking exact.
const A4_HZ: f64 = 440.0;
/// The bottom F of the keyboard, its string's 0 V.
const KEY_LOW: f64 = 41.0;
/// The reissue's "0.1 to 20kHz": a higher CV is held there.
const F_MAX_HZ: f64 = 20e3;
/// LO, 32', 16', 8', 4', 2' ("check" LO: two octaves below 32').
const RANGE_OCTAVES: [f64; 6] = [-4.0, -2.0, -1.0, 0.0, 1.0, 2.0];
/// Oscillators 2 and 3's FREQUENCY: "as much as a major sixth" either way.
const FREQUENCY_OCTAVES: f64 = 9.0 / 12.0;
/// Oscillator 3's with KEYBOARD CONTROL off: "a frequency sweep of 6 octaves".
const FREE_OCTAVES: f64 = 3.0;

// The waves (100-90, 1448): the triangle and saw "+1.7 to −1.7 V" as loaded, the rectangle 0 to
// 3.5 V from R22 4700 over R13 6200.
const WAVE_PP: f64 = 3.4;
const RECTANGLE_V: f64 = 3.5;
/// The core's triangle and saw tops (pins 10 and 8).
const CORE_TRIANGLE_V: f64 = 5.0;
const CORE_SAW_V: f64 = 10.0;
/// WAVEFORM's positions.
const TRIANGLE: usize = 0;
const SHARK_TOOTH: usize = 1;
const SAW: usize = 2;
const SQUARE: usize = 3;
/// The square's, wide and narrow rectangles' high shares ("check" 35 and 15 %: a user's measure).
const RECTANGLE_WIDTHS: [f64; 3] = [0.5, 0.35, 0.15];
/// The shark tooth: the triangle through R031 10k and the saw through R030 47k onto one node.
const R_SHARK_TRIANGLE: f64 = 10e3;
const R_SHARK_SAW: f64 = 47e3;
const R_SHARK: f64 = R_SHARK_TRIANGLE * R_SHARK_SAW / (R_SHARK_TRIANGLE + R_SHARK_SAW);

// The audio mixer (1446): each VOLUME a linear 25k with its switch, the wiper through R45, R47,
// R49 33k or R48 12k onto the node that C605 10 µF and R610 470 Ω tie to the input pair's base.
const R_VOLUME: f64 = 25e3;
const R_SERIES: [f64; 4] = [33e3, 33e3, 33e3, 12e3];
const R610: f64 = 470.0;
const C605: f64 = 10e-6;

// The random signal generator (1431): "−4 dBm" at the white and pink outputs, the pink through
// R907 into C904 + R908 and C905 + R909.
const NOISE_RMS_V: f64 = 0.488_991_941_972_149_8;
const R907: f64 = 10e3;
const R908: f64 = 3.3e3;
const C904: f64 = 0.12e-6;
const R909: f64 = 240.0;
const C905: f64 = 0.033e-6;
const NOISE_SEED: u32 = 2463534242;
/// The band the outputs' level is stated over.
const BAND_HZ: [f64; 2] = [20.0, 20e3];

// The contours (1437): C803, C806 10 µF through R809 100 Ω and ATTACK toward +9.3 V, then
// through DECAY toward SUSTAIN's voltage; ATTACK and DECAY 1M audio rheostats.
const C_T: f64 = 10e-6;
const CONTOUR_POT: f64 = 1e6;
const R_ATTACK: f64 = 100.0;
/// The decay path's floor, from the reissue's "Decay Time: 4 milliseconds" ("check").
const R_DECAY: f64 = 400.0;
const ATTACK_TARGET_V: f64 = 9.3;
/// R1401 in parallel with DECAY while the DECAY switch is off and the gate down.
const R1401: f64 = 1.5e3;

// The keyboard (1436): C102 1 µF through R110 330 Ω and GLIDE, R002 5M "No. 1 taper".
const C102: f64 = 1e-6;
const R110: f64 = 330.0;
const GLIDE_POT: f64 = 5e6;
/// The key whose CV a fresh module holds.
const START_KEY: u8 = 60;

// The VCA (1445): linear in the loudness contour from rest to its peak, shut below the reissue's
// "Loudness Contour Dynamic Range: 80dB".
const FLOOR: f64 = 1e-4;
/// A step's gate is high for half a step.
const GATE_SIXTEENTHS: f64 = 0.5;

// The VCF (1446, with the later Filter Board's values): five matched pairs stacked on Q602's
// collector, 0.068 µF across each rung's collectors, the tail exponential in the control node.
const C_LADDER: f64 = 0.068e-6;
/// Q602's base-emitter step for an octave of its current.
const OCTAVE_V: f64 = VT_25C * LN_2;
/// RANGE's trim: the corner at the control node's 0 V.
const CUTOFF_ZERO_HZ: f64 = 625.0;
/// Q602 saturates when R606 680 drops the input pair's emitters, 0.6 V under the bias string's
/// 1.96 V tap, to 0.2 V.
const TAIL_MAX_A: f64 = (10.0 * 200.0 / (220.0 + 4.0 * 150.0 + 200.0) - 0.6 - 0.2) / 680.0;
// The control node: CUTOFF (±10 V) and AMOUNT OF CONTOUR, linear 5k pots, through R55 and R601;
// the keyboard's CV through R53 and R54; R51 to J2's shorted contact; R52 from the modulation.
const CONTROL_POT: f64 = 5e3;
const R55: f64 = 200e3;
const R601: f64 = 47e3;
const R53: f64 = 300e3;
const R54: f64 = 150e3;
const R51: f64 = 100e3;
const R52: f64 = 33e3;
/// R602 as trimmed (R70 1.8k with SCALE R49 500 Ω): both KEYBOARD CONTROLs track an octave a
/// volt with the modulation's branch open.
const G602: f64 = 1.0 / (R53 * R54 / (R53 + R54) * OCTAVE_V)
    - (1.0 / R55 + 1.0 / R53 + 1.0 / R54 + 1.0 / R51 + 1.0 / R601);
/// The buffer: R617 180 Ω at Q614's collector, half of R621's 8.8 mA tail, swings
/// `BUFFER_SWING_V tanh(v / 2 V_T)`.
const BUFFER_SWING_V: f64 = 180.0 * (10.0 - 2.0 * 0.6) / 1e3 / 2.0;
/// Its small-signal gain on the top capacitor's volts.
const BUFFER_GAIN: f64 = BUFFER_SWING_V / (2.0 * VT_25C);
/// C607, C608 0.22 µF onto R619, R623 47k.
const C607_TAU_S: f64 = 47e3 * 0.22e-6;
// EMPHASIS: the output through C609, R14 (50k reverse audio), R609 1k (REGEN CAL, Q604's base on
// its wiper) and R608 150 to the bias tap.
const C609: f64 = 10e-6;
const R14: f64 = 50e3;
const R609: f64 = 1e3;
const R608: f64 = 150.0;
/// REGEN CAL is set so the loop's gain is 4 here: the filter "breaks into oscillation" at 10.
const EMPHASIS_ONSET: f64 = 0.9;
/// The transistors' noise at Q604's base, rms ("check": not drawn), so the filter oscillates from
/// silence.
const LADDER_NOISE_V: f64 = 1e-6;
const LADDER_SEED: u32 = 13;
const LADDER_ITERATIONS: usize = 40;
/// Newton stops after a step under this, in units of `2 V_T`.
const LADDER_TOLERANCE: f64 = 1e-10;

// The modulation mix (1444): oscillator 3 through R023 and the noise through R024 onto MOD MIX's
// ends, its wiper grounded; each end through R1502 or R1501 into a discrete amplifier's summing
// node, R1503 back; its output Q1503 only sources, R1507 to −10 V its only pull-down.
const R_MOD_MIX: f64 = 25e3;
const R_MOD_IN: f64 = 24e3;
const R_MOD_SUM: f64 = 43e3;
const R1503: f64 = 91e3;
const R1507: f64 = 10e3;
/// Q1503 saturated against +10 V.
const MOD_SATURATION_V: f64 = 9.8;
// The MODULATION wheel (1443): the output through R1508 onto R1402, a 50k audio pot wired as a
// rheostat from its wiper to ground.
const R1508: f64 = 1e3;
const R1402: f64 = 50e3;
/// The wheel's travel on R1402's A taper, solved for its "~1.2K when fully FWD".
const WHEEL_TRAVEL: f64 = 0.160_760_080_230_683_7;
/// The summers' MOD inputs, R32 and its kin: 1 V an octave.
const R_OSC_MOD: f64 = 51.1e3;
/// The PITCH wheel's ends: "as much as half an octave up or down".
const BEND_SEMITONES: f64 = 6.0;
/// The red output (1431): the pink's emitter through R914 onto C908, the "100 Hz lowpass filter".
const RED_TAU_S: f64 = 10e3 * 0.15e-6;

fn key_cv(key: u8) -> f64 {
    (f64::from(key) - KEY_LOW) / 12.0
}

/// The core's frequency at `octaves` over A4, held at 20 kHz.
fn hz(octaves: f64) -> f64 {
    (A4_HZ * octaves.exp2()).min(F_MAX_HZ)
}

// TUNE (Fig. 9-2): a linear 5k from +10 V over 5.1k to ground, its wiper into the three summers'
// TUNE inputs (R21, R80, R120) at R_OSC_MOD / 560k octaves a volt.
const TUNE_POT: f64 = 5e3;
const R_TUNE_TOP: f64 = 5.1e3;
const R_TUNE_IN: f64 = 560e3;

/// TUNE at `p` in octaves on all three oscillators, 0 at the middle, where the summers' trims put
/// the scale in tune.
fn tune_octaves(p: f64) -> f64 {
    let summed = |p: f64| {
        let total = R_TUNE_TOP + TUNE_POT;
        let wiper_v = 10.0 * (R_TUNE_TOP + TUNE_POT * p) / total;
        let wiper_ohms = TUNE_POT * (1.0 - p) * (R_TUNE_TOP + TUNE_POT * p) / total;
        R_OSC_MOD * wiper_v / (R_TUNE_IN + 3.0 * wiper_ohms)
    };
    summed(p) - summed(0.5)
}

/// The three summers' octaves over A4 on the glided CV `cv`, before the bend and the modulation.
fn octaves(params: &[f32; PARAMS], cv: f64) -> [f64; 3] {
    let knob = |index: usize, span: f64| span * (2.0 * f64::from(params[index]) - 1.0);
    let tune = tune_octaves(f64::from(params[TUNE]));
    let summed = |cv: f64, oscillator: usize, knob: f64| {
        let range = RANGE_OCTAVES[params[RANGES[oscillator]] as usize];
        cv + (KEY_LOW - 69.0) / 12.0 + range + knob + tune
    };
    let three = if params[OSC3_KEYBOARD] >= 0.5 {
        summed(cv, 2, knob(OSC3_FREQUENCY, FREQUENCY_OCTAVES))
    } else {
        summed(0.0, 2, knob(OSC3_FREQUENCY, FREE_OCTAVES))
    };
    [
        summed(cv, 0, 0.0),
        summed(cv, 1, knob(OSC2_FREQUENCY, FREQUENCY_OCTAVES)),
        three,
    ]
}

/// The comparator's high share at WAVEFORM's `position`.
fn width(position: usize) -> f64 {
    position
        .checked_sub(SQUARE)
        .map_or(0.5, |rectangle| RECTANGLE_WIDTHS[rectangle])
}

/// The wave WAVEFORM's `position` takes from the core, in volts; `reverse` is oscillator 3's.
fn wave(out: Cem3340Out, position: usize, reverse: bool) -> f64 {
    let triangle = WAVE_PP * (f64::from(out.triangle) / CORE_TRIANGLE_V - 0.5);
    let saw = WAVE_PP * (f64::from(out.saw) / CORE_SAW_V - 0.5);
    match position {
        TRIANGLE => triangle,
        SHARK_TOOTH if reverse => -saw,
        SHARK_TOOTH => (triangle / R_SHARK_TRIANGLE + saw / R_SHARK_SAW) * R_SHARK,
        SAW => saw,
        _ => RECTANGLE_V * f64::from(out.pulse),
    }
}

/// Oscillator 3's naive wave at the core's `phase`, as `wave` takes it from the core.
fn naive_wave(phase: f64, position: usize) -> f64 {
    let out = Cem3340Out {
        saw: (CORE_SAW_V * phase) as f32,
        triangle: (CORE_TRIANGLE_V * (1.0 - 2.0 * (phase - 0.5).abs())) as f32,
        pulse: f32::from(u8::from(phase >= 1.0 - width(position))),
    };
    wave(out, position, true)
}

/// The audio node's volts per source volt for each closed branch, by each wiper's Thevenin onto
/// R610, and C605's pole with the branches in parallel.
struct Mixer {
    gains: [f64; 4],
    pole: f64,
}

impl Mixer {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let mut branches = [None; 4];
        for (source, branch) in branches.iter_mut().enumerate() {
            let volume = VOLUMES[source];
            if params[volume + 1] < 0.5 {
                continue;
            }
            let p = f64::from(params[volume]);
            let shark = (source < 2) && (params[WAVEFORMS[source]] as usize == SHARK_TOOTH);
            let r_source = if shark { R_SHARK } else { 0.0 };
            let (above, below) = (r_source + R_VOLUME * (1.0 - p), R_VOLUME * p);
            let wiper_share = below / (above + below);
            *branch = Some((
                wiper_share,
                above * below / (above + below) + R_SERIES[source],
            ));
        }
        let g_sources: f64 = branches.iter().flatten().map(|(_, r)| 1.0 / r).sum();
        let g_node = 1.0 / R610 + g_sources;
        let corner_hz = 1.0 / (TAU * C605 * (R610 + 1.0 / g_sources));
        Self {
            gains: branches.map(|branch| branch.map_or(0.0, |(share, r)| share / r / g_node)),
            pole: (-TAU * corner_hz / fs).exp(),
        }
    }
}

/// `analog`'s power gain at `hz` by the bilinear transform at `fs`.
fn power_gain((b, a): Analog, hz: f64, fs: f64) -> f64 {
    let w = 2.0 * fs * (PI * hz / fs).tan();
    let at = |c: [f64; 3]| (c[2] - c[0] * w * w).hypot(c[1] * w);
    (at(b) / at(a)).powi(2)
}

/// The rms over `BAND_HZ` of unit-variance white noise at `fs` through a filter of the power
/// gain `power` at each frequency.
fn band_rms(power: impl Fn(f64) -> f64, fs: f64) -> f64 {
    const POINTS: usize = 4000;
    let [low, high] = BAND_HZ;
    let power = (0..POINTS)
        .map(|k| power(low + (high - low) * k as f64 / (POINTS - 1) as f64))
        .sum::<f64>()
        / POINTS as f64;
    (power * (high - low) / (fs / 2.0)).sqrt()
}

/// The "−3 dB/octave filter": R907 into the two shunt branches.
const fn pink_network() -> Analog {
    let (a, b) = (R908 * C904, R909 * C905);
    (
        [a * b, a + b, 1.0],
        [
            a * b + R907 * (C905 * a + C904 * b),
            a + b + R907 * (C904 + C905),
            1.0,
        ],
    )
}

/// Q901's noise, white and pink from the one source, each 0.489 V rms over `BAND_HZ`, and red,
/// the pink through C908's pole.
struct NoiseSource {
    uniform: Noise,
    white_gain: f64,
    pink_gain: f64,
    pink: Section,
    /// C908's pole by the bilinear transform, `y = b (x + x₁) − a y₁`: `[b, a]`.
    red_factors: [f64; 2],
    /// The pink's and the red's last volts.
    red_last: (f64, f64),
}

impl NoiseSource {
    fn new(fs: f64) -> Self {
        let k = 2.0 * fs * RED_TAU_S;
        Self {
            uniform: Noise::new(NOISE_SEED),
            white_gain: NOISE_RMS_V / band_rms(|_| 1.0, fs),
            pink_gain: NOISE_RMS_V / band_rms(|hz| power_gain(pink_network(), hz, fs), fs),
            pink: Section::new(pink_network(), 1.0 / fs),
            red_factors: [1.0 / (1.0 + k), (1.0 - k) / (1.0 + k)],
            red_last: (0.0, 0.0),
        }
    }

    /// White, pink and red, in volts.
    fn tick(&mut self) -> (f64, f64, f64) {
        // shortcut: four uniforms' sum stands for a Gaussian (Q901's spectrum and spread are not
        // drawn), exact on every platform without a logarithm; upgrade if a test needs its tails.
        let sum: f64 = (self.uniform.by_ref().take(4)).map(f64::from).sum();
        let x = sum * 0.75f64.sqrt();
        let pink = self.pink_gain * self.pink.tick(x);
        let ([b, a], (last_pink, last_red)) = (self.red_factors, self.red_last);
        let red = b * (pink + last_pink) - a * last_red;
        self.red_last = (pink, red);
        (self.white_gain * x, pink, red)
    }
}

fn attack_tau_s(p: f32) -> f64 {
    (R_ATTACK + CONTOUR_POT * taper_a(f64::from(p))) * C_T
}

fn decay_tau_s(p: f32) -> f64 {
    (R_DECAY + CONTOUR_POT * taper_a(f64::from(p))) * C_T
}

fn glide_tau_s(p: f32) -> f64 {
    (R110 + GLIDE_POT * taper_a(f64::from(p))) * C102
}

/// R019 (5k linear from +10 V) through R834 4.7k onto R835 4.7k.
fn loudness_sustain_v(p: f64) -> f64 {
    10.0 * p * 4.7e3 / (4.7e3 + 4.7e3 + 5e3 * p * (1.0 - p))
}

/// R018 (5k linear from +10 V) through R814 4.7k onto R815 3k and R850 150k to −10 V.
fn filter_sustain_v(p: f64) -> f64 {
    let r_load = 3e3 * 150e3 / 153e3;
    let v_load = -10.0 * 3e3 / 153e3;
    let r_source = 4.7e3 + 5e3 * p * (1.0 - p);
    v_load + (10.0 * p - v_load) * r_load / (r_source + r_load)
}

/// A contour's factors a sample; the release through DECAY, and with R1401 beside it.
struct ContourRates {
    attack: f64,
    decay: f64,
    release: [f64; 2],
    sustain_v: f64,
    peak_v: f64,
}

impl ContourRates {
    /// The knobs ATTACK, DECAY and SUSTAIN at `first` on, the sustain's divider `sustain_v`.
    fn new(params: &[f32; PARAMS], first: usize, sustain_v: fn(f64) -> f64, fs: f64) -> Self {
        let decay_s = decay_tau_s(params[first + 1]);
        let r1401_s = R1401 * C_T;
        let factor = |tau_s: f64| time::one_pole_factor(tau_s, fs);
        Self {
            attack: factor(attack_tau_s(params[first])),
            decay: factor(decay_s),
            release: [
                factor(decay_s),
                factor(decay_s * r1401_s / (decay_s + r1401_s)),
            ],
            sustain_v: sustain_v(f64::from(params[first + 2])),
            peak_v: sustain_v(1.0),
        }
    }
}

/// A contour generator's capacitor in volts: a trigger sets the flip-flop and charges it from where
/// it stands toward 9.3 V until the peak, then it falls toward the sustain; with the gate down the
/// sustain line goes to 0.
#[derive(Default)]
struct Contour {
    v: f64,
    attacking: bool,
}

impl Contour {
    fn tick(&mut self, rates: &ContourRates, gate: bool, trigger: bool, decay_on: bool) -> f64 {
        self.attacking |= trigger;
        if gate && self.attacking {
            self.v += (ATTACK_TARGET_V - self.v) * rates.attack;
            if self.v >= rates.peak_v {
                self.v = rates.peak_v;
                self.attacking = false;
            }
        } else if gate {
            self.v += (rates.sustain_v - self.v) * rates.decay;
        } else {
            self.attacking = false;
            self.v -= self.v * rates.release[usize::from(!decay_on)];
        }
        self.v
    }
}

/// R1402 from its wiper to ground at the wheel's `wheel`, 0–1.
fn wheel_ohms(wheel: f64) -> f64 {
    R1402 * taper_a(WHEEL_TRAVEL * wheel)
}

/// The modulation from the amplifier to the destinations: MOD MIX's gains, the bus's share at the
/// wheel's rheostat loaded by the destinations switched on, and the output's upward limit, R1507's
/// current into that load.
struct ModBus {
    /// Volts out a volt of oscillator 3 and of the noise, the amplifier's inversion undone (the
    /// owner's "upward glissandi" from 100-90's rising saw).
    gains: [f64; 2],
    share: f64,
    limit_v: f64,
}

impl ModBus {
    /// At the MODULATION wheel's `wheel`, 0–1.
    fn new(params: &[f32; PARAMS], wheel: f64) -> Self {
        let leg = |ohms: f64| {
            let parallel = ohms * R_MOD_SUM / (ohms + R_MOD_SUM);
            R1503 / R_MOD_SUM * parallel / (R_MOD_IN + parallel)
        };
        let p = f64::from(params[MOD_MIX]);
        let on = |index: usize| params[index] >= 0.5;
        // shortcut: R52 taken to ground (the control node stands within ±0.2 V) and the class A
        // limit hard (its knee is a few tens of millivolts); upgrade if a take shows either.
        let g_destinations = if on(OSC_MOD) { 3.0 / R_OSC_MOD } else { 0.0 }
            + if on(FILTER_MOD) { 1.0 / R52 } else { 0.0 };
        let wheel_ohms = wheel_ohms(wheel);
        let loaded_ohms = wheel_ohms / (1.0 + wheel_ohms * g_destinations);
        let load_ohms = 1.0 / (1.0 / (R1508 + loaded_ohms) + 1.0 / R1503);
        Self {
            gains: [leg(R_MOD_MIX * (1.0 - p)), leg(R_MOD_MIX * p)],
            share: loaded_ohms / (R1508 + loaded_ohms),
            limit_v: 10.0 * load_ohms / (load_ohms + R1507),
        }
    }

    /// The volts at the destinations for oscillator 3's `osc3_v` and the noise's `noise_v`;
    /// exactly 0 with the wheel at 0.
    fn volts(&self, osc3_v: f64, noise_v: f64) -> f64 {
        let out_v = self.gains[0] * osc3_v + self.gains[1] * noise_v;
        out_v.clamp(-MOD_SATURATION_V, self.limit_v) * self.share
    }
}

/// The ladder's corner for the tail current `amps`: `I / 8π V_T C` (Stinchcombe 2008, the Moog
/// ladder).
fn tail_hz(amps: f64) -> f64 {
    amps / (8.0 * PI * VT_25C * C_LADDER)
}

/// The control node's octaves of Q602's current against `CUTOFF_ZERO_HZ`, a passive sum onto
/// R602: CUTOFF's `20 p − 10` V, the glided keyboard CV `cv` through each closed KEYBOARD CONTROL,
/// the filter contour's `contour_v` through AMOUNT OF CONTOUR, and `modulation_v` through R52 while
/// FILTER MODULATION is on; each pot's Thevenin resistance in its branch.
fn cutoff_octaves(
    params: &[f32; PARAMS],
    cv: f64,
    contour_v: f64,
    modulation_v: Option<f64>,
) -> f64 {
    let thevenin = |p: f64| CONTROL_POT * p * (1.0 - p);
    let (cutoff, amount) = (f64::from(params[CUTOFF]), f64::from(params[CONTOUR_AMOUNT]));
    let r_cutoff = R55 + thevenin(cutoff);
    let r_amount = R601 + thevenin(amount);
    let g_keys: f64 = [(KEYBOARD_1, R53), (KEYBOARD_2, R54)]
        .into_iter()
        .filter(|&(index, _)| params[index] >= 0.5)
        .map(|(_, r)| 1.0 / r)
        .sum();
    let (g_modulation, modulation_amps) = modulation_v.map_or((0.0, 0.0), |v| (1.0 / R52, v / R52));
    let g = G602 + 1.0 / R51 + 1.0 / r_cutoff + 1.0 / r_amount + g_keys + g_modulation;
    let amps = (20.0 * cutoff - 10.0) / r_cutoff
        + amount * contour_v / r_amount
        + cv * g_keys
        + modulation_amps;
    amps / g / OCTAVE_V
}

/// The corner at the control node's `octaves`, held where Q602 saturates.
fn corner_hz(octaves: f64) -> f64 {
    (CUTOFF_ZERO_HZ * octaves.exp2()).min(tail_hz(TAIL_MAX_A))
}

/// R14 in the loop: the wiper to its cw end, a reverse audio taper's share, 0 at 10.
fn emphasis_ohms(p: f64) -> f64 {
    R14 * taper_a(1.0 - p)
}

/// EMPHASIS's share `β` of the output at Q604's base, through R14, REGEN CAL and R608, and C609's
/// factor an instant at `rate`.
struct Feedback {
    beta: f64,
    c609: f64,
}

impl Feedback {
    fn new(p: f32, rate: f64) -> Self {
        let loop_ohms = |p: f64| emphasis_ohms(p) + R608 + R609;
        let regen = (4.0 / BUFFER_GAIN * loop_ohms(EMPHASIS_ONSET) - R608) / R609;
        let ohms = loop_ohms(f64::from(p));
        Self {
            beta: (R608 + regen * R609) / ohms,
            c609: time::one_pole_factor(C609 * ohms, rate),
        }
    }
}

/// The ladder (1446): the four capacitors' volts over `2 V_T` obey `dx_k/dt = ω (tanh x_(k−1) −
/// tanh x_k)`, `ω = I / 4 V_T C`, `x_0` the input pair's bases' difference (Huovilainen 2004, with
/// matched pairs and base currents left out); the top capacitor through C607–C608 into the buffer,
/// the buffer through C609 and EMPHASIS's divider to Q604's base, both high passes from the last
/// instant. Trapezoidal, prewarped at the corner; Newton on all four.
struct Ladder {
    x: [f64; 4],
    /// Each `ẋ_k` at the last instant, the trapezoid's history.
    slopes: [f64; 4],
    /// C607–C608's charge as the top `x` it follows, C609's as the buffer's volts.
    c607: f64,
    c609: f64,
    c607_factor: f64,
    noise: Option<Noise>,
    rate: f64,
}

impl Ladder {
    /// At `rate`, the transistors' noise from `seed`, or none.
    fn new(rate: f64, seed: Option<u32>) -> Self {
        Self {
            x: [0.0; 4],
            slopes: [0.0; 4],
            c607: 0.0,
            c609: 0.0,
            c607_factor: time::one_pole_factor(C607_TAU_S, rate),
            noise: seed.map(Noise::new),
            rate,
        }
    }

    /// The buffer's volts one instant on, the input pair's base at `base_v`.
    fn tick(&mut self, base_v: f64, corner_hz: f64, feedback: &Feedback) -> f64 {
        // the uniform's rms is 1 / √3
        let hiss = (self.noise.as_mut()).map_or(0.0, |noise| {
            3.0f64.sqrt() * LADDER_NOISE_V * f64::from(noise.next().expect("endless"))
        });
        let base_v = base_v + hiss;
        let omega = TAU * corner_hz;
        let g = (PI * corner_hz / self.rate).tan();
        let start: [f64; 4] = std::array::from_fn(|k| self.x[k] + g / omega * self.slopes[k]);
        let beta = feedback.beta;
        // the stages' tanh, the input pair's first, and the buffer's
        let tanhs = |x: &[f64; 4], c607: f64, c609: f64| {
            let top = tanh(x[3] - c607);
            let x0 = (base_v - beta * (BUFFER_SWING_V * top - c609)) / (2.0 * VT_25C);
            (
                [tanh(x0), tanh(x[0]), tanh(x[1]), tanh(x[2]), tanh(x[3])],
                top,
            )
        };
        let mut x = self.x;
        for _ in 0..LADDER_ITERATIONS {
            let (t, top) = tanhs(&x, self.c607, self.c609);
            let residual: [f64; 4] =
                std::array::from_fn(|k| x[k] - start[k] - g * (t[k] - t[k + 1]));
            let sech = t.map(|t| 1.0 - t * t);
            let d_x0 = -beta * BUFFER_SWING_V * (1.0 - top * top) / (2.0 * VT_25C);
            let step = solve_ladder(
                residual,
                std::array::from_fn(|k| 1.0 + g * sech[k + 1]),
                std::array::from_fn(|k| -g * sech[k + 1]),
                -g * sech[0] * d_x0,
            );
            for (x, e) in x.iter_mut().zip(step) {
                *x += e.clamp(-1.0, 1.0);
            }
            if step.iter().all(|e| e.abs() < LADDER_TOLERANCE) {
                break;
            }
        }
        let (t, top) = tanhs(&x, self.c607, self.c609);
        self.slopes = std::array::from_fn(|k| omega * (t[k] - t[k + 1]));
        self.x = x;
        let out = BUFFER_SWING_V * top;
        self.c607 += (x[3] - self.c607) * self.c607_factor;
        self.c609 += (out - self.c609) * feedback.c609;
        out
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

struct Gradasso {
    fs: f64,
    table: BlepTable,
    patterns: Vec<RodomontePattern>,
    playing: u8,
    /// Beatrice's last chord, in keys.
    chord: u8,
    params: [f32; PARAMS],
    mixer: Mixer,
    feedback: Feedback,
    filter_rates: ContourRates,
    loudness_rates: ContourRates,
    /// C102's factors a sample through GLIDE and through R110 alone.
    glide_factors: [f64; 2],
    tempo_bpm: f64,
    /// The sounding key, which stays after the last is up.
    key: u8,
    gate: Gate,
    /// A contour attack to start at the next sample.
    trigger: bool,
    keys: LowestKey,
    /// CC 64 and CC 65: the DECAY and GLIDE foot switches.
    decay_pedal: bool,
    glide_pedal: bool,
    /// The MODULATION wheel 0–1 and the PITCH wheel's octaves, from their controls or CC 1 and
    /// pitch bend, the last wins.
    wheel: f64,
    bend_octaves: f64,
    mod_bus: ModBus,
    /// C102's volts.
    cv: f64,
    oscillators: [Cem3340; 3],
    noise: NoiseSource,
    c605: (f64, f64),
    /// The ladder at 4 × `fs`, the input pair its first stage.
    oversampled: Oversampled<1>,
    ladder: Ladder,
    filter_contour: Contour,
    loudness_contour: Contour,
}

impl Gradasso {
    fn new(state: &GradassoState, fs: f64) -> Self {
        let params = state.params;
        let oversampled = Oversampled::new(fs);
        let rate = oversampled.rate(fs);
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            playing: 0,
            chord: 0,
            params,
            mixer: Mixer::new(&params, fs),
            feedback: Feedback::new(params[EMPHASIS], rate),
            filter_rates: ContourRates::new(&params, FILTER_ATTACK, filter_sustain_v, fs),
            loudness_rates: ContourRates::new(&params, LOUDNESS_ATTACK, loudness_sustain_v, fs),
            glide_factors: Self::glide_factors(&params, fs),
            tempo_bpm: 120.0,
            key: START_KEY,
            gate: Gate::Down,
            trigger: false,
            keys: LowestKey::default(),
            decay_pedal: false,
            glide_pedal: false,
            wheel: f64::from(params[MOD_WHEEL]),
            bend_octaves: BEND_SEMITONES / 12.0 * f64::from(params[PITCH_WHEEL]),
            mod_bus: ModBus::new(&params, f64::from(params[MOD_WHEEL])),
            cv: key_cv(START_KEY),
            oscillators: [Cem3340::new(), Cem3340::new(), Cem3340::new()],
            noise: NoiseSource::new(fs),
            c605: (0.0, 0.0),
            oversampled,
            ladder: Ladder::new(rate, Some(LADDER_SEED)),
            filter_contour: Contour::default(),
            loudness_contour: Contour::default(),
        }
    }

    fn glide_factors(params: &[f32; PARAMS], fs: f64) -> [f64; 2] {
        [glide_tau_s(params[GLIDE]), R110 * C102].map(|tau_s| time::one_pole_factor(tau_s, fs))
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        let (params, fs) = (&self.params, self.fs);
        self.mixer = Mixer::new(params, fs);
        self.feedback = Feedback::new(params[EMPHASIS], self.ladder.rate);
        self.filter_rates = ContourRates::new(params, FILTER_ATTACK, filter_sustain_v, fs);
        self.loudness_rates = ContourRates::new(params, LOUDNESS_ATTACK, loudness_sustain_v, fs);
        self.glide_factors = Self::glide_factors(params, fs);
        match index {
            PITCH_WHEEL => self.set_bend(f64::from(value)),
            MOD_WHEEL => self.set_wheel(f64::from(value)),
            _ => self.mod_bus = ModBus::new(&self.params, self.wheel),
        }
    }

    /// The PITCH wheel at `bend`, −1 to 1.
    fn set_bend(&mut self, bend: f64) {
        self.bend_octaves = BEND_SEMITONES / 12.0 * bend;
    }

    fn set_wheel(&mut self, wheel: f64) {
        self.wheel = wheel;
        self.mod_bus = ModBus::new(&self.params, wheel);
    }

    /// A step's note: it triggers the contours only with the gate down, and a linked step holds
    /// the gate into the next.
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

    /// The lowest held key sounds; releasing the last drops the gate and leaves its pitch.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, .. } => {
                self.trigger |= self.keys.press(key);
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
            Midi::Control {
                controller: 1,
                value,
                ..
            } => self.set_wheel(f64::from(value) / 127.0),
            Midi::Control {
                controller: 64,
                value,
                ..
            } => self.decay_pedal = value >= 64,
            Midi::PitchBend { value, .. } => {
                self.set_bend(((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0));
            }
            Midi::Control {
                controller: 65,
                value,
                ..
            } => self.glide_pedal = value >= 64,
            _ => {}
        }
    }

    /// The buffer's volts times the VCA's gain, full scale at the buffer's swing.
    fn sample(&mut self) -> f32 {
        let (node, filter_v, modulation_v, gain) = self.voice();
        // the CV at `fs`, held over the circuit's instants
        let corner_hz = corner_hz(cutoff_octaves(
            &self.params,
            self.cv,
            filter_v,
            modulation_v,
        ));
        let (ladder, feedback) = (&mut self.ladder, &self.feedback);
        let buffer_v = (self.oversampled).tick([node], |[v]| ladder.tick(v, corner_hz, feedback));
        if gain < FLOOR {
            0.0
        } else {
            (f64::from(buffer_v) / BUFFER_SWING_V * gain) as f32
        }
    }

    /// The voice before the input pair: the audio node after C605 in volts, the filter contour in
    /// volts, the modulation's volts while FILTER MODULATION is on and the VCA's gain.
    fn voice(&mut self) -> (f64, f64, Option<f64>, f64) {
        match &mut self.gate {
            Gate::Step(Some(0)) => self.gate = Gate::Down,
            Gate::Step(Some(left)) => *left -= 1,
            _ => {}
        }
        let gate = self.gate != Gate::Down;
        let trigger = std::mem::take(&mut self.trigger);
        let params = &self.params;
        // Q107 opens with no key held, so C102 holds
        if gate {
            let glides = (params[GLIDE_ON] >= 0.5) || self.glide_pedal;
            let factor = self.glide_factors[usize::from(!glides)];
            self.cv += (key_cv(self.key) - self.cv) * factor;
        }
        let (white, pink, red) = self.noise.tick();
        // the NOISE switch's second pole: the modulation takes pink with white audio, red with pink
        let (audio_noise, mod_noise) = if params[NOISE] >= 0.5 {
            (pink, red)
        } else {
            (white, pink)
        };
        let osc_mod = params[OSC_MOD] >= 0.5;
        let octaves = octaves(params, self.cv).map(|octaves| octaves + self.bend_octaves);
        // oscillator 3 first: its own modulation from the phase the last sample left, the loop's
        // wave naive (shortcut: aliased self-FM at the range's top; upgrade if a take shows it)
        let positions = WAVEFORMS.map(|index| params[index] as usize);
        let own_v = if osc_mod {
            let own = naive_wave(self.oscillators[2].phase(), positions[2]);
            self.mod_bus.volts(own, mod_noise)
        } else {
            0.0
        };
        let three = (self.oscillators[2]).tick(
            &self.table,
            hz(octaves[2] + own_v) / self.fs,
            width(positions[2]),
            None,
        );
        let three_v = wave(three, positions[2], true);
        let modulation_v = self.mod_bus.volts(three_v, mod_noise);
        let oscillator_v = if osc_mod { modulation_v } else { 0.0 };
        let mut node = 0.0;
        for source in 0..2 {
            let increment = hz(octaves[source] + oscillator_v) / self.fs;
            let out = self.oscillators[source].tick(
                &self.table,
                increment,
                width(positions[source]),
                None,
            );
            node += self.mixer.gains[source] * wave(out, positions[source], false);
        }
        node += self.mixer.gains[2] * three_v;
        node += self.mixer.gains[3] * audio_noise;
        let node = high_pass(&mut self.c605, self.mixer.pole, node);
        let decay_on = (params[DECAY] >= 0.5) || self.decay_pedal;
        let filter_v = (self.filter_contour).tick(&self.filter_rates, gate, trigger, decay_on);
        let loudness_v =
            (self.loudness_contour).tick(&self.loudness_rates, gate, trigger, decay_on);
        let gain = (loudness_v / self.loudness_rates.peak_v).max(0.0);
        let filter_modulation_v = (params[FILTER_MOD] >= 0.5).then_some(modulation_v);
        (node, filter_v, filter_modulation_v, gain)
    }
}

impl Module for Gradasso {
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
    use crate::test_events::{BLOCK, note, note_off, process, step};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};
    use cleo_dsp::{DenormalGuard, MAX_FACTOR, Oversampler};
    use realfft::RealFftPlanner;
    use realfft::num_complex::Complex64;

    fn module(params: &[(usize, f32)], fs: f64) -> Gradasso {
        let mut state = GradassoState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        Gradasso::new(&state, fs)
    }

    /// The three oscillators' frequencies on the glided CV `cv`, unbent and unmodulated.
    fn pitches(params: &[f32; PARAMS], cv: f64) -> [f64; 3] {
        octaves(params, cv).map(hz)
    }

    fn key_hz(key: u8) -> f64 {
        440.0 * ((f64::from(key) - 69.0) / 12.0).exp2()
    }

    fn cents(hz: f64, reference_hz: f64) -> f64 {
        1200.0 * (hz / reference_hz).log2()
    }

    fn press(module: &mut Gradasso, key: u8) {
        module.midi(Midi::NoteOn {
            channel: 0,
            key,
            velocity: 100,
        });
    }

    fn release(module: &mut Gradasso, key: u8) {
        module.midi(Midi::NoteOff {
            channel: 0,
            key,
            velocity: 64,
        });
    }

    fn cc(controller: u8, value: u8) -> Midi {
        Midi::Control {
            channel: 0,
            controller,
            value,
        }
    }

    /// The audio node after C605 in volts, the key held from the start.
    fn held(params: &[(usize, f32)], key: u8, seconds: f64, fs: f64) -> Vec<f32> {
        let mut module = module(params, fs);
        press(&mut module, key);
        (0..(seconds * fs) as usize)
            .map(|_| module.voice().0 as f32)
            .collect()
    }

    /// WAVEFORM's `position` alone at `hz`, after the core's first 4096 samples.
    fn wave_alone(position: usize, reverse: bool, hz: f64, fs: f64, len: usize) -> Vec<f32> {
        let table = BlepTable::new();
        let mut core = Cem3340::new();
        (0..4096 + len)
            .map(|_| {
                let out = core.tick(&table, hz / fs, width(position), None);
                wave(out, position, reverse) as f32
            })
            .skip(4096)
            .collect()
    }

    fn rms(signal: &[f64]) -> f64 {
        (signal.iter().map(|x| x * x).sum::<f64>() / signal.len() as f64).sqrt()
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.log10()
    }

    #[test]
    fn every_key_in_every_range_sounds_at_one_volt_an_octave_from_the_bottom_f() {
        for (range, range_octaves) in RANGE_OCTAVES.into_iter().enumerate() {
            for knob in [0.0, 0.5, 1.0] {
                let mut params = vec![(OSC2_FREQUENCY, knob), (OSC3_FREQUENCY, knob)];
                params.extend(RANGES.map(|index| (index, range as f32)));
                let params = module(&params, 48000.0).params;
                let knob_octaves = 0.75 * (2.0 * f64::from(knob) - 1.0);
                for key in 41..=84 {
                    let hz = pitches(&params, key_cv(key));
                    for (oscillator, knob_octaves) in
                        [0.0, knob_octaves, knob_octaves].into_iter().enumerate()
                    {
                        let octaves = range_octaves + knob_octaves;
                        let expected = key_hz(key) * octaves.exp2();
                        if expected >= F_MAX_HZ {
                            continue;
                        }
                        let off = cents(hz[oscillator], expected);
                        assert!(
                            off.abs() < 0.01,
                            "oscillator {oscillator}, key {key} at {range}, {knob}: {off}"
                        );
                    }
                }
            }
        }
        // the cores run at the frequency they are given, F 32' to C7 2'
        for fs in RATES {
            for (range, key) in [(1.0, 41), (3.0, 60), (3.0, 69), (5.0, 84)] {
                let y = held(&[(OSC1_RANGE, range)], key, 2.5, fs);
                let falls: Vec<f32> = y[(1.5 * fs) as usize..].iter().map(|&x| -x).collect();
                let hz = period_frequency(&falls, fs).unwrap();
                let expected = key_hz(key) * RANGE_OCTAVES[range as usize].exp2();
                let off = cents(hz, expected);
                assert!(off.abs() < 0.01, "{fs} Hz, key {key} at {range}: {off}");
            }
        }
    }

    #[test]
    fn oscillator_3_without_the_keyboard_spans_0_682_to_43_65_hz_in_lo() {
        for (knob, expected) in [(0.0, 0.682_086_389_517_585_7), (1.0, 43.653_528_929_125_49)] {
            let params = module(
                &[
                    (OSC3_KEYBOARD, 0.0),
                    (OSC3_RANGE, 0.0),
                    (OSC3_FREQUENCY, knob),
                ],
                48000.0,
            )
            .params;
            for key in [0, 41, 127] {
                let hz = pitches(&params, key_cv(key))[2];
                assert!((hz / expected - 1.0).abs() < 0.001, "{knob}, {key}: {hz}");
            }
        }
    }

    #[test]
    fn the_frequency_is_held_at_20_khz() {
        let params = module(&[(OSC1_RANGE, 5.0), (OSC2_RANGE, 5.0)], 48000.0).params;
        for key in [120, 127] {
            assert_eq!(pitches(&params, key_cv(key))[..2], [F_MAX_HZ; 2], "{key}");
        }
    }

    #[test]
    fn each_wave_aliases_at_most_80_db_down_from_f_32_to_c7_2() {
        let waves = (0..6)
            .map(|position| (position, false))
            .chain([(SHARK_TOOTH, true)]);
        let waves: Vec<(usize, bool)> = waves.collect();
        for fs in RATES {
            for (range, key) in [(1, 41), (3, 60), (3, 69), (5, 72), (5, 84)] {
                let hz = pitches(
                    &module(&[(OSC1_RANGE, range as f32)], fs).params,
                    key_cv(key),
                )[0];
                // alias_db parts harmonics 32 bins apart
                let len = (40.0 * fs / hz).log2().ceil().exp2().max(65536.0) as usize;
                for &(position, reverse) in &waves {
                    let y = wave_alone(position, reverse, hz, fs, len);
                    let alias = alias_db(&y, hz, fs);
                    assert!(
                        alias <= -80.0,
                        "{fs} Hz, key {key} at {range}, wave {position} {reverse}: {alias}"
                    );
                }
            }
        }
    }

    /// The rising crossings of the middle between the signal's extremes, between samples
    /// linearly.
    fn crossings(signal: &[f32]) -> Vec<f64> {
        let top = signal.iter().fold(f32::MIN, |a, &b| a.max(b));
        let bottom = signal.iter().fold(f32::MAX, |a, &b| a.min(b));
        let middle = f64::from(top + bottom) / 2.0;
        (signal.windows(2).enumerate())
            .filter_map(|(i, pair)| {
                let (a, b) = (f64::from(pair[0]) - middle, f64::from(pair[1]) - middle);
                ((a < 0.0) && (b >= 0.0)).then(|| i as f64 + a / (a - b))
            })
            .collect()
    }

    #[test]
    fn the_rectangles_are_high_for_50_35_and_15_percent() {
        for fs in RATES {
            for (position, expected) in [(SQUARE, 0.5), (4, 0.35), (5, 0.15)] {
                let y = wave_alone(position, false, 220.0, fs, (0.1 * fs) as usize);
                let rises = crossings(&y);
                let falls = crossings(&y.iter().map(|&x| -x).collect::<Vec<_>>());
                let period = (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f64;
                let first_fall = falls.iter().find(|&&fall| fall > rises[0]).unwrap();
                let high = (first_fall - rises[0]) / period;
                assert!(
                    (high - expected).abs() < 0.001,
                    "{fs} Hz, {position}: {high}"
                );
            }
        }
    }

    #[test]
    fn the_mixer_sums_each_wiper_onto_470_ohms() {
        for fs in RATES {
            // at A3 at full, mVpp and mV rms at the input pair's base
            for (position, pp, rms_mv) in [
                (SAW, 55.33, Some(13.73)),
                (TRIANGLE, 47.51, None),
                (SHARK_TOOTH, 27.72, None),
                (SQUARE, 57.54, None),
            ] {
                let mixer = Mixer::new(&module(&[(OSC1_WAVEFORM, position as f32)], fs).params, fs);
                let y = wave_alone(position, false, 220.0, fs, fs as usize);
                let y: Vec<f64> = y.iter().map(|&x| mixer.gains[0] * f64::from(x)).collect();
                let mean = y.iter().sum::<f64>() / y.len() as f64;
                let y: Vec<f64> = y.iter().map(|x| x - mean).collect();
                let top = y.iter().fold(f64::MIN, |a, &b| a.max(b));
                let bottom = y.iter().fold(f64::MAX, |a, &b| a.min(b));
                let got = 1000.0 * (top - bottom);
                assert!((got / pp - 1.0).abs() < 0.01, "{fs} Hz, {position}: {got}");
                if let Some(expected) = rms_mv {
                    let got = 1000.0 * rms(&y);
                    assert!((got / expected - 1.0).abs() < 0.01, "{fs} Hz: {got}");
                }
            }
        }
        let full = Mixer::new(&module(&[], 48000.0).params, 48000.0).gains[0];
        for (volume, expected) in [(0.25, -13.18), (0.5, -7.51), (0.75, -3.64)] {
            let mixer = Mixer::new(&module(&[(MIX_OSC1, volume)], 48000.0).params, 48000.0);
            let got = db(mixer.gains[0] / full);
            assert!((got - expected).abs() < 0.1, "{volume}: {got}");
        }
        // a switch off opens its branch, and the node's scale moves with it
        let both = Mixer::new(
            &module(&[(MIX_OSC1 + 1, 1.0), (MIX_OSC2 + 1, 1.0)], 48000.0).params,
            48000.0,
        );
        assert!(both.gains[0] < full, "{} against {full}", both.gains[0]);
        assert_eq!(both.gains[2..], [0.0; 2]);
    }

    #[test]
    fn the_input_pair_compresses_one_to_three_full_saws() {
        for fs in RATES {
            // the measure's window: the first second from the cores' start, past the model's first
            // 2000 samples at 44100 Hz, the saws drifting apart by 0.3 %
            let window = (2000.0 / 44100.0 * fs).round() as usize..fs as usize;
            for (count, expected) in [(1, -0.36), (2, -0.74), (3, -1.13)] {
                let switches: Vec<(usize, f32)> =
                    (0..count).map(|i| (VOLUMES[i] + 1, 1.0)).collect();
                let gain = Mixer::new(&module(&switches, fs).params, fs).gains[0];
                let table = BlepTable::new();
                let mut cores = [Cem3340::new(), Cem3340::new(), Cem3340::new()];
                let x: Vec<f64> = (0..window.end)
                    .map(|_| {
                        (cores[..count].iter_mut().zip([1.0, 1.003, 0.997]))
                            .map(|(core, ratio)| {
                                let out = core.tick(&table, 220.0 * ratio / fs, 0.5, None);
                                gain * wave(out, SAW, false)
                            })
                            .sum()
                    })
                    .skip(window.start)
                    .collect();
                let mean = x.iter().sum::<f64>() / x.len() as f64;
                let through = |block: fn(f64) -> f64| -> Vec<f64> {
                    let mut pair = Oversampled::<1>::new(fs);
                    (x.iter())
                        .map(|&x| f64::from(pair.tick([x - mean], |[v]| block(v))))
                        .collect()
                };
                let compressed = through(|v| tanh(v / (2.0 * VT_25C)));
                let linear = through(|v| v / (2.0 * VT_25C));
                let got = db(rms(&compressed) / rms(&linear));
                assert!((got - expected).abs() < 0.05, "{fs} Hz, {count}: {got}");
            }
            // three full saws at C6
            let gain = Mixer::new(&module(&[], fs).params, fs).gains[0];
            let mut pair = Oversampled::<1>::new(fs);
            let y: Vec<f32> = wave_alone(SAW, false, 1046.5, fs, 1 << 17)
                .iter()
                .map(|&x| pair.tick([3.0 * gain * f64::from(x)], |[v]| tanh(v / (2.0 * VT_25C))))
                .skip(4096)
                .collect();
            let alias = alias_db(&y, 1046.5, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    /// `signal`'s rms over `BAND_HZ`, from its spectrum.
    fn spectrum_band_rms(signal: &[f64], fs: f64) -> f64 {
        let n = signal.len();
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let mut input = signal.to_vec();
        let mut output = fft.make_output_vec();
        fft.process(&mut input, &mut output).unwrap();
        let bin = |hz: f64| (hz * n as f64 / fs) as usize;
        let band = &output[bin(BAND_HZ[0])..=bin(BAND_HZ[1])];
        (2.0 * band
            .iter()
            .map(realfft::num_complex::Complex::norm_sqr)
            .sum::<f64>())
        .sqrt()
            / n as f64
    }

    #[test]
    fn white_and_pink_noise_stand_at_0_489_v_rms_and_pink_falls_3_2_db_an_octave() {
        for fs in RATES {
            let mut noise = NoiseSource::new(fs);
            let (white, pink): (Vec<f64>, Vec<f64>) = (0..(8.0 * fs) as usize)
                .map(|_| noise.tick())
                .map(|(w, p, _)| (w, p))
                .unzip();
            for (name, signal) in [("white", &white), ("pink", &pink)] {
                let got = spectrum_band_rms(signal, fs);
                assert!((got / 0.489 - 1.0).abs() < 0.02, "{fs} Hz {name}: {got}");
            }
            // the network's mean power gain over 100–125 Hz and 4–5 kHz, free of the noise's spread
            let band = |low: f64| {
                let gains = (0..200).map(|k| {
                    power_gain(
                        pink_network(),
                        low * (1.0 + 0.25 * f64::from(k) / 199.0),
                        fs,
                    )
                });
                gains.sum::<f64>() / 200.0
            };
            let slope = 10.0 * (band(4000.0) / band(100.0)).log10() / 40f64.log2();
            assert!((slope + 3.2).abs() < 0.1, "{fs} Hz: {slope}");
        }
    }

    /// Seconds from the first level to the crossing of `level`, from the sample before it on the
    /// exponential through that one and its predecessor toward `asymptote`.
    fn crossing_s(levels: &[f64], level: f64, asymptote: f64, fs: f64) -> f64 {
        let n = (levels.iter())
            .position(|&x| (x - level) * (levels[0] - level) <= 0.0)
            .unwrap();
        let ratio = (asymptote - levels[n - 1]) / (asymptote - levels[n - 2]);
        let rest = ((asymptote - level) / (asymptote - levels[n - 1])).ln() / ratio.ln();
        ((n - 1) as f64 + rest) / fs
    }

    /// The time from the first level to `1 / e` of the way left to `asymptote`.
    fn tau_s(levels: &[f64], asymptote: f64, fs: f64) -> f64 {
        let level = asymptote + (levels[0] - asymptote) / std::f64::consts::E;
        crossing_s(levels, level, asymptote, fs)
    }

    type SustainV = fn(f64) -> f64;

    #[test]
    fn the_contours_run_on_their_time_constants_and_end_the_attack_at_the_peak() {
        let kinds: [(usize, SustainV, f64); 2] = [
            (LOUDNESS_ATTACK, loudness_sustain_v, 0.771),
            (FILTER_ATTACK, filter_sustain_v, 0.512),
        ];
        for fs in RATES {
            for (first, sustain_v, end_taus) in kinds {
                for p in [0.0, 0.5, 1.0] {
                    let params = module(
                        &[(first, p), (first + 1, p), (first + 2, 0.0), (DECAY, 1.0)],
                        fs,
                    )
                    .params;
                    let rates = ContourRates::new(&params, first, sustain_v, fs);
                    let (attack_s, decay_s) = (attack_tau_s(p), decay_tau_s(p));
                    let mut contour = Contour::default();
                    let mut attack = vec![0.0, contour.tick(&rates, true, true, true)];
                    while contour.attacking {
                        attack.push(contour.tick(&rates, true, false, true));
                    }
                    let peak_s = crossing_s(&attack, rates.peak_v, ATTACK_TARGET_V, fs);
                    let half = rates.peak_v / 2.0;
                    let half_s = crossing_s(&attack, half, ATTACK_TARGET_V, fs);
                    let attack_tau = half_s / (ATTACK_TARGET_V / (ATTACK_TARGET_V - half)).ln();
                    let len = (8.0 * decay_s * fs) as usize + 2;
                    let mut decay = vec![contour.v];
                    decay.extend((0..len).map(|_| contour.tick(&rates, true, false, true)));
                    let mut released = Contour {
                        v: rates.peak_v,
                        attacking: false,
                    };
                    let mut release = vec![released.v];
                    release.extend((0..len).map(|_| released.tick(&rates, false, false, true)));
                    for (name, got, expected) in [
                        ("attack", attack_tau, attack_s),
                        ("peak", peak_s / attack_tau, end_taus),
                        ("decay", tau_s(&decay, rates.sustain_v, fs), decay_s),
                        ("release", tau_s(&release, 0.0, fs), decay_s),
                    ] {
                        assert!(
                            (got / expected - 1.0).abs() < 0.01,
                            "{fs} Hz, {first} {p} {name}: {got}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn sustain_holds_its_loaded_share_of_the_peak() {
        let shares: [(usize, [f64; 3]); 2] = [
            (LOUDNESS_ATTACK, [0.2273, 0.4413, 0.6820]),
            (FILTER_ATTACK, [0.1953, 0.4084, 0.6551]),
        ];
        let fs = 48000.0;
        for (first, expected) in shares {
            for (p, expected) in [0.25, 0.5, 0.75].into_iter().zip(expected) {
                let sustain_v =
                    [loudness_sustain_v, filter_sustain_v][usize::from(first == FILTER_ATTACK)];
                let params = module(&[(first + 1, 0.0), (first + 2, p)], fs).params;
                let rates = ContourRates::new(&params, first, sustain_v, fs);
                let mut contour = Contour::default();
                contour.tick(&rates, true, true, true);
                for _ in 0..(0.2 * fs) as usize {
                    contour.tick(&rates, true, false, true);
                }
                let got = contour.v / rates.peak_v;
                assert!((got / expected - 1.0).abs() < 0.005, "{first} {p}: {got}");
            }
        }
    }

    #[test]
    fn a_trigger_starts_the_attack_from_where_the_contour_stands() {
        let fs = 48000.0;
        let params = module(&[(LOUDNESS_ATTACK, 0.5), (LOUDNESS_ATTACK + 1, 0.5)], fs).params;
        let rates = ContourRates::new(&params, LOUDNESS_ATTACK, loudness_sustain_v, fs);
        let mut contour = Contour::default();
        contour.tick(&rates, true, true, true);
        for gate in [true, false] {
            for _ in 0..(0.5 * fs) as usize {
                contour.tick(&rates, gate, false, true);
            }
        }
        let standing = contour.v;
        assert!(standing > 0.5, "{standing}");
        let next = contour.tick(&rates, true, true, true);
        let expected = standing + (ATTACK_TARGET_V - standing) * rates.attack;
        assert!((next - expected).abs() < 1e-12, "{next} against {expected}");
    }

    #[test]
    fn decay_off_releases_through_r1401_in_at_most_15_ms_and_cc_64_engages_decay() {
        for fs in RATES {
            let release = |params: &[(usize, f32)], pedal: Option<u8>| {
                let mut module = module(params, fs);
                if let Some(value) = pedal {
                    module.midi(cc(64, value));
                }
                press(&mut module, 60);
                for _ in 0..(0.1 * fs) as usize {
                    module.voice();
                }
                release(&mut module, 60);
                let mut levels = vec![module.loudness_contour.v];
                levels.extend((0..(0.5 * fs) as usize).map(|_| {
                    module.voice();
                    module.loudness_contour.v
                }));
                tau_s(&levels, 0.0, fs)
            };
            let decay = [(LOUDNESS_ATTACK + 1, 1.0), (LOUDNESS_ATTACK + 2, 1.0)];
            let off = release(&[decay[0], decay[1], (DECAY, 0.0)], None);
            assert!(off <= 15e-3, "{fs} Hz: {off}");
            assert!((off / 14.978e-3 - 1.0).abs() < 0.01, "{fs} Hz: {off}");
            let fast = [(LOUDNESS_ATTACK + 1, 0.1), (LOUDNESS_ATTACK + 2, 1.0)];
            let tau = decay_tau_s(0.1);
            for (params, pedal) in [
                (vec![fast[0], fast[1], (DECAY, 1.0)], None),
                (vec![fast[0], fast[1], (DECAY, 0.0)], Some(127)),
            ] {
                let got = release(&params, pedal);
                assert!((got / tau - 1.0).abs() < 0.01, "{fs} Hz, {pedal:?}: {got}");
            }
        }
    }

    /// Under the engine's flush to zero.
    #[test]
    fn a_released_note_ends_at_exactly_zero() {
        let _guard = DenormalGuard::new();
        for fs in RATES {
            let params = [(LOUDNESS_ATTACK + 1, 0.0), (MIX_NOISE + 1, 1.0)];
            let mut module = module(&params, fs);
            let len = (1.0 * fs) as usize;
            let release = (0.2 * fs) as usize;
            let y = process(
                &mut module,
                len,
                BLOCK,
                &[(0, note(60, 100)), (release, note_off(60))],
            );
            let silent = silent_from(&y).expect("silent");
            assert!(silent >= release, "{fs} Hz: {silent}");
        }
    }

    /// C102's volts each sample over `seconds`.
    fn glide(module: &mut Gradasso, seconds: f64) -> Vec<f64> {
        (0..(seconds * module.fs) as usize)
            .map(|_| {
                module.voice();
                module.cv
            })
            .collect()
    }

    #[test]
    fn the_glide_charges_c102_on_its_time_constant_and_holds_with_no_key() {
        for fs in RATES {
            for (p, expected) in [(0.0, 0.33e-3), (0.5, 0.750_33), (1.0, 5.000_33)] {
                for (switch, pedal) in [(1.0, 0), (0.0, 127)] {
                    let mut module = module(&[(GLIDE, p), (GLIDE_ON, switch)], fs);
                    module.midi(cc(65, pedal));
                    press(&mut module, 41);
                    glide(&mut module, 0.05);
                    module.cv = key_cv(41);
                    press(&mut module, 53);
                    release(&mut module, 41);
                    let mut levels = vec![module.cv];
                    levels.extend(glide(&mut module, 1.2 * expected + 0.01));
                    let got = tau_s(&levels, 1.0, fs);
                    assert!(
                        (got / expected - 1.0).abs() < 0.01,
                        "{fs} Hz, {p} {switch}: {got}"
                    );
                }
            }
            // with no key held C102 holds, and the next key glides from it
            let mut synth = module(&[(GLIDE, 0.5), (GLIDE_ON, 1.0)], fs);
            press(&mut synth, 41);
            glide(&mut synth, 0.01);
            press(&mut synth, 65);
            glide(&mut synth, 0.2);
            release(&mut synth, 41);
            release(&mut synth, 65);
            let left = synth.cv;
            let after = glide(&mut synth, 0.5);
            assert_eq!(after, vec![left; after.len()], "{fs} Hz: moved");
            press(&mut synth, 41);
            let next = glide(&mut synth, 0.01);
            assert!(
                (next[0] < left) && (next[0] > key_cv(41)),
                "{fs} Hz: {}",
                next[0]
            );
            // GLIDE off jumps within R110's 0.33 ms
            let mut synth = module(&[(GLIDE, 1.0)], fs);
            press(&mut synth, 41);
            let jumped = glide(&mut synth, 0.01);
            assert!(jumped[jumped.len() - 1].abs() < 1e-9, "{fs} Hz");
        }
    }

    #[test]
    fn the_lowest_key_sounds_and_only_a_key_with_none_held_triggers() {
        let mut module = module(&[], 48000.0);
        let strike = |module: &mut Gradasso, key: u8| {
            module.trigger = false;
            press(module, key);
            module.trigger
        };
        assert!(strike(&mut module, 60), "a key with none held triggers");
        assert!(
            !strike(&mut module, 67),
            "a key under a held one does not trigger"
        );
        assert_eq!(module.key, 60, "the lowest held key sounds");
        assert!(
            !strike(&mut module, 55),
            "a lower key takes over without a trigger"
        );
        assert_eq!(module.key, 55);
        release(&mut module, 55);
        assert_eq!(
            module.key, 60,
            "releasing the lowest falls back to the lowest held"
        );
        release(&mut module, 60);
        release(&mut module, 67);
        assert_eq!(
            (module.key, module.gate),
            (67, Gate::Down),
            "with no key held the last pitch stays"
        );
        assert!(strike(&mut module, 48), "a key after all are up triggers");
    }

    #[test]
    fn a_linked_step_holds_the_gate_without_a_trigger() {
        let fs = 48000.0;
        let mut module = module(&[], fs);
        let at = |note, slide| {
            Some(Step {
                note,
                level: 4,
                slide,
            })
        };
        module.patterns[0].steps[..3].copy_from_slice(&[at(0, false), at(12, true), at(5, false)]);
        let sixteenth = time::samples(time::sixteenths_s(1.0, 120.0), fs) as usize;
        let attacking = |module: &Gradasso| module.loudness_contour.attacking;
        process(&mut module, 1, 1, &[(0, step(0))]);
        assert!(attacking(&module), "the first step triggers");
        process(&mut module, sixteenth, BLOCK, &[]);
        assert_eq!(module.gate, Gate::Step(None), "held into the link");
        process(&mut module, 1, 1, &[(0, step(1))]);
        assert!(!attacking(&module), "the linked step is legato");
        process(&mut module, sixteenth, BLOCK, &[]);
        assert_eq!(module.gate, Gate::Down, "the linked step's gate falls");
        process(&mut module, 1, 1, &[(0, step(2))]);
        assert!(attacking(&module), "a detached step triggers");
    }

    #[test]
    fn the_level_sets_nothing() {
        let fs = 48000.0;
        let render = |velocity| {
            let mut module = module(&[], fs);
            process(&mut module, 4096, BLOCK, &[(0, note(60, velocity))])
        };
        assert_eq!(render(1), render(127));
    }

    /// The buffer's gain in dB re `BUFFER_GAIN` for a 10 µV sine at `hz` on the input pair's base,
    /// the ladder alone at 4 × `fs` without its noise.
    fn ladder_gain_db(corner_hz: f64, p: f32, hz: f64, fs: f64) -> f64 {
        let rate = 4.0 * fs;
        let level = 1e-5;
        let feedback = Feedback::new(p, rate);
        let mut ladder = Ladder::new(rate, None);
        let len = ((0.4f64).max(12.0 / hz) * rate) as usize;
        let y: Vec<f64> = (0..len)
            .map(|n| {
                let x = level * (TAU * hz * n as f64 / rate).sin();
                ladder.tick(x, corner_hz, &feedback)
            })
            .skip(len / 2)
            .collect();
        let mean = y.iter().sum::<f64>() / y.len() as f64;
        let sum: Complex64 = (y.iter().enumerate())
            .map(|(n, &y)| {
                let phase = TAU * hz * (n + len / 2) as f64 / rate;
                (y - mean) * Complex64::from_polar(1.0, -phase)
            })
            .sum();
        db(2.0 * sum.norm() / y.len() as f64 / (level * BUFFER_GAIN))
    }

    /// The linearised ladder's gain in dB re `BUFFER_GAIN`: four stages `1 / (1 + s / ω)`, the
    /// loop through C607–C608's and C609's high passes.
    fn linear_response_db(corner_hz: f64, p: f32, hz: f64) -> f64 {
        let s = Complex64::new(0.0, hz / corner_hz);
        let h = (1.0 + s).powi(-4);
        let high_pass = |corner_hz: f64| Complex64::new(0.0, hz) / Complex64::new(corner_hz, hz);
        let c607 = high_pass(1.0 / (TAU * C607_TAU_S));
        let ohms = emphasis_ohms(f64::from(p)) + R608 + R609;
        let c609 = high_pass(1.0 / (TAU * C609 * ohms));
        let k = BUFFER_GAIN * Feedback::new(p, 192e3).beta;
        db((c607 * h / (1.0 + k * c607 * c609 * h)).norm())
    }

    #[test]
    fn the_small_signal_response_is_the_linear_ladders_to_twice_the_corner() {
        // the measured table's brackets
        for (p, ratio, expected) in [(0.0, 1.0, -11.73), (0.5, 0.1, -5.39), (0.8, 1.0, -2.73)] {
            let got = linear_response_db(1000.0, p, 1000.0 * ratio);
            assert!((got - expected).abs() < 0.01, "{p}, {ratio}: {got}");
        }
        for fs in RATES {
            for corner_hz in [100.0, 1000.0] {
                for p in [0.0, 0.5, 0.8] {
                    for ratio in [0.1, 0.5, 1.0, 2.0] {
                        let hz = corner_hz * ratio;
                        let got = ladder_gain_db(corner_hz, p, hz, fs);
                        let expected = linear_response_db(corner_hz, p, hz);
                        assert!(
                            (got - expected).abs() < 0.1,
                            "{fs} Hz, {corner_hz} Hz, {p}, {ratio}: {got} against {expected}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_control_node_reads_cutoff_keyboard_contour_and_modulation_in_octaves() {
        let params = |pairs: &[(usize, f32)]| module(pairs, 48000.0).params;
        let both = [(KEYBOARD_1, 1.0), (KEYBOARD_2, 1.0)];
        let within_cent = |got: f64, expected: f64| (got - expected).abs() * 1200.0 < 0.01;
        for (cutoff, off, on, on_at_2_5_v) in [
            (0.0, -5.090_684_862_185_11, -5.0, -2.5),
            (0.5, 0.0, 0.0, 2.500_138_314_193_365),
            (1.0, 5.090_684_862_185_11, 5.0, 7.5),
        ] {
            let off_got = cutoff_octaves(&params(&[(CUTOFF, cutoff)]), 1.0, 0.0, None);
            let p = params(&[(CUTOFF, cutoff), both[0], both[1]]);
            let (on_got, at_2_5_v) = (
                cutoff_octaves(&p, 0.0, 0.0, None),
                cutoff_octaves(&p, 2.5, 0.0, None),
            );
            assert!(within_cent(off_got, off), "{cutoff} off: {off_got}");
            assert!(within_cent(on_got, on), "{cutoff} on: {on_got}");
            assert!(
                within_cent(at_2_5_v, on_at_2_5_v),
                "{cutoff} at 2.5 V: {at_2_5_v}"
            );
        }
        for (switches, expected) in [(&both[..1], 0.337), (&both[1..], 0.671), (&both[..], 1.000)] {
            let p = params(switches);
            let slope = cutoff_octaves(&p, 1.0, 0.0, None) - cutoff_octaves(&p, 0.0, 0.0, None);
            assert!((slope - expected).abs() < 0.001, "{switches:?}: {slope}");
        }
        let peak_v = filter_sustain_v(1.0);
        for (amount, expected) in [(0.25, 1.981), (0.5, 3.938), (0.75, 5.944), (1.0, 8.077)] {
            let p = params(&[(CONTOUR_AMOUNT, amount)]);
            let octaves =
                cutoff_octaves(&p, 0.0, peak_v, None) - cutoff_octaves(&p, 0.0, 0.0, None);
            assert!(
                (octaves / expected - 1.0).abs() < 0.01,
                "{amount}: {octaves}"
            );
        }
        let modulated = cutoff_octaves(&params(&[(CUTOFF, 0.0)]), 0.0, 0.0, Some(0.0));
        assert!((modulated + 4.825_474).abs() < 1e-5, "{modulated}");
    }

    #[test]
    fn the_corner_is_held_at_38_9_khz() {
        assert!((tail_hz(1e-6) - 22.77).abs() < 0.005, "{}", tail_hz(1e-6));
        let held = corner_hz(10.0);
        assert!((held - 38_865.18).abs() < 0.1, "{held}");
        assert_eq!(corner_hz(5.0), CUTOFF_ZERO_HZ * 32.0);
    }

    /// The ladder from its noise alone at EMPHASIS `p`: the pitch over the last 0.2 s, or 0 when
    /// it does not oscillate, and the buffer's peak-to-peak.
    fn oscillation(corner_hz: f64, p: f32, seconds: f64, fs: f64) -> (f64, f64) {
        let rate = 4.0 * fs;
        let feedback = Feedback::new(p, rate);
        let mut ladder = Ladder::new(rate, Some(LADDER_SEED));
        let len = (seconds * rate) as usize;
        let y: Vec<f64> = (0..len)
            .map(|_| ladder.tick(0.0, corner_hz, &feedback))
            .skip(len - (0.2 * rate) as usize)
            .collect();
        let mean = y.iter().sum::<f64>() / y.len() as f64;
        let (low, high) = (y.iter()).fold((f64::MAX, f64::MIN), |(l, h), &y| (l.min(y), h.max(y)));
        let ups: Vec<usize> = (1..y.len())
            .filter(|&n| (y[n] - mean > 0.0) && (y[n - 1] - mean <= 0.0))
            .collect();
        if (ups.len() < 3) || (high - low < 0.01) {
            return (0.0, high - low);
        }
        let hz = (ups.len() - 1) as f64 * rate / (ups[ups.len() - 1] - ups[0]) as f64;
        (hz, high - low)
    }

    #[test]
    fn the_filter_oscillates_from_emphasis_9_just_below_the_corner() {
        for fs in RATES {
            assert_eq!(oscillation(1000.0, 0.89, 2.0, fs).0, 0.0, "{fs} Hz at 0.89");
            assert!(
                oscillation(1000.0, 0.91, 2.0, fs).0 > 0.0,
                "{fs} Hz at 0.91"
            );
            for (corner_hz, ratio) in [(1000.0, 0.9588), (10e3, 0.9436), (20e3, 0.944_95)] {
                let (hz, pp) = oscillation(corner_hz, 1.0, 0.8, fs);
                let off = hz / corner_hz / ratio - 1.0;
                assert!(off.abs() < 0.005, "{fs} Hz, {corner_hz} Hz: {hz}");
                assert!(
                    (pp / 0.40 - 1.0).abs() < 0.05,
                    "{fs} Hz, {corner_hz} Hz: {pp} Vpp"
                );
            }
            assert_eq!(oscillation(50.0, 1.0, 6.0, fs).0, 0.0, "{fs} Hz at 50 Hz");
        }
    }

    #[test]
    fn emphasis_thins_the_pass_band() {
        for fs in RATES {
            for (p, expected) in [(0.0, -1.28), (0.5, -5.30), (0.75, -9.96), (0.9, -13.96)] {
                let got = ladder_gain_db(2000.0, p, 200.0, fs);
                assert!((got - expected).abs() < 0.1, "{fs} Hz, {p}: {got}");
            }
        }
    }

    #[test]
    fn one_and_three_full_saws_overload_the_open_filter() {
        for fs in RATES {
            let rate = 4.0 * fs;
            let feedback = Feedback::new(0.0, rate);
            for (count, expected) in [(1, -0.25), (3, -1.84)] {
                let switches: Vec<(usize, f32)> =
                    (0..count).map(|i| (VOLUMES[i] + 1, 1.0)).collect();
                let gain = Mixer::new(&module(&switches, fs).params, fs).gains[0];
                let saw = wave_alone(SAW, false, 220.0, fs, (0.5 * fs) as usize);
                let x: Vec<f64> = saw
                    .iter()
                    .map(|&v| count as f64 * gain * f64::from(v))
                    .collect();
                let mean = x.iter().sum::<f64>() / x.len() as f64;
                let through = |scale: f64| -> Vec<f64> {
                    let mut oversampled = Oversampled::<1>::new(fs);
                    let mut ladder = Ladder::new(rate, None);
                    (x.iter())
                        .map(|&x| {
                            let y = oversampled
                                .tick([scale * (x - mean)], |[v]| ladder.tick(v, 20e3, &feedback));
                            f64::from(y) / scale
                        })
                        .skip((0.25 * fs) as usize)
                        .collect()
                };
                let got = db(rms(&through(1.0)) / rms(&through(1e-3)));
                assert!((got - expected).abs() < 0.05, "{fs} Hz, {count}: {got}");
            }
        }
    }

    /// Oscillator 1's saw at C7 2' into a 20 kHz corner at EMPHASIS 0.6, through the band limit at
    /// `2^factor_log2` times the rate and back, from 0.15 s on; without the ladder's noise.
    fn c7_through_the_vcf(factor_log2: u32, fs: f64) -> Vec<f32> {
        let gain = Mixer::new(&module(&[], fs).params, fs).gains[0];
        let (mut up, mut down) = (
            Oversampler::new(factor_log2, fs),
            Oversampler::new(factor_log2, fs),
        );
        let factor = up.factor();
        let rate = factor as f64 * fs;
        let feedback = Feedback::new(0.6, rate);
        let mut ladder = Ladder::new(rate, None);
        let mut band = crate::circuit::band_limit(fs);
        let skip = (0.15 * fs) as usize;
        let mut high = [0.0; MAX_FACTOR];
        let y: Vec<f32> = wave_alone(SAW, false, C7_2_HZ, fs, skip + 65536)
            .into_iter()
            .map(|x| {
                let x = (band.iter_mut()).fold(gain * f64::from(x), |x, svf| svf.tick(x));
                up.up(x as f32, &mut high[..factor]);
                for x in &mut high[..factor] {
                    *x = ladder.tick(f64::from(*x), 20e3, &feedback) as f32;
                }
                down.down(&high[..factor])
            })
            .collect();
        y[skip..].to_vec()
    }

    const C7_2_HZ: f64 = 4_186.009_044_809_578;

    #[test]
    fn four_times_is_within_30_db_of_eight_and_aliases_80_db_down_on_c7s_saw() {
        for fs in RATES {
            let (four, eight) = (c7_through_the_vcf(2, fs), c7_through_the_vcf(3, fs));
            let alias = alias_db(&four, C7_2_HZ, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
            // the harmonics' levels below 20 kHz: the resamplers' phases differ
            let level = |y: &[f32], m: f64| {
                let sum: Complex64 = (y.iter().enumerate())
                    .map(|(n, &y)| {
                        let phase = TAU * m * C7_2_HZ * n as f64 / fs;
                        f64::from(y) * Complex64::from_polar(1.0, -phase)
                    })
                    .sum();
                sum.norm()
            };
            let harmonics = (1..).map(f64::from).take_while(|m| m * C7_2_HZ < 20e3);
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
    fn no_source_below_the_onset_is_silence_but_the_noise() {
        for fs in RATES {
            let params = [(MIX_OSC1 + 1, 0.0), (CUTOFF, 0.5), (EMPHASIS, 0.85)];
            let mut module = module(&params, fs);
            press(&mut module, 60);
            let len = (2.0 * fs) as usize;
            let peak = (0..len)
                .map(|_| module.sample())
                .skip(len / 4)
                .fold(0.0f32, |a, y| a.max(y.abs()));
            assert!(peak < 1e-3, "{fs} Hz: {peak}");
        }
    }

    #[test]
    fn every_control_at_its_ends_stays_finite_and_under_24_dbfs() {
        let ends: Vec<[f32; PARAMS]> = vec![
            std::array::from_fn(|i| GRADASSO.params[i].min),
            std::array::from_fn(|i| GRADASSO.params[i].max),
            std::array::from_fn(|i| {
                let desc = &GRADASSO.params[i];
                if i % 2 == 0 { desc.min } else { desc.max }
            }),
            std::array::from_fn(|i| {
                let desc = &GRADASSO.params[i];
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
                        (0, EventKind::Midi(cc(1, 127))),
                        (0, bend(16383)),
                        (0, note(0, 100)),
                        (len / 8, bend(0)),
                        (len / 4, note(127, 100)),
                        (len / 2, note_off(0)),
                        (3 * len / 4, note_off(127)),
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

    fn bend(value: u16) -> EventKind {
        EventKind::Midi(Midi::PitchBend { channel: 0, value })
    }

    fn mod_bus(pairs: &[(usize, f32)], wheel: f64) -> ModBus {
        ModBus::new(&module(pairs, 48000.0).params, wheel)
    }

    #[test]
    fn mod_mix_trades_oscillator_3_for_the_noise() {
        let expected = [
            0.840_413_742_149_981_5,
            0.745_657_161_586_365_2,
            0.608_451_457_608_986_4,
            0.392_038_600_723_763_6,
            0.0,
        ];
        for (k, p) in [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().enumerate() {
            let [osc3, noise] = mod_bus(&[(MOD_MIX, p)], 1.0).gains;
            for (name, got, want) in [
                ("osc 3", osc3, expected[k]),
                ("noise", noise, expected[4 - k]),
            ] {
                assert!((got - want).abs() <= 1e-3 * want, "{p} {name}: {got}");
            }
        }
    }

    #[test]
    fn the_wheel_shares_the_bus_through_its_rheostat_and_the_output_limits_the_rise() {
        let osc_mod = [(OSC_MOD, 1.0)];
        let both = [(OSC_MOD, 1.0), (FILTER_MOD, 1.0)];
        for (wheel, ohms, share, limit_v) in [
            (0.25, 240.453, 0.191_662, 1.086_444),
            (0.5, 516.882, 0.334_070, 1.281_612),
            (0.75, 834.668, 0.443_107, 1.484_224),
            (1.0, 1200.0, 0.528_530, 1.692_646),
        ] {
            let within = |got: f64, want: f64, share: f64| (got / want - 1.0).abs() < share;
            assert!(
                within(wheel_ohms(wheel), ohms, 0.005),
                "{wheel}: {}",
                wheel_ohms(wheel)
            );
            let got = mod_bus(&osc_mod, wheel).share;
            assert!(within(got, share, 0.005), "{wheel}: {got}");
            let got = mod_bus(&both, wheel).limit_v;
            assert!(within(got, limit_v, 0.01), "{wheel}: {got}");
        }
        let still = mod_bus(&both, 0.0);
        assert_eq!(still.share, 0.0);
        assert_eq!(still.volts(RECTANGLE_V, -1.0).abs(), 0.0);
    }

    #[test]
    fn a_full_wheel_trills_the_rectangle_up_10_9_semitones_and_sweeps_the_triangle() {
        let semitones = |v: f64| 12.0 * mod_bus(&[(OSC_MOD, 1.0)], 1.0).volts(v, 0.0);
        let rectangle = semitones(RECTANGLE_V);
        assert!((rectangle - 10.889).abs() < 0.05, "{rectangle}");
        for sign in [-1.0, 1.0] {
            let triangle = semitones(sign * WAVE_PP / 2.0);
            assert!((triangle - sign * 9.061).abs() < 0.05, "{triangle}");
        }
        let both = [(OSC_MOD, 1.0), (FILTER_MOD, 1.0), (CUTOFF, 0.5)];
        let bus = mod_bus(&both, 1.0);
        let params = module(&both, 48000.0).params;
        for sign in [-1.0, 1.0] {
            let v = bus.volts(sign * WAVE_PP / 2.0, 0.0);
            let octaves = cutoff_octaves(&params, 0.0, 0.0, Some(v))
                - cutoff_octaves(&params, 0.0, 0.0, Some(0.0));
            assert!((octaves - sign * 2.174).abs() < 0.05, "{octaves}");
        }
    }

    #[test]
    fn red_noise_falls_8_7_db_an_octave_at_0_244_v_rms() {
        for fs in RATES {
            let mut noise = NoiseSource::new(fs);
            let [b, a] = noise.red_factors;
            let red_gain = |hz: f64| {
                let (sin, cos) = (TAU * hz / fs).sin_cos();
                let pole = b * b * ((1.0 + cos).powi(2) + sin * sin)
                    / ((1.0 + a * cos).powi(2) + (a * sin).powi(2));
                power_gain(pink_network(), hz, fs) * pole
            };
            // the networks' rms, free of the noise's spread, and the draw's
            let expected = noise.pink_gain * band_rms(red_gain, fs);
            assert!((expected / 0.244 - 1.0).abs() < 0.02, "{fs} Hz: {expected}");
            let red: Vec<f64> = (0..(8.0 * fs) as usize).map(|_| noise.tick().2).collect();
            let drawn = spectrum_band_rms(&red, fs);
            assert!((drawn / expected - 1.0).abs() < 0.05, "{fs} Hz: {drawn}");
            // the mean power gain over 100–125 Hz and 4–5 kHz
            let band = |low: f64| {
                let gains = (0..200).map(|k| red_gain(low * (1.0 + 0.25 * f64::from(k) / 199.0)));
                gains.sum::<f64>() / 200.0
            };
            let slope = 10.0 * (band(4000.0) / band(100.0)).log10() / 40f64.log2();
            assert!((slope + 8.7).abs() < 0.2, "{fs} Hz: {slope}");
        }
    }

    /// Oscillator 3 in LO at FREQUENCY's middle without the keyboard, modulating itself at the
    /// wheel's `wheel`: its rate and the share of each period its phase spends in the upper half.
    fn self_modulated(position: f32, wheel: f64, fs: f64) -> (f64, f64) {
        let params = [
            (OSC3_RANGE, 0.0),
            (OSC3_KEYBOARD, 0.0),
            (OSC3_WAVEFORM, position),
            (OSC_MOD, 1.0),
        ];
        let mut module = module(&params, fs);
        module.set_wheel(wheel);
        // each wrap's sample and the samples in the upper half before it
        let (mut wraps, mut upper, mut last) = (Vec::new(), 0usize, 0.0);
        for i in 0..(4.0 * fs) as usize {
            module.voice();
            let phase = module.oscillators[2].phase();
            if phase < last {
                wraps.push((i, upper));
            }
            upper += usize::from(phase >= 0.5);
            last = phase;
        }
        let ((first, upper_first), (end, upper_end)) = (wraps[0], wraps[wraps.len() - 1]);
        let samples = (end - first) as f64;
        (
            (wraps.len() - 1) as f64 * fs / samples,
            (upper_end - upper_first) as f64 / samples,
        )
    }

    #[test]
    fn oscillator_3_modulating_itself_slows_its_triangle_and_bends_its_saw() {
        for fs in RATES {
            for (wheel, expected) in [(0.5, 5.355), (1.0, 5.215)] {
                let (hz, _) = self_modulated(TRIANGLE as f32, wheel, fs);
                assert!(
                    (hz / expected - 1.0).abs() < 0.002,
                    "{fs} Hz, {wheel}: {hz}"
                );
            }
            let (_, upper) = self_modulated(SAW as f32, 1.0, fs);
            assert!((upper - 0.372).abs() < 0.005, "{fs} Hz: {upper}");
        }
    }

    #[test]
    fn the_pitch_wheel_bends_all_three_oscillators_6_semitones() {
        let mut module = module(&[], 48000.0);
        module.midi(Midi::PitchBend {
            channel: 0,
            value: 0,
        });
        assert!(
            (1200.0 * module.bend_octaves + 600.0).abs() < 0.001,
            "{}",
            module.bend_octaves
        );
        module.midi(Midi::PitchBend {
            channel: 0,
            value: 16383,
        });
        let top = 1200.0 * module.bend_octaves;
        assert!((top - 600.0 * 8191.0 / 8192.0).abs() < 0.001, "{top}");
        // oscillator 3 alone without the keyboard, at the bottom F of 8'
        let fs = 48000.0;
        let params = [
            (MIX_OSC1 + 1, 0.0),
            (MIX_OSC3 + 1, 1.0),
            (OSC3_KEYBOARD, 0.0),
        ];
        let mut module = self::module(&params, fs);
        module.midi(Midi::PitchBend {
            channel: 0,
            value: 0,
        });
        let node: Vec<f32> = (0..(2.0 * fs) as usize)
            .map(|_| module.voice().0 as f32)
            .skip((0.5 * fs) as usize)
            .collect();
        let got = period_frequency(&node, fs).unwrap();
        let bent = cents(got, key_hz(41));
        assert!((bent + 600.0).abs() < 0.1, "{bent}");
    }

    #[test]
    fn the_wheel_at_0_or_both_switches_off_with_the_bend_centred_change_nothing() {
        let voice = [
            (MIX_OSC2 + 1, 1.0),
            (MIX_OSC3 + 1, 1.0),
            (MIX_NOISE + 1, 1.0),
            (OSC3_RANGE, 0.0),
            (CUTOFF, 0.6),
            (EMPHASIS, 0.5),
        ];
        let with = |extra: &[(usize, f32)]| [&voice[..], extra].concat();
        for fs in RATES {
            let len = fs as usize;
            let render = |params: &[(usize, f32)], wheel: u8| {
                let mut module = module(params, fs);
                let events = [
                    (0, EventKind::Midi(cc(1, wheel))),
                    (0, bend(8192)),
                    (10, note(48, 100)),
                    (len / 3, note(55, 100)),
                    (len / 2, note_off(48)),
                ];
                process(&mut module, len, BLOCK, &events)
            };
            let still = render(&voice, 0);
            let wheel_at_0 = render(&with(&[(MOD_MIX, 0.7), (OSC_MOD, 1.0)]), 0);
            let switches_off = render(&with(&[(MOD_MIX, 0.3)]), 127);
            let same = |other: &[f32]| {
                still
                    .iter()
                    .zip(other)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            };
            assert!(same(&wheel_at_0), "{fs} Hz: the wheel at 0");
            assert!(same(&switches_off), "{fs} Hz: both switches off");
        }
    }

    #[test]
    fn tune_spans_270_cents_down_and_279_up_and_no_preset_holds_it() {
        for (p, expected) in [
            (0.0, -270.197_456_791),
            (0.25, -135.885_767_349),
            (0.5, 0.0),
            (0.75, 138.143_592_179),
            (1.0, 279.260_458_603),
        ] {
            let cents = 1200.0 * tune_octaves(p);
            assert!((cents - expected).abs() < 0.01, "{p}: {cents}");
        }
        assert_eq!(tune_octaves(0.5), 0.0);
        let state = GradassoState::default();
        assert_eq!(state.module_controls(), ["tune"], "no preset holds it");
        assert_eq!(state.params[TUNE], 0.5);
    }

    #[test]
    fn tune_moves_all_three_oscillators_and_leaves_the_cutoff() {
        let cv = key_cv(57);
        for keyboard in [0.0, 1.0] {
            let at = |p: f32| module(&[(TUNE, p), (OSC3_KEYBOARD, keyboard)], 48000.0).params;
            let centre = at(0.5);
            for p in [0.0, 0.3, 1.0] {
                let tuned = at(p);
                let t = tune_octaves(f64::from(p));
                for (got, reference) in pitches(&tuned, cv).iter().zip(pitches(&centre, cv)) {
                    let off = cents(*got, reference * t.exp2());
                    assert!(off.abs() < 0.01, "KEYBOARD {keyboard}, TUNE {p}: {off}");
                }
                assert_eq!(
                    cutoff_octaves(&tuned, cv, 2.0, Some(1.0)),
                    cutoff_octaves(&centre, cv, 2.0, Some(1.0)),
                    "the filter does not follow TUNE"
                );
            }
        }
    }

    #[test]
    fn every_knob_is_continuous() {
        for desc in GRADASSO.params {
            if !matches!(desc.steps, Steps::Labels(_) | Steps::Count(2)) {
                assert!(matches!(desc.steps, Steps::Continuous), "{}", desc.id);
            }
        }
        assert_ne!(tune_octaves(0.3), tune_octaves(0.3 + 1e-4));
    }

    #[test]
    fn the_wheel_controls_set_what_midi_sets() {
        let fs = 48000.0;
        let mut module = module(&[(PITCH_WHEEL, -0.5), (MOD_WHEEL, 0.25)], fs);
        assert_eq!((module.bend_octaves, module.wheel), (-0.25, 0.25));
        let index = u16::try_from(PITCH_WHEEL).unwrap();
        process(
            &mut module,
            BLOCK,
            BLOCK,
            &[
                (0, bend(16383)),
                (8, EventKind::Param { index, value: 1.0 }),
            ],
        );
        assert_eq!(module.bend_octaves, 0.5, "the last wins");
        let index = u16::try_from(MOD_WHEEL).unwrap();
        process(
            &mut module,
            BLOCK,
            BLOCK,
            &[
                (0, EventKind::Param { index, value: 0.5 }),
                (8, EventKind::Midi(cc(1, 127))),
            ],
        );
        assert_eq!(module.wheel, 1.0, "the last wins");
        assert_eq!(GradassoState::default().bend_semitones(), 6.0);
    }

    #[test]
    fn no_nan_with_every_control_jumping_end_to_end_in_one_sample() {
        for fs in RATES {
            let mut module = module(&[], fs);
            let mut events = vec![(0, note(36, 100)), (1, note(60, 100))];
            for block in 0..400 {
                let end = f32::from(u8::from(block % 2 == 0));
                for (index, desc) in GRADASSO.params.iter().enumerate() {
                    let index = u16::try_from(index).unwrap();
                    let value = desc.min + end * (desc.max - desc.min);
                    events.push((block * 64, EventKind::Param { index, value }));
                }
            }
            events.push((300 * 64, note_off(36)));
            let y = process(&mut module, 400 * 64, 64, &events);
            assert!(
                y.iter().all(|x| x.is_finite() && (x.abs() < 15.85)),
                "{fs} Hz"
            );
            assert!(y.iter().any(|&x| x != 0.0), "{fs} Hz: sounding");
        }
    }
}
