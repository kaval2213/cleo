//! Rabicano: a drum machine of ten circuit lines, each a model of an analog drum machine's voice
//! from its service notes' voicing board: diodes by Shockley's law and transistors by
//! Ebers–Moll, each solved by Newton's method per step, capacitors by implicit Euler.

use crate::circuit::{CircuitLine, CircuitMachine, FITTED_RATE, Voice};
use crate::drum_line::{Choke, Hits, Kit, line_names, line_param_ids, line_params};
use crate::{Line, LineState, PATTERNS, Pattern, State};
use cleo_dsp::Noise;
use cleo_dsp::math::exp;
use cleo_module::{Kind, Module, ModuleType, ParamDesc, Setup};
use serde::{Deserialize, Serialize};
use std::any::Any;

pub(crate) static RABICANO: ModuleType = ModuleType {
    id: "rabicano",
    kind: Kind::Instrument,
    inputs: 0,
    params: &PARAMS,
    indicators: &[],
    uses_patterns: true,
    follows: false,
    sequences: true,
    presets: &[],
};

/// A line's id, its MIDI key and its parameters' ids.
macro_rules! line {
    ($id:literal, $key:literal) => {
        (
            Line {
                id: $id,
                name: concat!("rabicano-", $id),
                key: $key,
            },
            line_param_ids!($id),
        )
    };
}

/// General MIDI's percussion keys.
const LINE_IDS: [(Line, [&str; 2]); 10] = [
    line!("bass", 36),
    line!("snare", 38),
    line!("tom-low", 45),
    line!("tom-high", 48),
    line!("clap", 39),
    line!("rim", 37),
    line!("closed-hat", 42),
    line!("open-hat", 46),
    line!("crash", 49),
    line!("ride", 51),
];

const LINES: [Line; 10] = {
    let mut lines = [LINE_IDS[0].0; 10];
    let mut index = 0;
    while index < lines.len() {
        lines[index] = LINE_IDS[index].0;
        index += 1;
    }
    lines
};

static PARAMS: [ParamDesc; 2 * LINES.len()] = {
    let mut ids = [["", ""]; 10];
    let mut index = 0;
    while index < ids.len() {
        ids[index] = LINE_IDS[index].1;
        index += 1;
    }
    line_params(&ids)
};

/// A closed hat cuts the open hat's ring; the cymbals ring on.
fn choke(id: &str) -> Option<Choke> {
    let rank = match id {
        "closed-hat" => 0,
        "open-hat" => 1,
        _ => return None,
    };
    Some(Choke { group: 0, rank })
}

/// The line's voice with its accent volts at levels 1–4 and its gain `G` in dB on the voice's
/// volts.
fn circuit_line(id: &str) -> CircuitLine {
    let line = |voice: fn(f64) -> Box<dyn Voice>, accents, gain_db: f64| CircuitLine {
        voice,
        accents,
        gain: 10.0_f64.powf(gain_db / 20.0),
        choke: choke(id),
    };
    match id {
        "bass" => line(|rate| Box::new(Bass::new(rate)), BASS_ACCENTS, -5.7),
        // shortcut: the lines but the Bass are silent until their voices' steps.
        _ => line(|_| Box::new(Silent), BASS_ACCENTS, 0.0),
    }
}

fn lines() -> Vec<CircuitLine> {
    LINES.iter().map(|line| circuit_line(line.id)).collect()
}

struct Silent;

impl Voice for Silent {
    fn start(&mut self, _accent: f64, _dt: f64) {}

    fn tick(&mut self) -> f64 {
        0.0
    }
}

const VT: f64 = 0.02585;
/// The 1SS133, taken as a 1N4148.
const DIODE_IS: f64 = 2.52e-9;
const DIODE_N: f64 = 1.752;
/// The 2SC2603 at hFE class F.
const BJT_IS: f64 = 1e-14;
const BETA_F: f64 = 400.0;

