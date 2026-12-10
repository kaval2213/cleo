//! Orrilo: a monophonic synthesizer whose voice is a circuit model: the keyboard's exponential
//! ladder, whose highest key sounds with a trigger at every change of the sounding key;
//! PORTAMENTO's RC on that linear CV; two linear cores (Hz per volt) behind exponential pairs that
//! take VCO 2's PITCH and the FM of MG/T.EXT and EG1/EXT; VCO 1's triangle folded by two diodes,
//! its saw, its comparator's pulse with PW and the white noise; VCO 2's saw, square and narrow
//! pulse; the exclusive-or of the two comparators as the ring modulator; the two LEVELs into the
//! mixer's virtual ground. The parts are the Keio service manual's: the circuit diagrams KLM-127
//! and KLM-128, the parts list and the adjustment procedure.

use crate::circuit::{HeldKeys, VT_25C, taper_a};
use crate::rodomonte::{NOTES, RodomontePattern, STEPS};
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::{BlepEdges, BlepTable, Noise, time};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::LN_2;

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
    ],
    indicators: &[],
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
const PARAMS: usize = 11;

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
/// EG 1's TO VCO: R1 1k with R2 2k.
const R_EG1_VCO: f64 = 1e3 * 2e3 / 3e3;
/// MASTER TUNE's pot between the rails through R36.
const TUNE_POT: f64 = 100e3;
const R36: f64 = 10e6;
const TUNE_START: f64 = 0.5;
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
struct Controls {
    glide_factor: f64,
    waves: [usize; 2],
    pw_from: f64,
    scale_octaves: [f64; 2],
    pitch_octaves: f64,
    fm_mg_share: f64,
    fm_eg1_share: f64,
    /// Each VCO's current into IC8 a volt of its selected wave.
    level_amps: [f64; 2],
}

impl Controls {
    fn new(params: &[f32; PARAMS], fs: f64) -> Self {
        let waves = [
            params[VCO1_WAVEFORM] as usize,
            params[VCO2_WAVEFORM] as usize,
        ];
        let level = |vco: usize, index: usize| {
            level_amps(SOURCE_OHMS[vco][waves[vco]], f64::from(params[index]))
        };
        Self {
            glide_factor: time::one_pole_factor(portamento_tau_s(params[PORTAMENTO]), fs),
            waves,
            pw_from: high_from(pw_v(f64::from(params[VCO1_PW]))),
            scale_octaves: [
                SCALE_OCTAVES[0][params[VCO1_SCALE] as usize],
                SCALE_OCTAVES[1][params[VCO2_SCALE] as usize],
            ],
            pitch_octaves: pitch_octaves(f64::from(params[VCO2_PITCH])),
            fm_mg_share: taper_a(f64::from(params[FM_MG])),
            fm_eg1_share: taper_a(f64::from(params[FM_EG1])),
            level_amps: [level(0, VCO1_LEVEL), level(1, VCO2_LEVEL)],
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
}

impl Orrilo {
    fn new(state: &OrriloState, fs: f64) -> Self {
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            playing: 0,
            chord: 0,
            params: state.params,
            controls: Controls::new(&state.params, fs),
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
            _ => {}
        }
    }

    /// IC8's output in volts, the gate and the trigger.
    fn voice(&mut self) -> (f64, bool, bool) {
        match &mut self.gate {
            Gate::Step(Some(0)) => self.gate = Gate::Down,
            Gate::Step(Some(left)) => *left -= 1,
            _ => {}
        }
        let gate = self.gate != Gate::Down;
        let trigger = std::mem::take(&mut self.trigger);
        let c = &self.controls;
        // Q23 opens with no key down, so C6 holds
        if gate {
            self.cv += (key_cv(self.key) - self.cv) * c.glide_factor;
        }
        // EG 1's TO VCO and TOTAL EXT: 0 V until the envelopes and the MG
        let (eg1_v, total_v) = (0.0, 0.0);
        let octaves = fm_octaves(eg1_v, R_EG1_VCO, c.fm_eg1_share)
            + fm_octaves(total_v, 0.0, c.fm_mg_share)
            + tune_octaves(TUNE_START);
        let increments = [
            hz(self.cv, c.scale_octaves[0] + octaves) / self.fs,
            hz(self.cv, c.scale_octaves[1] + octaves + c.pitch_octaves) / self.fs,
        ];
        let white_v = self.white.tick();
        let [v1, v2] = (self.vcos).tick(&self.table, increments, c.waves, c.pw_from, white_v);
        let ic8_v = -R73 * (c.level_amps[0] * v1 + c.level_amps[1] * v2);
        (ic8_v, gate, trigger)
    }

    // The filters and the VCA pass IC8's output until their steps.
    fn sample(&mut self) -> f32 {
        (self.voice().0 / FULL_SCALE_V) as f32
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
            let (_, gate, trigger) = module.voice();
            for _ in 1..sixteenth {
                module.voice();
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
    fn pitch_master_tune_and_the_fm_reach_their_octaves() {
        let near = |got: f64, expected: f64, what: &str| {
            assert!((got / expected - 1.0).abs() < 0.005, "{what}: {got}");
        };
        near(pitch_octaves(1.0), 1.121, "PITCH 1");
        near(-pitch_octaves(0.0), 1.121, "PITCH 0");
        near(1200.0 * pitch_octaves(0.75), 538.8, "PITCH 0.75");
        near(-1200.0 * pitch_octaves(0.25), 538.8, "PITCH 0.25");
        assert_eq!(pitch_octaves(0.5), 0.0);
        near(1200.0 * tune_octaves(1.0), 213.3, "MASTER TUNE 1");
        near(-1200.0 * tune_octaves(0.0), 213.3, "MASTER TUNE 0");
        assert_eq!(tune_octaves(TUNE_START), 0.0);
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
            .map(|_| module.voice().0 as f32)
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

    #[test]
    fn every_control_at_its_ends_stays_finite_and_under_24_dbfs() {
        let ends = |pick: fn(usize) -> bool| -> Vec<(usize, f32)> {
            (0..PARAMS)
                .map(|i| {
                    let desc = &ORRILO.params[i];
                    (i, if pick(i) { desc.max } else { desc.min })
                })
                .collect()
        };
        let all: [fn(usize) -> bool; 4] = [|_| false, |_| true, |i| i % 2 == 1, |i| i % 2 == 0];
        for fs in RATES {
            for pick in all {
                let mut module = module(&ends(pick), fs);
                let len = (0.5 * fs) as usize;
                let y = process(
                    &mut module,
                    len,
                    BLOCK,
                    &[
                        (0, note(0, 100)),
                        (len / 4, note(127, 100)),
                        (len / 2, note_off(0)),
                        (3 * len / 4, note_off(127)),
                    ],
                );
                let peak = y.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
                assert!(peak.is_finite() && (peak < 15.85), "{fs} Hz: {peak}");
            }
        }
    }
}
