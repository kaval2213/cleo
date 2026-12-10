//! Orrilo: a monophonic synthesizer whose voice is a circuit model: the keyboard's exponential
//! ladder, whose highest key sounds with a trigger at every change of the sounding key;
//! PORTAMENTO's RC on that linear CV; two linear cores (Hz per volt) behind exponential pairs that
//! take VCO 2's PITCH and the FM of MG/T.EXT and EG1/EXT; VCO 1's triangle folded by two diodes,
//! its saw, its comparator's pulse with PW and the white noise; VCO 2's saw, square and narrow
//! pulse; the exclusive-or of the two comparators as the ring modulator; the two LEVELs into the
//! mixer's virtual ground; EG 1 (a delay, then an attack toward 0 V and its release, which feeds
//! the pairs) and EG 2 (attack, hold, decay, sustain, release); the VCA, a transistor in
//! saturation whose base current EG 2 sets; between the mixer and the VCA two KORG35s in series, the
//! high pass and the low pass, each with CUTOFF, PEAK and EG2/EXT and MG/T.EXT into its control
//! summer. The parts are the Keio service manual's: the circuit diagrams KLM-127
//! and KLM-128, the parts list and the adjustment procedure.

use crate::circuit::{HeldKeys, Oversampled, VT_25C, taper_a};
use crate::rodomonte::{NOTES, RodomontePattern, STEPS};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::{BlepEdges, BlepTable, Korg35, Korg35Control, Korg35Parts, Noise, math, time};
use cleo_module::{
    Block, EventKind, IndicatorDesc, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{LN_2, PI};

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

/// A patch-panel input's choices: its normal (or none), then the sources it takes in their order,
/// the MOMENTARY switch only on a trigger input.
macro_rules! patch_labels {
    ($normal:literal) => {
        &[
            $normal,
            "orrilo-source-mg-triangle",
            "orrilo-source-mg-rectangle",
            "orrilo-source-eg-1-out",
            "orrilo-source-eg-1-reverse",
            "orrilo-source-eg-2-reverse",
            "orrilo-source-pink",
            "orrilo-source-white",
            "orrilo-source-sample-hold",
            "orrilo-source-mvca",
            "orrilo-source-control-wheel",
            "orrilo-source-kbd-cv",
            "orrilo-source-kbd-trig",
        ]
    };
    ($normal:literal, trigger) => {
        &[
            $normal,
            "orrilo-source-mg-triangle",
            "orrilo-source-mg-rectangle",
            "orrilo-source-eg-1-out",
            "orrilo-source-eg-1-reverse",
            "orrilo-source-eg-2-reverse",
            "orrilo-source-pink",
            "orrilo-source-white",
            "orrilo-source-sample-hold",
            "orrilo-source-mvca",
            "orrilo-source-control-wheel",
            "orrilo-source-momentary",
            "orrilo-source-kbd-cv",
            "orrilo-source-kbd-trig",
        ]
    };
}

pub(crate) static ORRILO: ModuleType = ModuleType {
    id: "orrilo",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * portamento_tau_s(p)) as f32),
            ..position("portamento", "orrilo-portamento", 0.0)
        },
        switch(
            "vco-1-waveform",
            "orrilo-vco-1-waveform",
            &[
                "orrilo-waveform-triangle",
                "orrilo-waveform-saw",
                "orrilo-waveform-pulse",
                "orrilo-waveform-noise",
            ],
            1.0,
        ),
        position("vco-1-pw", "orrilo-vco-1-pw", 0.0),
        switch(
            "vco-1-scale",
            "orrilo-vco-1-scale",
            &[
                "orrilo-scale-32",
                "orrilo-scale-16",
                "orrilo-scale-8",
                "orrilo-scale-4",
            ],
            2.0,
        ),
        switch(
            "vco-2-waveform",
            "orrilo-vco-2-waveform",
            &[
                "orrilo-waveform-saw",
                "orrilo-waveform-square",
                "orrilo-waveform-narrow",
                "orrilo-waveform-ring",
            ],
            0.0,
        ),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * pitch_octaves(f64::from(p))) as f32),
            ..position("vco-2-pitch", "orrilo-vco-2-pitch", 0.5)
        },
        switch(
            "vco-2-scale",
            "orrilo-vco-2-scale",
            &[
                "orrilo-scale-16",
                "orrilo-scale-8",
                "orrilo-scale-4",
                "orrilo-scale-2",
            ],
            1.0,
        ),
        position("fm-mg", "orrilo-fm-mg", 0.0),
        position("fm-eg-1", "orrilo-fm-eg-1", 0.0),
        position("vco-1-level", "orrilo-vco-1-level", 1.0),
        position("vco-2-level", "orrilo-vco-2-level", 0.0),
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * delay_s(f64::from(p))) as f32),
            ..position("eg-1-delay", "orrilo-eg-1-delay", 0.0)
        },
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * eg1_attack_tau_s(f64::from(p))) as f32),
            ..position("eg-1-attack", "orrilo-eg-1-attack", 0.0)
        },
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * eg1_release_tau_s(f64::from(p))) as f32),
            ..position("eg-1-release", "orrilo-eg-1-release", 0.0)
        },
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * hold_s(f64::from(p))) as f32),
            ..position("eg-2-hold", "orrilo-eg-2-hold", 0.0)
        },
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * eg2_attack_s(f64::from(p))) as f32),
            ..position("eg-2-attack", "orrilo-eg-2-attack", 0.0)
        },
        ParamDesc {
            unit: Some(Unit::Ms),
            // the time constant at SUSTAIN's middle
            shown: Some(|p| (1000.0 * decay_tau_s(f64::from(p), 0.5)) as f32),
            ..position("eg-2-decay", "orrilo-eg-2-decay", 0.5)
        },
        position("eg-2-sustain", "orrilo-eg-2-sustain", 1.0),
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(|p| (1000.0 * eg2_release_tau_s(f64::from(p))) as f32),
            ..position("eg-2-release", "orrilo-eg-2-release", 0.0)
        },
        position("hp-cutoff", "orrilo-hp-cutoff", 0.0),
        position("hp-peak", "orrilo-hp-peak", 0.0),
        position("hp-eg-2", "orrilo-hp-eg-2", 0.0),
        position("hp-mg", "orrilo-hp-mg", 0.0),
        position("lp-cutoff", "orrilo-lp-cutoff", 1.0),
        position("lp-peak", "orrilo-lp-peak", 0.0),
        position("lp-eg-2", "orrilo-lp-eg-2", 0.0),
        position("lp-mg", "orrilo-lp-mg", 0.0),
        position("mg-frequency", "orrilo-mg-frequency", 0.5),
        position("mg-waveform", "orrilo-mg-waveform", 0.5),
        ParamDesc {
            min: -1.0,
            ..position("control-wheel", "orrilo-control-wheel", 0.0)
        },
        ParamDesc {
            steps: Steps::Count(2),
            unit: None,
            ..position("momentary", "orrilo-momentary", 0.0)
        },
        switch(
            "patch-freq",
            "orrilo-patch-freq",
            patch_labels!("orrilo-normal-eg-1-to-vco"),
            0.0,
        ),
        switch(
            "patch-total-ext",
            "orrilo-patch-total-ext",
            patch_labels!("orrilo-source-mg-triangle"),
            0.0,
        ),
        switch(
            "patch-hp-cutoff",
            "orrilo-patch-hp-cutoff",
            patch_labels!("orrilo-normal-eg-2-to-vcf"),
            0.0,
        ),
        switch(
            "patch-lp-cutoff",
            "orrilo-patch-lp-cutoff",
            patch_labels!("orrilo-normal-eg-2-to-vcf"),
            0.0,
        ),
        switch(
            "patch-initial-gain",
            "orrilo-patch-initial-gain",
            patch_labels!("orrilo-patch-none"),
            0.0,
        ),
        switch(
            "patch-trig-in",
            "orrilo-patch-trig-in",
            patch_labels!("orrilo-normal-keyboard-trigger", trigger),
            0.0,
        ),
        switch(
            "patch-eg-1-trig-in",
            "orrilo-patch-eg-1-trig-in",
            patch_labels!("orrilo-normal-trig-in", trigger),
            0.0,
        ),
        switch(
            "patch-sh-in",
            "orrilo-patch-sh-in",
            patch_labels!("orrilo-patch-none"),
            0.0,
        ),
        switch(
            "patch-sh-clock",
            "orrilo-patch-sh-clock",
            patch_labels!("orrilo-patch-none", trigger),
            0.0,
        ),
        switch(
            "patch-mvca-in",
            "orrilo-patch-mvca-in",
            patch_labels!("orrilo-patch-none"),
            0.0,
        ),
        switch(
            "patch-mvca-control",
            "orrilo-patch-mvca-control",
            patch_labels!("orrilo-normal-eg-1-to-mvca"),
            0.0,
        ),
        ParamDesc {
            unit: Some(Unit::Cents),
            shown: Some(|p| (1200.0 * tune_octaves(f64::from(p))) as f32),
            ..position("master-tune", "orrilo-master-tune", 0.5)
        },
    ],
    indicators: &[
        IndicatorDesc { id: "trigger" },
        IndicatorDesc { id: "mg-rate" },
    ],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const PORTAMENTO: usize = 0;
const VCO1_WAVEFORM: usize = 1;
const VCO1_PW: usize = 2;
const VCO1_SCALE: usize = 3;
const VCO2_WAVEFORM: usize = 4;
const VCO2_PITCH: usize = 5;
const VCO2_SCALE: usize = 6;
const FM_MG: usize = 7;
const FM_EG1: usize = 8;
const VCO1_LEVEL: usize = 9;
const VCO2_LEVEL: usize = 10;
const EG1_DELAY: usize = 11;
const EG1_ATTACK: usize = 12;
const EG1_RELEASE: usize = 13;
const EG2_HOLD: usize = 14;
const EG2_ATTACK: usize = 15;
const EG2_DECAY: usize = 16;
const EG2_SUSTAIN: usize = 17;
const EG2_RELEASE: usize = 18;
/// Each filter's CUTOFF, PEAK, EG2/EXT and MG/T.EXT from here, the high pass's then the low
/// pass's.
const HP: usize = 19;
const LP: usize = 23;
const MG_FREQUENCY: usize = 27;
const MG_WAVEFORM: usize = 28;
const CONTROL_WHEEL: usize = 29;
const MOMENTARY: usize = 30;
/// The patch panel's inputs from here, in the order of `FREQ_IN` to `MVCA_CONTROL_IN`.
const PATCH: usize = 31;
const MASTER_TUNE: usize = PATCH + INPUTS;
const PARAMS: usize = MASTER_TUNE + 1;

const FREQ_IN: usize = 0;
const TOTAL_EXT_IN: usize = 1;
const HP_CUTOFF_IN: usize = 2;
const LP_CUTOFF_IN: usize = 3;
const INITIAL_GAIN_IN: usize = 4;
const TRIG_IN: usize = 5;
const EG1_TRIG_IN: usize = 6;
const SH_IN: usize = 7;
const SH_CLOCK_IN: usize = 8;
const MVCA_IN: usize = 9;
const MVCA_CONTROL_IN: usize = 10;
const INPUTS: usize = 11;
/// The inputs that take the MOMENTARY switch.
const TRIGGER_INPUTS: [usize; 3] = [TRIG_IN, EG1_TRIG_IN, SH_CLOCK_IN];

/// What a patch cord takes, in the order the trigger inputs list them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    MgTriangle,
    MgRectangle,
    Eg1Out,
    Eg1Reverse,
    Eg2Reverse,
    Pink,
    White,
    SampleHold,
    Mvca,
    Wheel,
    Switch,
    KbdCv,
    KbdTrig,
}

const SOURCES: [Source; 13] = [
    Source::MgTriangle,
    Source::MgRectangle,
    Source::Eg1Out,
    Source::Eg1Reverse,
    Source::Eg2Reverse,
    Source::Pink,
    Source::White,
    Source::SampleHold,
    Source::Mvca,
    Source::Wheel,
    Source::Switch,
    Source::KbdCv,
    Source::KbdTrig,
];

/// The source `input` takes at its selector's `value`, `None` for its normal.
fn chosen(input: usize, value: f32) -> Option<Source> {
    let index = (value as usize).checked_sub(1)?;
    let skips_switch = !TRIGGER_INPUTS.contains(&input) && (index >= Source::Switch as usize);
    Some(SOURCES[index + usize::from(skips_switch)])
}

/// The sources computed from inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Envelopes,
    SampleHold,
    Mvca,
}

impl Node {
    const fn inputs(self) -> [usize; 2] {
        match self {
            Self::Envelopes => [TRIG_IN, EG1_TRIG_IN],
            Self::SampleHold => [SH_IN, SH_CLOCK_IN],
            Self::Mvca => [MVCA_IN, MVCA_CONTROL_IN],
        }
    }

    /// The node `input` reads with `choice` patched into it.
    fn feeding(input: usize, choice: Option<Source>) -> Option<Self> {
        match choice {
            Some(Source::Eg1Out | Source::Eg1Reverse | Source::Eg2Reverse) => Some(Self::Envelopes),
            Some(Source::SampleHold) => Some(Self::SampleHold),
            Some(Source::Mvca) => Some(Self::Mvca),
            Some(_) => None,
            // MVCA CONTROL's normal is EG 1's TO MVCA
            None => (input == MVCA_CONTROL_IN).then_some(Self::Envelopes),
        }
    }
}

/// The nodes in the order that takes the fewest inputs a sample late: an input fed by a node not
/// yet run in the sample (a feedback patch) reads its last sample.
fn node_order(patch: &[Option<Source>; INPUTS]) -> [Node; 3] {
    use Node::{Envelopes as E, Mvca as M, SampleHold as S};
    let late = |order: &[Node; 3]| {
        let at = |node: Node| order.iter().position(|&n| n == node);
        (order.iter().enumerate())
            .flat_map(|(position, node)| node.inputs().map(|input| (position, input)))
            .filter(|&(position, input)| {
                Node::feeding(input, patch[input]).is_some_and(|from| at(from) >= Some(position))
            })
            .count()
    };
    [
        [E, S, M],
        [E, M, S],
        [S, E, M],
        [S, M, E],
        [M, E, S],
        [M, S, E],
    ]
    .into_iter()
    .min_by_key(late)
    .expect("six orders")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OrriloState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<RodomontePattern>,
}