/// The root of `f` (its value and slope) from `x`, each step at most `max_step`, until a step
/// is under `tolerance` or after 60.
fn newton(mut x: f64, tolerance: f64, max_step: f64, f: impl Fn(f64) -> (f64, f64)) -> f64 {
    for _ in 0..60 {
        let (y, slope) = f(x);
        let step = (y / slope).clamp(-max_step, max_step);
        x -= step;
        if step.abs() < tolerance {
            break;
        }
    }
    x
}

/// A diode's current at `v` and its slope.
fn diode(v: f64) -> (f64, f64) {
    let e = exp((v / (DIODE_N * VT)).min(40.0));
    (DIODE_IS * (e - 1.0), DIODE_IS * e / (DIODE_N * VT))
}

/// The current through a diode in series with `r` for a drop `v` across both, and its slope.
fn diode_resistor(v: f64, r: f64) -> (f64, f64) {
    if v <= 0.0 {
        return diode(v);
    }
    let i = newton((v / r).min(1e-2) * 0.5, 1e-15, f64::INFINITY, |i| {
        let (d, slope) = diode(v - i * r);
        (i - d, 1.0 + slope * r)
    });
    let slope = diode(v - i * r).1;
    (i, slope / (1.0 + slope * r))
}

/// A capacitor at `vc` one step `dt` on, charged from `source` through a diode and `r`,
/// discharged by `load` (its current at a voltage and the slope).
fn charge(vc: f64, source: f64, r: f64, c: f64, dt: f64, load: impl Fn(f64) -> (f64, f64)) -> f64 {
    newton(vc, 1e-9, f64::INFINITY, |v| {
        let (i, slope) = diode_resistor(source - v, r);
        let (current, load_slope) = load(v);
        (c * (v - vc) / dt - i + current, c / dt + slope + load_slope)
    })
}

/// The node `r_in` from `v_in` feeds into two antiparallel diodes and `r_load` to ground.
fn antiparallel_clamp(v_in: f64, r_in: f64, r_load: f64, v_last: f64) -> f64 {
    newton(v_last, 1e-12, f64::INFINITY, |v| {
        let (i, slope) = diode(v.abs());
        (
            (v - v_in) / r_in + i.copysign(v) + v / r_load,
            1.0 / r_in + slope + 1.0 / r_load,
        )
    })
}

/// The 909's VCA transistor: its base fed from `v_envelope` through 470k, its emitter on a 47 Ω
/// node carrying the signal (millivolts), its collector at an op amp's virtual ground, so `V_ce`
/// is about 0 and the collector current about `−I_b (1 + β_R v / V_T)`: the signal times the
/// envelope, plus the envelope itself. The collector current and the base's volts.
fn saturated_vca(v_envelope: f64, v_emitter: f64, vb_last: f64, beta_r: f64) -> (f64, f64) {
    const R_BASE: f64 = 470e3;
    // An exponential junction: steps damped to 4 V_T.
    let vb = newton(vb_last, 1e-12, 4.0 * VT, |vb| {
        let forward = exp(((vb - v_emitter) / VT).min(80.0));
        let reverse = exp((vb / VT).min(80.0));
        let ib = BJT_IS * ((forward - 1.0) / BETA_F + (reverse - 1.0) / beta_r);
        let slope = BJT_IS * (forward / BETA_F + reverse / beta_r) / VT;
        (ib - (v_envelope - vb) / R_BASE, slope + 1.0 / R_BASE)
    });
    let forward = exp((vb - v_emitter) / VT);
    let reverse = exp(vb / VT);
    let ic = BJT_IS * (forward - reverse) - BJT_IS / beta_r * (reverse - 1.0);
    (ic, vb)
}

