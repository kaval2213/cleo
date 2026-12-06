//! Margutte: a monophonic bass line synthesizer whose voice is a circuit model: a saw or a
//! transistor-shaped square into a diode ladder low-pass, with an accent and an RC slide.

use crate::circuit::taper_a;
use crate::margutte_control::{AccentPaths, Control};
use crate::margutte_vcf::{Vcf, cutoff_current};
use crate::{Lane, PATTERNS, Pattern, PatternNote, PatternNotes, State};
use cleo_dsp::nodal::VT;
use cleo_dsp::{
    Blep, BlepEdges, BlepTable, LATENCY, MAX_FACTOR, Oversampler, Smoother, Wave, math, time,
};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::ops::RangeInclusive;

/// A panel position 0–1, which the circuit maps by its part's taper.
const fn position(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default,
        steps: Steps::Continuous,
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: true,
    }
}

pub(crate) static MARGUTTE: ModuleType = ModuleType {
    id: "margutte",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        ParamDesc {
            steps: Steps::Labels(&["margutte-waveform-saw", "margutte-waveform-square"]),
            ..position("waveform", "margutte-waveform", 0.0)
        },
        ParamDesc {
            min: -700.0,
            max: 700.0,
            unit: Some(Unit::Cents),
            ..position("tuning", "margutte-tuning", 0.0)
        },
        position("cutoff", "margutte-cutoff", 0.5),
        position("resonance", "margutte-resonance", 0.5),
        position("env-mod", "margutte-env-mod", 0.5),
        ParamDesc {
            unit: Some(Unit::Ms),
            shown: Some(decay_to_10_percent_ms),
            ..position("decay", "margutte-decay", 0.8)
        },
        position("accent", "margutte-accent", 0.5),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

/// The MEG line's time to 10 % at DECAY 0, 0.25, 0.5, 0.75 and 1, the circuit's.
const DECAY_TO_10_PERCENT_MS: [f64; 5] = [168.0, 273.0, 517.0, 1083.0, 2397.0];

/// DECAY's MEG line to 10 %: the time constant `1 µF (68k + 1M A(p))` times its ratio to the
/// circuit's time, which the diodes' drop moves and which is near linear between the five
/// positions (within 0.07 % of the circuit at 33 positions).
fn decay_to_10_percent_ms(p: f32) -> f32 {
    let tau_ms = |p: f64| 68.0 + 1000.0 * taper_a(p);
    let ratio = |i: usize| DECAY_TO_10_PERCENT_MS[i] / tau_ms(i as f64 / 4.0);
    let x = 4.0 * f64::from(p.clamp(0.0, 1.0));
    let i = (x as usize).min(3);
    let share = x - i as f64;
    (tau_ms(x / 4.0) * (ratio(i) + share * (ratio(i + 1) - ratio(i)))) as f32
}

pub const STEPS: usize = 16;
/// A pattern's notes span three octaves from its lowest.
const NOTES: u8 = 36;
const OCTAVES: u8 = 3;
/// MIDI's rule: a velocity from here accents.
const ACCENTED_FROM: u8 = 100;
const ACCENTED_VELOCITY: u8 = 127;
/// The step roll's new note's, so a new note reads unaccented.
const PLAIN_VELOCITY: u8 = 96;

/// A step's note: semitones above the pattern's lowest key, and whether it slides from the
/// note before it with the gate held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub note: u8,
    pub slide: bool,
}

/// The edge rule: a value out of range read from a file is clamped where it is used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MarguttePattern {
    pub steps: [Option<Step>; STEPS],
    /// A step's own, whether it holds a note; a rest plays unaccented.
    pub accents: [bool; STEPS],
    /// 0–3; 1 plays a step's note 0 at key 24.
    pub octave: u8,
}

impl Default for MarguttePattern {
    fn default() -> Self {
        Self {
            steps: [None; STEPS],
            accents: [false; STEPS],
            octave: 1,
        }
    }
}

impl MarguttePattern {
    fn lowest(&self) -> u8 {
        12 + 12 * self.octave.min(OCTAVES)
    }

    fn step_mut(&mut self, (step, key): (u16, u8)) -> Option<&mut Step> {
        let lowest = self.lowest();
        (self.steps.get_mut(usize::from(step))?.as_mut())
            .filter(|held| lowest + held.note.min(NOTES) == key)
    }

    fn velocity(&self, step: usize) -> u8 {
        if self.accents[step] {
            ACCENTED_VELOCITY
        } else {
            PLAIN_VELOCITY
        }
    }
}

/// A note is one step long; a step holds one note; the accent lane is a step's.
impl PatternNotes for MarguttePattern {
    fn notes(&self) -> Vec<PatternNote> {
        let lowest = self.lowest();
        (self.steps.iter().enumerate())
            .filter_map(|(step, held)| {
                held.map(|held| PatternNote {
                    step: step as u16,
                    key: lowest + held.note.min(NOTES),
                    length: 1,
                    velocity: self.velocity(step),
                    flags: if held.slide { PatternNote::SLIDE } else { 0 },
                })
            })
            .collect()
    }

    fn steps(&self) -> u16 {
        STEPS as u16
    }

    fn keys(&self) -> RangeInclusive<u8> {
        let lowest = self.lowest();
        lowest..=lowest + NOTES
    }

    fn slides(&self) -> bool {
        true
    }

    fn set_slide(&mut self, at: (u16, u8), on: bool) {
        if let Some(held) = self.step_mut(at) {
            held.slide = on;
        }
    }