impl Default for OrriloState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| ORRILO.params[i].default),
            patterns: vec![RodomontePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for OrriloState {
    fn module_type(&self) -> &'static ModuleType {
        &ORRILO
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Orrilo::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Orrilo(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Orrilo(RodomontePattern::default()))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &["master-tune"]
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Orrilo(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const V_RAIL: f64 = 15.0;
/// A 4558's output on ±15 V.
const V_SWING: f64 = 13.5;
/// The output's full scale: SIGNAL OUT's specified 2 Vp-p.
const FULL_SCALE_V: f64 = 1.0;

// The keyboard: the ladder as the adjustment procedure trims it, made exact; the top C taken as
// MIDI 84, so A4 is 440 Hz at 8'.
const KEY_TOP: f64 = 84.0;
const V_TOP: f64 = 8.39;
const START_KEY: u8 = 60;
/// A step's note sounds this long unless it links into the next.
const GATE_SIXTEENTHS: f64 = 0.5;

fn key_cv(key: u8) -> f64 {
    V_TOP * ((f64::from(key) - KEY_TOP) / 12.0).exp2()
}

// PORTAMENTO: R30 and Q23 on, then VR10 (2M audio) onto C6.
const R30_Q23: f64 = 680.0 + 300.0;
const PORTAMENTO_POT: f64 = 2e6;
const C6: f64 = 0.22e-6;

fn portamento_tau_s(p: f32) -> f64 {
    (R30_Q23 + PORTAMENTO_POT * taper_a(f64::from(p))) * C6
}

// The pitch: each core linear in the glided CV, the exponential pairs' octaves on top.
const A4_HZ: f64 = 440.0;
const SCALE_OCTAVES: [[f64; 4]; 2] = [[-2.0, -1.0, 0.0, 1.0], [-1.0, 0.0, 1.0, 2.0]];
const OCTAVE_V: f64 = VT_25C * LN_2;
/// IC4's feedback R39 over the inputs' R43 (R44), onto R40 and R38 at the pairs' base node.
const R39: f64 = 110e3;
const R_FM_IN: f64 = 100e3;
const K_BASE: f64 = 100.0 / (5.11e3 + 100.0);
const FM_POT: f64 = 100e3;
/// The pairs' octaves at IC4's rails.
const IC4_MOST_OCTAVES: f64 = V_SWING * K_BASE / OCTAVE_V;
/// EG 1's TO VCO: R1 1k with R2 2k.
const R_EG1_VCO: f64 = 1e3 * 2e3 / 3e3;
/// MASTER TUNE's pot between the rails through R36.
const TUNE_POT: f64 = 100e3;
const R36: f64 = 10e6;
/// PITCH's pot between the rails through R55 onto R47, with VR6's R56 beside it.
const PITCH_POT: f64 = 100e3;
const R55: f64 = 75e3;
const R47_R56: f64 = 100.0 * 470e3 / (100.0 + 470e3);

/// The core's frequency on the glided CV `cv` with SCALE's and the pairs' `octaves`.
fn hz(cv: f64, octaves: f64) -> f64 {
    A4_HZ * cv / key_cv(69) * octaves.exp2()
}

/// A pot's wiper `share` of `pot_ohms` from its low end, fed from `source_v` through
/// `source_ohms`, its other end grounded: the wiper's Thevenin volts and ohms.
fn wiper(source_v: f64, source_ohms: f64, share: f64, pot_ohms: f64) -> (f64, f64) {
    let (down, up) = (pot_ohms * share, pot_ohms * (1.0 - share));
    let total = source_ohms + pot_ohms;
    (source_v * down / total, (source_ohms + up) * down / total)
}

/// An FM intensity (100k audio at `share`) from a source into IC4 through R43 (R44): octaves,
/// positive volts up.
fn fm_octaves(source_v: f64, source_ohms: f64, share: f64) -> f64 {
    let (v, ohms) = wiper(source_v, source_ohms, share, FM_POT);
    v / (ohms + R_FM_IN) * R39 * K_BASE / OCTAVE_V
}

/// A linear pot at `p` between the rails: its wiper's volts and ohms.
fn rails_wiper(p: f64, pot_ohms: f64) -> (f64, f64) {
    (2.0 * V_RAIL * (p - 0.5), pot_ohms * p * (1.0 - p))
}

/// MASTER TUNE at `p` through R36 into IC4, in octaves on both VCOs.
fn tune_octaves(p: f64) -> f64 {
    let (v, ohms) = rails_wiper(p, TUNE_POT);
    v / (ohms + R36) * R39 * K_BASE / OCTAVE_V
}

/// IC12's output (pin 1's volts) from CUTOFF at `cutoff` and the volts of EG2/EXT's and
/// MG/T.EXT's sources through their pots' shares.
fn summer(cutoff: f64, eg2: (f64, f64), mg: (f64, f64)) -> f64 {
    let (cutoff_v, cutoff_ohms) = rails_wiper(cutoff, CUTOFF_POT);
    let (trim_v, trim_ohms) = rails_wiper(FC_TRIM, FC_POT);
    let [eg2, mg] = [eg2, mg].map(|(v, share)| {
        let (v, ohms) = wiper(v, 0.0, share, CV_POT);
        (v, ohms + R78)
    });
    let branches = [
        (cutoff_v, cutoff_ohms + R91),
        (trim_v, trim_ohms + R76),
        eg2,
        mg,
    ];
    let amps: f64 = branches.iter().map(|(v, ohms)| v / ohms).sum();
    let siemens: f64 = 1.0 / R96 + branches.iter().map(|(_, ohms)| 1.0 / ohms).sum::<f64>();
    (amps / siemens * SUMMER_GAIN).clamp(-V_SWING, V_SWING)
}

/// VCO 2's PITCH at `p`, in octaves.
fn pitch_octaves(p: f64) -> f64 {
    let (v, ohms) = rails_wiper(p, PITCH_POT);
    v * R47_R56 / (ohms + R55 + R47_R56) / OCTAVE_V
}

// The cores: a falling ramp from the thyristor's 14.2 V to 6.9 V, through the follower's 0.97
// and AC coupled, reset at once.
const SAW_PEAK_V: f64 = (V_RAIL - 0.8 - (7.5 - 0.6)) * 0.97 / 2.0;
/// The followers' output resistance.
const R_FOLLOW: f64 = 330.0;
const R4: f64 = 100e3;
/// D2 and D3 at the fold's current.
const FOLD_V: f64 = 0.5;
/// R6 with R7 to +15 V after IC2B's fold.
const TRIANGLE_GAIN: f64 = 100e3 / 110e3;
const TRIANGLE_OFFSET_V: f64 = V_RAIL * 10e3 / 110e3;
const R_TRIANGLE: f64 = 10e3 * 100e3 / 110e3;
/// The phases where the saw passes ±`FOLD_V`: the triangle's knees.
const KNEES: [f64; 2] = [
    (1.0 - FOLD_V / SAW_PEAK_V) / 2.0,
    f64::midpoint(1.0, FOLD_V / SAW_PEAK_V),
];
/// The comparators through R2 (R63) 100k onto R1 6.8k (R64 68k): the high volts and the ohms.
const R_PULSE: f64 = 100e3;
const PULSE_V: [f64; 2] = [
    V_SWING * 6.8e3 / (R_PULSE + 6.8e3),
    V_SWING * 68e3 / (R_PULSE + 68e3),
];
const R_PULSES: [f64; 2] = [
    R_PULSE * 6.8e3 / (R_PULSE + 6.8e3),
    R_PULSE * 68e3 / (R_PULSE + 68e3),
];
/// VCO 1's PW: VR9 (1M linear) from R10 300k and R11 100k's node onto R12 1k.
const R10_R11: f64 = 300e3 * 100e3 / 400e3;
const PW_POT: f64 = 1e6;
const R12: f64 = 1e3;
const PW_TOP_V: f64 = V_RAIL * 100e3 / 400e3 * (PW_POT + R12) / (PW_POT + R12 + R10_R11);
/// VCO 2's narrow pulse: IC6's + input on R70 100k and R69 22k.
const NARROW_V: f64 = V_RAIL * 22e3 / 122e3;
/// The 4011 at 0 or 15 V through R65 47k onto R67 4.7k and R66 100k to −15 V.
const XOR_G: f64 = 1.0 / 47e3 + 1.0 / 100e3 + 1.0 / 4.7e3;
const XOR_LOW_V: f64 = -V_RAIL / 100e3 / XOR_G;
const XOR_HIGH_V: f64 = XOR_LOW_V + V_RAIL / 47e3 / XOR_G;
/// W.NOISE's 5 Vp-p as 6 σ, through R37.
const NOISE_SIGMA_V: f64 = 5.0 / 6.0;
const R37: f64 = 1e3;
const NOISE_SEED: u32 = 2463534242;
// The VCO MIXER: each LEVEL (100k audio) into IC8's virtual ground through R75 (R77), R73 back.
const LEVEL_POT: f64 = 100e3;
const R75: f64 = 100e3;
const R73: f64 = 100e3;

// EG 2 on C40 6.8 µF through IC22's (a 4007's) switches.
const C40: f64 = 6.8e-6;
/// A 4007 switch on, at 15 V.
const R_SWITCH: f64 = 300.0;
/// The attack's target on R180 470 Ω and R179 680 Ω.
const EG2_TARGET_V: f64 = V_RAIL * 680.0 / (470.0 + 680.0);
const R_EG2_ATTACK: f64 = 470.0 * 680.0 / (470.0 + 680.0) + R_SWITCH;
const EG2_ATTACK_POT: f64 = 2e6;
/// R178.
const R_EG2_DECAY: f64 = 1e3 + R_SWITCH;
const EG2_DECAY_POT: f64 = 1e6;
const EG2_RELEASE_POT: f64 = 1e6;
/// Q21 turns on and ends the attack: R181 43k from the output, R176 150k to −15 V.
const EG2_PEAK_V: f64 = (0.6 + V_RAIL * 43e3 / 193e3) / (150e3 / 193e3);
/// SUSTAIN (VR31, 10k linear) on R168 2.7k, from +15 V through R169 4.3k.
const SUSTAIN_POT: f64 = 10e3;
const SUSTAIN_SOURCE_V: f64 = V_RAIL * 2.7e3 / 7e3;
const R_SUSTAIN_SOURCE: f64 = 4.3e3 * 2.7e3 / 7e3;
// HOLD TIME (VR34, 2M audio) from the 4069's output onto C42 10 µF, from D30's drop to the
// Schmitt's threshold behind R190 1M with R188 10M back.
const C42: f64 = 10e-6;
const R_CMOS: f64 = 500.0;
const HOLD_POT: f64 = 2e6;
const SCHMITT_V: f64 = 7.5 * 11.0 / 10.0;
const R_SCHMITT: f64 = 11e6;
const DIODE_V: f64 = 0.6;
// EG 1: DELAY (VR27, 2M audio) charging C39 6.8 µF through R155 2.2k, R194 3.3k in series with
// C39; C38 3.3 µF at 10 V at rest (R159 1k, R160 2k), ATTACK and RELEASE (VR28, VR29, 2M audio).
const C39: f64 = 6.8e-6;
const R155: f64 = 2.2e3;
const R194: f64 = 3.3e3;
const DELAY_POT: f64 = 2e6;
const C38: f64 = 3.3e-6;
const EG1_REST_V: f64 = V_RAIL * 2e3 / 3e3;
const R_EG1_RELEASE: f64 = 1e3 * 2e3 / 3e3 + R_SWITCH;
const EG1_POT: f64 = 2e6;
// The VCA: the signal through R123 6.2k onto R121 220 Ω at Q19's emitter, the collector into
// IC11B's virtual ground with R118 180k back, the base fed from EG 2 through R124 1M.
const R123: f64 = 6.2e3;
const R121: f64 = 220.0;
const R118: f64 = 180e3;
const R124: f64 = 1e6;
/// The selected C945's (GR rank) forward and reverse gains.
const BETA_F: f64 = 300.0;
const BETA_R: f64 = 5.0;
const BASE_PEAK_AMPS: f64 = (EG2_PEAK_V - 0.6) / R124;
/// The filters' and the VCA's rate, 8 × `fs`.
const OVERSAMPLE_LOG2: u32 = 3;

// The filters (KLM-127): IC9 the high pass, IC10 the low pass, each a KORG35 with C26 (C29) on
// pin 4, C15 (C28) on pin 5, R107 (R111) and R106 (R113) with C27 (C30) at the feedback node,
// the 4558 behind pin 7 with R99 (R117), D9 and D10 (D20, D21; 1S1555 as a 1N4148) across it and
// R101 (R116) onto C16 (C31), PEAK VR19 (VR22) 10kB with R92 (R127) 2.2k; pin 2 on R103 (R112)
// 220 to ground and R105 (R115) 15k to R110's node, which both chips load.
// R101 reads "1K" on both scans; 4.7k as R116, since at 1k the high pass latches from PEAK 0.05.
const R103: f64 = 220.0;
const R105: f64 = 15e3;
const R110: f64 = 470.0;
const V_NEG: f64 = -V_RAIL + R110 * 2.0 * (V_RAIL - 0.2) / R105;
const K35_PARTS: Korg35Parts = Korg35Parts {
    c4: 3300e-12,
    c5: 1000e-12,
    r_feedback_down: 220.0,
    r_feedback: 5.6e3,
    c_feedback: 1000e-12,
    r_gain_top: 270e3,
    r_gain: 4.7e3,
    c_gain: 10e-6,
    diode_amps: 2.52e-9,
    diode_n: 1.752,
    unity_hz: 3e6,
    peak_pot: 10e3,
    r_peak: 2.2e3,
    pin2_v: V_NEG * R103 / (R105 + R103),
    pin2_ohms: R105 * R103 / (R105 + R103),
};
/// R100 20k onto R104 47 Ω: IC8's output under C15.
const HP_IN: f64 = 47.0 / (20e3 + 47.0);
/// R108 2.2k onto R109 47 Ω: the high pass's output into IC10's pin 3.
const LP_IN: f64 = 47.0 / (2.2e3 + 47.0);
const HP_SEED: u32 = 3;
const LP_SEED: u32 = 4;
// IC12 (IC12B): a non-inverting summer, R96 (R95) 10k at its + input, gain 1 + R93 / R98; CUTOFF
// (VR20, VR21, 100kB between the rails) through R91 (R129) 470k, FC ADJ (VR7, VR8, 100kB
// trimmers) through R76 (R128) 1M, EG2/EXT and MG/T.EXT (100kA each) through 100k.
const R96: f64 = 10e3;
const SUMMER_GAIN: f64 = 1.0 + 100e3 / 4.7e3;
const CUTOFF_POT: f64 = 100e3;
const R91: f64 = 470e3;
const FC_POT: f64 = 100e3;
const R76: f64 = 1e6;
const CV_POT: f64 = 100e3;
const R78: f64 = 100e3;
/// FC ADJ set by the adjustment 7-4: 500 Hz self-oscillation at CUTOFF 5, PEAK 10.
const FC_TRIM: f64 = 0.8776;
/// C32 into PEAK's 10k and the VCA's 6.4k.
const C32_HZ: f64 = 1.0 / (2.0 * PI * 3.3e-6 * 3.9e3);

// The MG (KLM-127): IC14 integrates onto C22; IC15A flips at the triangle's ±2.7 V (R149 20k
// against R150 100k). FREQUENCY (VR25, 10k linear) between R147 2.2k and R148 to ground across
// IC15A's output; its wiper through R154 8.2k and Q17 or Q18 into an end of WAVEFORM (VR26, 1M
// linear), whose wiper is IC14's input.
const C22: f64 = 0.1e-6;
const R147: f64 = 2.2e3;
/// R148 reads "48 Ω", not a standard value.
const R148: f64 = 47.0;
const FREQUENCY_POT: f64 = 10e3;
const R154: f64 = 8.2e3;
const WAVEFORM_POT: f64 = 1e6;
/// Q17 (Q18) on, with VR26's end.
const R_ON_MG: f64 = 3e3;
const MG_PEAK_V: f64 = V_SWING * 20e3 / 100e3;
/// The triangle out through R144.
const R144: f64 = 1e3;
/// IC15A through D14 onto R145 4.3k and R146 2.7k.
const RECTANGLE_V: f64 = (V_SWING - DIODE_V) * 2.7e3 / 7e3;
const R_RECTANGLE: f64 = 4.3e3 * 2.7e3 / 7e3;
// P.NOISE (KLM-128): IC4B inverts W.NOISE through R35 6.8k into R28 220k with C2 0.022 µF.
const PINK_GAIN: f64 = 220e3 / 6.8e3;
const PINK_TAU_S: f64 = 220e3 * 0.022e-6;
// The EGs' outputs: EG-1 OUT on R19 1k and R18 2k from +15 V; EG 1's REVERSE OUT through R164
// 2.7k onto R165 2.7k; EG 2's REV OUT through R170 1k.
const R_EG1_OUT: f64 = 1e3 * 2e3 / 3e3;
const R_EG1_REVERSE: f64 = 2.7e3 / 2.0;
const R_EG2_REVERSE: f64 = 1e3;
/// The trigger inputs: R193 (R158) 220k pulls the jack's node up; on while it is below Q22's base
/// (D27, R187 100k onto R186 33k) less D31's (D24's) drop.
const R_TRIGGER_UP: f64 = 220e3;
const TRIGGER_ON_V: f64 = DIODE_V * (100e3 + 33e3) / 33e3;
/// KBD TRIG's high time at a change of the sounding key.
const RETRIGGER_S: f64 = 2e-3;
/// The TRIGGER lamp's shortest lit time from a turn-on of TRIG IN's line, so a trigger shorter
/// than a screen's frame shows.
const TRIGGER_LAMP_S: f64 = 0.05;
/// KBD CV out through R46.
const R46: f64 = 100.0;
// The S/H (KLM-128): IN onto R10 100k into IC2A, then R4 470 Ω and F1 (500 Ω on) onto C1 0.1 µF,
// IC1 following out through R7 1k. IC2B compares CLOCK (R38 220k up, R13 100k down) with R6 10k
// and R9 1k's 1.36 V: F1 conducts above it.
const R10: f64 = 100e3;
const SH_TAU_S: f64 = (470.0 + 500.0) * 0.1e-6;
const R7: f64 = 1e3;
const R38: f64 = 220e3;
const R13: f64 = 100e3;
const CLOCK_V: f64 = V_RAIL * 1e3 / 11e3;
// The MVCA (KLM-128): CONTROL through R22 10k onto R25 100k drives TR1, its emitter on R26 1k
// and R27 33k to −15 V, the LED in its collector; the CdS cell's conductance taken linear in the
// LED's current, VR2 setting unity at 5 V. Out through R23 470 Ω.
const R22: f64 = 10e3;
const R25: f64 = 100e3;
const R26: f64 = 1e3;
const R27: f64 = 33e3;
const CDS_ON_S: f64 = 3e-3;
const CDS_OFF_S: f64 = 30e-3;
const R23: f64 = 470.0;
/// The CONTROL WHEEL's travel.
const WHEEL_V: f64 = 5.0;

/// The MG's falling and rising slopes in volts a second: FREQUENCY's wiper share of IC15A's
/// output and its resistance, through either part of WAVEFORM.
fn mg_slopes(frequency: f64, waveform: f64) -> [f64; 2] {
    let top = R147 + FREQUENCY_POT * (1.0 - frequency);
    let bottom = R148 + FREQUENCY_POT * frequency;
    let (share, ohms) = (bottom / (top + bottom), top * bottom / (top + bottom));
    let amps_ohms = V_SWING * share / C22;
    let series = ohms + R154 + R_ON_MG;
    [
        amps_ohms / (series + WAVEFORM_POT * (1.0 - waveform)),
        amps_ohms / (series + WAVEFORM_POT * waveform),
    ]
}

/// The LED's current for CONTROL's volts: D2 clamps the base below −0.6 V, the emitter a drop
/// under it; off below 0.175 V.
fn led_amps(control_v: f64) -> f64 {
    let emitter_v = control_v.max(-DIODE_V) * R25 / (R22 + R25) - DIODE_V;
    (emitter_v / R26 + (emitter_v + V_RAIL) / R27).max(0.0)
}

/// The LED's current at 5 V, where the MVCA's gain is unity.
const LED_FULL_AMPS: f64 = {
    let emitter_v = 5.0 * R25 / (R22 + R25) - DIODE_V;
    emitter_v / R26 + (emitter_v + V_RAIL) / R27
};

/// A source's volts and resistance, as an input sees it.
type Signal = (f64, f64);

/// A node pulled up to +15 V through `up_ohms`, with `extra_siemens` to ground, and a source.
fn node_v((source_v, ohms): Signal, up_ohms: f64, extra_siemens: f64) -> f64 {
    // an open switch's infinite ohms leave the node to the pull-up
    let siemens = 1.0 / ohms.max(1.0);
    (source_v * siemens + V_RAIL / up_ohms) / (siemens + 1.0 / up_ohms + extra_siemens)
}

/// TRIG IN and EG1 TRIG IN: on while the jack's node is below the threshold.
fn trigger_on(source: Signal) -> bool {
    node_v(source, R_TRIGGER_UP, 0.0) < TRIGGER_ON_V
}

/// The S/H's CLOCK: C1 follows its input while the node is above IC2B's reference.
fn clock_tracks(source: Signal) -> bool {
    node_v(source, R38, 1.0 / R13) > CLOCK_V
}

/// SUSTAIN's wiper at `p`: its volts and the resistance it adds to the decay's path.
fn sustain(p: f64) -> (f64, f64) {
    wiper(SUSTAIN_SOURCE_V, R_SUSTAIN_SOURCE, p, SUSTAIN_POT)
}

fn eg2_attack_tau_s(p: f64) -> f64 {
    (R_EG2_ATTACK + EG2_ATTACK_POT * taper_a(p)) * C40
}

/// EG 2's attack from 0 to the peak.
fn eg2_attack_s(p: f64) -> f64 {
    eg2_attack_tau_s(p) * (EG2_TARGET_V / (EG2_TARGET_V - EG2_PEAK_V)).ln()
}

fn decay_tau_s(p: f64, sustain_p: f64) -> f64 {
    (R_EG2_DECAY + EG2_DECAY_POT * taper_a(p) + sustain(sustain_p).1) * C40
}

fn eg2_release_tau_s(p: f64) -> f64 {
    (R_SWITCH + EG2_RELEASE_POT * taper_a(p)) * C40
}

/// HOLD's charge of C42: the resistance, and the volts toward which it charges with the
/// Schmitt's load.
fn hold_source(p: f64) -> (f64, f64) {
    let ohms = R_CMOS + HOLD_POT * taper_a(p);
    (
        ohms * R_SCHMITT / (ohms + R_SCHMITT),
        V_RAIL * R_SCHMITT / (R_SCHMITT + ohms),
    )
}

/// How long HOLD holds the gate after its end.
fn hold_s(p: f64) -> f64 {
    let (ohms, toward_v) = hold_source(p);
    C42 * ohms * ((toward_v - DIODE_V) / (toward_v - SCHMITT_V)).ln()
}

/// DELAY's charge of C39: the resistance to +15 V, and C39's volts below the rail at which the
/// node above R194 reaches the Schmitt's threshold.
fn delay_source(p: f64) -> (f64, f64) {
    let source = R155 + DELAY_POT * taper_a(p);
    let ohms = source + R194;
    (ohms, (V_RAIL - SCHMITT_V) * ohms / source)
}

fn delay_s(p: f64) -> f64 {
    let (ohms, flip_v) = delay_source(p);
    // at DELAY 0 the step across R194 flips it at once
    C39 * ohms * ((V_RAIL - DIODE_V) / flip_v).ln().max(0.0)
}

fn eg1_attack_tau_s(p: f64) -> f64 {
    (R_SWITCH + EG1_POT * taper_a(p)) * C38
}

fn eg1_release_tau_s(p: f64) -> f64 {
    (R_EG1_RELEASE + EG1_POT * taper_a(p)) * C38
}

/// Q19 in saturation (Ebers–Moll, the collector at IC11B's virtual ground, `I_S` negligible
/// beside the base current): the collector current for the emitter at `emitter_v`.
fn q19_amps(emitter_v: f64, base_amps: f64) -> f64 {
    let u = math::exp(-emitter_v / VT_25C);
    base_amps * (u - 1.0 - 1.0 / BETA_R) / (u / BETA_F + 1.0 / BETA_R)
}

const VCA_NEWTON_STEPS: usize = 50;

/// The VCA's output for `input_v` behind C32 and Q19's base current: the emitter node by Newton,
/// the collector's signal current into R118, its DC (the base current's share) left out.
fn vca_v(input_v: f64, base_amps: f64) -> f64 {
    let ohms = R123 * R121 / (R123 + R121);
    let source_v = input_v * R121 / (R123 + R121);
    // the emitter's current `base_amps · (g + 1)` and its slope
    let gain = |v: f64| {
        let u = math::exp(-v / VT_25C);
        let den = u / BETA_F + 1.0 / BETA_R;
        let slope = -(1.0 / BETA_R + (1.0 + 1.0 / BETA_R) / BETA_F) / (den * den) * u / VT_25C;
        ((u - 1.0 - 1.0 / BETA_R) / den, slope)
    };
    let mut v = source_v;
    for _ in 0..VCA_NEWTON_STEPS {
        let (g, slope) = gain(v);
        let step = (v - source_v - ohms * base_amps * (g + 1.0)) / (1.0 - ohms * base_amps * slope);
        v -= step;
        if step.abs() < 1e-12 {
            break;
        }
    }
    let collector_amps = q19_amps(v, base_amps) - q19_amps(0.0, base_amps);
    (-R118 * collector_amps).clamp(-V_SWING, V_SWING)
}

const TRIANGLE: usize = 0;
const SAW1: usize = 1;
const PULSE: usize = 2;
const SAW2: usize = 0;
const NARROW: usize = 2;
const RING: usize = 3;

/// The phase from which a comparator on the falling saw is high: the saw under `threshold_v`.
fn high_from(threshold_v: f64) -> f64 {
    (1.0 - threshold_v / SAW_PEAK_V) / 2.0
}

/// VCO 1's comparator threshold at PW's `p`.
fn pw_v(p: f64) -> f64 {
    PW_TOP_V * (R12 + PW_POT * p) / (R12 + PW_POT)
}

/// The source resistance of each VCO's wave at its WAVEFORM position.
const SOURCE_OHMS: [[f64; 4]; 2] = [
    [R_TRIANGLE, R_FOLLOW + R4, R_PULSES[0], R37],
    [R_FOLLOW, R_PULSES[1], R_PULSES[1], 1.0 / XOR_G],
];

/// A LEVEL's current into IC8 a volt of its source.
fn level_amps(source_ohms: f64, p: f64) -> f64 {
    let (v, ohms) = wiper(1.0, source_ohms, taper_a(p), LEVEL_POT);
    v / (ohms + R75)
}

/// Each time within the sample (0 to 1 after its start) at which a phase starting at `phase` and
/// advancing `increment` passes `at` or a whole number of periods on.
fn passes(phase: f64, increment: f64, at: f64, mut edge: impl FnMut(f64)) {
    let mut cycle = (phase - at).floor() + 1.0;
    loop {
        let t = (at + cycle - phase) / increment;
        if t > 1.0 {
            return;
        }
        edge(t);
        cycle += 1.0;
    }
}

/// A comparator high from the phase `high_from` to the period's end: the times within the sample
/// and the directions of its edges, in order, for a phase starting at `phase`.
fn comparator_edges(
    phase: f64,
    increment: f64,
    high_from: f64,
) -> impl Iterator<Item = (f64, bool)> {
    // the periods counted apart, so rounding never gives an edge twice
    let mut up = (phase - high_from).floor() + 1.0;
    let mut down = phase.floor() + 1.0;
    std::iter::from_fn(move || {
        let rises = high_from + up < down;
        let next = if rises { high_from + up } else { down };
        let t = (next - phase) / increment;
        (t <= 1.0).then(|| {
            if rises {
                up += 1.0;
            } else {
                down += 1.0;
            }
            (t, rises)
        })
    })
}

/// The two cores and each one's selected wave, band limited by its edges' residuals.
struct Vcos {
    phases: [f64; 2],
    edges: [BlepEdges; 2],
}

impl Vcos {
    /// Each VCO's selected wave in volts one sample on, `LATENCY` late: `waves` the WAVEFORM
    /// positions, `pw_from` VCO 1's comparator's phase, `white_v` the noise.
    // shortcut: a moved threshold (PW, a WAVEFORM switch) changes the naive wave without a
    // residual; add one if a take clicks.
    fn tick(
        &mut self,
        table: &BlepTable,
        increments: [f64; 2],
        waves: [usize; 2],
        pw_from: f64,
        white_v: f64,
    ) -> [f64; 2] {
        let ([p1, p2], [d1, d2]) = (self.phases, increments);
        let [one, two] = &mut self.edges;
        let add = |edges: &mut BlepEdges, t: f64, jump: f64, slope: f64| {
            edges.add(table, 1.0 - t, jump as f32, slope as f32);
        };
        let pulse = |edges: &mut BlepEdges, (t, rises): (f64, bool), volts: f64| {
            add(
                edges,
                t,
                if rises { 2.0 * volts } else { -2.0 * volts },
                0.0,
            );
        };
        match waves[0] {
            TRIANGLE => {
                let slope = TRIANGLE_GAIN * 2.0 * SAW_PEAK_V * d1;
                for knee in KNEES {
                    passes(p1, d1, knee, |t| add(one, t, 0.0, -slope));
                }
                passes(p1, d1, 0.0, |t| add(one, t, 0.0, 2.0 * slope));
            }
            SAW1 => passes(p1, d1, 0.0, |t| add(one, t, 2.0 * SAW_PEAK_V, 0.0)),
            PULSE => {
                for edge in comparator_edges(p1, d1, pw_from) {
                    pulse(one, edge, PULSE_V[0]);
                }
            }
            _ => {}
        }
        let from2 = if waves[1] == NARROW {
            high_from(NARROW_V)
        } else {
            0.5
        };
        match waves[1] {
            SAW2 => passes(p2, d2, 0.0, |t| add(two, t, 2.0 * SAW_PEAK_V, 0.0)),
            RING => {
                // each edge of either comparator flips the exclusive-or, taken in time order so
                // that two at once cancel
                let mut high = (p1 >= pw_from) != (p2 >= 0.5);
                let mut first = comparator_edges(p1, d1, pw_from).peekable();
                let mut second = comparator_edges(p2, d2, 0.5).peekable();
                while let Some((t, _)) = match (first.peek(), second.peek()) {
                    (Some(a), Some(b)) if a.0 > b.0 => second.next(),
                    (Some(_), _) => first.next(),
                    _ => second.next(),
                } {
                    high = !high;
                    let swing = XOR_HIGH_V - XOR_LOW_V;
                    add(two, t, if high { swing } else { -swing }, 0.0);
                }
            }
            _ => {
                for edge in comparator_edges(p2, d2, from2) {
                    pulse(two, edge, PULSE_V[1]);
                }
            }
        }
        let phases = [(p1 + d1).fract(), (p2 + d2).fract()];
        self.phases = phases;
        let saw = |phase: f64| SAW_PEAK_V * (1.0 - 2.0 * phase);
        let level = |high: bool, volts: f64| if high { volts } else { -volts };
        let naive = [
            match waves[0] {
                TRIANGLE => {
                    TRIANGLE_GAIN * -(saw(phases[0]).abs() - FOLD_V).max(0.0) + TRIANGLE_OFFSET_V
                }
                SAW1 => saw(phases[0]),
                PULSE => level(phases[0] >= pw_from, PULSE_V[0]),
                _ => white_v,
            },
            match waves[1] {
                SAW2 => saw(phases[1]),
                RING => {
                    let high = (phases[0] >= pw_from) != (phases[1] >= 0.5);
                    if high { XOR_HIGH_V } else { XOR_LOW_V }
                }
                _ => level(phases[1] >= from2, PULSE_V[1]),
            },
        ];
        [0, 1].map(|vco| f64::from(self.edges[vco].push(naive[vco] as f32)))
    }
}

/// The parameters' values as the circuit uses them.
#[derive(PartialEq)]
struct Controls {
    glide_factor: f64,
    waves: [usize; 2],
    pw_from: f64,
    scale_octaves: [f64; 2],
    pitch_octaves: f64,
    tune_octaves: f64,
    fm_mg_share: f64,
    fm_eg1_share: f64,
    /// Each VCO's current into IC8 a volt of its selected wave.
    level_amps: [f64; 2],
    eg2_attack_factor: f64,
    decay_factor: f64,
    eg2_release_factor: f64,
    sustain_v: f64,
    hold_factor: f64,
    /// The volts toward which C42 charges.
    hold_toward_v: f64,
    delay_factor: f64,
    /// C39's volts below the rail at which the delay ends.
    delay_flip_v: f64,
    eg1_attack_factor: f64,
    eg1_release_factor: f64,
    filters: [FilterKnobs; 2],
    /// The MG's falling and rising slopes, volts a sample.
    mg_steps: [f64; 2],
    pink_factor: f32,
    sh_factor: f64,
    cds_factors: [f32; 2],
    retrigger_samples: u64,
    trigger_lamp_samples: u64,
    patch: [Option<Source>; INPUTS],
    order: [Node; 3],
}

/// A filter's CUTOFF, PEAK and its CV pots' shares.
#[derive(Clone, Copy, PartialEq)]
struct FilterKnobs {
    cutoff: f64,
    peak: f64,
    eg2_share: f64,
    mg_share: f64,
}

impl FilterKnobs {
    /// Pin 1's volts with EG2/EXT's source at `eg2_v` and MG/T.EXT's at `mg_v`.
    fn pin1_v(&self, eg2_v: f64, mg_v: f64) -> f64 {
        summer(self.cutoff, (eg2_v, self.eg2_share), (mg_v, self.mg_share))
    }
}

impl Controls {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let waves = [
            params[VCO1_WAVEFORM] as usize,
            params[VCO2_WAVEFORM] as usize,
        ];
        let at = |index: usize| f64::from(params[index]);
        let level = |vco: usize, index: usize| level_amps(SOURCE_OHMS[vco][waves[vco]], at(index));
        let factor = |tau_s: f64| time::one_pole_factor(tau_s, fs);
        let (hold_ohms, hold_toward_v) = hold_source(at(EG2_HOLD));
        let (delay_ohms, delay_flip_v) = delay_source(at(EG1_DELAY));
        let patch = std::array::from_fn(|input| chosen(input, params[PATCH + input]));
        Self {
            glide_factor: time::one_pole_factor(portamento_tau_s(params[PORTAMENTO]), fs),
            waves,
            pw_from: high_from(pw_v(f64::from(params[VCO1_PW]))),
            scale_octaves: [
                SCALE_OCTAVES[0][params[VCO1_SCALE] as usize],
                SCALE_OCTAVES[1][params[VCO2_SCALE] as usize],
            ],
            pitch_octaves: pitch_octaves(f64::from(params[VCO2_PITCH])),
            tune_octaves: tune_octaves(at(MASTER_TUNE)),
            fm_mg_share: taper_a(f64::from(params[FM_MG])),
            fm_eg1_share: taper_a(f64::from(params[FM_EG1])),
            level_amps: [level(0, VCO1_LEVEL), level(1, VCO2_LEVEL)],
            eg2_attack_factor: factor(eg2_attack_tau_s(at(EG2_ATTACK))),
            decay_factor: factor(decay_tau_s(at(EG2_DECAY), at(EG2_SUSTAIN))),
            eg2_release_factor: factor(eg2_release_tau_s(at(EG2_RELEASE))),
            sustain_v: sustain(at(EG2_SUSTAIN)).0,
            hold_factor: factor(C42 * hold_ohms),
            hold_toward_v,
            delay_factor: factor(C39 * delay_ohms),
            delay_flip_v,
            eg1_attack_factor: factor(eg1_attack_tau_s(at(EG1_ATTACK))),
            eg1_release_factor: factor(eg1_release_tau_s(at(EG1_RELEASE))),
            filters: [HP, LP].map(|first| FilterKnobs {
                cutoff: at(first),
                peak: at(first + 1),
                eg2_share: taper_a(at(first + 2)),
                mg_share: taper_a(at(first + 3)),
            }),
            mg_steps: mg_slopes(at(MG_FREQUENCY), at(MG_WAVEFORM)).map(|slope| slope / fs),
            pink_factor: factor(PINK_TAU_S) as f32,
            sh_factor: factor(SH_TAU_S),
            cds_factors: [CDS_ON_S, CDS_OFF_S].map(|tau_s| factor(tau_s) as f32),
            retrigger_samples: time::samples(RETRIGGER_S, fs),
            trigger_lamp_samples: time::samples(TRIGGER_LAMP_S, fs),
            patch,
            order: node_order(&patch),
        }
    }
}

/// EG 1's C39 and C38 and EG 2's C40 and C42, in volts.
#[derive(Clone, Copy)]
struct Envelopes {
    c39: f64,
    c38: f64,
    c40: f64,
    c42: f64,
    /// EG 2's attack runs until Q21 sees the peak.
    attacking: bool,
}

impl Envelopes {
    const REST: Self = Self {
        c39: DIODE_V,
        c38: EG1_REST_V,
        c40: 0.0,
        c42: V_RAIL,
        attacking: false,
    };

    /// One sample on with each EG's gate and trigger.
    fn tick(&mut self, c: &Controls, eg1: (bool, bool), (gate, trigger): (bool, bool)) {
        // EG 2: HOLD keeps the gate up until C42 reaches the Schmitt's threshold
        if gate {
            self.c42 = DIODE_V;
        } else {
            self.c42 += (c.hold_toward_v - self.c42) * c.hold_factor;
        }
        let held = gate || (self.c42 < SCHMITT_V);
        // a trigger restarts the attack from where C40 stands
        self.attacking |= trigger;
        if held && self.attacking {
            self.c40 += (EG2_TARGET_V - self.c40) * c.eg2_attack_factor;
            if self.c40 >= EG2_PEAK_V {
                (self.c40, self.attacking) = (EG2_PEAK_V, false);
            }
        } else if held {
            self.c40 += (c.sustain_v - self.c40) * c.decay_factor;
        } else {
            self.c40 -= self.c40 * c.eg2_release_factor;
            self.attacking = false;
        }
        // EG 1: D25 empties C39 at every trigger and with the gate down, so each trigger
        // restarts the delay; after it C38 falls toward 0 while the gate holds, else it charges
        // back toward its rest
        let (gate, trigger) = eg1;
        if trigger || !gate {
            self.c39 = DIODE_V;
        } else {
            self.c39 += (V_RAIL - self.c39) * c.delay_factor;
        }
        if gate && (V_RAIL - self.c39 <= c.delay_flip_v) {
            self.c38 -= self.c38 * c.eg1_attack_factor;
        } else {
            self.c38 += (EG1_REST_V - self.c38) * c.eg1_release_factor;
        }
    }
}

/// W.NOISE: Gaussian at `fs`.
struct WhiteNoise {
    uniform: Noise,
}

impl WhiteNoise {
    fn tick(&mut self) -> f64 {
        // shortcut: four uniforms' sum stands for a Gaussian, as Rinaldo's, exact on every
        // platform; upgrade if a test needs its tails
        let sum: f64 = (self.uniform.by_ref().take(4)).map(f64::from).sum();
        NOISE_SIGMA_V * 0.75_f64.sqrt() * sum
    }
}

/// The MG: the triangle between ±`MG_PEAK_V` at its two slopes and the rectangle high while it
/// falls, each band limited at its corners and edges; free running from the triangle's bottom.
struct Mg {
    triangle_v: f64,
    falling: bool,
    edges: [BlepEdges; 2],
}

impl Mg {
    const START: Self = Self {
        triangle_v: -MG_PEAK_V,
        falling: false,
        edges: [BlepEdges::new(), BlepEdges::new()],
    };

    /// The triangle's and the rectangle's volts one sample on, `LATENCY` late, at the falling
    /// and rising `steps` (volts a sample).
    fn tick(&mut self, table: &BlepTable, [fall, rise]: [f64; 2]) -> [f64; 2] {
        let step = if self.falling { -fall } else { rise };
        let corner_v = if self.falling { -MG_PEAK_V } else { MG_PEAK_V };
        let mut v = self.triangle_v + step;
        let turns = if self.falling {
            v <= corner_v
        } else {
            v >= corner_v
        };
        let [triangle, rectangle] = &mut self.edges;
        if turns {
            let t = (corner_v - self.triangle_v) / step;
            self.falling = !self.falling;
            let after = if self.falling { -fall } else { rise };
            v = corner_v + after * (1.0 - t);
            triangle.add(table, 1.0 - t, 0.0, (after - step) as f32);
            let jump = if self.falling {
                RECTANGLE_V
            } else {
                -RECTANGLE_V
            };
            rectangle.add(table, 1.0 - t, jump as f32, 0.0);
        }
        self.triangle_v = v;
        let rectangle_v = if self.falling { RECTANGLE_V } else { 0.0 };
        [
            f64::from(triangle.push(v as f32)),
            f64::from(rectangle.push(rectangle_v as f32)),
        ]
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

struct Orrilo {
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
    /// C6's volts.
    cv: f64,
    vcos: Vcos,
    white: WhiteNoise,
    envelopes: Envelopes,
    vca: Oversampled<1>,
    filters: Filters,
    mg: Mg,
    /// P.NOISE's volts.
    pink_v: f32,
    /// The CONTROL WHEEL, −1 to 1.
    wheel: f64,
    /// The MOMENTARY switch.
    pressed: bool,
    /// The keyboard's gate at the last sample, and KBD TRIG's samples left high.
    was_gated: bool,
    retrigger_left: u64,
    /// TRIG IN's and EG1 TRIG IN's lines at the last sample, where patched.
    triggers_on: [bool; 2],
    /// The TRIGGER lamp's samples left: from TRIG IN's last turn-on, at least 1 while it is on.
    trigger_lamp_left: u64,
    /// C1's volts.
    sh_v: f64,
    /// The photocell's conductance, as the MVCA's gain.
    cds: f32,
    /// Every source's signal at its last evaluation.
    sources: [Signal; SOURCES.len()],
}

/// One sample of the voice, in volts: IC8's output and the CVs taken at `fs` by the filters and
/// the VCA.
struct Lines {
    ic8: f64,
    /// HP and LP CUT OFF FREQ.
    cutoff: [f64; 2],
    total_ext: f64,
    /// EG 2 with INITIAL GAIN, into the VCA.
    gain: f64,
}

/// The high pass and the low pass, and C32's charge.
struct Filters {
    rate: f64,
    chips: [Korg35; 2],
    c32_v: f64,
    c32_factor: f64,
}

impl Filters {
    fn new(knobs: &[FilterKnobs; 2], rate: f64) -> Self {
        let chip = |k: &FilterKnobs, seed| {
            let control = K35_PARTS.control(rate, k.pin1_v(0.0, 0.0));
            Korg35::new(K35_PARTS, rate, Some(seed), control, k.peak)
        };
        Self {
            rate,
            chips: [chip(&knobs[0], HP_SEED), chip(&knobs[1], LP_SEED)],
            c32_v: 0.0,
            c32_factor: 1.0 - math::exp(-2.0 * PI * C32_HZ / rate),
        }
    }

    /// Each filter's control with its CUT OFF FREQ input at `cutoff_v` and TOTAL EXT at
    /// `total_ext_v`.
    fn controls(
        &self,
        knobs: &[FilterKnobs; 2],
        cutoff_v: [f64; 2],
        total_ext_v: f64,
    ) -> [Korg35Control; 2] {
        [0, 1].map(|i| K35_PARTS.control(self.rate, knobs[i].pin1_v(cutoff_v[i], total_ext_v)))
    }

    /// IC8's volts through both into C32's far end.
    fn tick(&mut self, ic8_v: f64, controls: [Korg35Control; 2], knobs: &[FilterKnobs; 2]) -> f64 {
        let [high_pass, low_pass] = &mut self.chips;
        let hp_v = high_pass.tick(0.0, HP_IN * ic8_v, controls[0], knobs[0].peak);
        let lp_v = low_pass.tick(LP_IN * hp_v, 0.0, controls[1], knobs[1].peak);
        self.c32_v += (lp_v - self.c32_v) * self.c32_factor;
        lp_v - self.c32_v
    }
}

impl Orrilo {
    fn new(state: &OrriloState, fs: f64) -> Self {
        let controls = Controls::new(&state.params, fs);
        let vca = Oversampled::times(OVERSAMPLE_LOG2, fs);
        Self {
            filters: Filters::new(&controls.filters, vca.rate(fs)),
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            playing: 0,
            chord: 0,
            params: state.params,
            controls,
            tempo_bpm: 120.0,
            key: START_KEY,
            gate: Gate::Down,
            trigger: false,
            keys: HeldKeys::default(),
            cv: key_cv(START_KEY),
            vcos: Vcos {
                phases: [0.0; 2],
                edges: [BlepEdges::new(), BlepEdges::new()],
            },
            white: WhiteNoise {
                uniform: Noise::new(NOISE_SEED),
            },
            envelopes: Envelopes::REST,
            vca,
            mg: Mg::START,
            pink_v: 0.0,
            wheel: f64::from(state.params[CONTROL_WHEEL]),
            pressed: state.params[MOMENTARY] >= 0.5,
            was_gated: false,
            retrigger_left: 0,
            triggers_on: [false; 2],
            trigger_lamp_left: 0,
            sh_v: 0.0,
            cds: 0.0,
            sources: [(0.0, 0.0); SOURCES.len()],
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            CONTROL_WHEEL => self.wheel = f64::from(value),
            MOMENTARY => self.pressed = value >= 0.5,
            _ => {}
        }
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

    /// The highest held key sounds, with a trigger at every change of it; releasing the last
    /// drops the gate and leaves its pitch.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, .. } => {
                self.trigger |= self.keys.press_retriggering(key);
                self.key = self.keys.highest().expect("the key pressed is held");
                self.gate = Gate::Keys;
            }
            Midi::NoteOff { key, .. } => {
                let fell_back = self.keys.release_retriggering(key);
                if self.gate != Gate::Keys {
                    return;
                }
                self.trigger |= fell_back;
                match self.keys.highest() {
                    Some(key) => self.key = key,
                    None => self.gate = Gate::Down,
                }
            }
            Midi::PitchBend { value, .. } => {
                self.wheel = ((f64::from(value) - 8192.0) / 8192.0).clamp(-1.0, 1.0);
            }
            Midi::Control {
                controller: 64,
                value,
                ..
            } => self.pressed = value >= 64,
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

    /// The voice one sample on: the sources, the computed ones in `Controls::order`, then the
    /// inputs that are not sources.
    fn voice(&mut self) -> Lines {
        let (gate, trigger) = self.keyboard();
        let c = &self.controls;
        // Q23 opens with no key down, so C6 holds
        if gate {
            self.cv += (key_cv(self.key) - self.cv) * c.glide_factor;
        }
        // KBD TRIG goes high with no key and for a while at each change of the sounding key
        if trigger && self.was_gated {
            self.retrigger_left = c.retrigger_samples;
        }
        let kbd_high = !gate || (self.retrigger_left > 0);
        self.retrigger_left = self.retrigger_left.saturating_sub(1);
        self.was_gated = gate;
        let white_v = self.white.tick();
        let [triangle_v, rectangle_v] = self.mg.tick(&self.table, c.mg_steps);
        self.pink_v += ((-PINK_GAIN * white_v) as f32 - self.pink_v) * c.pink_factor;
        let sources = &mut self.sources;
        sources[Source::MgTriangle as usize] = (triangle_v, R144);
        sources[Source::MgRectangle as usize] = (rectangle_v, R_RECTANGLE);
        sources[Source::Pink as usize] = (f64::from(self.pink_v), 0.0);
        sources[Source::White as usize] = (white_v, R37);
        sources[Source::Wheel as usize] = (WHEEL_V * self.wheel, 0.0);
        let switch_ohms = if self.pressed { 0.0 } else { f64::INFINITY };
        sources[Source::Switch as usize] = (0.0, switch_ohms);
        sources[Source::KbdCv as usize] = (self.cv.min(V_SWING), R46);
        sources[Source::KbdTrig as usize] = (if kbd_high { 5.0 } else { 0.0 }, 0.0);
        let patched = |input: usize, sources: &[Signal; SOURCES.len()]| {
            c.patch[input].map(|source| sources[source as usize])
        };
        for node in c.order {
            match node {
                Node::Envelopes => {
                    // a patched trigger input is on below its threshold and triggers as it
                    // turns on
                    let mut line = |at: usize, input: usize, normal: (bool, bool)| {
                        patched(input, sources).map_or(normal, |source| {
                            let on = trigger_on(source);
                            let was_on = std::mem::replace(&mut self.triggers_on[at], on);
                            (on, on && !was_on)
                        })
                    };
                    let both = line(0, TRIG_IN, (gate, trigger));
                    let eg1 = line(1, EG1_TRIG_IN, both);
                    self.envelopes.tick(c, eg1, both);
                    self.trigger_lamp_left = if both.1 {
                        c.trigger_lamp_samples
                    } else {
                        (self.trigger_lamp_left.saturating_sub(1)).max(u64::from(both.0))
                    };
                    let Envelopes { c38, c40, .. } = self.envelopes;
                    sources[Source::Eg1Out as usize] = (5.0 - 0.5 * c38, R_EG1_OUT);
                    sources[Source::Eg1Reverse as usize] = (0.5 * c38, R_EG1_REVERSE);
                    sources[Source::Eg2Reverse as usize] = (-c40, R_EG2_REVERSE);
                }
                Node::SampleHold => {
                    if patched(SH_CLOCK_IN, sources).is_some_and(clock_tracks) {
                        let (v, ohms) = patched(SH_IN, sources).unwrap_or((0.0, 0.0));
                        self.sh_v += (v * R10 / (ohms + R10) - self.sh_v) * c.sh_factor;
                    }
                    sources[Source::SampleHold as usize] = (self.sh_v.clamp(-V_SWING, V_SWING), R7);
                }
                Node::Mvca => {
                    let control_v = patched(MVCA_CONTROL_IN, sources)
                        .map_or(sources[Source::Eg1Out as usize].0, |(v, _)| v);
                    let target = (led_amps(control_v) / LED_FULL_AMPS) as f32;
                    let [on, off] = c.cds_factors;
                    self.cds += (target - self.cds) * if target > self.cds { on } else { off };
                    let in_v = patched(MVCA_IN, sources).map_or(0.0, |(v, _)| v);
                    let out_v = (in_v * f64::from(self.cds)).clamp(-V_SWING, V_SWING);
                    sources[Source::Mvca as usize] = (out_v, R23);
                }
            }
        }
        let c40 = self.envelopes.c40;
        // EG 1's TO VCO on R1 1k and R2 2k
        let (freq_v, freq_ohms) =
            patched(FREQ_IN, sources).unwrap_or((-0.5 * self.envelopes.c38, R_EG1_VCO));
        let (total_ext_v, total_ext_ohms) =
            patched(TOTAL_EXT_IN, sources).unwrap_or((triangle_v, R144));
        // IC4's output swings to its rails
        let octaves = (fm_octaves(freq_v, freq_ohms, c.fm_eg1_share)
            + fm_octaves(total_ext_v, total_ext_ohms, c.fm_mg_share)
            + c.tune_octaves)
            .clamp(-IC4_MOST_OCTAVES, IC4_MOST_OCTAVES);
        // a core above half the rate is band limited to nothing audible: held there, its edges
        // stay at most two a sample
        let increments = [
            hz(self.cv, c.scale_octaves[0] + octaves) / self.fs,
            hz(self.cv, c.scale_octaves[1] + octaves + c.pitch_octaves) / self.fs,
        ]
        .map(|increment| increment.min(0.5));
        let [v1, v2] = (self.vcos).tick(&self.table, increments, c.waves, c.pw_from, white_v);
        // INITIAL GAIN adds its positive volts through D22, the sum held at EG 2's peak
        let gain_v = patched(INITIAL_GAIN_IN, sources)
            .map_or(c40, |(v, _)| (c40 + v.max(0.0)).clamp(0.0, EG2_PEAK_V));
        Lines {
            ic8: -R73 * (c.level_amps[0] * v1 + c.level_amps[1] * v2),
            cutoff: [HP_CUTOFF_IN, LP_CUTOFF_IN]
                .map(|input| patched(input, sources).map_or(c40, |(v, _)| v)),
            total_ext: total_ext_v,
            gain: gain_v,
        }
    }

    fn sample(&mut self) -> f32 {
        let lines = self.voice();
        // the CVs at `fs`, held over the oversampled frames
        let knobs = self.controls.filters;
        let controls = self.filters.controls(&knobs, lines.cutoff, lines.total_ext);
        let base_amps = BASE_PEAK_AMPS * lines.gain.max(0.0) / EG2_PEAK_V;
        let filters = &mut self.filters;
        let y = (self.vca).tick([lines.ic8], |[x]| {
            vca_v(filters.tick(x, controls, &knobs), base_amps)
        });
        (f64::from(y) / FULL_SCALE_V) as f32
    }
}

impl Module for Orrilo {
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
        // the machine's MG RATE LED hangs on IC15B, lit while the triangle rises
        let lamps = [self.trigger_lamp_left > 0, !self.mg.falling];
        for (indicator, lit) in block.indicators.iter_mut().zip(lamps) {
            *indicator = f32::from(u8::from(lit));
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
    use cleo_dsp::test_util::{RATES, alias_db};
    use cleo_module::{Event, Transport};
    use std::f64::consts::TAU;

    fn module(params: &[(usize, f32)], fs: f64) -> Orrilo {
        let mut state = OrriloState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        Orrilo::new(&state, fs)
    }

    fn press(module: &mut Orrilo, key: u8) {
        module.midi(Midi::NoteOn {
            channel: 0,
            key,
            velocity: 100,
        });
    }

    fn release(module: &mut Orrilo, key: u8) {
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
    fn the_highest_key_sounds_with_a_trigger_at_every_change_and_the_pitch_stays() {
        let mut module = module(&[], 48000.0);
        let strike = |module: &mut Orrilo, key: u8| {
            module.trigger = false;
            press(module, key);
            module.trigger
        };
        let lift = |module: &mut Orrilo, key: u8| {
            module.trigger = false;
            release(module, key);
            module.trigger
        };
        assert!(strike(&mut module, 60), "a key with none held triggers");
        assert!(
            strike(&mut module, 67),
            "a higher key takes over and triggers"
        );
        assert!(!strike(&mut module, 55), "a lower key changes nothing");
        assert_eq!(module.key, 67);
        assert!(lift(&mut module, 67), "the fall back triggers");
        assert_eq!(module.key, 60);
        assert!(!lift(&mut module, 55), "a key that does not sound");
        assert!(!lift(&mut module, 60), "the last key up");
        assert_eq!(
            (module.key, module.gate),
            (60, Gate::Down),
            "the pitch stays"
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
        let run = |module: &mut Orrilo, index: usize| {
            module.play_step(index);
            let (gate, trigger) = module.keyboard();
            for _ in 1..sixteenth {
                module.keyboard();
            }
            (gate, trigger)
        };
        assert_eq!(run(&mut module, 0), (true, true), "the first step triggers");
        assert_eq!(module.gate, Gate::Step(None), "held into the link");
        assert_eq!(
            run(&mut module, 1),
            (true, false),
            "the linked step is legato"
        );
        assert_eq!(module.gate, Gate::Down, "the linked step's gate falls");
        assert_eq!(
            run(&mut module, 2),
            (true, true),
            "a detached step triggers"
        );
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

    /// The keyboard's 37 contacts, each alone at +15 V, at node 1 loaded by `load_ohms`: from
    /// node 1 down to the pressed contact, each section's share into what hangs above it.
    fn ladder(load_ohms: f64) -> Vec<f64> {
        let parallel = |a: f64, b: f64| a * b / (a + b);
        (0..37)
            .map(|pressed| {
                let mut above = 403.0 + load_ohms;
                let mut share = load_ohms / above;
                for contact in (pressed..36).rev() {
                    let upper = contact + 1;
                    let node = if upper % 2 == 1 {
                        parallel(above, 61.9e3)
                    } else {
                        above
                    };
                    let series = if contact % 2 == 0 { 403.0 } else { 427.0 };
                    share *= node / (series + node);
                    above = series + node;
                }
                15.0 * share
            })
            .collect()
    }

    /// The ladder after IC4's R34, R35 with VR4 and R33 trimmed so C-2 to C-4 are each half the
    /// next, and VR3's offset (the adjustment procedure's 7-3).
    fn ladder_trimmed() -> Vec<f64> {
        let (r34, r35, r33) = (2.94e3, 4.27e3, 68e3);
        let keys = |vr4: f64| {
            let load = (r34 + r35) * (r33 + vr4) / (r34 + r35 + r33 + vr4);
            ladder(load)
                .iter()
                .map(|v| v * r35 / (r34 + r35))
                .collect::<Vec<_>>()
        };
        let miss = |vr4: f64| {
            let v = keys(vr4);
            (v[36] - 2.0 * v[24]) - (v[24] - 2.0 * v[12])
        };
        let (mut low, mut high) = (0.0, 100e3);
        for _ in 0..60 {
            let middle = f64::midpoint(low, high);
            if miss(middle) * miss(low) > 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        let v = keys(f64::midpoint(low, high));
        let offset = v[36] - 2.0 * v[24];
        v.iter().map(|x| x + offset).collect()
    }

    #[test]
    fn the_trimmed_law_is_within_1_6_cents_of_the_ladder() {
        let v = ladder_trimmed();
        assert!((v[36] - V_TOP).abs() < 0.005, "top C {}", v[36]);
        for (contact, &volts) in v.iter().enumerate() {
            let law = key_cv(48 + contact as u8) / key_cv(84) * v[36];
            let off = cents(volts, law);
            // the bottom C's 1.612 cents, the most
            assert!(off.abs() < 1.65, "contact {contact}: {off} cents");
        }
    }

    #[test]
    fn every_key_in_every_scale_sounds_at_its_octaves_from_a4() {
        // 32' to 4' and 16' to 2'
        let scales = [
            (VCO1_SCALE, [-2.0, -1.0, 0.0, 1.0]),
            (VCO2_SCALE, [-1.0, 0.0, 1.0, 2.0]),
        ];
        for (vco, (scale, positions)) in scales.into_iter().enumerate() {
            for (position, expected_octaves) in positions.into_iter().enumerate() {
                let controls = module(&[(scale, position as f32)], 48000.0).controls;
                let octaves = controls.scale_octaves[vco];
                assert_eq!(octaves, expected_octaves, "VCO {vco}, {position}");
                for key in 24..=108 {
                    let expected = 440.0 * ((f64::from(key) - 69.0) / 12.0 + octaves).exp2();
                    let off = cents(hz(key_cv(key), octaves), expected);
                    assert!(off.abs() < 0.01, "VCO {vco}, {position}, key {key}: {off}");
                }
            }
        }
    }

    #[test]
    fn pitch_and_the_fm_reach_their_octaves() {
        let near = |got: f64, expected: f64, what: &str| {
            assert!((got / expected - 1.0).abs() < 0.005, "{what}: {got}");
        };
        near(pitch_octaves(1.0), 1.121, "PITCH 1");
        near(-pitch_octaves(0.0), 1.121, "PITCH 0");
        near(1200.0 * pitch_octaves(0.75), 538.8, "PITCH 0.75");
        near(-1200.0 * pitch_octaves(0.25), 538.8, "PITCH 0.25");
        assert_eq!(pitch_octaves(0.5), 0.0);
        near(
            fm_octaves(1.0, 0.0, taper_a(1.0)),
            1.185,
            "the FM a volt at full",
        );
        near(fm_octaves(5.0, 0.0, taper_a(1.0)), 5.93, "the FM's +5 V");
        near(
            -fm_octaves(-5.0, R_EG1_VCO, taper_a(1.0)),
            5.848,
            "EG1/EXT's rest at 1",
        );
        near(
            -fm_octaves(-5.0, R_EG1_VCO, taper_a(0.5)),
            0.783,
            "EG1/EXT's rest at 0.5",
        );
    }

    #[test]
    fn master_tune_moves_both_vcos_by_its_octaves_and_not_the_filters() {
        // the model's cents at 0, 0.25, 0.5, 0.75, 1
        let model = [-213.338_326, -106.469_533, 0.0, 106.469_533, 213.338_326];
        for (i, expected) in model.into_iter().enumerate() {
            let p = i as f64 / 4.0;
            let got = 1200.0 * tune_octaves(p);
            assert!((got - expected).abs() < 0.01, "at {p}: {got} cents");
        }
        assert_eq!(tune_octaves(0.5), 0.0);
        for p in [0.05, 0.1, 0.2, 0.3, 0.4, 0.45] {
            let sum = tune_octaves(p) + tune_octaves(1.0 - p);
            assert!(sum.abs() < 1e-15, "odd about 0.5 at {p}: {sum}");
        }
        // one sample on at once: the cores' increments and the filters' pin 1
        let fs = 48000.0;
        let tick = |p: f32| {
            let mut module = module(&[(MASTER_TUNE, p), (FM_MG, 0.6), (HP + 3, 0.6)], fs);
            press(&mut module, 69);
            for _ in 0..1000 {
                module.voice();
            }
            let before = module.vcos.phases;
            let lines = module.voice();
            let increments: [f64; 2] = std::array::from_fn(|vco| {
                let d = (before[vco] - module.vcos.phases[vco]).rem_euclid(1.0);
                d.min(1.0 - d)
            });
            let knobs = module.controls.filters;
            let pin1 = [0, 1].map(|i| knobs[i].pin1_v(lines.cutoff[i], lines.total_ext));
            (increments, pin1)
        };
        let (centre, centre_pin1) = tick(0.5);
        for p in [0.0, 0.25, 0.75, 1.0] {
            let (moved, pin1) = tick(p);
            for vco in 0..2 {
                let off =
                    1200.0 * (moved[vco] / centre[vco]).log2() - 1200.0 * tune_octaves(p.into());
                assert!(off.abs() < 0.01, "VCO {}, at {p}: {off} cents", vco + 1);
            }
            assert_eq!(pin1, centre_pin1, "the filters at {p}");
        }
    }

    #[test]
    fn the_mg_t_ext_depths_reach_the_table() {
        let near = |got: f64, expected: f64, what: &str| {
            assert!((got / expected - 1.0).abs() < 0.005, "{what}: {got}");
        };
        // the VCOs' and a filter's at CUTOFF 0.5, at the triangle's peaks
        let vco = [0.135, 0.421, 1.024, 3.137];
        let filter = [0.219, 0.689, 1.687, 5.130];
        let node_octaves = |v: f64, share: f64| {
            K35_PARTS
                .control_node(summer(0.5, (0.0, 0.0), (v, share)))
                .0
                / (25.7e-3 * LN_2)
        };
        for (i, (vco, filter)) in vco.into_iter().zip(filter).enumerate() {
            let p = (i + 1) as f64 / 4.0;
            let share = taper_a(p);
            near(
                fm_octaves(MG_PEAK_V, R144, share),
                vco,
                &format!("VCOs at {p}"),
            );
            near(
                -fm_octaves(-MG_PEAK_V, R144, share),
                vco,
                &format!("VCOs low at {p}"),
            );
            let mid = node_octaves(0.0, share);
            near(
                node_octaves(MG_PEAK_V, share) - mid,
                filter,
                &format!("filter at {p}"),
            );
            near(
                mid - node_octaves(-MG_PEAK_V, share),
                filter,
                &format!("filter low at {p}"),
            );
        }
    }

    #[test]
    fn every_knob_is_continuous() {
        let fs = 48000.0;
        let knobs = (0..PARAMS).filter(|&i| {
            (i != CONTROL_WHEEL) && matches!(ORRILO.params[i].steps, Steps::Continuous)
        });
        for index in knobs {
            for p in [0.1, 0.5, 0.9] {
                let at = |p: f32| module(&[(index, p)], fs).controls;
                assert!(at(p) != at(p + 1e-4), "{} at {p}", ORRILO.params[index].id);
            }
        }
    }

    #[test]
    fn only_master_tune_is_a_module_control() {
        let state = OrriloState::default();
        assert_eq!(
            state.module_controls(),
            ["master-tune"],
            "no preset holds it"
        );
        assert_eq!(state.params[MASTER_TUNE], 0.5);
    }

    /// The glided CV a sample, for `seconds`.
    fn glide(module: &mut Orrilo, seconds: f64) -> Vec<f64> {
        (0..(seconds * module.fs) as usize)
            .map(|_| {
                module.voice();
                module.cv
            })
            .collect()
    }

    /// The time from the first level to `1 / e` of the way left to `asymptote`, the steps between
    /// samples taken as exponential.
    fn tau_s(levels: &[f64], asymptote: f64, fs: f64) -> f64 {
        let level = asymptote + (levels[0] - asymptote) / std::f64::consts::E;
        let n = (levels.iter())
            .position(|&x| (x - level) * (levels[0] - level) <= 0.0)
            .unwrap();
        let ratio = (asymptote - levels[n]) / (asymptote - levels[n - 1]);
        let rest = ((asymptote - level) / (asymptote - levels[n - 1])).ln() / ratio.ln();
        ((n - 1) as f64 + rest) / fs
    }

    #[test]
    fn portamento_charges_c6_on_its_time_constant_and_holds_with_no_key() {
        for fs in RATES {
            for (p, expected) in [(0.0, 0.2156e-3), (0.5, 66.22e-3), (1.0, 440.2e-3)] {
                let mut module = module(&[(PORTAMENTO, p)], fs);
                press(&mut module, 48);
                module.cv = key_cv(48);
                press(&mut module, 60);
                let mut levels = vec![module.cv];
                levels.extend(glide(&mut module, 1.5 * expected + 0.001));
                let got = tau_s(&levels, key_cv(60), fs);
                assert!((got / expected - 1.0).abs() < 0.01, "{fs} Hz, {p}: {got}");
            }
            // with no key down C6 holds, and the next key glides from it
            let mut synth = module(&[(PORTAMENTO, 0.5)], fs);
            press(&mut synth, 48);
            glide(&mut synth, 0.3);
            press(&mut synth, 72);
            glide(&mut synth, 0.05);
            release(&mut synth, 72);
            release(&mut synth, 48);
            let left = synth.cv;
            let after = glide(&mut synth, 0.5);
            assert_eq!(after, vec![left; after.len()], "{fs} Hz: moved");
            press(&mut synth, 36);
            let next = glide(&mut synth, 0.001);
            assert!(
                (next[0] < left) && (next[0] > key_cv(36)),
                "{fs} Hz: {}",
                next[0]
            );
        }
    }

    /// IC8's output, `key` held, after the residuals' first 4096 samples.
    fn mixer(params: &[(usize, f32)], key: u8, len: usize, fs: f64) -> Vec<f32> {
        let mut module = module(params, fs);
        press(&mut module, key);
        (0..4096 + len)
            .map(|_| module.voice().ic8 as f32)
            .skip(4096)
            .collect()
    }

    #[test]
    fn each_wave_aliases_at_most_80_db_down_from_midi_36_to_96() {
        let off = (VCO1_LEVEL, 0.0);
        let on = (VCO2_LEVEL, 1.0);
        let cases: [(&str, Vec<(usize, f32)>); 8] = [
            ("VCO 1 triangle", vec![(VCO1_WAVEFORM, 0.0)]),
            ("VCO 1 saw", vec![(VCO1_WAVEFORM, 1.0)]),
            ("VCO 1 pulse PW 0", vec![(VCO1_WAVEFORM, 2.0)]),
            (
                "VCO 1 pulse PW 0.7",
                vec![(VCO1_WAVEFORM, 2.0), (VCO1_PW, 0.7)],
            ),
            ("VCO 2 saw", vec![off, on, (VCO2_WAVEFORM, 0.0)]),
            ("VCO 2 square", vec![off, on, (VCO2_WAVEFORM, 1.0)]),
            ("VCO 2 narrow", vec![off, on, (VCO2_WAVEFORM, 2.0)]),
            (
                "VCO 2 narrow at 2'",
                vec![off, on, (VCO2_WAVEFORM, 2.0), (VCO2_SCALE, 3.0)],
            ),
        ];
        for fs in RATES {
            for (name, params) in &cases {
                let octaves = if params.contains(&(VCO2_SCALE, 3.0)) {
                    2.0
                } else {
                    0.0
                };
                for key in [36, 48, 60, 69, 72, 84, 96] {
                    let hz = 440.0 * ((f64::from(key) - 69.0) / 12.0 + octaves).exp2();
                    let y = mixer(params, key, 1 << 16, fs);
                    let alias = alias_db(&y, hz, fs);
                    assert!(alias <= -80.0, "{fs} Hz, {name}, key {key}: {alias}");
                }
            }
        }
    }

    /// `waves` alone at `hz` each, after the residuals' first 4096 samples.
    fn vcos(hz: [f64; 2], waves: [usize; 2], pw_from: f64, len: usize, fs: f64) -> Vec<[f64; 2]> {
        let table = BlepTable::new();
        let mut vcos = Vcos {
            phases: [0.0; 2],
            edges: [BlepEdges::new(), BlepEdges::new()],
        };
        let mut white = WhiteNoise {
            uniform: Noise::new(NOISE_SEED),
        };
        (0..4096 + len)
            .map(|_| vcos.tick(&table, hz.map(|f| f / fs), waves, pw_from, white.tick()))
            .skip(4096)
            .collect()
    }

    #[test]
    fn the_pulses_are_high_for_their_shares() {
        for fs in RATES {
            // whole periods of 300 Hz at every rate, so the mean is the share
            let len = (100.0 * fs / 300.0) as usize;
            let share = |vco: usize, wave: usize, pw_from: f64| {
                let y = vcos([300.0; 2], [wave, wave], pw_from, len, fs);
                let mean = y.iter().map(|v| v[vco]).sum::<f64>() / len as f64;
                100.0 * (0.5 + mean / (2.0 * PULSE_V[vco]))
            };
            for (p, expected) in [(0.0, 50.04), (0.5, 74.7), (0.9, 94.3)] {
                let got = share(0, PULSE, high_from(pw_v(p)));
                assert!(
                    (got / expected - 1.0).abs() < 0.001,
                    "{fs} Hz, PW {p}: {got}"
                );
            }
            let low = 100.0 - share(1, NARROW, 0.5);
            assert!((low / 11.8 - 1.0).abs() < 0.001, "{fs} Hz, narrow: {low}");
            let square = share(1, 1, 0.5);
            assert!((square - 50.0).abs() < 1e-3, "{fs} Hz, square: {square}");
        }
    }

    /// The level of `hz` in `signal`, which holds whole periods of it.
    fn line(signal: &[f64], hz: f64, fs: f64) -> f64 {
        let (re, im) = (signal.iter().enumerate()).fold((0.0, 0.0), |(re, im), (i, &x)| {
            let (sin, cos) = (TAU * hz * i as f64 / fs).sin_cos();
            (re + x * cos, im - x * sin)
        });
        2.0 * re.hypot(im) / signal.len() as f64
    }

    #[test]
    fn the_ring_of_two_squares_holds_their_difference_and_sum_and_neither_fundamental() {
        for fs in RATES {
            // 3 and 5 times 50 Hz: the product holds only even multiples of 50 Hz
            let y: Vec<f64> = vcos([150.0, 250.0], [PULSE, RING], 0.5, fs as usize, fs)
                .iter()
                .map(|v| v[1])
                .collect();
            let difference = line(&y, 100.0, fs);
            for (hz, expected_db) in [(400.0, -0.98), (200.0, -8.55)] {
                let got = db(line(&y, hz, fs) / difference);
                assert!((got - expected_db).abs() < 0.05, "{fs} Hz, {hz} Hz: {got}");
            }
            for hz in [150.0, 250.0] {
                let got = db(line(&y, hz, fs) / difference);
                assert!(got < -120.0, "{fs} Hz, {hz} Hz: {got}");
            }
        }
    }

    #[test]
    fn the_ring_of_one_pitch_cancels_edges_at_once() {
        // both cores wrap together: two flips at once, no step
        let fs = 48000.0;
        let y = vcos([440.0; 2], [PULSE, RING], 0.5, 4096, fs);
        let peak = y
            .iter()
            .fold(0.0f64, |a, v| a.max((v[1] - XOR_LOW_V).abs()));
        assert!(peak < 1e-6, "{peak}");
    }

    #[test]
    fn the_levels_give_their_currents() {
        let fs: f64 = 48000.0;
        let len = (100.0 * fs / 220.0).round() as usize;
        let pw_from = high_from(pw_v(0.0));
        let cases = [
            ("VCO 1 triangle", 0, TRIANGLE, 23.3, 7.5),
            ("VCO 1 saw", 0, SAW1, 27.3, 6.8),
            ("VCO 1 square", 0, PULSE, 17.9, 7.6),
            ("VCO 2 saw", 1, SAW2, 81.5, 20.2),
            ("VCO 2 narrow", 1, NARROW, 70.7, 19.4),
            ("ring", 1, RING, 14.2, 6.0),
        ];
        for (name, vco, wave, pp_ua, rms_ua) in cases {
            let y = vcos([330.0, 220.0], [wave, wave], pw_from, len, fs);
            let amps = level_amps(SOURCE_OHMS[vco][wave], 1.0);
            let i: Vec<f64> = y.iter().map(|v| 1e6 * amps * v[vco]).collect();
            let mean = i.iter().sum::<f64>() / len as f64;
            let rms = (i.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / len as f64).sqrt();
            let (low, high) =
                (i.iter()).fold((f64::MAX, f64::MIN), |(l, h), &x| (l.min(x), h.max(x)));
            assert!((rms / rms_ua - 1.0).abs() < 0.01, "{name} rms: {rms}");
            assert!(
                ((high - low) / pp_ua - 1.0).abs() < 0.01,
                "{name} pp: {}",
                high - low
            );
        }
        let y = vcos([220.0; 2], [3, 0], 0.5, 1 << 18, fs);
        let rms = 1e6
            * level_amps(R37, 1.0)
            * (y.iter().map(|v| v[0] * v[0]).sum::<f64>() / y.len() as f64).sqrt();
        assert!((rms / 8.2 - 1.0).abs() < 0.01, "noise rms: {rms}");
        for (p, expected) in [(0.75, -9.8), (0.5, -17.5), (0.25, -27.4)] {
            let got = db(level_amps(R_FOLLOW, p) / level_amps(R_FOLLOW, 1.0));
            assert!((got - expected).abs() < 0.1, "LEVEL {p}: {got}");
        }
    }

    /// The controls and the envelopes at rest for `params`.
    fn envelopes(params: &[(usize, f32)], fs: f64) -> (Controls, Envelopes) {
        (module(params, fs).controls, Envelopes::REST)
    }

    /// The samples from the first tick until `done` holds, the first tick triggered and every
    /// tick with `gate`.
    fn ticks_until(
        c: &Controls,
        envelopes: &mut Envelopes,
        gate: bool,
        done: impl Fn(&Envelopes) -> bool,
    ) -> usize {
        let mut trigger = true;
        let mut n = 0;
        while !done(envelopes) {
            let line = (gate, std::mem::take(&mut trigger));
            envelopes.tick(c, line, line);
            n += 1;
        }
        n
    }

    /// `level` before the first tick and after each of `len` ticks with `gate` and no trigger.
    fn levels(
        c: &Controls,
        envelopes: &mut Envelopes,
        gate: bool,
        len: usize,
        level: fn(&Envelopes) -> f64,
    ) -> Vec<f64> {
        let mut out = vec![level(envelopes)];
        for _ in 0..len {
            envelopes.tick(c, (gate, false), (gate, false));
            out.push(level(envelopes));
        }
        out
    }

    #[test]
    fn eg_2_peaks_at_5_07_v_and_sustains_up_to_4_96_v() {
        assert!((EG2_PEAK_V - 5.07).abs() < 0.005, "{EG2_PEAK_V}");
        for (p, expected) in [(0.0, 0.0), (0.5, 2.48), (1.0, 4.96)] {
            let got = sustain(p).0;
            assert!((got - expected).abs() < 0.005, "SUSTAIN {p}: {got}");
        }
        let (c, mut envelopes) = envelopes(&[(EG2_DECAY, 0.0)], 48000.0);
        ticks_until(&c, &mut envelopes, true, |e| e.c40 >= EG2_PEAK_V);
        assert!(!envelopes.attacking);
        assert_eq!(envelopes.c40, EG2_PEAK_V, "the attack ends at the peak");
        let settled = levels(&c, &mut envelopes, true, 48000, |e| e.c40);
        let last = settled[settled.len() - 1];
        assert!((last - sustain(1.0).0).abs() < 1e-6, "{last}");
    }

    #[test]
    fn the_envelopes_take_their_times() {
        // the design's table, to the model's precision
        let near = |got: f64, expected: f64, what: &str| {
            assert!((got / expected - 1.0).abs() < 0.01, "{what}: {got}");
        };
        for fs in RATES {
            let rows = [
                (
                    0.0,
                    [3.334e-3, 28.26e-3, 2.04e-3, 3.789e-3, 0.0, 0.99e-3, 3.19e-3],
                ),
                (0.5, [1.734, 1.048, 1.022, 2.312, 1.551, 0.991, 0.9932]),
                (1.0, [11.54, 6.828, 6.802, 16.95, 10.31, 6.601, 6.603]),
            ];
            for (p, [attack2, decay, release2, hold, delay, attack1, release1]) in rows {
                let params: Vec<(usize, f32)> = [
                    EG1_DELAY,
                    EG1_ATTACK,
                    EG1_RELEASE,
                    EG2_HOLD,
                    EG2_ATTACK,
                    EG2_DECAY,
                    EG2_RELEASE,
                ]
                .map(|index| (index, p))
                .into_iter()
                .chain([(EG2_SUSTAIN, 0.5)])
                .collect();
                let (c, rest) = envelopes(&params, fs);
                let what = |name: &str| format!("{fs} Hz, {p}: {name}");

                let mut e = rest;
                let n = ticks_until(&c, &mut e, true, |e| e.c40 >= EG2_PEAK_V);
                near(n as f64 / fs, attack2, &what("EG 2 attack"));
                let len = (1.5 * decay * fs) as usize;
                let to_sustain = levels(&c, &mut e, true, len, |e| e.c40);
                near(tau_s(&to_sustain, c.sustain_v, fs), decay, &what("decay"));

                e = Envelopes { c40: 4.0, ..rest };
                let len = (1.5 * release2 * fs) as usize;
                let falling = levels(&c, &mut e, false, len, |e| e.c40);
                near(tau_s(&falling, 0.0, fs), release2, &what("EG 2 release"));

                e = rest;
                e.tick(&c, (true, true), (true, true));
                let n = ticks_until(&c, &mut e, false, |e| e.c42 >= SCHMITT_V);
                near(n as f64 / fs, hold, &what("hold"));

                e = rest;
                let n = ticks_until(&c, &mut e, true, |e| e.c38 < EG1_REST_V) - 1;
                if delay == 0.0 {
                    assert_eq!(n, 0, "{}", what("delay"));
                } else {
                    near(n as f64 / fs, delay, &what("delay"));
                }
                e = Envelopes {
                    c39: V_RAIL,
                    ..rest
                };
                let len = (1.5 * attack1 * fs) as usize;
                let falling = levels(&c, &mut e, true, len, |e| e.c38);
                near(tau_s(&falling, 0.0, fs), attack1, &what("EG 1 attack"));
                e = Envelopes { c38: 0.0, ..rest };
                let len = (1.5 * release1 * fs) as usize;
                let rising = levels(&c, &mut e, false, len, |e| e.c38);
                near(
                    tau_s(&rising, EG1_REST_V, fs),
                    release1,
                    &what("EG 1 release"),
                );
            }
        }
    }

    #[test]
    fn a_trigger_mid_release_restarts_the_attack_from_where_c40_stands() {
        let (c, rest) = envelopes(&[(EG2_RELEASE, 0.5)], 48000.0);
        let mut e = Envelopes {
            c40: EG2_PEAK_V,
            ..rest
        };
        levels(&c, &mut e, false, 14400, |e| e.c40);
        let before = e.c40;
        assert!((before > 0.5) && (before < 4.0), "{before}");
        e.tick(&c, (true, true), (true, true));
        assert_eq!(
            e.c40,
            before + (EG2_TARGET_V - before) * c.eg2_attack_factor
        );
    }

    #[test]
    fn each_trigger_restarts_eg_1s_delay_and_c38_releases_during_it() {
        let fs = 48000.0;
        let p = 0.2;
        let (c, rest) = envelopes(&[(EG1_DELAY, p)], fs);
        let mut e = rest;
        e.tick(&c, (true, true), (true, true));
        let fallen = levels(
            &c,
            &mut e,
            true,
            (delay_s(f64::from(p)) * fs) as usize + 960,
            |e| e.c38,
        );
        assert!(fallen[fallen.len() - 1] < 0.1, "{:?}", fallen.last());
        // a second trigger, the gate still up: C38 rises through RELEASE until the delay ends
        e.tick(&c, (true, true), (true, true));
        let mut n = 1;
        let mut last = e.c38;
        loop {
            e.tick(&c, (true, false), (true, false));
            if e.c38 < last {
                break;
            }
            (last, n) = (e.c38, n + 1);
        }
        assert!(last > 9.9, "released to {last}");
        let got = f64::from(n) / fs;
        let expected = delay_s(f64::from(p));
        assert!(
            (got / expected - 1.0).abs() < 0.01,
            "{got} against {expected}"
        );
    }

    #[test]
    fn eg_1_at_rest_lowers_both_vcos_5_85_octaves_at_full() {
        let fs = 48000.0;
        let mut module = module(&[(FM_EG1, 1.0), (EG1_DELAY, 1.0)], fs);
        press(&mut module, START_KEY);
        module.voice();
        let octaves = (module.vcos.phases[0] * fs / hz(key_cv(START_KEY), 0.0)).log2();
        assert!((octaves / -5.85 - 1.0).abs() < 0.005, "{octaves}");
    }

    #[test]
    fn the_vcas_small_signal_gain_follows_eg_2() {
        for (share, expected) in [(1.0, 4.48), (0.5, 2.43), (0.25, 1.27)] {
            let base = BASE_PEAK_AMPS * share;
            let got = (vca_v(1e-3, base) - vca_v(-1e-3, base)).abs() / 2e-3;
            assert!(
                (got / expected - 1.0).abs() < 0.01,
                "EG 2 at {share}: {got}"
            );
        }
    }

    /// `input` through the VCA at 8 × `fs` with EG 2 at its peak, after its first 4096 samples.
    fn through_vca(input: impl Iterator<Item = f64>, fs: f64) -> Vec<f64> {
        let mut vca = Oversampled::<1>::times(OVERSAMPLE_LOG2, fs);
        input
            .map(|x| f64::from(vca.tick([x], |[x]| vca_v(x, BASE_PEAK_AMPS))))
            .skip(4096)
            .collect()
    }

    #[test]
    fn the_vcas_second_harmonic_grows_with_the_drive() {
        for fs in RATES {
            for (amplitude, expected_db) in [(0.16, -28.7), (0.32, -22.8), (0.64, -17.0)] {
                let sine = (0..4096 + fs as usize)
                    .map(|i| amplitude * (TAU * 220.0 * i as f64 / fs).sin());
                let y = through_vca(sine, fs);
                let got = db(line(&y, 440.0, fs) / line(&y, 220.0, fs));
                assert!(
                    (got - expected_db).abs() < 0.5,
                    "{fs} Hz, {amplitude} V: {got}"
                );
            }
        }
    }

    #[test]
    fn the_vca_is_shut_with_eg_2_at_0() {
        for i in -300..=300 {
            assert_eq!(vca_v(f64::from(i) / 100.0, 0.0), 0.0);
        }
    }

    #[test]
    fn the_vca_aliases_at_most_80_db_down() {
        // VCO 2's saw at MIDI 96, 0.5 Vpp behind C32
        let hz = 440.0 * (27.0_f64 / 12.0).exp2();
        for fs in RATES {
            let saw = vcos([hz; 2], [SAW1, SAW2], 0.5, 4096 + (1 << 16), fs);
            let y = through_vca(saw.iter().map(|v| 0.25 * v[1] / SAW_PEAK_V), fs);
            let y: Vec<f32> = y.iter().map(|&v| v as f32).collect();
            let alias = alias_db(&y, hz, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    #[test]
    fn every_control_jumping_end_to_end_stays_finite_and_under_24_dbfs() {
        // one render a rate: every 0.125 s all controls jump at once to the next of four end
        // patterns (all at their minimum, all at their maximum, the odd ones at their maximum,
        // the even ones), twice over, under key 0 held and key 127 coming and going
        let all: [fn(usize) -> bool; 4] = [|_| false, |_| true, |i| i % 2 == 1, |i| i % 2 == 0];
        let jump = |pick: fn(usize) -> bool| -> Vec<(usize, EventKind)> {
            (0..PARAMS)
                .map(|i| {
                    let desc = &ORRILO.params[i];
                    let value = if pick(i) { desc.max } else { desc.min };
                    let index = u16::try_from(i).unwrap();
                    (0, EventKind::Param { index, value })
                })
                .collect()
        };
        // at 8 × 44100 and 48000 Hz Newton stalls at PEAK 1 with CUTOFF at the top, as the
        // model's does: checked only where neither this pattern nor the last stalls
        let stalls = |pick: fn(usize) -> bool, first: usize| pick(first) && pick(first + 1);
        for fs in RATES {
            let mut module = module(&[], fs);
            let len = (0.125 * fs) as usize;
            let mut last = all[0];
            for (segment, pick) in all.into_iter().cycle().take(8).enumerate() {
                let mut events = jump(pick);
                if segment == 0 {
                    events.push((0, note(0, 100)));
                }
                let key = if segment % 2 == 0 {
                    note(127, 100)
                } else {
                    note_off(127)
                };
                events.push((len / 2, key));
                let unconverged = module.filters.chips.each_ref().map(Korg35::unconverged);
                let y = process(&mut module, len, BLOCK, &events);
                let peak = y.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
                assert!(
                    peak.is_finite() && (peak < 15.85),
                    "{fs} Hz, segment {segment}: {peak}"
                );
                for ((chip, first), before) in
                    module.filters.chips.iter().zip([HP, LP]).zip(unconverged)
                {
                    if (fs >= 96000.0) || !(stalls(pick, first) || stalls(last, first)) {
                        let more = chip.unconverged() - before;
                        assert_eq!(more, 0, "{fs} Hz, segment {segment}, control {first}");
                    }
                }
                last = pick;
            }
        }
    }

    #[test]
    fn ic12_gives_pin_1_its_volts() {
        for (cutoff, expected) in [(0.0, -3.746_742), (0.5, 2.029_658), (1.0, 7.802_516)] {
            let got = summer(cutoff, (0.0, 0.0), (0.0, 0.0));
            assert!((got - expected).abs() < 1e-3, "CUTOFF {cutoff}: {got} V");
        }
    }

    #[test]
    fn a_loud_sine_through_the_open_filters_bends_in_the_diodes_odd_harmonics() {
        // the 2nd and the 3rd harmonic in dB re the fundamental, at the high pass and then the
        // low pass, for a sine of 1, 2 and 4 V at IC8
        let list = [
            (1.0, [-64.2, -37.3], [-56.6, -30.0]),
            (2.0, [-59.7, -23.9], [-53.8, -18.8]),
            (4.0, [-57.1, -16.5], [-53.9, -13.4]),
        ];
        let hz = 220.0;
        for fs in RATES {
            let rate = 8.0 * fs;
            let open = |cutoff| K35_PARTS.control(rate, summer(cutoff, (0.0, 0.0), (0.0, 0.0)));
            let (hp_control, lp_control) = (open(0.0), open(1.0));
            for (amplitude, hp_db, lp_db) in list {
                let mut high_pass = Korg35::new(K35_PARTS, rate, None, hp_control, 0.0);
                let mut low_pass = Korg35::new(K35_PARTS, rate, None, lp_control, 0.0);
                // 0.3 s each half, 66 whole periods
                let len = (0.6 * rate) as usize;
                let (hp, lp): (Vec<f64>, Vec<f64>) = (0..len)
                    .map(|i| {
                        let x = amplitude * (TAU * hz * i as f64 / rate).sin();
                        let h = high_pass.tick(0.0, HP_IN * x, hp_control, 0.0);
                        (h, low_pass.tick(LP_IN * h, 0.0, lp_control, 0.0))
                    })
                    .skip(len / 2)
                    .unzip();
                for (name, y, expected) in [("high", hp, hp_db), ("low", lp, lp_db)] {
                    let fundamental = line(&y, hz, rate);
                    for (k, expected) in [2.0, 3.0].into_iter().zip(expected) {
                        let got = db(line(&y, k * hz, rate) / fundamental);
                        assert!(
                            (got - expected).abs() < 0.5,
                            "{fs} Hz, {amplitude} V, {name} pass, harmonic {k}: {got} dB"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn signal_out_gives_0_434_v_rms_for_vco_1s_saw_through_the_open_filters() {
        // the level as rms: the peak to peak hangs on the decimator's ringing at the saw's reset
        for fs in RATES {
            let mut module = module(&[], fs);
            let len = (0.7 * fs) as usize;
            let y = process(&mut module, len, BLOCK, &[(0, note(48, 100))]);
            let window = &y[(0.2 * fs) as usize..];
            let count = window.len() as f64;
            let mean = window.iter().map(|&x| f64::from(x)).sum::<f64>() / count;
            let square: f64 = window.iter().map(|&x| (f64::from(x) - mean).powi(2)).sum();
            let rms = (square / count).sqrt() * FULL_SCALE_V;
            assert!((rms / 0.433_864 - 1.0).abs() < 0.01, "{fs} Hz: {rms} V");
        }
    }

    #[test]
    fn vco_2s_saw_at_midi_96_through_both_filters_aliases_at_most_80_db_down() {
        let hz = 440.0 * (27.0_f64 / 12.0).exp2();
        for fs in RATES {
            let params = [
                (VCO1_LEVEL, 0.0),
                (VCO2_LEVEL, 1.0),
                (LP, 0.95),
                (LP + 1, 0.6),
            ];
            let mut module = module(&params, fs);
            let skip = 8192;
            let y = process(&mut module, skip + (1 << 16), BLOCK, &[(0, note(96, 100))]);
            let alias = alias_db(&y[skip..], hz, fs);
            assert!(alias <= -80.0, "{fs} Hz: {alias}");
        }
    }

    /// A take's parameters and events.
    type Take = (Vec<(usize, f32)>, Vec<(usize, EventKind)>);

    /// Three takes on the normals, each at 48000 Hz for 1.5 s: EG 1 into FREQ, the filters on
    /// EG 2 with hold and delay, and a legato line with every envelope slow.
    fn normals_takes() -> [Take; 3] {
        let at = |s: f64| (s * 48000.0) as usize;
        let phrase = vec![
            (at(0.0), note(48, 100)),
            (at(0.35), note_off(48)),
            (at(0.5), note(55, 100)),
            (at(0.85), note_off(55)),
            (at(1.0), note(63, 100)),
            (at(1.3), note_off(63)),
        ];
        let legato = vec![
            (at(0.0), note(48, 100)),
            (at(0.4), note(60, 100)),
            (at(0.5), note_off(48)),
            (at(0.8), note(55, 100)),
            (at(0.9), note_off(60)),
            (at(1.2), note_off(55)),
        ];
        [
            (
                vec![
                    (FM_EG1, 0.35),
                    (EG1_ATTACK, 0.55),
                    (EG1_RELEASE, 0.5),
                    (EG2_SUSTAIN, 0.8),
                ],
                phrase.clone(),
            ),
            (
                vec![
                    (VCO1_SCALE, 0.0),
                    (VCO2_WAVEFORM, 1.0),
                    (VCO2_SCALE, 0.0),
                    (VCO1_LEVEL, 0.8),
                    (VCO2_LEVEL, 0.6),
                    (EG2_DECAY, 0.35),
                    (EG2_SUSTAIN, 0.3),
                    (EG2_RELEASE, 0.2),
                    (EG2_HOLD, 0.6),
                    (EG1_DELAY, 0.6),
                    (FM_EG1, 0.3),
                    (HP, 0.15),
                    (HP + 1, 0.5),
                    (HP + 2, 0.4),
                    (LP, 0.3),
                    (LP + 1, 0.6),
                    (LP + 2, 0.5),
                ],
                phrase,
            ),
            (
                vec![
                    (EG2_ATTACK, 0.4),
                    (EG2_DECAY, 0.5),
                    (EG2_SUSTAIN, 0.3),
                    (PORTAMENTO, 0.6),
                    (FM_EG1, 0.2),
                    (EG1_ATTACK, 0.3),
                    (LP, 0.5),
                    (LP + 2, 0.7),
                ],
                legato,
            ),
        ]
    }

    /// FNV-1a over the samples' bits.
    fn hash(y: &[f32]) -> u64 {
        y.iter().fold(0xcbf2_9ce4_8422_2325, |h, x| {
            (h ^ u64::from(x.to_bits())).wrapping_mul(0x0100_0000_01b3)
        })
    }

    #[test]
    fn every_input_at_its_normal_renders_as_before_the_patch_panel() {
        // the hashes of these takes rendered before the patch panel existed
        let before: [u64; 3] = [
            0x5687_bd1e_ec92_c922,
            0x1b60_187c_b5cc_279b,
            0x0c6c_3912_ef61_5b56,
        ];
        for ((params, events), expected) in normals_takes().into_iter().zip(before) {
            let mut module = module(&params, 48000.0);
            let y = process(&mut module, 72000, BLOCK, &events);
            assert_eq!(hash(&y), expected);
        }
    }

    /// The selector value that patches `source` into `input`.
    fn patch(input: usize, source: Source) -> (usize, f32) {
        let value = (1..=SOURCES.len())
            .find(|&value| chosen(input, value as f32) == Some(source))
            .expect("the input takes the source");
        (PATCH + input, value as f32)
    }

    fn source(module: &Orrilo, source: Source) -> f64 {
        module.sources[source as usize].0
    }

    fn mg_rate_hz(frequency: f64, waveform: f64) -> f64 {
        let [fall, rise] = mg_slopes(frequency, waveform);
        1.0 / (2.0 * MG_PEAK_V / fall + 2.0 * MG_PEAK_V / rise)
    }

    /// The MG's triangle and rectangle over `len` samples.
    fn mg(frequency: f64, waveform: f64, len: usize, fs: f64) -> Vec<[f64; 2]> {
        let table = BlepTable::new();
        let steps = mg_slopes(frequency, waveform).map(|slope| slope / fs);
        let mut mg = Mg::START;
        (0..len).map(|_| mg.tick(&table, steps)).collect()
    }

    #[test]
    fn the_mgs_rate_is_linear_in_frequency_and_the_simulation_keeps_it() {
        let list = [
            (0.0, 0.0938),
            (0.25, 5.065),
            (0.5, 10.019),
            (0.75, 14.983),
            (1.0, 19.989),
        ];
        for (frequency, expected) in list {
            let rate = mg_rate_hz(frequency, 0.5);
            assert!(
                (rate / expected - 1.0).abs() < 0.005,
                "{frequency}: {rate} Hz"
            );
            for fs in RATES {
                // the rectangle's first two rises, a period apart, between samples linearly
                let y = mg(frequency, 0.5, (1.6 * fs / rate) as usize, fs);
                let half = RECTANGLE_V / 2.0;
                let rises: Vec<f64> = (1..y.len())
                    .filter(|&i| (y[i - 1][1] < half) && (y[i][1] >= half))
                    .map(|i| i as f64 - (y[i][1] - half) / (y[i][1] - y[i - 1][1]))
                    .collect();
                let period_s = (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f64 / fs;
                let simulated = 1.0 / period_s;
                assert!(
                    (simulated / rate - 1.0).abs() < 0.001,
                    "{fs} Hz, FREQUENCY {frequency}: {simulated} Hz"
                );
            }
        }
    }

    #[test]
    fn waveform_shares_the_period_and_the_mgs_levels_hold() {
        // WAVEFORM at FREQUENCY 0.5: the rise and the fall in ms, the rectangle's high share
        let list = [
            (0.0, 1.38, 98.44, 0.9862),
            (0.25, 25.64, 74.17, 0.7431),
            (0.5, 49.91, 49.91, 0.5),
            (0.75, 74.17, 25.64, 0.2569),
            (1.0, 98.44, 1.38, 0.0138),
        ];
        for (waveform, rise_ms, fall_ms, high) in list {
            let [fall, rise] = mg_slopes(0.5, waveform);
            let close = |got: f64, expected: f64| (got / expected - 1.0).abs() < 0.005;
            assert!(
                close(2e3 * MG_PEAK_V / rise, rise_ms),
                "WAVEFORM {waveform}: rise"
            );
            assert!(
                close(2e3 * MG_PEAK_V / fall, fall_ms),
                "WAVEFORM {waveform}: fall"
            );
            assert!(
                close(rise / (rise + fall), high),
                "WAVEFORM {waveform}: high"
            );
        }
        assert!((MG_PEAK_V / 2.70 - 1.0).abs() < 0.005, "{MG_PEAK_V} V");
        assert!((RECTANGLE_V / 4.98 - 1.0).abs() < 0.005, "{RECTANGLE_V} V");
        for fs in RATES {
            let y = mg(0.5, 0.5, (0.3 * fs) as usize, fs);
            let settled = &y[1000..];
            let top = settled.iter().fold(f64::MIN, |a, v| a.max(v[0]));
            let bottom = settled.iter().fold(f64::MAX, |a, v| a.min(v[0]));
            assert!((top / MG_PEAK_V - 1.0).abs() < 0.005, "{fs} Hz: {top} V");
            assert!(
                (bottom / -MG_PEAK_V - 1.0).abs() < 0.005,
                "{fs} Hz: {bottom} V"
            );
        }
    }

    #[test]
    fn each_mg_wave_aliases_at_most_85_db_down_at_frequency_1() {
        for fs in RATES {
            for waveform in [0.0, 0.5, 1.0] {
                // the shortest spectrum that parts 20 Hz's harmonics
                let skip = 1024;
                let y = mg(
                    1.0,
                    waveform,
                    skip + ((fs / 0.625) as usize).next_power_of_two(),
                    fs,
                );
                let rate = mg_rate_hz(1.0, waveform);
                for (wave, name) in [(0, "triangle"), (1, "rectangle")] {
                    let x: Vec<f32> = y[skip..].iter().map(|v| v[wave] as f32).collect();
                    let alias = alias_db(&x, rate, fs);
                    assert!(
                        alias <= -85.0,
                        "{fs} Hz, WAVEFORM {waveform}, {name}: {alias}"
                    );
                }
            }
        }
    }

    #[test]
    fn pink_falls_6_db_an_octave_above_its_corner() {
        for fs in RATES {
            let mut module = module(&[], fs);
            let len = fs as usize;
            let (white, pink): (Vec<f64>, Vec<f64>) = (0..len)
                .map(|_| {
                    module.voice();
                    (
                        source(&module, Source::White),
                        source(&module, Source::Pink),
                    )
                })
                .unzip();
            // whole hertz over one second: each bin apart
            let band = |from: u32| {
                let power = |y: &[f64]| -> f64 {
                    (from..from + 20)
                        .map(|hz| line(y, f64::from(hz), fs).powi(2))
                        .sum()
                };
                power(&pink) / power(&white)
            };
            let per_octave = 10.0 * (band(1600) / band(400)).log10() / 2.0;
            assert!((per_octave + 6.0).abs() < 0.5, "{fs} Hz: {per_octave} dB");
        }
    }

    #[test]
    fn the_sample_and_hold_samples_the_ramp_once_a_period_and_holds_exactly() {
        for fs in RATES {
            let params = [
                (MG_FREQUENCY, 0.75),
                (MG_WAVEFORM, 1.0),
                patch(SH_IN, Source::Wheel),
                patch(SH_CLOCK_IN, Source::MgRectangle),
            ];
            let mut module = module(&params, fs);
            // a ramp of 2 V a second on the wheel
            let len = (2.0 * fs) as usize;
            let mut windows = 0;
            let (mut was_tracking, mut held, mut ramp_v) = (false, 0.0, 0.0);
            for i in 0..len {
                module.wheel = (-2.0 + 4.0 * i as f64 / len as f64) / WHEEL_V;
                module.voice();
                let tracking = clock_tracks(module.sources[Source::MgRectangle as usize]);
                let sh_v = source(&module, Source::SampleHold);
                if tracking {
                    windows += usize::from(!was_tracking);
                } else {
                    assert_eq!(sh_v, held, "{fs} Hz, sample {i}");
                    if was_tracking {
                        assert!((sh_v - ramp_v).abs() < 1e-3, "{fs} Hz, sample {i}");
                    }
                }
                (was_tracking, held, ramp_v) = (tracking, sh_v, WHEEL_V * module.wheel);
            }
            let expected = 2.0 * mg_rate_hz(0.75, 1.0);
            assert!(
                (windows as f64 - expected).abs() <= 1.0,
                "{fs} Hz: {windows}"
            );
        }
    }

    #[test]
    fn the_sample_and_hold_holds_with_clock_unpatched_and_takes_a_value_a_note_from_kbd_trig() {
        let fs = 48000.0;
        let mut unclocked = module(&[patch(SH_IN, Source::White)], fs);
        for _ in 0..4800 {
            unclocked.voice();
            assert_eq!(source(&unclocked, Source::SampleHold), 0.0);
        }
        let params = [
            patch(SH_IN, Source::Pink),
            patch(SH_CLOCK_IN, Source::KbdTrig),
        ];
        let mut module = module(&params, fs);
        let held = |module: &mut Orrilo| {
            // past KBD TRIG's 2 ms, the value held through the note
            let values: Vec<f64> = (0..4800)
                .map(|_| {
                    module.voice();
                    source(module, Source::SampleHold)
                })
                .skip(200)
                .collect();
            assert!(values.iter().all(|v| v.to_bits() == values[0].to_bits()));
            values[0]
        };
        press(&mut module, 48);
        let first = held(&mut module);
        // a higher key with the first still held: KBD TRIG's retrigger takes a new value
        press(&mut module, 60);
        let second = held(&mut module);
        release(&mut module, 60);
        let third = held(&mut module);
        assert_ne!(first, second);
        assert_ne!(second, third);
    }

    #[test]
    fn the_mvca_follows_the_leds_current_with_the_cells_lag() {
        // CONTROL's volts, the LED's mA
        let list = [
            (0.0, 0.0),
            (0.175, 0.0),
            (0.5, 0.305),
            (1.0, 0.773),
            (2.5, 2.178),
            (5.0, 4.520),
        ];
        for (control_v, ma) in list {
            let got = 1e3 * led_amps(control_v);
            // within 0.5 % or the table's last digit
            let tolerance_ma = f64::max(0.005 * ma, 0.0005);
            assert!((got - ma).abs() <= tolerance_ma, "{control_v} V: {got} mA");
            let gain = led_amps(control_v) / LED_FULL_AMPS;
            assert!(
                (gain - ma / 4.520).abs() <= tolerance_ma / 4.520,
                "{control_v} V: {gain}"
            );
        }
        for fs in RATES {
            let params = [
                patch(MVCA_IN, Source::White),
                patch(MVCA_CONTROL_IN, Source::Wheel),
            ];
            let mut module = module(&params, fs);
            for _ in 0..1000 {
                module.voice();
                assert_eq!(source(&module, Source::Mvca), 0.0, "{fs} Hz");
            }
            // CONTROL from 0 to 5 V and back: 90 % and then 10 %
            let until = |module: &mut Orrilo, wheel: f64, done: fn(f32) -> bool| {
                module.wheel = wheel;
                let n = (1..fs as usize).find(|_| {
                    module.voice();
                    done(module.cds)
                });
                1e3 * n.expect("the cell gets there") as f64 / fs
            };
            let on_ms = until(&mut module, 1.0, |g| g >= 0.9);
            // settled at unity, as the measurement's half second at 5 V
            until(&mut module, 1.0, |g| g >= 0.9999);
            let off_ms = until(&mut module, 0.0, |g| g <= 0.1);
            assert!((on_ms / 6.89 - 1.0).abs() < 0.02, "{fs} Hz: {on_ms} ms");
            assert!((off_ms / 69.1 - 1.0).abs() < 0.02, "{fs} Hz: {off_ms} ms");
        }
    }

    #[test]
    fn a_trigger_input_is_on_below_its_threshold() {
        assert!(trigger_on((0.0, 0.0)));
        assert!(trigger_on((0.0, 4.3e3)));
        assert!(!trigger_on((0.0, f64::INFINITY)));
        assert!(!trigger_on((5.0, 0.0)));
    }

    #[test]
    fn the_mgs_rectangle_into_trig_in_triggers_once_a_period() {
        for fs in RATES {
            let params = [(MG_FREQUENCY, 0.25), patch(TRIG_IN, Source::MgRectangle)];
            let mut module = module(&params, fs);
            let mut was_on = false;
            let mut triggers = 0;
            for _ in 0..(2.0 * fs) as usize {
                module.voice();
                let on = module.triggers_on[0];
                triggers += usize::from(on && !was_on);
                was_on = on;
            }
            let expected = 2.0 * mg_rate_hz(0.25, 0.5);
            assert!(
                (triggers as f64 - expected).abs() <= 1.0,
                "{fs} Hz: {triggers}"
            );
        }
    }

    #[test]
    fn a_patched_trigger_input_takes_the_keyboards_trigger_out() {
        let fs = 48000.0;
        // TRIG IN on the switch left open: neither EG moves
        let run = |params: &[(usize, f32)], midi: Midi| {
            let mut module = module(params, fs);
            module.midi(midi);
            for _ in 0..4800 {
                module.voice();
            }
            module.envelopes
        };
        let key = Midi::NoteOn {
            channel: 0,
            key: 60,
            velocity: 100,
        };
        let pedal = Midi::Control {
            channel: 0,
            controller: 64,
            value: 127,
        };
        let open = run(&[patch(TRIG_IN, Source::Switch)], key);
        assert_eq!((open.c40, open.c38), (0.0, EG1_REST_V));
        // EG1 TRIG IN alone: EG 2 attacks, EG 1 stays
        let split = run(&[patch(EG1_TRIG_IN, Source::Switch)], key);
        assert!(split.c40 > 1.0, "{}", split.c40);
        assert_eq!(split.c38, EG1_REST_V);
        // the switch pressed by CC 64 starts both
        let pressed = run(&[patch(TRIG_IN, Source::Switch)], pedal);
        assert!((pressed.c40 > 1.0) && (pressed.c38 < EG1_REST_V));
    }

    #[test]
    fn the_momentary_switch_is_no_cv() {
        for input in 0..INPUTS {
            let desc = &ORRILO.params[PATCH + input];
            let takes =
                (0..=desc.max as usize).any(|v| chosen(input, v as f32) == Some(Source::Switch));
            assert_eq!(takes, TRIGGER_INPUTS.contains(&input), "input {input}");
            // every other source on every input, in order
            let others: Vec<Source> = (1..=desc.max as usize)
                .filter_map(|v| chosen(input, v as f32))
                .filter(|&s| s != Source::Switch)
                .collect();
            let expected: Vec<Source> = SOURCES
                .into_iter()
                .filter(|&s| s != Source::Switch)
                .collect();
            assert_eq!(others, expected, "input {input}");
        }
    }

    #[test]
    fn a_feedback_patch_reads_its_input_a_sample_late() {
        use Node::{Envelopes as E, Mvca as M, SampleHold as S};
        let patched = |pairs: &[(usize, Source)]| {
            let mut patch = [None; INPUTS];
            for &(input, source) in pairs {
                patch[input] = Some(source);
            }
            node_order(&patch)
        };
        assert_eq!(patched(&[]), [E, S, M]);
        assert_eq!(patched(&[(SH_IN, Source::Mvca)]), [E, M, S]);
        assert_eq!(patched(&[(TRIG_IN, Source::SampleHold)]), [S, E, M]);
        let cycle = [(SH_IN, Source::Mvca), (MVCA_IN, Source::SampleHold)];
        assert_eq!(patched(&cycle), [E, S, M]);
        // EG-1 OUT into TRIG IN: EG 1's rest (0 V) triggers it, its attack lets go, and so on,
        // each sample's line from the last sample's EG-1 OUT
        let mut module = module(&[patch(TRIG_IN, Source::Eg1Out)], 48000.0);
        let mut last = (0.0, 0.0);
        let mut turns = 0;
        for _ in 0..48000 {
            let was_on = module.triggers_on[0];
            module.voice();
            assert_eq!(module.triggers_on[0], trigger_on(last));
            turns += usize::from(module.triggers_on[0] && !was_on);
            last = module.sources[Source::Eg1Out as usize];
        }
        assert!(turns > 10, "{turns}");
    }

    #[test]
    fn no_nan_with_every_input_stepping_through_every_source_while_playing() {
        // one render a rate: every 28 blocks each selector takes its next position, the wheel
        // and the switch flip every 3 blocks, keys come and go; the MG at its fastest, so it
        // runs most of a period on each source
        let params = [
            (FM_MG, 1.0),
            (FM_EG1, 1.0),
            (HP + 3, 1.0),
            (LP + 3, 1.0),
            (MG_FREQUENCY, 1.0),
        ];
        for fs in RATES {
            let mut module = module(&params, fs);
            let mut events = vec![(0, note(36, 100)), (1, note(96, 100))];
            for block in 0..400 {
                let frame = block * 64;
                if block % 28 == 0 {
                    for input in 0..INPUTS {
                        let desc = &ORRILO.params[PATCH + input];
                        let value = ((block / 28) as f32).min(desc.max);
                        let index = u16::try_from(PATCH + input).unwrap();
                        events.push((frame, EventKind::Param { index, value }));
                    }
                }
                if block % 3 == 0 {
                    let up = block % 2 == 0;
                    let value = if up { 16383 } else { 0 };
                    events.push((
                        frame,
                        EventKind::Midi(Midi::PitchBend { channel: 0, value }),
                    ));
                    events.push((
                        frame,
                        EventKind::Midi(Midi::Control {
                            channel: 0,
                            controller: 64,
                            value: u8::from(up) * 127,
                        }),
                    ));
                }
                if block % 50 == 25 {
                    events.extend([(frame, note_off(96)), (frame + 32, note(96, 100))]);
                }
            }
            let y = process(&mut module, 400 * 64, 64, &events);
            let at = y.iter().position(|x| !(x.is_finite() && (x.abs() < 15.85)));
            assert!(
                at.is_none(),
                "{fs} Hz: at source position {:?}",
                at.map(|i| i / 64 / 28)
            );
        }
    }

    /// Both lamps at the end of each block of `frames` over `len` samples.
    fn lamps(
        module: &mut Orrilo,
        len: usize,
        frames: usize,
        events: &[(usize, EventKind)],
    ) -> Vec<[f32; 2]> {
        let mut lit = Vec::new();
        for start in (0..len).step_by(frames) {
            let end = (start + frames).min(len);
            let mut block_events: Vec<Event> = (events.iter())
                .filter(|(frame, _)| (start..end).contains(frame))
                .map(|&(frame, kind)| Event {
                    frame: frame - start,
                    kind,
                })
                .collect();
            let (mut left, mut right) = (vec![0.0; end - start], vec![0.0; end - start]);
            let mut indicators = [0.0; 2];
            module.process(&mut Block::new(
                &[],
                [&mut left, &mut right],
                Transport::default(),
                &mut block_events,
                &mut [],
                &mut indicators,
            ));
            lit.push(indicators);
        }
        lit
    }

    #[test]
    fn the_trigger_lamp_shows_a_1_ms_trigger_for_50_ms_and_a_held_key_while_held() {
        let fs = 48000.0;
        let frames = 64;
        let at = |ms: f64| (ms * fs / 1000.0) as usize;
        // a 1 ms key at 20 ms, then a key held from 100 ms to 250 ms
        let events = [
            (at(20.0), note(60, 100)),
            (at(21.0), note_off(60)),
            (at(100.0), note(62, 100)),
            (at(250.0), note_off(62)),
        ];
        let mut module = module(&[], fs);
        let lit = lamps(&mut module, at(300.0), frames, &events);
        for (block, [trigger, _]) in lit.into_iter().enumerate() {
            let ms = 1000.0 * ((block + 1) * frames) as f64 / fs;
            let expected = match ms {
                ..=20.0 | 70.1..=100.0 | 250.1.. => 0.0,
                20.1..69.9 | 100.1..250.0 => 1.0,
                _ => continue,
            };
            assert_eq!(trigger, expected, "{ms} ms");
        }
    }

    #[test]
    fn the_mg_rate_lamp_lights_once_a_period() {
        // FREQUENCY 0.5's 10 Hz keeps the rectangle's shorter part over 1 ms at either end of
        // WAVEFORM, longer than a block of 16
        let frames = 16;
        let waveforms = [0.0, 0.5, 1.0];
        for fs in RATES {
            let segment = (0.5 * fs) as usize;
            let events: Vec<(usize, EventKind)> = (waveforms.iter().enumerate())
                .map(|(i, &value)| {
                    let index = u16::try_from(MG_WAVEFORM).unwrap();
                    (i * segment, EventKind::Param { index, value })
                })
                .collect();
            let mut module = module(&[(MG_FREQUENCY, 0.5)], fs);
            let lit = lamps(&mut module, waveforms.len() * segment, frames, &events);
            let rises: Vec<usize> = (1..lit.len())
                .filter(|&block| (lit[block - 1][1] < 0.5) && (lit[block][1] > 0.5))
                .map(|block| block * frames)
                .collect();
            for (i, &waveform) in waveforms.iter().enumerate() {
                // the first rise after the switch starts a whole period
                let within: Vec<usize> = (rises.iter().copied())
                    .filter(|&rise| (i * segment..(i + 1) * segment).contains(&rise))
                    .collect();
                let (first, last) = (within[0], within[within.len() - 1]);
                let hz = (within.len() - 1) as f64 * fs / (last - first) as f64;
                let expected = mg_rate_hz(0.5, f64::from(waveform));
                assert!(
                    (hz / expected - 1.0).abs() < 0.01,
                    "{fs} Hz, WAVEFORM {waveform}: {hz} against {expected}"
                );
            }
        }
    }
}