/// Node E per level 1–4: the manual's unaccented third of the amplitude to the fit.
const BASS_ACCENTS: [f64; 4] = [8.0, 10.2167, 12.4333, 14.65];
/// The CPU's TRIG pulse.
const TRIGGER_S: f64 = 2e-3;
/// The panel's Tune (VR2), Decay (VR5) and Attack (VR3) as fitted to the reference sample.
const BASS_TUNE: f64 = 100e3;
const BASS_DECAY: f64 = 350e3;
const BASS_ATTACK: f64 = 337.5;
/// Unsettled by the scan, fitted: Q12's and Q6's reverse beta, ENV1's and ENV2's sources as
/// shares of E, `IC13b`'s turning threshold.
const BASS_BETA_R: f64 = 32.7;
const BASS_ENV1: f64 = 0.2;
const BASS_ENV2: f64 = 0.148;
const BASS_THRESHOLD: f64 = 4.53;
const BASS_SEED: u32 = 2463534242;
/// The noise generator's swing at the fitted rate.
const BASS_NOISE_V: f64 = 2.1;

/// The TR-909's bass drum (Roland, TR-909 service notes, 1984, the voicing board, p. 11), at
/// `IC11a`'s output in volts with Level (VR4) at 100k.
struct Bass {
    /// The noise's swing, white at the circuit's rate, so its level in the audio band is the
    /// fitted rate's.
    noise_volts: f64,
    tune: f64,
    accent: f64,
    dt: f64,
    steps: u32,
    c5: f64,
    c5_last: f64,
    c7: f64,
    c8: f64,
    c9: f64,
    c11: f64,
    c12: f64,
    c13: f64,
    /// The pulse's nodes: C2's far end, P and Q9's emitter.
    x: f64,
    p: f64,
    y: f64,
    triangle: f64,
    direction: f64,
    shaped: f64,
    vb12: f64,
    vb6: f64,
    noise: Noise,
}

impl Bass {
    fn new(rate: f64) -> Self {
        Self {
            noise_volts: BASS_NOISE_V * (rate / FITTED_RATE).sqrt(),
            tune: BASS_TUNE,
            accent: 0.0,
            dt: 0.0,
            steps: 0,
            c5: 0.0,
            c5_last: 0.0,
            c7: 0.0,
            c8: 0.0,
            c9: 0.0,
            c11: 0.0,
            c12: 0.0,
            c13: 0.0,
            x: 0.0,
            p: 0.0,
            y: 0.0,
            triangle: 0.0,
            direction: 1.0,
            shaped: 0.0,
            vb12: 0.0,
            vb6: 0.0,
            noise: Noise::new(BASS_SEED),
        }
    }
}

impl Voice for Bass {
    fn start(&mut self, accent: f64, dt: f64) {
        *self = Self {
            accent,
            dt,
            noise_volts: self.noise_volts,
            tune: self.tune,
            ..Self::new(FITTED_RATE)
        };
    }