    fn lanes(&self) -> &'static [Lane] {
        &[Lane::ACCENT]
    }

    fn value(&self, (step, _): (u16, u8), _lane: usize) -> u8 {
        (self.accents.get(usize::from(step))).map_or(0, |&on| u8::from(on))
    }

    fn set_value(&mut self, (step, _): (u16, u8), _lane: usize, value: u8) {
        if let Some(accent) = self.accents.get_mut(usize::from(step)) {
            *accent = value > 0;
        }
    }

    /// The note's length and velocity are dropped; the step keeps its accent.
    fn add(&mut self, note: PatternNote) {
        let keys = self.keys();
        if let Some(step) = self.steps.get_mut(usize::from(note.step))
            && keys.contains(&note.key)
        {
            *step = Some(Step {
                note: note.key - keys.start(),
                slide: (note.flags & PatternNote::SLIDE) != 0,
            });
        }
    }

    fn move_note(&mut self, from: (u16, u8), to: (u16, u8)) {
        let Some(held) = self.step_mut(from).copied() else {
            return;
        };
        self.delete(from);
        self.add(PatternNote {
            step: to.0,
            key: to.1,
            length: 1,
            velocity: PLAIN_VELOCITY,
            flags: if held.slide { PatternNote::SLIDE } else { 0 },
        });
    }

    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
        if self.step_mut(at).is_some() {
            self.accents[usize::from(at.0)] = velocity >= ACCENTED_FROM;
        }
    }

    fn delete(&mut self, at: (u16, u8)) {
        if self.step_mut(at).is_some() {
            self.steps[usize::from(at.0)] = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MargutteState {
    #[serde(skip)]
    params: [f32; 7],
    #[serde(with = "crate::patterns")]
    patterns: Vec<MarguttePattern>,
}

impl Default for MargutteState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| MARGUTTE.params[i].default),
            patterns: vec![MarguttePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for MargutteState {
    fn module_type(&self) -> &'static ModuleType {
        &MARGUTTE
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Margutte::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Margutte(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Margutte(MarguttePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Margutte(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const WAVEFORM: usize = 0;
const TUNING: usize = 1;
const CUTOFF: usize = 2;
const RESONANCE: usize = 3;
const ENV_MOD: usize = 4;
const DECAY: usize = 5;
const ACCENT: usize = 6;

/// The CPU's GATE is high for half a step.
const GATE_SIXTEENTHS: f64 = 0.5;

/// SLIDE's pole: the CV ladder's 100k output resistance into C35 0.22 µF.
const SLIDE_TAU_S: f64 = 100e3 * 0.22e-6;

/// The VCO's pitch: the CV is 1 V at C1 (key 24), 1 V an octave, and the exponential converter
/// is trimmed to 110 Hz at 2.75 V; TUNING adds its cents.
fn vco_hz(key: f64, cents: f64) -> f64 {
    let cv = 1.0 + (key - 24.0) / 12.0;
    110.0 * (cv - 2.75 + cents / 1200.0).exp2()
}

// The square's network, by the service notes' main board.
const VCC: f64 = 12.0;
/// IC16's reference, the CPU's logic level, where R36 ends.
const REF: f64 = 5.333;
/// C33 falls in a straight line from the top to the bottom, then Q24 and Q27 recharge it.
const SAW_TOP: f64 = 12.0;
const SAW_BOTTOM: f64 = 5.5;
const R34: f64 = 10e3;
const R35: f64 = 100e3;
const R36: f64 = 10e3;
const R45: f64 = 22e3;
const C10: f64 = 0.01e-6;
const C11: f64 = 1e-6;
/// Q8's emitter-base voltage conducting and its emitter-collector voltage saturated, from an
/// Ebers–Moll solve of the network; `Q8_RD` is the base-emitter slope in ohms, which makes the
/// rise as gradual as that solve's.
const Q8_ON: f64 = 0.625;
const Q8_SAT: f64 = 0.03;
const Q8_BETA: f64 = 400.0;
const Q8_RD: f64 = 300.0;
/// The share of C10's voltage at the base while Q8 is off, and the base node's conductance.
const K_OFF: f64 = R35 / (R34 + R35);
const K_B: f64 = 1.0 / R35 + 1.0 / R34;
const SUBSTEPS: usize = 16;

const SAW_MIDDLE: f64 = f64::midpoint(SAW_TOP, SAW_BOTTOM);
const SAW_HALF: f64 = (SAW_TOP - SAW_BOTTOM) / 2.0;

fn saw_volts(phase: f64) -> f64 {
    SAW_TOP - (SAW_TOP - SAW_BOTTOM) * phase
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Q8 {
    Off,
    On,
    Saturated,
}

/// The network in one of Q8's states at C10's voltage `q`, the emitter `e` and the saw `s`
/// falling at `ds` V/s: the base current, the collector, and the derivatives of `q`, `e` and
/// the collector.
struct Solved {
    ib: f64,
    c: f64,
    dq: f64,
    de: f64,
    dc: f64,
}

fn solve(mode: Q8, q: f64, e: f64, s: f64, ds: f64) -> Solved {
    let x = s - q;
    let (gain, ib, ic, ie) = match mode {
        Q8::Off => {
            return Solved {
                ib: 0.0,
                c: REF,
                dq: -q / (C10 * (R34 + R35)),
                de: (VCC - e) / (R45 * C11),
                dc: 0.0,
            };
        }
        // V_eb = Q8_ON + r_d I_e, I_c = β I_b.
        Q8::On => {
            let gain = 1.0 + K_B * Q8_RD * (1.0 + Q8_BETA);
            let ib = (K_B * (e - Q8_ON) - s / R35 - x / R34) / gain;
            (gain, ib, Q8_BETA * ib, (1.0 + Q8_BETA) * ib)
        }
        // V_ec = Q8_SAT.
        Q8::Saturated => {
            let gain = 1.0 + K_B * Q8_RD;
            let ic = (e - Q8_SAT - REF) / R36;
            let ib = (K_B * (e - Q8_ON - Q8_RD * ic) - s / R35 - x / R34) / gain;
            (gain, ib, ic, ib + ic)
        }
    };
    let b = e - Q8_ON - Q8_RD * ie;
    let dq = (x - b) / (R34 * C10);
    let de = ((VCC - e) / R45 - ie) / C11;
    if mode == Q8::On {
        let dib = (K_B * de - ds / R35 - (ds - dq) / R34) / gain;
        Solved {
            ib,
            c: REF + R36 * ic,
            dq,
            de,
            dc: R36 * Q8_BETA * dib,
        }
    } else {
        Solved {
            ib,
            c: e - Q8_SAT,
            dq,
            de,
            dc: de,
        }
    }
}

/// The collector's second derivative: each state is linear, so a difference along its own path
/// is exact.
fn curvature(mode: Q8, q: f64, e: f64, s: f64, ds: f64) -> f64 {
    const DT: f64 = 1e-7;
    let now = solve(mode, q, e, s, ds);
    let later = solve(mode, q + now.dq * DT, e + now.de * DT, s + ds * DT, ds);
    (later.dc - now.dc) / DT
}

/// The conditions of a state, each positive while it holds: off, the emitter-base voltage under
/// `Q8_ON`; conducting, the base current positive and β times it under the collector's limit;
/// saturated, the base current positive and β times it over the limit.
fn margins(mode: Q8, q: f64, e: f64, s: f64) -> (f64, f64) {
    if mode == Q8::Off {
        let margin = Q8_ON - (e - (s - q * K_OFF));
        return (margin, margin);
    }
    let ib = solve(mode, q, e, s, 0.0).ib;
    let limit = (e - Q8_SAT - REF) / R36;
    if mode == Q8::On {
        (ib, limit - Q8_BETA * ib)
    } else {
        (ib, Q8_BETA * ib - limit)
    }
}

fn margin(mode: Q8, q: f64, e: f64, s: f64) -> f64 {
    let (a, b) = margins(mode, q, e, s);
    a.min(b)
}

/// The state a state ends into, by the condition that fails first, so a crossing found a hair
/// early still leaves the state it ends.
fn next_mode(mode: Q8, q: f64, e: f64, s: f64) -> Q8 {
    if mode == Q8::Off {
        let ib = solve(Q8::On, q, e, s, 0.0).ib;
        return if Q8_BETA * ib > (e - Q8_SAT - REF) / R36 {
            Q8::Saturated
        } else {
            Q8::On
        };
    }
    let (base_current, limit) = margins(mode, q, e, s);
    match mode {
        _ if base_current <= limit => Q8::Off,
        Q8::On => Q8::Saturated,
        _ => Q8::On,
    }
}

/// The square: the saw into Q8's base through R35 in parallel with C10 and R34, the emitter on
/// R45 from +12 V held by C11, the collector on R36 to the reference. Q8 is a switch of three
/// states, each linear; C10's and C11's voltages are integrated in 16 substeps a sample (Heun);
/// a change of state is found within its substep by regula falsi (Illinois) on its condition,
/// the saw's reset at its time, and each change's jump, slope and curvature go to Blep's
/// residuals. Its output, in volts, lags by `LATENCY`.
struct Square {
    fs: f64,
    mode: Q8,
    q: f64,
    e: f64,
    phase: f64,
    edges: BlepEdges,
}

impl Square {
    fn new(fs: f64) -> Self {
        Self {
            fs,
            mode: Q8::Off,
            q: 0.0,
            e: 9.0,
            phase: 0.0,
            edges: BlepEdges::new(),
        }
    }

    fn heun(&self, mode: Q8, s: f64, ds: f64, dt: f64) -> (f64, f64) {
        let a = solve(mode, self.q, self.e, s, ds);
        let b = solve(
            mode,
            self.q + a.dq * dt,
            self.e + a.de * dt,
            s + ds * dt,
            ds,
        );
        (
            self.q + (a.dq + b.dq) * dt / 2.0,
            self.e + (a.de + b.de) * dt / 2.0,
        )
    }

    /// Leaves `self.mode` at `before` samples before the current sample's end, the saw moving
    /// from `s_before` to `s_after`. At the saw's reset the state is the one whose conditions
    /// hold; at a crossing, the one the state ends into.
    fn change(
        &mut self,
        table: &BlepTable,
        before: f64,
        (s_before, s_after): (f64, f64),
        ds: f64,
        reset: bool,
    ) {
        let (mode, q, e) = (self.mode, self.q, self.e);
        let mut new = if reset {
            mode
        } else {
            next_mode(mode, q, e, s_after)
        };
        while reset && (margin(new, q, e, s_after) < 0.0) {
            new = next_mode(new, q, e, s_after);
        }
        let (from, to) = (
            solve(mode, q, e, s_before, ds),
            solve(new, q, e, s_after, ds),
        );
        let per_sample = 1.0 / self.fs;
        let curve = curvature(new, q, e, s_after, ds) - curvature(mode, q, e, s_before, ds);
        self.edges.add(
            table,
            before,
            (to.c - from.c) as f32,
            ((to.dc - from.dc) * per_sample) as f32,
        );
        self.edges
            .add_curve(table, before, (curve * per_sample * per_sample) as f32);
        self.mode = new;
    }

    fn tick(&mut self, table: &BlepTable, increment: f64) -> f32 {
        let h = 1.0 / (self.fs * SUBSTEPS as f64);
        let per_substep = increment / SUBSTEPS as f64;
        let ds = -(SAW_TOP - SAW_BOTTOM) * increment * self.fs;
        let before = |j: usize, r: f64| 1.0 - (j as f64 + r) / SUBSTEPS as f64;
        for j in 0..SUBSTEPS {
            let s0 = saw_volts(self.phase);
            if self.phase + per_substep >= 1.0 {
                let r = (1.0 - self.phase) / per_substep;
                (self.q, self.e) = self.heun(self.mode, s0, ds, r * h);
                let saw = (SAW_BOTTOM, SAW_TOP);
                self.change(table, before(j, r), saw, ds, true);
                (self.q, self.e) = self.heun(self.mode, SAW_TOP, ds, (1.0 - r) * h);
                self.phase = per_substep * (1.0 - r);
                continue;
            }
            let mut m0 = margin(self.mode, self.q, self.e, s0);
            // A state entered at a crossing that already fails its own condition: the next one
            // at once.
            if m0 < 0.0 {
                self.change(table, before(j, 0.0), (s0, s0), ds, false);
                m0 = margin(self.mode, self.q, self.e, s0);
            }
            let (q1, e1) = self.heun(self.mode, s0, ds, h);
            let m1 = margin(self.mode, q1, e1, s0 + ds * h);
            if (m1 < 0.0) && (m0 >= 0.0) {
                let r = self.crossing(s0, ds, h, m0, m1);
                (self.q, self.e) = self.heun(self.mode, s0, ds, r * h);
                let s = s0 + ds * r * h;
                self.change(table, before(j, r), (s, s), ds, false);
                (self.q, self.e) = self.heun(self.mode, s, ds, (1.0 - r) * h);
            } else {
                (self.q, self.e) = (q1, e1);
            }
            self.phase += per_substep;
        }
        let s = saw_volts(self.phase);
        let naive = solve(self.mode, self.q, self.e, s, ds).c;
        self.edges.push(naive as f32)
    }

    /// Where within the substep, 0 to 1, the state's margin falls from `m0` through 0 to `m1`.
    fn crossing(&self, s0: f64, ds: f64, h: f64, m0: f64, m1: f64) -> f64 {
        let (mut lo, mut hi, mut m_lo, mut m_hi) = (0.0, 1.0, m0, m1);
        let mut r = 0.0;
        for _ in 0..40 {
            r = lo + (hi - lo) * m_lo / (m_lo - m_hi);
            let (q, e) = self.heun(self.mode, s0, ds, r * h);
            let m = margin(self.mode, q, e, s0 + ds * r * h);
            if m.abs() < 1e-15 {
                break;
            }
            if m > 0.0 {
                (lo, m_lo) = (r, m);
            } else {
                (hi, m_hi) = (r, m);
                // Illinois: keeps the retained end from stalling.
                m_lo /= 2.0;
            }
        }
        r
    }

    /// The collector without Blep at the last sample's end.
    #[cfg(test)]
    fn collector(&self) -> f64 {
        solve(self.mode, self.q, self.e, saw_volts(self.phase), 0.0).c
    }
}

/// The saw, C33 discharged in a straight line by the converter's current and recharged at once,
/// and the square; both in volts, `LATENCY` late.
struct Vco {
    saw: Blep,
    square: Square,
}

impl Vco {
    fn new(fs: f64) -> Self {
        Self {
            saw: Blep::new(),
            square: Square::new(fs),
        }
    }

    /// Its voltage at rest for each wave, once its edges' delay holds the rest.
    fn rest(&mut self, table: &BlepTable) -> (f32, f32) {
        for _ in 0..LATENCY {
            self.tick(table, 0.0);
        }
        self.tick(table, 0.0)
    }

    fn tick(&mut self, table: &BlepTable, increment: f64) -> (f32, f32) {
        // Blep's saw rises from −1 to 1.
        let rising = f64::from(self.saw.tick(table, increment, Wave::Saw, None));
        let saw = SAW_MIDDLE - SAW_HALF * rising;
        (saw as f32, self.square.tick(table, increment))
    }
}

/// The VCF runs at this power of two times the rate, with the VCA.
const OVERSAMPLE_LOG2: u32 = 2;

/// The VCO's volts raised to the VCF's rate, the VCF and the VCA there, and their current
/// brought back to the rate over `FULL_SCALE`.
struct Filter {
    oversampler: Oversampler,
    vcf: Vcf,
}

impl Filter {
    /// At rest for the VCO's `v_rest`, so the voice starts without a step into the loop, which
    /// would ring its 9 Hz peak for seconds.
    fn new(fs: f64, factor_log2: u32, v_rest: f32, i_f: f64, resonance: f64) -> Self {
        let mut oversampler = Oversampler::new(factor_log2, fs);
        let mut high = [0.0; MAX_FACTOR];
        for _ in 0..time::samples(0.01, fs) {
            oversampler.up(v_rest, &mut high);
        }
        let rate = oversampler.factor() as f64 * fs;
        Self {
            oversampler,
            vcf: Vcf::new(rate, f64::from(v_rest), i_f, resonance),
        }
    }

    fn tick(&mut self, volts: f32, i_f: f64, resonance: f64, iabc: f64) -> f32 {
        let mut high = [0.0; MAX_FACTOR];
        let high = &mut high[..self.oversampler.factor()];
        self.oversampler.up(volts, high);
        for x in high.iter_mut() {
            let pin = self.vcf.tick(f64::from(*x), i_f, resonance);
            *x = (vca(pin, iabc) / FULL_SCALE) as f32;
        }
        self.oversampler.down(high)
    }
}

struct Margutte {
    fs: f64,
    table: BlepTable,
    patterns: Vec<MarguttePattern>,
    playing: u8,
    /// Beatrice's last chord, in keys.
    transpose: u8,
    params: [f32; 7],
    tuning: Smoother,
    cutoff: Smoother,
    resonance: Smoother,
    env_mod: Smoother,
    accent_level: Smoother,
    tempo_bpm: f64,
    /// The latched note's key.
    key: u8,
    /// The CV in keys: it follows `key` at once, or through SLIDE's pole while `slide` is on.
    cv: f64,
    slide: bool,
    slide_pole: f64,
    /// The accent latch: the playing step's accent, or the last MIDI note's.
    accent: bool,
    gate: bool,
    /// Samples until the CPU's GATE falls; none while it holds into a slid step or a key.
    gate_left: Option<u64>,
    /// The MIDI key that holds the gate.
    gate_key: Option<u8>,
    vco: Vco,
    control: Control,
    accent_paths: AccentPaths,
    filter: Filter,
}

impl Margutte {
    fn new(state: &MargutteState, fs: f64) -> Self {
        let params = state.params;
        let smoother =
            |index: usize| Smoother::new(params[index], MARGUTTE.params[index].smoothing_s(), fs);
        let table = BlepTable::new();
        let mut vco = Vco::new(fs);
        let (saw, pulse) = vco.rest(&table);
        let control = Control::new(fs, params[DECAY]);
        let (cutoff, env_mod) = (f64::from(params[CUTOFF]), f64::from(params[ENV_MOD]));
        let (i_f, m0) = cutoff_current(cutoff, env_mod, control.meg(), 0.0);
        let accent_paths = AccentPaths::new(fs, control.meg(), m0);
        let v_rest = if params[WAVEFORM] >= 0.5 { pulse } else { saw };
        let resonance = f64::from(params[RESONANCE]);
        Self {
            fs,
            table,
            patterns: state.patterns.clone(),
            playing: 0,
            transpose: 0,
            params,
            tuning: smoother(TUNING),
            cutoff: smoother(CUTOFF),
            resonance: smoother(RESONANCE),
            env_mod: smoother(ENV_MOD),
            accent_level: smoother(ACCENT),
            tempo_bpm: 120.0,
            key: 36,
            cv: 36.0,
            slide: false,
            slide_pole: (-1.0 / (SLIDE_TAU_S * fs)).exp(),
            accent: false,
            gate: false,
            gate_left: None,
            gate_key: None,
            vco,
            control,
            accent_paths,
            filter: Filter::new(fs, OVERSAMPLE_LOG2, v_rest, i_f, resonance),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        match index {
            TUNING => self.tuning.set_target(value),
            CUTOFF => self.cutoff.set_target(value),
            RESONANCE => self.resonance.set_target(value),
            ENV_MOD => self.env_mod.set_target(value),
            ACCENT => self.accent_level.set_target(value),
            DECAY => self.control.set_decay(value),
            _ => {}
        }
    }

    /// A step's note raises the gate for half the step, or holds it into the next step when that
    /// one slides into its note; a rest leaves the gate as it is, which has fallen. The step's
    /// accent and slide hold until the next step; a rest has neither.
    // shortcut: the next step is read in the playing pattern, wrapping to its start, not in the
    // next bar's pattern; read that one if a slide across a pattern change should hold.
    fn play_step(&mut self, index: usize) {
        let pattern = &self.patterns[usize::from(self.playing)];
        let step = pattern.steps[index];
        self.accent = step.is_some() && pattern.accents[index];
        self.slide = step.is_some_and(|step| step.slide);
        let Some(step) = step else {
            return;
        };
        self.key = pattern.lowest() + step.note.min(NOTES) + self.transpose;
        let slides_on = pattern.steps[(index + 1) % STEPS].is_some_and(|next| next.slide);
        self.gate = true;
        self.gate_left = (!slides_on)
            .then(|| time::samples(time::sixteenths_s(GATE_SIXTEENTHS, self.tempo_bpm), self.fs));
    }

    /// A note on raises the gate, or slides while it is up, and accents from velocity 100; the
    /// gate falls at its key's note off.
    fn midi(&mut self, midi: Midi) {
        match midi {
            Midi::NoteOn { key, velocity, .. } => {
                self.slide = self.gate;
                self.accent = velocity >= ACCENTED_FROM;
                self.key = key;
                self.gate = true;
                self.gate_left = None;
                self.gate_key = Some(key);
            }
            Midi::NoteOff { key, .. } if self.gate_key == Some(key) => self.release(),
            _ => {}
        }
    }

    fn release(&mut self) {
        self.gate = false;
        self.gate_left = None;
        self.gate_key = None;
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let square = self.params[WAVEFORM] >= 0.5;
        for i in frames {
            let cents = f64::from(self.tuning.tick());
            let cutoff = f64::from(self.cutoff.tick());
            let resonance = f64::from(self.resonance.tick());
            let env_mod = f64::from(self.env_mod.tick());
            let accent_level = f64::from(self.accent_level.tick());
            if let Some(left) = &mut self.gate_left {
                if *left == 0 {
                    self.gate = false;
                    self.gate_left = None;
                } else {
                    *left -= 1;
                }
            }
            let key = f64::from(self.key);
            self.cv = if self.slide {
                key + (self.cv - key) * self.slide_pole
            } else {
                key
            };
            let veg = self.control.tick(self.gate, self.accent);
            let (d27, i_f) = self.accent_paths.tick(
                self.control.meg(),
                self.accent,
                accent_level,
                cutoff,
                env_mod,
                resonance,
            );
            let iabc = veg + d27;
            let y = if self.gate || (iabc > SILENT_IABC) {
                let increment = vco_hz(self.cv, cents) / self.fs;
                let (saw, pulse) = self.vco.tick(&self.table, increment);
                self.filter
                    .tick(if square { pulse } else { saw }, i_f, resonance, iabc)
            } else {
                0.0
            };
            outputs[0][i] = y;
            outputs[1][i] = y;
        }
    }
}

/// An unaccented note's peak control current, in amperes.
const PEAK_IABC: f64 = 48.6e-6;
/// The VCA's current at full scale: the peak of the loudest unaccented note at the defaults, the
/// saw at E♭2 (`the_loudest_unaccented_note_at_the_defaults_peaks_at_full_scale`).
const FULL_SCALE: f64 = 16.45e-6;
/// Below this control current, 144 dB under a note's peak, the VCA is closed and gives exactly 0.
const SILENT_IABC: f64 = PEAK_IABC / (1u32 << 24) as f64;

/// IC15 (BA662A), an OTA: its output current from its control current and its input's voltage.
fn vca(pin: f64, iabc: f64) -> f64 {
    iabc * math::tanh(pin / (2.0 * VT))
}

impl Module for Margutte {
    fn process(&mut self, block: &mut Block<'_>) {
        self.tempo_bpm = block.transport.tempo_bpm;
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(&mut block.outputs, start..event.frame);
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
                    self.transpose = chord.key.min(11) + if chord.octave { 12 } else { 0 };
                }
                EventKind::Play | EventKind::Stop => self.release(),
                EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, MarguttePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::{BLOCK, note, note_off, process, step};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};
    use cleo_module::Chord;

    fn render(
        state: &MargutteState,
        fs: f64,
        len: usize,
        events: &[(usize, EventKind)],
    ) -> Vec<f32> {
        process(&mut Margutte::new(state, fs), len, BLOCK, events)
    }

    fn with(params: &[(usize, f32)]) -> MargutteState {
        let mut state = MargutteState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    /// Equal temperament from A4 at 440 Hz, moved by cents.
    fn tempered_hz(key: u8, cents: f64) -> f64 {
        440.0 * ((f64::from(key) - 69.0) / 12.0 + cents / 1200.0).exp2()
    }

    /// Measured half a second in, once the filter's input coupling and its loop's 9 Hz peak have
    /// settled from the note's start: at 0.1 s they move the square's crossings by up to 4 cents.
    #[test]
    fn pitch_is_tempered_from_a_at_110_hz_and_tuning_moves_it_700_cents() {
        for fs in RATES {
            let settle = (0.5 * fs) as usize;
            for (key, cents) in [(24, 0.0), (45, 0.0), (72, 0.0), (45, -700.0), (45, 700.0)] {
                for waveform in [0.0, 1.0] {
                    let state = with(&[(WAVEFORM, waveform), (TUNING, cents as f32)]);
                    let y = render(&state, fs, settle + (1 << 15), &[(0, note(key, 64))]);
                    let hz = period_frequency(&y[settle..], fs).unwrap();
                    let error = 1200.0 * (hz / tempered_hz(key, cents)).log2();
                    assert!(
                        error.abs() < 1.0,
                        "key {key} {cents} cents wave {waveform} at {fs} Hz: {error} cents"
                    );
                }
            }
        }
    }

    /// The VCO alone, after C11 settles.
    fn vco(fs: f64, hz: f64, len: usize) -> (Vec<f32>, Vec<f32>) {
        let table = BlepTable::new();
        let mut vco = Vco::new(fs);
        let settle = (0.15 * fs) as usize;
        (0..settle + len)
            .map(|_| vco.tick(&table, hz / fs))
            .skip(settle)
            .unzip()
    }

    /// The bound is −80 dB; the square reads −96 dB at G5, and −87 dB with a state left a substep
    /// late (a crossing found a hair early, its state taken again), so it holds −90 dB.
    #[test]
    fn saw_and_square_stay_band_limited_to_g5() {
        let fs = 44100.0;
        let cases = [24, 36, 45, 60, 67, 72].map(|key| (key, 0.0));
        for (key, cents) in cases.into_iter().chain([(72, 700.0)]) {
            let hz = tempered_hz(key, cents);
            let (saw, square) = vco(fs, hz, 1 << 16);
            for (name, y) in [("saw", saw), ("square", square)] {
                let alias = alias_db(&y, hz, fs);
                assert!(
                    alias < -90.0,
                    "{name} key {key} {cents} cents: {alias:.1} dB"
                );
            }
        }
    }

    /// A whole period of the naive collector near 0.25 s, when C11 has settled: where it passes
    /// 10 % of its swing after its low as a share of the period from the saw's reset (between
    /// samples linearly), its peak, and its last sample before the next reset. After `k` samples
    /// the state is at time `k`; the saw resets at whole periods from 0.
    fn square_shape(fs: f64, hz: f64) -> (f64, f64, f64) {
        let table = BlepTable::new();
        let mut square = Square::new(fs);
        let len = (0.25 * fs) as usize;
        let naive: Vec<f64> = (0..len)
            .map(|_| {
                square.tick(&table, hz / fs);
                square.collector()
            })
            .collect();
        // naive[i] lies at time i + 1.
        let period = fs / hz;
        let start = ((len as f64 / period).floor() - 2.0) * period;
        let (k0, k1) = (
            start.ceil() as usize - 1,
            (start + period).floor() as usize - 1,
        );
        let cycle = &naive[k0..=k1];
        let (lowest, &low) = (cycle.iter().enumerate())
            .min_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        let peak = cycle.iter().copied().fold(0.0, f64::max);
        let level = low + 0.1 * (peak - low);
        let k = lowest + cycle[lowest..].iter().position(|&v| v > level).unwrap();
        let t10 = (k0 + k) as f64 + (level - cycle[k - 1]) / (cycle[k] - cycle[k - 1]);
        ((t10 - start) / period, peak, cycle[cycle.len() - 1])
    }

    #[test]
    fn square_rises_peaks_and_resets_where_the_switch_model_does() {
        let stated = [
            (24, 0.4550, 8.810, 7.603),
            (45, 0.5537, 9.009, 8.271),
            (72, 0.6529, 9.034, 8.871),
        ];
        let close = |measured: f64, stated: f64| (measured / stated - 1.0).abs() < 0.01;
        for fs in RATES {
            for (key, rise, peak, reset) in stated {
                let (r, p, v) = square_shape(fs, tempered_hz(key, 0.0));
                let at = format!("key {key} at {fs} Hz: {r:.4}, {p:.3} V, {v:.3} V");
                assert!(close(r, rise) && close(p, peak) && close(v, reset), "{at}");
            }
        }
    }

    fn pattern_state(steps: &[(usize, u8, bool)]) -> MargutteState {
        let mut state = MargutteState::default();
        for &(index, note, slide) in steps {
            state.patterns[2].steps[index] = Some(Step { note, slide });
        }
        state
    }

    #[test]
    fn gate_is_half_a_step_and_holds_into_a_slid_step() {
        let state = pattern_state(&[(0, 0, false), (1, 7, true), (3, 12, false)]);
        for fs in RATES {
            let mut module = Margutte::new(&state, fs);
            let sixteenth = time::samples(0.125, fs) as usize;
            let half = time::samples(0.0625, fs) as usize;
            let chord = EventKind::Chord(Some(Chord {
                key: 2,
                minor: false,
                octave: true,
            }));
            let pattern = EventKind::Pattern { index: 2, since: 0 };
            process(
                &mut module,
                1,
                BLOCK,
                &[(0, pattern), (0, chord), (0, step(0))],
            );
            assert_eq!(module.key, 38, "key 24 moved by Beatrice's 14");
            process(&mut module, sixteenth - 1, BLOCK, &[]);
            assert!(module.gate, "{fs} Hz: held into the slid step");
            process(&mut module, half, BLOCK, &[(0, step(1))]);
            assert_eq!(module.key, 45);
            assert!(module.gate, "{fs} Hz: up for half the slid step");
            process(&mut module, 2, BLOCK, &[]);
            assert!(!module.gate, "{fs} Hz: down after half the step");
            process(&mut module, sixteenth, BLOCK, &[(0, step(2))]);
            assert!(!module.gate, "{fs} Hz: a rest leaves it down");
            assert_eq!(module.key, 45);
        }
    }

    #[test]
    fn a_held_key_slides_and_its_note_off_drops_the_gate() {
        let mut module = Margutte::new(&MargutteState::default(), 48000.0);
        let events = [(0, note(40, 64)), (10, note(47, 120)), (20, note_off(40))];
        process(&mut module, 30, BLOCK, &events);
        assert_eq!(
            (module.key, module.gate),
            (47, true),
            "the older key's note off"
        );
        process(&mut module, 1, BLOCK, &[(0, note_off(47))]);
        assert!(!module.gate);
    }

    /// A held key's next note slides by SLIDE's 22 ms pole: half way in 15.2 ms, and within a cent
    /// of its note in 156, 144 and 101 ms from an octave, a fifth and a semitone below.
    #[test]
    fn a_slide_is_half_way_in_15_2_ms_and_within_a_cent_by_its_interval() {
        let close = |ms: f64, stated: f64, what: &str| {
            assert!((ms / stated - 1.0).abs() < 0.01, "{what}: {ms} ms");
        };
        for fs in RATES {
            for (interval, stated_ms) in [(12, 156.0), (7, 144.0), (1, 101.0)] {
                let mut module = Margutte::new(&MargutteState::default(), fs);
                process(&mut module, 10, BLOCK, &[(0, note(36, 64))]);
                process(&mut module, 1, BLOCK, &[(0, note(36 + interval, 64))]);
                let target = f64::from(36 + interval);
                let distance = f64::from(interval);
                let (mut half, mut within) = (None, None);
                for k in 1..(0.2 * fs) as usize {
                    let left = target - module.cv;
                    if half.is_none() && (left <= distance / 2.0) {
                        half = Some(k);
                    }
                    if within.is_none() && (left < 0.01) {
                        within = Some(k);
                    }
                    process(&mut module, 1, BLOCK, &[]);
                }
                let ms = |k: Option<usize>| 1000.0 * k.unwrap() as f64 / fs;
                let what = format!("{interval} keys at {fs} Hz");
                close(ms(half), 15.25, &format!("{what}: half way"));
                close(ms(within), stated_ms, &format!("{what}: within a cent"));
            }
        }
    }

    /// A step's slide glides the CV and its accent latches until the next step; a plain step
    /// jumps, a rest has neither.
    #[test]
    fn a_step_latches_its_accent_and_slide_until_the_next() {
        let mut state = pattern_state(&[(0, 0, false), (1, 12, true), (3, 7, false)]);
        state.patterns[2].accents[1] = true;
        state.patterns[2].accents[2] = true;
        let mut module = Margutte::new(&state, 44100.0);
        let pattern = EventKind::Pattern { index: 2, since: 0 };
        process(&mut module, 100, BLOCK, &[(0, pattern), (0, step(0))]);
        assert_eq!((module.cv, module.accent), (24.0, false), "a plain step");
        process(&mut module, 100, BLOCK, &[(0, step(1))]);
        assert!(
            (24.0 < module.cv) && (module.cv < 36.0) && module.accent,
            "a slid, accented step: {}",
            module.cv
        );
        process(&mut module, 1, BLOCK, &[(0, step(2))]);
        assert!(
            (!module.accent) && (!module.slide),
            "a rest's accent is not played"
        );
        assert_eq!(module.cv, 36.0, "SLIDE off: the CV at its note");
        process(&mut module, 1, BLOCK, &[(0, step(3))]);
        assert_eq!(module.cv, 31.0, "a plain step jumps");
    }

    /// Velocity 100 accents a MIDI note: DECAY is shorted, so its filter envelope falls faster.
    #[test]
    fn a_midi_note_accents_from_velocity_100() {
        let state = with(&[(DECAY, 1.0)]);
        let meg = |velocity: u8| {
            let mut module = Margutte::new(&state, 44100.0);
            process(&mut module, 13230, BLOCK, &[(0, note(36, velocity))]);
            (module.accent, module.control.meg())
        };
        let (plain, accented) = (meg(ACCENTED_FROM - 1), meg(ACCENTED_FROM));
        assert!((!plain.0) && accented.0);
        assert!(accented.1 < plain.1 - 1.0, "{accented:?} against {plain:?}");
    }

    /// The VCA closes 14 ms after the gate falls; the tail rule's bound is twice that and 1 s. The
    /// oversampler's taps hold nothing above 2^-24 when the VCA's current falls under its floor.
    /// An accented note's level path closes with the MEG line, which DECAY's short ends sooner.
    #[test]
    fn silent_without_a_note_and_a_released_note_reaches_exactly_0() {
        let plain = pattern_state(&[(0, 0, false)]);
        let mut accented = plain.clone();
        accented.patterns[2].accents[0] = true;
        accented.params[ACCENT] = 1.0;
        for (state, fs) in [&plain, &accented]
            .into_iter()
            .flat_map(|state| RATES.map(|fs| (state, fs)))
        {
            let len = (0.3 * fs) as usize;
            let y = render(state, fs, len, &[]);
            assert!(y.iter().all(|&x| x == 0.0), "{fs} Hz: no note");
            let events = [(0, EventKind::Pattern { index: 2, since: 0 }), (0, step(0))];
            let len = (1.1 * fs) as usize;
            let y = render(state, fs, len, &events);
            let half = time::samples(0.0625, fs) as usize;
            assert!(y[..half].iter().any(|&x| x != 0.0), "{fs} Hz: the note");
            let silent = silent_from(&y).expect("the note ends");
            assert!(silent > half, "{fs} Hz: the VCA's release");
            let last = y[silent - 1].abs();
            assert!(last < 2.0_f32.powi(-24), "{fs} Hz: ends from {last}");
            assert!(silent < half + (1.028 * fs) as usize, "{fs} Hz: {silent}");
        }
    }

    /// Every control at its ends, each pair of Cutoff, Resonance and Env mod at their four corners,
    /// Accent with each pair of Resonance and Cutoff.
    #[test]
    fn every_key_and_control_end_stays_finite_and_under_24_dbfs() {
        let ceiling = 10.0_f32.powf(24.0 / 20.0);
        // Tuning, Decay, Cutoff, Resonance, Env mod, Accent.
        let rows = [
            (-700.0, 0.0, 0.0, 0.0, 0.0, 1.0),
            (0.0, 0.5, 0.5, 0.5, 0.5, 0.5),
            (700.0, 1.0, 1.0, 1.0, 1.0, 1.0),
            (-700.0, 1.0, 1.0, 0.0, 1.0, 1.0),
            (700.0, 0.0, 0.0, 1.0, 0.0, 1.0),
            (0.0, 1.0, 1.0, 1.0, 0.0, 0.0),
            (0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
        ];
        for fs in RATES {
            // Every key for 10 ms, each sliding into the next, accented from key 64.
            let each = (0.01 * fs) as usize;
            let events: Vec<_> = (0..=127)
                .map(|key| {
                    let velocity = if key < 64 { 64 } else { ACCENTED_VELOCITY };
                    (usize::from(key) * each, note(key, velocity))
                })
                .collect();
            for waveform in [0.0, 1.0] {
                for (cents, decay, cutoff, resonance, env_mod, accent) in rows {
                    let state = with(&[
                        (WAVEFORM, waveform),
                        (TUNING, cents),
                        (DECAY, decay),
                        (CUTOFF, cutoff),
                        (RESONANCE, resonance),
                        (ENV_MOD, env_mod),
                        (ACCENT, accent),
                    ]);
                    let y = render(&state, fs, 128 * each, &events);
                    for (key, y) in y.chunks(each).enumerate() {
                        let peak = y.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                        let at = format!(
                            "key {key} wave {waveform} at {fs} Hz, Tuning {cents} Decay {decay} \
                             Cutoff {cutoff} Resonance {resonance} Env mod {env_mod} \
                             Accent {accent}"
                        );
                        assert!(peak.is_finite() && (peak < ceiling), "{at}: {peak}");
                    }
                }
            }
        }
    }

    fn note_peak(fs: f64, key: u8) -> f32 {
        let half = time::samples(0.0625, fs) as usize;
        let events = [(0, note(key, 64)), (half, note_off(key))];
        let y = render(&MargutteState::default(), fs, (0.1 * fs) as usize, &events);
        y.iter().fold(0.0, |peak, &x| peak.max(x.abs()))
    }

    /// Half a step of each key of the default octave, the saw.
    #[test]
    fn the_loudest_unaccented_note_at_the_defaults_peaks_at_full_scale() {
        let loudest = (24..=60)
            .map(|key| (note_peak(44100.0, key), key))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        assert_eq!(loudest.1, 39, "{loudest:?}");
        for fs in RATES {
            let peak = note_peak(fs, 39);
            assert!((peak - 1.0).abs() < 0.01, "{fs} Hz: {peak}");
        }
    }

    /// The saw at G5 through the filter at 4 and at 8 times the rate, Cutoff, Env mod and
    /// Resonance full with C62 at its peak: their windowed magnitude spectra to 20 kHz, as the
    /// oversamplers' phases differ, the 8 × one's extra stage delaying it.
    #[test]
    fn four_times_the_rate_is_within_45_db_of_eight_at_g5() {
        let i_f = cutoff_current(1.0, 1.0, 11.3, 0.0).0;
        for fs in RATES {
            let table = BlepTable::new();
            let increment = tempered_hz(79, 0.0) / fs;
            let spectra = [2, 3].map(|factor_log2| {
                let mut vco = Vco::new(fs);
                let (saw, _) = vco.rest(&table);
                let mut filter = Filter::new(fs, factor_log2, saw, i_f, 1.0);
                let y: Vec<f64> = (0..(0.4 * fs) as usize)
                    .map(|_| {
                        let (saw, _) = vco.tick(&table, increment);
                        f64::from(filter.tick(saw, i_f, 1.0, PEAK_IABC))
                    })
                    .skip((0.2 * fs) as usize)
                    .collect();
                magnitudes(&y, fs)
            });
            let (difference, total) = spectra[0].iter().zip(&spectra[1]).fold(
                (0.0, 0.0),
                |(difference, total), (four, eight)| {
                    (difference + (four - eight).powi(2), total + eight * eight)
                },
            );
            let db = 10.0 * (difference / total).log10();
            assert!(db < -45.0, "{fs} Hz: {db} dB");
        }
    }

    /// The magnitude spectrum to 20 kHz of the longest power-of-two start of `y`, Blackman–Harris
    /// windowed.
    fn magnitudes(y: &[f64], fs: f64) -> Vec<f64> {
        let n = 1 << y.len().ilog2();
        let mut windowed: Vec<f64> = (y[..n].iter().enumerate())
            .map(|(i, v)| {
                let x = std::f64::consts::TAU * i as f64 / n as f64;
                let window = 0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos()
                    - 0.01168 * (3.0 * x).cos();
                v * window
            })
            .collect();
        let fft = realfft::RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let mut spectrum = fft.make_output_vec();
        fft.process(&mut windowed, &mut spectrum).unwrap();
        let audible = (20000.0 * n as f64 / fs) as usize;
        spectrum[..=audible].iter().map(|c| c.norm()).collect()
    }

    fn pattern_note(step: u16, key: u8, velocity: u8) -> PatternNote {
        PatternNote {
            step,
            key,
            length: 1,
            velocity,
            flags: 0,
        }
    }

    #[test]
    fn accents_are_the_steps_own() {
        let mut pattern = MarguttePattern::default();
        pattern.set_value((3, 0), 0, 1);
        assert_eq!(pattern.value((3, 0), 0), 1, "a rest takes an accent");
        pattern.add(pattern_note(3, 30, ACCENTED_FROM - 1));
        assert_eq!(
            pattern.notes()[0].velocity,
            ACCENTED_VELOCITY,
            "add keeps it"
        );
        pattern.move_note((3, 30), (5, 31));
        assert_eq!(
            (pattern.value((3, 0), 0), pattern.value((5, 0), 0)),
            (1, 0),
            "the accent stays on its step",
        );
        assert_eq!(pattern.notes()[0].velocity, PLAIN_VELOCITY);
    }

    #[test]
    fn velocities_accent_from_100() {
        let mut pattern = MarguttePattern::default();
        pattern.add(pattern_note(0, 24, 0));
        pattern.set_velocity((0, 24), ACCENTED_FROM);
        assert!(pattern.accents[0]);
        pattern.set_velocity((0, 24), ACCENTED_FROM - 1);
        assert!(!pattern.accents[0]);
        pattern.set_velocity((1, 24), ACCENTED_FROM);
        assert!(!pattern.accents[1], "no note there");
    }

    #[test]
    fn decay_shows_the_meg_line_s_time_to_10_percent() {
        let table = (DECAY_TO_10_PERCENT_MS.into_iter().enumerate())
            .map(|(i, stated_ms)| (i as f32 / 4.0, stated_ms));
        // Between them, `Control`'s line measured at 44100 Hz.
        let between = [
            (0.125, 209.5),
            (0.375, 369.2),
            (0.625, 741.1),
            (0.875, 1605.1),
        ];
        for (decay, stated_ms) in table.chain(between) {
            let shown = f64::from(decay_to_10_percent_ms(decay));
            assert!(
                (shown / stated_ms - 1.0).abs() < 0.01,
                "DECAY {decay}: {shown} ms against {stated_ms}"
            );
        }
    }

    #[test]
    fn notes_follow_the_octave_and_stay_in_range() {
        let mut pattern = MarguttePattern {
            octave: 9,
            ..MarguttePattern::default()
        };
        pattern.steps[0] = Some(Step {
            note: 99,
            slide: true,
        });
        let notes = pattern.notes();
        assert_eq!(pattern.keys(), 48..=84, "the octave clamped to 3");
        assert_eq!((notes[0].key, notes[0].flags), (84, PatternNote::SLIDE));
        pattern.add(pattern_note(1, 47, PLAIN_VELOCITY));
        assert_eq!(pattern.notes().len(), 1, "a key below the range is dropped");
    }
}