    fn tick(&mut self) -> f64 {
        let dt = self.dt;
        // Node E, Q2's emitter, during TRIG (p. 5).
        let e = if f64::from(self.steps) * dt < TRIGGER_S {
            self.accent
        } else {
            0.0
        };
        self.steps = self.steps.saturating_add(1);
        // ENV3, the pitch: D7 and R21 2.2k into C9 0.33µ; out through R57 22k + Tune and R26 330k.
        let r_tune = 22e3 + self.tune;
        let pitch_load = 1.0 / r_tune + 1.0 / 330e3;
        self.c9 = charge(self.c9, e, 2.2e3, 0.33e-6, dt, |v| {
            (v * pitch_load, pitch_load)
        });
        // Q3's gate: C7 33n through D6 and R20 6.8k, out through R18 + R17 940k.
        self.c7 = charge(self.c7, e, 6.8e3, 0.033e-6, dt, |v| {
            (v / 940e3, 1.0 / 940e3)
        });
        // ENV1, the amplitude: while half of C7 is above 0.6 V, R35 1.8k and D9 from its source
        // into C8 0.33µ; out through R58 47k + Decay and R54 470k into Q12's base.
        let source = if self.c7 / 2.0 > 0.6 {
            BASS_ENV1 * self.accent
        } else {
            0.0
        };
        let (r_decay, vb12) = (47e3 + BASS_DECAY, self.vb12);
        self.c8 = charge(self.c8, source, 1.8e3, 0.33e-6, dt, |v| {
            let base = if v > vb12 { 1.0 / 470e3 } else { 0.0 };
            (
                v / r_decay + (v - vb12).max(0.0) / 470e3,
                1.0 / r_decay + base,
            )
        });
        // ENV2, the attack: R41 22k from its source into C12 33n; out through R42 470k into Q6's
        // base.
        self.c12 += dt
            * ((BASS_ENV2 * e - self.c12) / 22e3 - (self.c12 - self.vb6).max(0.0) / 470e3)
            / 0.033e-6;
        // The VCO: IC12a gives 150k/330k V_C9 + 150k/1.5M 15 V, IC12b and Q10 its sign, IC13a
        // integrates it into R59 47k and C14 33n, IC13b turns at the threshold.
        let control = 150.0 / 330.0 * self.c9 + 1.5;
        self.triangle += self.direction * control / (47e3 * 0.033e-6) * dt;
        if self.triangle > BASS_THRESHOLD {
            (self.triangle, self.direction) = (2.0 * BASS_THRESHOLD - self.triangle, -1.0);
        } else if self.triangle < -BASS_THRESHOLD {
            (self.triangle, self.direction) = (-2.0 * BASS_THRESHOLD - self.triangle, 1.0);
        }
        // The sine shaper: R52 10k into D10, D11; R53 2.2k and R43 47 to Q12's emitter.
        self.shaped = antiparallel_clamp(self.triangle, 10e3, 2247.0, self.shaped);
        // The pulse: Q8 follows E (R5 100k) and the pitch envelope (R6 22k) onto C5 6.8n (R14
        // 22k); C2 3.3n and R7 100k into P (R15 100k to ground); Q9 follows P, C3 4.7n from P to
        // Q9's emitter.
        let base8 = (e / 100e3 + self.c9 / 22e3) / (1.0 / 100e3 + 1.0 / 22e3);
        self.c5 = (base8 - 0.6).max(self.c5 - dt * self.c5 / (22e3 * 6.8e-9));
        let on = if self.p > 0.6 { 1.0 } else { 0.0 };
        let (a11, a12) = (3.3e-9 / dt + 1.0 / 100e3, -1.0 / 100e3);
        let (a21, a22) = (1.0 / 100e3, -2.0 / 100e3 + 4.7e-9 / dt * (on - 1.0));
        let b1 = 3.3e-9 / dt * (self.c5 - self.c5_last + self.x);
        let b2 = 4.7e-9 / dt * (on * 0.6 + self.y - self.p);
        let determinant = a11 * a22 - a12 * a21;
        self.x = (b1 * a22 - a12 * b2) / determinant;
        self.p = (a11 * b2 - a21 * b1) / determinant;
        self.c5_last = self.c5;
        self.y = (self.p - 0.6).max(0.0);
        // The noise: the shift registers (white here) through C15, R46 4.7k, C13 0.1µ, R45 4.7k
        // into node N.
        let noise = self.noise_volts * f64::from(self.noise.next().expect("endless"));
        self.c13 += dt * ((noise - self.c13) / 4.7e3 - self.c13 / (4.7e3 + 330.0)) / 0.1e-6;
        // Node N: the pulse through C11 0.47µ and R44 22k, the noise, R56 330 to ground; Attack
        // and R55 47 to Q6's emitter.
        let i11 = (self.y - self.c11) / 22e3;
        self.c11 += dt * i11 / 0.47e-6;
        let n = (i11 + self.c13 / 4.7e3) / (1.0 / 330.0 + 1.0 / (BASS_ATTACK + 47.0) + 1.0 / 4.7e3);
        let emitter12 = self.shaped * 47.0 / 2247.0;
        let (ic12, vb12) = saturated_vca(self.c8, emitter12, self.vb12, BASS_BETA_R);
        let emitter6 = n * 47.0 / (BASS_ATTACK + 47.0);
        let (ic6, vb6) = saturated_vca(self.c12, emitter6, self.vb6, BASS_BETA_R);
        (self.vb12, self.vb6) = (vb12, vb6);
        // IC11a with Level (VR4) at 100k.
        100e3 * (ic12 + ic6)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RabicanoKit;

impl Kit for RabicanoKit {
    const LINES: &'static [Line] = &LINES;
    const NAMES: &'static [&'static str] = &line_names(&LINES);
    type Values = [Option<u8>; 2];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RabicanoState {
    #[serde(skip)]
    params: Vec<f32>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<Hits<RabicanoKit>>,
    #[serde(deserialize_with = "crate::drum_line::line_states::<RabicanoKit, _>")]
    lines: Vec<LineState>,
}

impl Default for RabicanoState {
    fn default() -> Self {
        Self {
            params: PARAMS.iter().map(|desc| desc.default).collect(),
            patterns: vec![Hits::default(); usize::from(PATTERNS)],
            lines: vec![LineState::Normal; LINES.len()],
        }
    }
}

impl State for RabicanoState {
    fn module_type(&self) -> &'static ModuleType {
        &RABICANO
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(CircuitMachine::new(
            self.patterns.clone(),
            &self.lines,
            &self.params,
            lines(),
            setup,
        ))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Rabicano(self.patterns[usize::from(index)].clone()))
    }

    fn lines(&self) -> &'static [Line] {
        RabicanoKit::LINES
    }

    fn line_states(&self) -> &[LineState] {
        &self.lines
    }

    fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        self.lines.copy_from_slice(states);
        Box::new(self.lines.clone())
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Rabicano(hits) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = hits.clone();
        Box::new((index, hits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleState;
    use crate::circuit::factor_log2;
    use crate::drum_line::{DECAY, PITCH};
    use crate::test_events::{BLOCK, process, step};
    use cleo_dsp::test_util::{RATES, period_frequency, silent_from};
    use cleo_module::EventKind;

    /// The rate a circuit runs at for `fs`.
    fn circuit_rate(fs: f64) -> f64 {
        fs * f64::from(1 << factor_log2(fs))
    }

    /// The Bass at `fs`'s circuit rate, transposed by `rho`, for `len` steps: each step's
    /// output, triangle and C9.
    fn bass(fs: f64, accent: f64, rho: f64, tune: f64, len: usize) -> Vec<[f64; 3]> {
        let rate = circuit_rate(fs);
        let mut bass = Bass::new(rate);
        bass.tune = tune;
        bass.start(accent, rho / rate);
        (0..len)
            .map(|_| [bass.tick(), bass.triangle, bass.c9])
            .collect()
    }

    /// The highest RMS over 50 ms.
    fn loudness(y: &[f64], rate: f64) -> f64 {
        let window = (0.05 * rate) as usize;
        let mut sum: f64 = y[..window].iter().map(|x| x * x).sum();
        let mut most = sum;
        for k in window..y.len() {
            sum += y[k] * y[k] - y[k - window] * y[k - window];
            most = most.max(sum);
        }
        (most / window as f64).sqrt()
    }

    #[test]
    fn every_key_is_as_listed() {
        let keys = [
            ("bass", 36),
            ("rim", 37),
            ("snare", 38),
            ("clap", 39),
            ("closed-hat", 42),
            ("tom-low", 45),
            ("open-hat", 46),
            ("tom-high", 48),
            ("crash", 49),
            ("ride", 51),
        ];
        for (id, key) in keys {
            let line = LINES.iter().find(|line| line.id == id).unwrap();
            assert_eq!(line.key, key, "{id}");
        }
        assert_eq!(LINES.len(), keys.len());
    }

    #[test]
    fn the_bass_rests_at_its_vcos_pitch() {
        let rest_hz = 1.5 / (4.0 * 47e3 * 33e-9 * BASS_THRESHOLD);
        for fs in RATES {
            let rate = circuit_rate(fs);
            for rho in [0.5, 1.0, 2.0] {
                let len = (1.2 * rate) as usize;
                let triangle: Vec<f32> = (bass(fs, BASS_ACCENTS[3], rho, BASS_TUNE, len).iter())
                    .skip((0.7 * rate) as usize)
                    .map(|step| step[1] as f32)
                    .collect();
                let frequency = period_frequency(&triangle, rate).unwrap();
                let cents = 1200.0 * (frequency / (rho * rest_hz)).log2();
                assert!(cents.abs() < 1.0, "ρ {rho} at {fs} Hz: {cents} cents");
            }
        }
    }

    #[test]
    fn the_pitch_envelope_falls_with_its_time_constant_at_tunes_ends() {
        for fs in RATES {
            let rate = circuit_rate(fs);
            for tune in [0.0, 100e3] {
                let r = 1.0 / (1.0 / (22e3 + tune) + 1.0 / 330e3);
                let tau = 0.33e-6 * r;
                let steps = bass(fs, BASS_ACCENTS[3], 1.0, tune, (0.1 * rate) as usize);
                let from = (0.01 * rate) as usize;
                let to = from + (tau * rate).round() as usize;
                let measured = (to - from) as f64 / rate / (steps[from][2] / steps[to][2]).ln();
                assert!(
                    (measured / tau - 1.0).abs() < 0.01,
                    "Tune {tune} at {fs} Hz: {measured} s against {tau} s"
                );
            }
        }
    }

    #[test]
    fn the_bass_at_level_4_is_9_2_db_over_level_1() {
        for fs in RATES {
            let rate = circuit_rate(fs);
            let heard = |accent| {
                let steps = bass(fs, accent, 1.0, BASS_TUNE, (0.3 * rate) as usize);
                let y: Vec<f64> = steps.iter().map(|step| step[0]).collect();
                loudness(&y, rate)
            };
            let db = 20.0 * (heard(BASS_ACCENTS[3]) / heard(BASS_ACCENTS[0])).log10();
            assert!((db - 9.2).abs() < 0.1, "{db} dB at {fs} Hz");
        }
    }

    fn setup(fs: f64) -> Setup {
        Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
        }
    }

    /// `len` frames of `line` hit at `level` on step 0 with its Pitch and Decay.
    fn render(fs: f64, line: usize, level: u8, pitch: f32, decay: f32, len: usize) -> Vec<f32> {
        let mut state = ModuleState::new("rabicano").unwrap();
        let mut pattern = state.cleared_pattern().unwrap();
        pattern.hits_mut().unwrap().set_level(0, line, level);
        state.set_pattern(0, pattern);
        let param = |index: usize, value| EventKind::Param {
            index: index as u16,
            value,
        };
        let events = [
            (0, param(2 * line, pitch)),
            (0, param(2 * line + 1, decay)),
            (0, step(0)),
        ];
        process(&mut *state.build(&setup(fs)), len, BLOCK, &events)
    }

    #[test]
    fn the_tail_reaches_exactly_zero() {
        let heard = render(44100.0, 0, 4, PITCH.default, DECAY.default, 66150);
        let end = silent_from(&heard).unwrap();
        assert!((1..heard.len()).contains(&end), "{end}");
    }

    #[test]
    fn every_level_and_extreme_stays_finite_and_within_24_dbfs() {
        let bound = 10.0_f32.powf(24.0 / 20.0);
        for fs in RATES {
            for level in 1..=4 {
                for (pitch, decay) in [
                    (PITCH.min, DECAY.min),
                    (PITCH.min, DECAY.max),
                    (PITCH.max, DECAY.min),
                    (PITCH.max, DECAY.max),
                ] {
                    let heard = render(fs, 0, level, pitch, decay, (0.5 * fs) as usize);
                    let peak = heard.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                    assert!(
                        heard.iter().all(|x| x.is_finite()) && (peak > 0.0) && (peak <= bound),
                        "level {level}, Pitch {pitch}, Decay {decay} at {fs} Hz: {peak}"
                    );
                }
            }
        }
    }
}
