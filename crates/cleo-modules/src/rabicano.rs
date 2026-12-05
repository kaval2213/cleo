//! Rabicano: a drum machine of ten circuit lines, each a model of an analog drum machine's voice
//! from its service notes' voicing board: diodes by Shockley's law and transistors by
//! Ebers–Moll, each solved by Newton's method per step, capacitors by implicit Euler, the
//! linear filters and high-Q resonators by the trapezoidal rule.

use crate::circuit::{CircuitLine, CircuitMachine, Voice};
use crate::drum_line::{Choke, Hits, Kit, line_names, line_param_ids, line_params};
use crate::metal::{Cymbal, CymbalSettings, Hat, HatSettings, METAL_ACCENTS, PERIODS};
use crate::{Line, LineState, PATTERNS, Pattern, State};
use cleo_dsp::math::{exp, tanh};
use cleo_module::{Kind, Module, ModuleType, ParamDesc, Setup};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::LN_2;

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
    let line = |voice: fn() -> Box<dyn Voice>, accents, gain_db: f64| CircuitLine {
        voice,
        accents,
        gain: 10.0_f64.powf(gain_db / 20.0),
        level_gains_db: [0.0; 4],
        choke: choke(id),
    };
    match id {
        "bass" => line(|| Box::new(Bass::new()), BASS_ACCENTS, -4.9),
        "snare" => line(|| Box::new(Snare::new()), BASS_ACCENTS, -26.7),
        "tom-low" => line(|| Box::new(Tom::new(&TOM_LOW)), BASS_ACCENTS, -22.0),
        "tom-high" => line(|| Box::new(Tom::new(&TOM_HIGH)), BASS_ACCENTS, -13.5),
        "clap" => CircuitLine {
            level_gains_db: CLAP_LEVEL_GAINS_DB,
            ..line(|| Box::new(Clap::new()), BASS_ACCENTS, 7.4)
        },
        "rim" => CircuitLine {
            level_gains_db: RIM_LEVEL_GAINS_DB,
            ..line(|| Box::new(RimShot::new()), BASS_ACCENTS, -34.4)
        },
        "closed-hat" => line(|| Box::new(Hat::new(&CLOSED_HAT)), METAL_ACCENTS, -1.5),
        "open-hat" => line(|| Box::new(Hat::new(&OPEN_HAT)), METAL_ACCENTS, -2.9),
        "crash" => line(|| Box::new(Cymbal::new(&CRASH)), METAL_ACCENTS, 5.3),
        "ride" => line(|| Box::new(Cymbal::new(&RIDE)), METAL_ACCENTS, -4.1),
        _ => unreachable!("{id} is not a Rabicano line"),
    }
}

fn lines() -> Vec<CircuitLine> {
    LINES.iter().map(|line| circuit_line(line.id)).collect()
}

pub(crate) const VT: f64 = 0.02585;
/// The 1SS133, taken as a 1N4148.
pub(crate) const DIODE_IS: f64 = 2.52e-9;
pub(crate) const DIODE_N: f64 = 1.752;
/// The 2SC2603 at hFE class F.
pub(crate) const BJT_IS: f64 = 1e-14;
pub(crate) const BETA_F: f64 = 400.0;
/// Unsettled by the scan, fitted on the Bass and taken by every voice: the VCA transistors'
/// reverse beta, the VCOs' turning threshold.
const BETA_R: f64 = 32.7;
const THRESHOLD: f64 = 4.53;
/// The CPU's TRIG pulse.
const TRIGGER_S: f64 = 2e-3;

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
pub(crate) fn diode(v: f64) -> (f64, f64) {
    let e = exp((v / (DIODE_N * VT)).min(40.0));
    (DIODE_IS * (e - 1.0), DIODE_IS * e / (DIODE_N * VT))
}

/// The current through a diode in series with `r` for a drop `v` across both, and its slope.
/// Solved on the diode's voltage from above the root, where the diode alone would carry `v / r`:
/// the residual is convex and rising there, so Newton falls onto the root without overshooting.
fn diode_resistor(v: f64, r: f64) -> (f64, f64) {
    if v <= 0.0 {
        return diode(v);
    }
    // ln(1 + v / (r I_S)) bounded above by its binary exponent's bits: no libm, the same bits
    // everywhere.
    let octaves = ((1.0 + v / (r * DIODE_IS)).to_bits() >> 52) as f64 - 1022.0;
    let mut vd = v.min(DIODE_N * VT * LN_2 * octaves);
    for _ in 0..60 {
        let (d, slope) = diode(vd);
        let step = (d - (v - vd) / r) / (slope + 1.0 / r);
        vd -= step;
        if step < 1e-13 {
            break;
        }
    }
    let slope = diode(vd).1;
    ((v - vd) / r, slope / (1.0 + slope * r))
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

/// The 909's VCA transistor: its base fed from `v_envelope` through `r_base`, its emitter on a
/// 47 Ω node carrying the signal (millivolts), its collector at an op amp's virtual ground, so
/// `V_ce` is about 0 and the collector current about `−I_b (1 + β_R v / V_T)`: the signal times
/// the envelope, plus the envelope itself. The collector current and the base's volts.
fn saturated_vca(v_envelope: f64, v_emitter: f64, vb_last: f64, r_base: f64) -> (f64, f64) {
    // An exponential junction: steps damped to 4 V_T.
    let vb = newton(vb_last, 1e-12, 4.0 * VT, |vb| {
        let forward = exp(((vb - v_emitter) / VT).min(80.0));
        let reverse = exp((vb / VT).min(80.0));
        let ib = BJT_IS * ((forward - 1.0) / BETA_F + (reverse - 1.0) / BETA_R);
        let slope = BJT_IS * (forward / BETA_F + reverse / BETA_R) / VT;
        (ib - (v_envelope - vb) / r_base, slope + 1.0 / r_base)
    });
    let forward = exp((vb - v_emitter) / VT);
    let reverse = exp(vb / VT);
    let ic = BJT_IS * (forward - reverse) - BJT_IS / BETA_R * (reverse - 1.0);
    (ic, vb)
}

/// A capacitor at `vc` one step `dt` on, charged from `source` through a diode and `r_source`,
/// discharged through `loads` (each a conductance and its far end's volts); Newton only while
/// the diode conducts.
pub(crate) fn envelope(
    vc: f64,
    source: f64,
    c: f64,
    dt: f64,
    r_source: f64,
    loads: &[(f64, f64)],
) -> f64 {
    let g: f64 = loads.iter().map(|load| load.0).sum();
    let far: f64 = loads.iter().map(|load| load.0 * load.1).sum();
    if source - vc > 0.3 {
        return charge(vc, source, r_source, c, dt, |v| (g * v - far, g));
    }
    (c * vc / dt + far) / (c / dt + g)
}

/// The envelopes' usual charging resistance, the diode's own.
pub(crate) const R_DIODE: f64 = 100.0;

/// An analog section `b(s) / a(s)` (coefficients of `s²`, `s`, 1) by the bilinear transform at
/// a step, the trapezoidal rule on its capacitors.
pub(crate) struct Section {
    b: [f64; 3],
    a: [f64; 3],
    x: [f64; 2],
    y: [f64; 2],
}

/// An analog section's numerator and denominator.
pub(crate) type Analog = ([f64; 3], [f64; 3]);

impl Section {
    pub(crate) fn new((b, a): Analog, dt: f64) -> Self {
        let k = 2.0 / dt;
        let z = |c: [f64; 3]| {
            [
                c[0] * k * k + c[1] * k + c[2],
                2.0 * (c[2] - c[0] * k * k),
                c[0] * k * k - c[1] * k + c[2],
            ]
        };
        Self {
            b: z(b),
            a: z(a),
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    pub(crate) fn tick(&mut self, x: f64) -> f64 {
        let [b, a] = [self.b, self.a];
        let y =
            (b[0] * x + b[1] * self.x[0] + b[2] * self.x[1] - a[1] * self.y[0] - a[2] * self.y[1])
                / a[0];
        (self.x, self.y) = ([x, self.x[0]], [y, self.y[0]]);
        y
    }
}

/// A unity-gain Sallen–Key low pass of `r1`, `r2`, the capacitor to the output and the one to
/// ground.
pub(crate) const fn sallen_key_lowpass(r1: f64, r2: f64, c_feedback: f64, c_ground: f64) -> Analog {
    (
        [0.0, 0.0, 1.0],
        [r1 * r2 * c_feedback * c_ground, c_ground * (r1 + r2), 1.0],
    )
}

/// A unity-gain Sallen–Key high pass of `c1`, `c2`, the resistor to the output and the one to
/// ground.
const fn sallen_key_highpass(r_feedback: f64, r_ground: f64, c1: f64, c2: f64) -> Analog {
    (
        [1.0, 0.0, 0.0],
        [
            1.0,
            (c1 + c2) / (c1 * c2 * r_ground),
            1.0 / (c1 * c2 * r_feedback * r_ground),
        ],
    )
}

pub(crate) const fn rc_highpass(rc: f64) -> Analog {
    ([0.0, rc, 0.0], [0.0, rc, 1.0])
}

const fn rc_lowpass(rc: f64) -> Analog {
    ([0.0, 0.0, 1.0], [0.0, rc, 1.0])
}

/// The snare's and toms' VCO: a comparator with hysteresis, a 4069 inverter powered from VDD and
/// VSS, an integrator of 47k and `c`. The triangle falls at `VDD / (47k c)` and rises at
/// `|VSS| / (47k c)` between ±the threshold; held at 0, falling, while TRIG resets it.
struct Vco {
    c: f64,
    triangle: f64,
    direction: f64,
}

impl Vco {
    const fn new(c: f64) -> Self {
        Self {
            c,
            triangle: 0.0,
            direction: -1.0,
        }
    }

    fn step(&mut self, vdd: f64, vss: f64, dt: f64, reset: bool) -> f64 {
        if reset {
            (self.triangle, self.direction) = (0.0, -1.0);
            return 0.0;
        }
        let supply = if self.direction < 0.0 { vdd } else { -vss };
        let rate = supply / (47e3 * self.c);
        self.triangle += self.direction * rate * dt;
        if self.triangle > THRESHOLD {
            (self.triangle, self.direction) = (2.0 * THRESHOLD - self.triangle, -1.0);
        } else if self.triangle < -THRESHOLD {
            (self.triangle, self.direction) = (-2.0 * THRESHOLD - self.triangle, 1.0);
        }
        self.triangle
    }
}

/// Node E per level 1–4: the manual's unaccented third of the amplitude to the fit.
const BASS_ACCENTS: [f64; 4] = [8.0, 10.2167, 12.4333, 14.65];
/// The panel's Tune (VR2), Decay (VR5) and Attack (VR3) as fitted to the reference sample.
const BASS_TUNE: f64 = 98e3;
const BASS_DECAY: f64 = 363.6e3;
const BASS_ATTACK: f64 = 497.1;
/// Unsettled by the scan, fitted: ENV1's and ENV2's sources as shares of E.
const BASS_ENV1: f64 = 0.188;
const BASS_ENV2: f64 = 0.218;
/// The noise generator's swing at this voice.
const BASS_NOISE_V: f64 = 2.1;

/// The TR-909's bass drum (Roland, TR-909 service notes, 1984, the voicing board, p. 11), at
/// `IC11a`'s output in volts with Level (VR4) at 100k.
struct Bass {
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
}

impl Bass {
    fn new() -> Self {
        Self {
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
        }
    }
}

impl Voice for Bass {
    fn start(&mut self, accent: f64, dt: f64) {
        *self = Self {
            accent,
            dt,
            tune: self.tune,
            ..Self::new()
        };
    }

    fn tick(&mut self, noise: f64) -> f64 {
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
        if self.triangle > THRESHOLD {
            (self.triangle, self.direction) = (2.0 * THRESHOLD - self.triangle, -1.0);
        } else if self.triangle < -THRESHOLD {
            (self.triangle, self.direction) = (-2.0 * THRESHOLD - self.triangle, 1.0);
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
        let noise = BASS_NOISE_V * noise;
        self.c13 += dt * ((noise - self.c13) / 4.7e3 - self.c13 / (4.7e3 + 330.0)) / 0.1e-6;
        // Node N: the pulse through C11 0.47µ and R44 22k, the noise, R56 330 to ground; Attack
        // and R55 47 to Q6's emitter.
        let i11 = (self.y - self.c11) / 22e3;
        self.c11 += dt * i11 / 0.47e-6;
        let n = (i11 + self.c13 / 4.7e3) / (1.0 / 330.0 + 1.0 / (BASS_ATTACK + 47.0) + 1.0 / 4.7e3);
        let emitter12 = self.shaped * 47.0 / 2247.0;
        let (ic12, vb12) = saturated_vca(self.c8, emitter12, self.vb12, 470e3);
        let emitter6 = n * 47.0 / (BASS_ATTACK + 47.0);
        let (ic6, vb6) = saturated_vca(self.c12, emitter6, self.vb6, 470e3);
        (self.vb12, self.vb6) = (vb12, vb6);
        // IC11a with Level (VR4) at 100k.
        100e3 * (ic12 + ic6)
    }
}

/// The panel's Tune (VR6) as the volts it gives IC35 at rest, Tone (VR7) and Snappy (VR9) as
/// resistances, fitted to the reference sample.
const SNARE_TUNE: f64 = 1.966;
const SNARE_TONE: f64 = 291e3;
const SNARE_SNAPPY: f64 = 7.18e3;
/// Unsettled by the scan, fitted: node G's fall after TRIG, the noise's swing at this voice.
const SNARE_GATE_S: f64 = 31.9e-3;
const SNARE_NOISE_V: f64 = 11.32;
/// VCO-1's and VCO-2's capacitors, C69 and C71.
const SNARE_VCOS: [f64; 2] = [0.01e-6, 0.0068e-6];
/// The noise's filters: C85 0.015µ into R286 10k + R302 220k (with R285 3.3k), `IC40a`'s low pass
/// (R301, R300 22k, C81 3.3n, C84 220p), `IC39a`'s high pass to the snappy (C76, C75 2.2n, R276
/// 6.8k, R277 47k), C80 0.022µ into R299 4.7k + R298 47 to the tone.
const SNARE_INPUT: Analog = rc_highpass(222e3 * 0.015e-6);
const SNARE_LOWPASS: Analog = sallen_key_lowpass(22e3, 22e3, 3.3e-9, 220e-12);
const SNARE_HIGHPASS: Analog = sallen_key_highpass(6.8e3, 47e3, 2.2e-9, 2.2e-9);
const SNARE_TONE_INPUT: Analog = rc_highpass(4747.0 * 0.022e-6);

/// The TR-909's snare drum (Roland, TR-909 service notes, 1984, the voicing board, p. 11; its
/// description p. 6), at `IC40b`'s output in volts with Level (VR8) at 50k.
struct Snare {
    accent: f64,
    dt: f64,
    steps: u32,
    input: Section,
    lowpass: Section,
    highpass: Section,
    tone_input: Section,
    vcos: [Vco; 2],
    c66: f64,
    c67: f64,
    c73: f64,
    c82: f64,
    c83: f64,
    x70: f64,
    x79: f64,
    shaped: [f64; 2],
    vb47: f64,
    vb48: f64,
    vb50: f64,
    vb51: f64,
}

impl Snare {
    fn new() -> Self {
        Self::at_rest(0.0, 1.0)
    }

    fn at_rest(accent: f64, dt: f64) -> Self {
        Self {
            accent,
            dt,
            steps: 0,
            input: Section::new(SNARE_INPUT, dt),
            lowpass: Section::new(SNARE_LOWPASS, dt),
            highpass: Section::new(SNARE_HIGHPASS, dt),
            tone_input: Section::new(SNARE_TONE_INPUT, dt),
            vcos: SNARE_VCOS.map(Vco::new),
            c66: 0.0,
            c67: 0.0,
            c73: 0.0,
            c82: 0.0,
            c83: 0.0,
            x70: 0.0,
            x79: 0.0,
            shaped: [0.0; 2],
            vb47: 0.0,
            vb48: 0.0,
            vb50: 0.0,
            vb51: 0.0,
        }
    }
}

impl Voice for Snare {
    fn start(&mut self, accent: f64, dt: f64) {
        *self = Self::at_rest(accent, dt);
    }

    fn tick(&mut self, noise: f64) -> f64 {
        let dt = self.dt;
        let time = f64::from(self.steps) * dt;
        let trigger = time < TRIGGER_S;
        self.steps = self.steps.saturating_add(1);
        // Node G, Q41's emitter: the accent gated by TRIG (IC34b's ×3.13), held by C68 after it.
        let g = if trigger {
            self.accent - 0.6
        } else {
            (self.accent - 0.6) * exp(-(time - TRIGGER_S) / SNARE_GATE_S)
        };
        let noise = self.input.tick(SNARE_NOISE_V * noise * 3.3 / 13.3);
        let low = self.lowpass.tick(noise);
        let snappy_in = self.highpass.tick(low) * 47.0 / 2247.0;
        let tone_in = self.tone_input.tick(low) * 47.0 / 4747.0;
        // ENV1, the VCOs' supply: Q40's pulse through D56 and R247 47k into C66 0.01µ; IC35a reads
        // R249 100k from Tune and R248 470k from C66, IC35b mirrors it: VDD, VSS = −VDD.
        let source = if trigger { 14.4 } else { 0.0 };
        let supply_load = [(1.0 / 570e3, SNARE_TUNE)];
        self.c66 = envelope(self.c66, source, 0.01e-6, dt, 47e3, &supply_load);
        let vdd = (SNARE_TUNE / 100e3 + self.c66 / 470e3) / (1.0 / 100e3 + 1.0 / 470e3);
        // The VCOs and their shapers: R283 10k, D65, D66, R288 1.5k, R289 47; R305 10k, D69,
        // D70, R304 2.2k, R303 47.
        let triangle = self.vcos[0].step(vdd, -vdd, dt, trigger);
        self.shaped[0] = antiparallel_clamp(triangle, 10e3, 1547.0, self.shaped[0]);
        let triangle = self.vcos[1].step(vdd, -vdd, dt, trigger);
        self.shaped[1] = antiparallel_clamp(triangle, 10e3, 2247.0, self.shaped[1]);
        // ENV3: D68 into C83 0.1µ, R291 220k into C70 4.7n (Q46 clamps it during TRIG), R290
        // 22k into Q50's base.
        self.c83 = envelope(self.c83, g, 0.1e-6, dt, R_DIODE, &[(1.0 / 220e3, self.x70)]);
        self.x70 = if trigger {
            0.0
        } else {
            (4.7e-9 * self.x70 / dt + self.c83 / 220e3 + self.vb50 / 22e3)
                / (4.7e-9 / dt + 1.0 / 220e3 + 1.0 / 22e3)
        };
        // ENV2: D67 into C82 0.047µ, R295 220k into C79 0.01µ (Q49 clamps it), R293 220k into
        // Q51's base.
        self.c82 = envelope(
            self.c82,
            g,
            0.047e-6,
            dt,
            R_DIODE,
            &[(1.0 / 220e3, self.x79)],
        );
        self.x79 = if trigger {
            0.0
        } else {
            (0.01e-6 * self.x79 / dt + self.c82 / 220e3 + self.vb51 / 220e3)
                / (0.01e-6 / dt + 2.0 / 220e3)
        };
        // ENV5, the snappy: D64 into C73 470p (Q43 clamps it), R280 220k into Q47's base.
        self.c73 = if trigger {
            0.0
        } else {
            envelope(
                self.c73,
                g,
                470e-12,
                dt,
                R_DIODE,
                &[(1.0 / 220e3, self.vb47)],
            )
        };
        // ENV4, the tone: Q42 and D60 pass the accent into C67 0.47µ while G is high; out
        // through Tone and R254 100k to IC34a and R297 220k into Q48's base.
        let tone_loads = [(1.0 / (100e3 + SNARE_TONE), 0.0), (1.0 / 220e3, self.vb48)];
        self.c67 = envelope(self.c67, g - 0.6, 0.47e-6, dt, R_DIODE, &tone_loads);
        let emitter50 = self.shaped[0] * 47.0 / 1547.0;
        let (ic50, vb50) = saturated_vca(self.x70, emitter50, self.vb50, 22e3);
        let emitter51 = self.shaped[1] * 47.0 / 2247.0;
        let (ic51, vb51) = saturated_vca(self.x79, emitter51, self.vb51, 220e3);
        let (ic47, vb47) = saturated_vca(self.c73, snappy_in, self.vb47, 220e3);
        let (ic48, vb48) = saturated_vca(self.c67, tone_in, self.vb48, 220e3);
        (self.vb47, self.vb48, self.vb50, self.vb51) = (vb47, vb48, vb50, vb51);
        // IC39b turns Q47's current into volts across Snappy, R294 47k brings them to IC40b.
        50e3 * (ic48 + ic50 + ic51 - SNARE_SNAPPY * ic47 / 47e3)
    }
}

/// A tom's parts and its panel as fitted to its reference sample.
struct TomParts {
    /// VCO-1's, VCO-2's and VCO-3's capacitors.
    vcos: [f64; 3],
    /// ENV1's capacitor, ENV2's two, ENV3's.
    env1: f64,
    env2: [f64; 2],
    env3: f64,
    /// Tune as the volts `IC14a` gives VDD, Decay as a resistance.
    tune: f64,
    decay: f64,
    /// Unsettled by the scan, fitted: the toms' gated accent line as a share of E, the noise's
    /// swing at this tom.
    share: f64,
    noise: f64,
}

/// C18, C19, C20; C22; C21, C23; C25.
const TOM_LOW: TomParts = TomParts {
    vcos: [0.022e-6, 0.033e-6, 0.012e-6],
    env1: 0.22e-6,
    env2: [0.68e-6, 0.68e-6],
    env3: 0.056e-6,
    tune: 1.7,
    decay: 89.2e3,
    share: 0.648,
    noise: 8.0,
};

/// C97, C102, C103; C99; C98, C100; C106.
const TOM_HIGH: TomParts = TomParts {
    vcos: [0.015e-6, 0.022e-6, 0.0082e-6],
    env1: 0.15e-6,
    env2: [0.47e-6, 0.47e-6],
    env3: 0.047e-6,
    tune: 2.196,
    decay: 482.5e3,
    share: 0.37,
    noise: 9.17,
};

/// The tom noise: R190 22k and C161 4.7n, `IC27b`'s high pass (C51, C52 4.7n, R191 10k, R192
/// 220k); C53 0.047µ into R195 1k + R199 47 to Q33's emitter.
const TOM_INPUT: Analog = rc_lowpass(22e3 * 4.7e-9);
const TOM_HIGHPASS: Analog = sallen_key_highpass(10e3, 220e3, 4.7e-9, 4.7e-9);
const TOM_NOISE_INPUT: Analog = rc_highpass(1047.0 * 0.047e-6);

/// The TR-909's low or high tom with its tom noise (Roland, TR-909 service notes, 1984, the
/// voicing board, p. 11), at `IC18a`'s (`IC45a`'s) output in volts with Level (VR12, VR18) at 50k.
struct Tom {
    parts: &'static TomParts,
    accent: f64,
    dt: f64,
    steps: u32,
    input: Section,
    highpass: Section,
    noise_input: Section,
    vcos: [Vco; 3],
    c16: f64,
    c17: f64,
    c21: f64,
    c22: f64,
    c23: f64,
    c25: f64,
    c54: f64,
    shaped: [f64; 3],
    vb19: f64,
    vb20: f64,
    vb21: f64,
    vb33: f64,
}

impl Tom {
    fn new(parts: &'static TomParts) -> Self {
        Self::at_rest(parts, 0.0, 1.0)
    }

    fn at_rest(parts: &'static TomParts, accent: f64, dt: f64) -> Self {
        Self {
            parts,
            accent,
            dt,
            steps: 0,
            input: Section::new(TOM_INPUT, dt),
            highpass: Section::new(TOM_HIGHPASS, dt),
            noise_input: Section::new(TOM_NOISE_INPUT, dt),
            vcos: parts.vcos.map(Vco::new),
            c16: 0.0,
            c17: 0.0,
            c21: 0.0,
            c22: 0.0,
            c23: 0.0,
            c25: 0.0,
            c54: 0.0,
            shaped: [0.0; 3],
            vb19: 0.0,
            vb20: 0.0,
            vb21: 0.0,
            vb33: 0.0,
        }
    }
}

impl Voice for Tom {
    fn start(&mut self, accent: f64, dt: f64) {
        *self = Self::at_rest(self.parts, accent, dt);
    }

    fn tick(&mut self, noise: f64) -> f64 {
        let (parts, dt) = (self.parts, self.dt);
        let trigger = f64::from(self.steps) * dt < TRIGGER_S;
        self.steps = self.steps.saturating_add(1);
        // The toms' gated accent line (Q16, Q17).
        let e = if trigger {
            parts.share * self.accent
        } else {
            0.0
        };
        // The pitch: C16 0.1µ through R60 2.2M and C17 0.047µ through R61 470k into IC14b with
        // R66 100k from VDD and R64 100k: VDD = Tune, VSS = −(VDD + C16 / 22 + C17 / 4.7).
        self.c16 = envelope(self.c16, e, 0.1e-6, dt, R_DIODE, &[(1.0 / 2.2e6, 0.0)]);
        self.c17 = envelope(self.c17, e, 0.047e-6, dt, R_DIODE, &[(1.0 / 470e3, 0.0)]);
        let vss = -(parts.tune + self.c16 * 100.0 / 2200.0 + self.c17 * 100.0 / 470.0);
        // The tom noise's VCA: D26 into C54 0.0047µ (R198 100k to Q34 during TRIG), R200 100k
        // into Q33's base; R194 100k past Q33 into IC27a (R193 22k).
        let noise = self.highpass.tick(self.input.tick(parts.noise * noise));
        let noise_in = self.noise_input.tick(noise) * 47.0 / 1047.0;
        let base = (1.0 / 100e3, self.vb33);
        let held: &[(f64, f64)] = if trigger {
            &[base, (1.0 / 100e3, 0.0)]
        } else {
            &[base]
        };
        self.c54 = envelope(self.c54, e, 0.0047e-6, dt, R_DIODE, held);
        let (ic33, vb33) = saturated_vca(self.c54, noise_in, self.vb33, 100e3);
        self.vb33 = vb33;
        let tom_noise = 22e3 * ic33 - 0.22 * noise;
        // The VCOs and their shapers (10k, two diodes, 2.2k, 47); VCO-3's emitter node also
        // takes the tom noise through R114 22k.
        for (vco, shaped) in self.vcos.iter_mut().zip(&mut self.shaped) {
            let triangle = vco.step(parts.tune, vss, dt, trigger);
            *shaped = antiparallel_clamp(triangle, 10e3, 2247.0, *shaped);
        }
        let emitter21 =
            (self.shaped[2] / 2200.0 + tom_noise / 22e3) / (1.0 / 2200.0 + 1.0 / 22e3 + 1.0 / 47.0);
        // ENV1: D24 into C22, R107 470k into Q19's base. ENV2: D19 into C21, out through Decay
        // and R111 56k, and R100 100k into C23, which feeds Q20's base (R109 220k) and Q19's
        // (R108 220k). ENV3: D25 into C25, R110 470k into Q21's base.
        self.c22 = envelope(
            self.c22,
            e,
            parts.env1,
            dt,
            R_DIODE,
            &[(1.0 / 470e3, self.vb19)],
        );
        let env2_loads = [(1.0 / (parts.decay + 56e3), 0.0), (1.0 / 100e3, self.c23)];
        self.c21 = envelope(self.c21, e, parts.env2[0], dt, R_DIODE, &env2_loads);
        let swell_loads = [
            (1.0 / 100e3, self.c21),
            (1.0 / 220e3, self.vb20),
            (1.0 / 220e3, self.vb19),
        ];
        self.c23 = envelope(self.c23, 0.0, parts.env2[1], dt, R_DIODE, &swell_loads);
        self.c25 = envelope(
            self.c25,
            e,
            parts.env3,
            dt,
            R_DIODE,
            &[(1.0 / 470e3, self.vb21)],
        );
        // Q19's base sees C22 through R107 and C23 through R108: their Thévenin source.
        let r19 = 1.0 / (1.0 / 470e3 + 1.0 / 220e3);
        let env19 = (self.c22 / 470e3 + self.c23 / 220e3) / (1.0 / 470e3 + 1.0 / 220e3);
        let emitter19 = self.shaped[0] * 47.0 / 2247.0;
        let (ic19, vb19) = saturated_vca(env19, emitter19, self.vb19, r19);
        let emitter20 = self.shaped[1] * 47.0 / 2247.0;
        let (ic20, vb20) = saturated_vca(self.c23, emitter20, self.vb20, 220e3);
        let (ic21, vb21) = saturated_vca(self.c25, emitter21, self.vb21, 470e3);
        (self.vb19, self.vb20, self.vb21) = (vb19, vb20, vb21);
        50e3 * (ic19 + ic20 + ic21)
    }
}

/// Fitted to the reference sample: the sawtooth's top as a share of the accent, its period and
/// fall, how long it repeats, Q38's divider and TM's offset, the noise's swing at this voice, the
/// tail's source as a share of the gated accent.
const CLAP_TOP: f64 = 0.787;
const CLAP_PERIOD_S: f64 = 10.72e-3;
const CLAP_FALL_S: f64 = 23e-3;
const CLAP_WINDOW_S: f64 = 45e-3;
const CLAP_SENSE: f64 = 0.03;
const CLAP_OFFSET: f64 = 0.046;
const CLAP_NOISE_V: f64 = 9.09;
const CLAP_TAIL: f64 = 0.343;
/// On top of the accent, which the circuit hardly hears, so level 1 is 7 dB under level 4.
const CLAP_LEVEL_GAINS_DB: [f64; 4] = [-9.4, -6.1, -3.0, 0.0];
/// The noise through R208 47k into `IC26b`'s multiple-feedback band pass (R209 10k, R207 150k,
/// C42, C43 4.7n); to the strikes C56 0.022µ, R202 39k and R201 1k; to the tail C55 and R204 1k
/// into C57 0.47µ loaded by R205 3.3k.
const CLAP_BAND: Analog = multiple_feedback_bandpass(47e3, 10e3, 150e3, 4.7e-9);
const CLAP_STRIKE_INPUT: Analog = rc_highpass(40e3 * 0.022e-6);
const CLAP_TAIL_INPUT: Analog = rc_lowpass(1e3 * 3.3e3 / 4.3e3 * 0.47e-6);

/// An inverting multiple-feedback band pass of the input resistor, the one to ground, the
/// feedback resistor and its two equal capacitors.
const fn multiple_feedback_bandpass(r_in: f64, r_ground: f64, r_feedback: f64, c: f64) -> Analog {
    let r_parallel = r_in * r_ground / (r_in + r_ground);
    (
        [0.0, -1.0 / (r_in * c), 0.0],
        [
            1.0,
            2.0 / (r_feedback * c),
            1.0 / (r_parallel * r_feedback * c * c),
        ],
    )
}

/// The TR-909's hand clap (Roland, TR-909 service notes, 1984, the voicing board, p. 11), at
/// `IC28a`'s output in volts with Level (VR20) at 50k.
struct Clap {
    accent: f64,
    dt: f64,
    steps: u32,
    band: Section,
    strike_input: Section,
    tail_input: Section,
    /// The sawtooth's top, the share of it that recharges, its fall a step.
    top: f64,
    ratio: f64,
    fall: f64,
    c59: f64,
    c61: f64,
    c65: f64,
    i58: f64,
    v_ota: f64,
    vb37: f64,
}

impl Clap {
    fn new() -> Self {
        Self::at_rest(0.0, 1.0)
    }

    fn at_rest(accent: f64, dt: f64) -> Self {
        let top = CLAP_TOP * accent;
        Self {
            accent,
            dt,
            steps: 0,
            band: Section::new(CLAP_BAND, dt),
            strike_input: Section::new(CLAP_STRIKE_INPUT, dt),
            tail_input: Section::new(CLAP_TAIL_INPUT, dt),
            top,
            ratio: exp(-CLAP_PERIOD_S / CLAP_FALL_S),
            fall: exp(-dt / CLAP_FALL_S),
            c59: 0.0,
            c61: 0.0,
            c65: top,
            i58: 0.0,
            v_ota: 0.0,
            vb37: 0.0,
        }
    }
}

impl Voice for Clap {
    fn start(&mut self, accent: f64, dt: f64) {
        *self = Self::at_rest(accent, dt);
    }

    fn tick(&mut self, noise: f64) -> f64 {
        let dt = self.dt;
        let time = f64::from(self.steps) * dt;
        self.steps = self.steps.saturating_add(1);
        let band = self.band.tick(CLAP_NOISE_V * noise);
        let strike_in = self.strike_input.tick(band) / 40.0;
        let tail_in = self.tail_input.tick(band) * 3.3 / 4.3 * 47.0 / 3347.0;
        // ENV1, C65: charged to the top, it falls; while C62's window is open, each fall to
        // `ratio` of the top charges it again: the strikes.
        self.c65 *= self.fall;
        if (time < CLAP_WINDOW_S) && (self.c65 < self.ratio * self.top) {
            self.c65 = self.top;
        }
        // Q38's pair takes R224 470k and R238 15k of ENV1 against TM and steers R235's current
        // into the BA662, whose output current flows into R237 82k, then C58 1n into `IC28a`.
        let drive = CLAP_SENSE * (self.c65 - self.top) + CLAP_OFFSET;
        let i_abc = 1e-3 / (1.0 + exp(-drive / VT));
        let v_ota = 82e3 * i_abc * tanh(strike_in / (2.0 * VT));
        self.i58 = (self.i58 + 1e-9 * (v_ota - self.v_ota) / dt) / (1.0 + 82e3 * 1e-9 / dt);
        self.v_ota = v_ota;
        // The tail: C59 0.1µ charged during TRIG through R213 and R218 (44k) and D52 from the
        // gated accent; R233 470k into C61 0.1µ (D53 holds it above 0), R234 470k into Q37's
        // base.
        let source = if time < TRIGGER_S {
            CLAP_TAIL * (self.accent - 0.6)
        } else {
            0.0
        };
        self.c59 = envelope(
            self.c59,
            source,
            0.1e-6,
            dt,
            44e3,
            &[(1.0 / 470e3, self.c61)],
        );
        let swell_loads = [(1.0 / 470e3, self.c59), (1.0 / 470e3, self.vb37)];
        self.c61 = envelope(self.c61, 0.0, 0.1e-6, dt, R_DIODE, &swell_loads).max(0.0);
        let (ic37, vb37) = saturated_vca(self.c61, tail_in, self.vb37, 470e3);
        self.vb37 = vb37;
        -50e3 * (self.i58 + ic37)
    }
}

/// The op amps' rails.
const RAIL_V: f64 = 13.5;

/// An op amp with a bridged T in its feedback (`c_out` from the output to the T's middle and
/// `c_in` from the middle to the inverting input, `r_ground` from the middle to ground,
/// `r_feedback` across, `r_back` from the output's inverse to the middle), driven at its
/// non-inverting input, by the trapezoidal rule, which keeps the ring's decay; its output clips
/// at the rails, and then the inverting input leaves the virtual short.
pub(crate) struct BridgedT {
    /// `2 c_out / dt` and `2 c_in / dt`.
    a_out: f64,
    a_in: f64,
    g: f64,
    f: f64,
    g_back: f64,
    /// The capacitors' voltages, output to middle and middle to input, and their currents.
    v_out: f64,
    v_in: f64,
    i_out: f64,
    i_in: f64,
}

impl BridgedT {
    pub(crate) fn new(
        [c_out, c_in]: [f64; 2],
        r_ground: f64,
        r_feedback: f64,
        r_back: f64,
        dt: f64,
    ) -> Self {
        Self {
            a_out: 2.0 * c_out / dt,
            a_in: 2.0 * c_in / dt,
            g: 1.0 / r_ground,
            f: 1.0 / r_feedback,
            g_back: 1.0 / r_back,
            v_out: 0.0,
            v_in: 0.0,
            i_out: 0.0,
            i_in: 0.0,
        }
    }

    pub(crate) fn step(&mut self, u: f64) -> f64 {
        let (a_out, a_in, g, f, g_back) = (self.a_out, self.a_in, self.g, self.f, self.g_back);
        let (h_out, h_in) = (self.i_out, self.i_in);
        let m11 = a_out + a_in + g + g_back;
        // The middle node and the output, the inverting input at `u`.
        let (m12, m21, m22) = (g_back - a_out, -a_in, -f);
        let r1 = -a_out * self.v_out + a_in * (u + self.v_in) + h_out + h_in;
        let r2 = -a_in * (u + self.v_in) - f * u - h_in;
        let determinant = m11 * m22 - m12 * m21;
        let mut middle = (r1 * m22 - m12 * r2) / determinant;
        let mut y = (m11 * r2 - m21 * r1) / determinant;
        let mut input = u;
        if y.abs() > RAIL_V {
            // The middle node and the inverting input, the output at the rail.
            y = RAIL_V.copysign(y);
            let (m12, m21, m22) = (-a_in, -a_in, a_in + f);
            let r1 = a_out * (y - self.v_out) + a_in * self.v_in - g_back * y + h_out + h_in;
            let r2 = f * y - a_in * self.v_in - h_in;
            let determinant = m11 * m22 - m12 * m21;
            middle = (r1 * m22 - m12 * r2) / determinant;
            input = (m11 * r2 - m21 * r1) / determinant;
        }
        self.i_out = a_out * (middle - y + self.v_out) - h_out;
        self.i_in = a_in * (middle - input - self.v_in) - h_in;
        (self.v_out, self.v_in) = (y - middle, middle - input);
        y
    }
}

/// Fitted to the reference sample: how long Q63 passes the hit, the accent's share at Q64, the
/// fall of Q65's base drive.
const RIM_WIDTH_S: f64 = 0.1e-3;
const RIM_SHARE: f64 = 0.53;
const RIM_FALL_S: f64 = 19.5e-3;
/// On top of the accent, which the clipping resonators hardly hear, so level 1 is 7 dB under
/// level 4.
const RIM_LEVEL_GAINS_DB: [f64; 4] = [-7.2, -4.8, -2.4, 0.0];
/// F1 `IC48a` (C112, C113 0.01µ, R394 2.2k, R407 470k), F2 `IC49a` (C115, C116 0.027µ, R411
/// 2.2k, R414 330k), F3 `IC49b` (C117, C118 0.0047µ, R404 2.2k, R416 470k): each capacitor,
/// resistor to ground and feedback resistor.
const RIM_RESONATORS: [[f64; 3]; 3] = [
    [0.01e-6, 2.2e3, 470e3],
    [0.027e-6, 2.2e3, 330e3],
    [0.0047e-6, 2.2e3, 470e3],
];
/// R408, R415 and R417 summing F1, F2 and F3.
const RIM_MIX: [f64; 3] = [1.0 / 12e3, 1.0 / 12e3, 1.0 / 3.3e3];
/// `IC50a`'s C120 220p with Level (VR19) at 100k; `IC50b`'s Sallen–Key high pass (C121, C122
/// 0.01µ, R422 22k, R420 220k), its gain of 2 (R421, R419 4.7k) after it.
const RIM_LOWPASS: Analog = rc_lowpass(100e3 * 220e-12);
const RIM_HIGHPASS: Analog = {
    let (r1, r2, c) = (22e3, 220e3, 0.01e-6);
    (
        [r1 * r2 * c * c, 0.0, 0.0],
        [r1 * r2 * c * c, 2.0 * r1 * c, 1.0],
    )
};

/// The TR-909's rim shot (Roland, TR-909 service notes, 1984, the voicing board, p. 11, with
/// the change information's R417 3.3k), at `IC50b`'s output in volts.
struct RimShot {
    accent: f64,
    dt: f64,
    steps: u32,
    resonators: [BridgedT; 3],
    lowpass: Section,
    highpass: Section,
    c119: f64,
    clamp: f64,
    vb65: f64,
}

impl RimShot {
    fn new() -> Self {
        Self::at_rest(0.0, 1.0)
    }

    fn at_rest(accent: f64, dt: f64) -> Self {
        Self {
            accent,
            dt,
            steps: 0,
            resonators: RIM_RESONATORS.map(|[c, r_ground, r_feedback]| {
                BridgedT::new([c, c], r_ground, r_feedback, f64::INFINITY, dt)
            }),
            lowpass: Section::new(RIM_LOWPASS, dt),
            highpass: Section::new(RIM_HIGHPASS, dt),
            c119: 0.0,
            clamp: 0.0,
            vb65: 0.0,
        }
    }
}

impl Voice for RimShot {
    fn start(&mut self, accent: f64, dt: f64) {
        *self = Self::at_rest(accent, dt);
    }

    fn tick(&mut self, _noise: f64) -> f64 {
        let dt = self.dt;
        let time = f64::from(self.steps) * dt;
        self.steps = self.steps.saturating_add(1);
        // ENV, C119 0.047µ: R401 2.7k from Q64 (`IC48b`'s ×3.13 of the accent) while Q63 passes
        // the hit, R395 22k to ground.
        let (source, load) = if time < RIM_WIDTH_S {
            (RIM_SHARE * (self.accent - 0.6) / 2.7e3, 1.0 / 2.7e3)
        } else {
            (0.0, 0.0)
        };
        self.c119 = (0.047e-6 * self.c119 / dt + source) / (0.047e-6 / dt + load + 1.0 / 22e3);
        let mut sum = 0.0;
        for (g, resonator) in RIM_MIX.iter().zip(&mut self.resonators) {
            sum += g * resonator.step(self.c119);
        }
        let mix: f64 = RIM_MIX.iter().sum();
        // D91, D92 clamp the sum; R423 12k and R418 680 bring it to Q65's emitter, whose base
        // drive falls from +15 V through R403 1M.
        self.clamp = antiparallel_clamp(sum / mix, 1.0 / mix, 12680.0, self.clamp);
        let drive = 15.0 * exp(-time / RIM_FALL_S);
        let (ic65, vb65) = saturated_vca(drive, self.clamp * 680.0 / 12680.0, self.vb65, 1e6);
        self.vb65 = vb65;
        let level = self.lowpass.tick(-100e3 * ic65);
        2.0 * self.highpass.tick(level)
    }
}

/// Fitted to the reference samples: each metal line's time scale, its Decay, Tone and Level.
pub(crate) static CLOSED_HAT: HatSettings = HatSettings {
    tune: 0.567,
    level: 100e3,
    open: None,
    periods: PERIODS,
};
pub(crate) static OPEN_HAT: HatSettings = HatSettings {
    tune: 0.721,
    level: 33.7e3,
    open: Some(430e3),
    periods: PERIODS,
};
pub(crate) static CRASH: CymbalSettings = CymbalSettings {
    tune: 0.661,
    decay: 14.7e3,
    tone: 0.0185,
    level: 27.1e3,
    periods: PERIODS,
};
pub(crate) static RIDE: CymbalSettings = CymbalSettings {
    tune: 0.770,
    decay: 79.4e3,
    tone: 0.222,
    level: 100e3,
    periods: PERIODS,
};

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
    use crate::circuit::{FITTED_RATE, factor_log2};
    use crate::drum_line::{DECAY, PITCH};
    use crate::test_events::{BLOCK, note, process, step};
    use cleo_dsp::Noise;
    use cleo_dsp::test_util::{LEFT_SEED, RATES, period_frequency, silent_from};
    use cleo_module::EventKind;
    use std::f64::consts::TAU;

    /// The rate a circuit runs at for `fs`.
    fn circuit_rate(fs: f64) -> f64 {
        fs * f64::from(1 << factor_log2(fs))
    }

    /// `voice` hit at `accent` at `fs`'s circuit rate, transposed by `rho`, for `seconds` of
    /// steps fed the machine's noise: `read` of the voice and its output after each step.
    fn run<V: Voice + ?Sized, T>(
        voice: &mut V,
        fs: f64,
        accent: f64,
        rho: f64,
        seconds: f64,
        mut read: impl FnMut(&V, f64) -> T,
    ) -> Vec<T> {
        let rate = circuit_rate(fs);
        let scale = (rate / FITTED_RATE).sqrt();
        let mut noise = Noise::new(LEFT_SEED);
        voice.start(accent, rho / rate);
        (0..(seconds * rate) as usize)
            .map(|_| {
                let y = voice.tick(scale * f64::from(noise.next().unwrap()));
                read(voice, y)
            })
            .collect()
    }

    /// The Bass at `fs`'s circuit rate, transposed by `rho`: each step's output, triangle and C9.
    fn bass(fs: f64, accent: f64, rho: f64, tune: f64, seconds: f64) -> Vec<[f64; 3]> {
        let mut bass = Bass::new();
        bass.tune = tune;
        run(&mut bass, fs, accent, rho, seconds, |bass, y| {
            [y, bass.triangle, bass.c9]
        })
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
        let rest_hz = 1.5 / (4.0 * 47e3 * 33e-9 * THRESHOLD);
        for fs in RATES {
            let rate = circuit_rate(fs);
            for rho in [0.5, 1.0, 2.0] {
                let triangle: Vec<f32> = (bass(fs, BASS_ACCENTS[3], rho, BASS_TUNE, 1.2).iter())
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
                let steps = bass(fs, BASS_ACCENTS[3], 1.0, tune, 0.1);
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
    fn the_bass_at_level_4_is_9_5_db_over_level_1() {
        for fs in RATES {
            let rate = circuit_rate(fs);
            let heard = |accent| {
                let steps = bass(fs, accent, 1.0, BASS_TUNE, 0.3);
                let y: Vec<f64> = steps.iter().map(|step| step[0]).collect();
                loudness(&y, rate)
            };
            let db = 20.0 * (heard(BASS_ACCENTS[3]) / heard(BASS_ACCENTS[0])).log10();
            assert!((db - 9.5).abs() < 0.1, "{db} dB at {fs} Hz");
        }
    }

    /// Each VCO of `voice` at level 4 from `settled` seconds for 0.5 s at `VDD / (4 · 47k · C ·
    /// V_th)` within 1 cent.
    fn assert_rest_pitch<V: Voice, const N: usize>(
        name: &str,
        mut voice: V,
        capacitors: [f64; N],
        vdd: f64,
        settled: f64,
        triangles: impl Fn(&V) -> [f64; N],
    ) {
        for fs in RATES {
            let rate = circuit_rate(fs);
            let steps = run(
                &mut voice,
                fs,
                BASS_ACCENTS[3],
                1.0,
                settled + 0.5,
                |voice, _| triangles(voice),
            );
            for (index, c) in capacitors.iter().enumerate() {
                let triangle: Vec<f32> = (steps[(settled * rate) as usize..].iter())
                    .map(|triangles| triangles[index] as f32)
                    .collect();
                let frequency = period_frequency(&triangle, rate).unwrap();
                let rest_hz = vdd / (4.0 * 47e3 * c * THRESHOLD);
                let cents = 1200.0 * (frequency / rest_hz).log2();
                assert!(
                    cents.abs() < 1.0,
                    "{name} VCO-{} at {fs} Hz: {cents} cents",
                    index + 1
                );
            }
        }
    }

    #[test]
    fn the_snare_and_toms_rest_at_their_vcos_pitch() {
        let snare = Snare::new();
        assert_rest_pitch("snare", snare, SNARE_VCOS, SNARE_TUNE, 0.1, |snare| {
            snare.vcos.each_ref().map(|vco| vco.triangle)
        });
        // C16 falls with 220 ms: 1.5 s leaves VSS 0.02 % off Tune.
        for (name, parts) in [("low tom", &TOM_LOW), ("high tom", &TOM_HIGH)] {
            assert_rest_pitch(name, Tom::new(parts), parts.vcos, parts.tune, 1.5, |tom| {
                tom.vcos.each_ref().map(|vco| vco.triangle)
            });
        }
    }

    #[test]
    fn the_snares_vco_supply_falls_in_5_7_ms() {
        let tau = 0.01e-6 * 570e3;
        for fs in RATES {
            let rate = circuit_rate(fs);
            let over_rest = run(
                &mut Snare::new(),
                fs,
                BASS_ACCENTS[3],
                1.0,
                0.03,
                |snare, _| snare.c66 - SNARE_TUNE,
            );
            let from = (0.005 * rate) as usize;
            let to = from + (tau * rate).round() as usize;
            let measured = (to - from) as f64 / rate / (over_rest[from] / over_rest[to]).ln();
            assert!(
                (measured / tau - 1.0).abs() < 0.01,
                "{measured} s at {fs} Hz"
            );
        }
    }

    /// The toms' noise burst moves their levels' ratio by up to 0.5 dB with the noise's sequence:
    /// heard as the machine plays them, the model's noise and decimated. At 96 kHz the burst is
    /// another noise's, heard up to 48 kHz.
    #[test]
    fn the_snare_and_toms_level_4_over_level_1() {
        for (line, wanted) in [(1, 6.5), (2, 10.9), (3, 9.7)] {
            for fs in RATES {
                let heard = |level| {
                    let y = render(
                        fs,
                        &[line],
                        level,
                        PITCH.default,
                        DECAY.max,
                        (0.5 * fs) as usize,
                    );
                    loudness(&y.iter().map(|&x| f64::from(x)).collect::<Vec<_>>(), fs)
                };
                let db = 20.0 * (heard(4) / heard(1)).log10();
                let tolerance = if fs > 48000.0 { 0.2 } else { 0.1 };
                assert!(
                    (db - wanted).abs() < tolerance,
                    "line {line}: {db} dB at {fs} Hz"
                );
            }
        }
    }

    #[test]
    fn the_clap_and_rim_shot_level_4_is_7_db_over_level_1() {
        for line in [4, 5] {
            for fs in RATES {
                let heard = |level| {
                    let len = (0.5 * fs) as usize;
                    let y = render(fs, &[line], level, PITCH.default, DECAY.max, len);
                    loudness(&y.iter().map(|&x| f64::from(x)).collect::<Vec<_>>(), fs)
                };
                let db = 20.0 * (heard(4) / heard(1)).log10();
                assert!((db - 7.0).abs() < 0.1, "line {line}: {db} dB at {fs} Hz");
            }
        }
    }

    #[test]
    fn the_metal_lines_level_4_over_level_1() {
        for (line, wanted, seconds) in [(6, 5.4, 0.6), (7, 6.3, 0.6), (8, 7.7, 1.0), (9, 7.4, 1.0)]
        {
            for fs in RATES {
                let heard = |level| {
                    let len = (seconds * fs) as usize;
                    let y = render(fs, &[line], level, PITCH.default, DECAY.max, len);
                    loudness(&y.iter().map(|&x| f64::from(x)).collect::<Vec<_>>(), fs)
                };
                let db = 20.0 * (heard(4) / heard(1)).log10();
                assert!((db - wanted).abs() < 0.1, "line {line}: {db} dB at {fs} Hz");
            }
        }
    }

    #[test]
    fn a_closed_hat_fades_a_sounding_open_hat_in_1_ms() {
        let (open, closed) = (LINES[7].key, LINES[6].key);
        for fs in RATES {
            let at = (0.05 * fs) as usize;
            let len = at + (0.01 * fs) as usize;
            let heard = |events: &[(usize, EventKind)]| {
                let state = ModuleState::new("rabicano").unwrap();
                process(&mut *state.build(&setup(fs)), len, BLOCK, events)
            };
            let both = heard(&[(0, note(open, 127)), (at, note(closed, 127))]);
            let closed_alone = heard(&[(at, note(closed, 127))]);
            let open_hat: Vec<f32> = both.iter().zip(&closed_alone).map(|(a, b)| a - b).collect();
            assert!(
                open_hat[at - 10..at].iter().any(|&x| x != 0.0),
                "at {fs} Hz"
            );
            let faded = at + (0.001 * fs).ceil() as usize + 1;
            assert!(
                open_hat[faded..].iter().all(|&x| x == 0.0),
                "at {fs} Hz: {:?}",
                silent_from(&open_hat)
            );
        }
    }

    #[test]
    fn the_clap_strikes_five_times_a_period_apart() {
        for fs in RATES {
            let rate = circuit_rate(fs);
            let sawtooth = run(
                &mut Clap::new(),
                fs,
                BASS_ACCENTS[3],
                1.0,
                0.1,
                |clap, _| clap.c65,
            );
            let strikes: Vec<usize> = std::iter::once(0)
                .chain((1..sawtooth.len()).filter(|&k| sawtooth[k] > sawtooth[k - 1]))
                .collect();
            assert_eq!(strikes.len(), 5, "at {fs} Hz: {strikes:?}");
            for pair in strikes.windows(2) {
                let period = (pair[1] - pair[0]) as f64 / rate;
                assert!(
                    (period / CLAP_PERIOD_S - 1.0).abs() < 0.01,
                    "at {fs} Hz: {period} s"
                );
            }
        }
    }

    /// `section`'s response at `hz` for `rate`.
    fn response(section: &Section, hz: f64, rate: f64) -> (f64, f64) {
        let w = TAU * hz / rate;
        let at = |c: [f64; 3]| {
            (
                c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos(),
                -(c[1] * w.sin() + c[2] * (2.0 * w).sin()),
            )
        };
        let ((br, bi), (ar, ai)) = (at(section.b), at(section.a));
        let norm = ar * ar + ai * ai;
        ((br * ar + bi * ai) / norm, (bi * ar - br * ai) / norm)
    }

    #[test]
    fn the_noise_filters_sit_at_their_corner_and_q() {
        let filters = [
            ("snare low pass", SNARE_LOWPASS, 8.5e3, 1.94),
            ("snare high pass", SNARE_HIGHPASS, 4.05e3, 1.31),
            ("tom high pass", TOM_HIGHPASS, 722.0, 2.35),
        ];
        for (name, analog, hz, q) in filters {
            for fs in RATES {
                let rate = circuit_rate(fs);
                let section = Section::new(analog, 1.0 / rate);
                // A two-pole low or high pass is 90° from its passband at its corner, its gain Q.
                let (mut low, mut high) = (hz / 2.0, 2.0 * hz);
                let below = response(&section, low, rate).0 < 0.0;
                for _ in 0..60 {
                    let middle = (low * high).sqrt();
                    if (response(&section, middle, rate).0 < 0.0) == below {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                let (re, im) = response(&section, low, rate);
                let gain = re.hypot(im);
                assert!(
                    ((low / hz - 1.0).abs() < 0.01) && ((gain / q - 1.0).abs() < 0.01),
                    "{name} at {fs} Hz: {low} Hz, Q {gain}"
                );
            }
        }
    }

    #[test]
    fn the_clap_band_pass_sits_at_963_hz_and_q_2_13() {
        for fs in RATES {
            let rate = circuit_rate(fs);
            let section = Section::new(CLAP_BAND, 1.0 / rate);
            // Inverting: 90° behind below its centre, real and negative at it.
            let (mut low, mut high) = (500.0, 2000.0);
            for _ in 0..60 {
                let middle = f64::midpoint(low, high);
                if response(&section, middle, rate).1 < 0.0 {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            let centre = low;
            let peak = response(&section, centre, rate).0.abs();
            // The half-power points on either side.
            let edge = |mut inside: f64, mut outside: f64| {
                for _ in 0..60 {
                    let middle = (inside * outside).sqrt();
                    let (re, im) = response(&section, middle, rate);
                    if re.hypot(im) > peak / 2.0_f64.sqrt() {
                        inside = middle;
                    } else {
                        outside = middle;
                    }
                }
                inside
            };
            let q = centre / (edge(centre, 4.0 * centre) - edge(centre, centre / 4.0));
            assert!(
                ((centre / 963.0 - 1.0).abs() < 0.01) && ((q / 2.13 - 1.0).abs() < 0.01),
                "at {fs} Hz: {centre} Hz, Q {q}"
            );
        }
    }

    #[test]
    fn the_rim_shots_resonators_ring_at_their_frequency_and_decay() {
        for [c, r_ground, r_feedback] in RIM_RESONATORS {
            let hz = 1.0 / (TAU * c * (r_feedback * r_ground).sqrt());
            let tau = r_feedback * c;
            for fs in RATES {
                let rate = circuit_rate(fs);
                // An impulse well below the rails.
                let mut resonator =
                    BridgedT::new([c, c], r_ground, r_feedback, f64::INFINITY, 1.0 / rate);
                let ring: Vec<f64> = (0..(10.0 * tau * rate) as usize)
                    .map(|k| resonator.step(if k == 0 { 1e-3 } else { 0.0 }))
                    .collect();
                let rises: Vec<usize> = (1..ring.len())
                    .filter(|&k| (ring[k - 1] <= 0.0) && (ring[k] > 0.0))
                    .collect();
                let (first, last) = (rises[1], rises[rises.len() - 2]);
                let periods = (rises.len() - 3) as f64;
                let frequency = periods * rate / (last - first) as f64;
                // The ring falls as e^(−t / τ) between peaks a period apart.
                let peak = |from: usize| {
                    ring[from..from + (rate / hz) as usize]
                        .iter()
                        .fold(0.0_f64, |peak, x| peak.max(x.abs()))
                };
                let measured = (last - first) as f64 / rate / (peak(first) / peak(last)).ln();
                // A damped ring sounds `√(1 − 1 / 4Q²)` under its resonance: 0.5 % at Q 6.1.
                assert!(
                    ((frequency / hz - 1.0).abs() < 0.01) && ((measured / tau - 1.0).abs() < 0.01),
                    "{hz} Hz at {fs} Hz: {frequency} Hz, {measured} s against {tau} s"
                );
            }
        }
    }

    fn setup(fs: f64) -> Setup {
        Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
            settings: Vec::new(),
        }
    }

    /// `len` frames of `lines` hit at `level` on step 0, each with this Pitch and Decay.
    fn render(fs: f64, lines: &[usize], level: u8, pitch: f32, decay: f32, len: usize) -> Vec<f32> {
        let mut state = ModuleState::new("rabicano").unwrap();
        let mut pattern = state.cleared_pattern().unwrap();
        let param = |index: usize, value| {
            (
                0,
                EventKind::Param {
                    index: index as u16,
                    value,
                },
            )
        };
        let mut events = Vec::new();
        for &line in lines {
            pattern.hits_mut().unwrap().set_level(0, line, level);
            events.extend([param(2 * line, pitch), param(2 * line + 1, decay)]);
        }
        state.set_pattern(0, pattern);
        events.push((0, step(0)));
        process(&mut *state.build(&setup(fs)), len, BLOCK, &events)
    }

    #[test]
    fn the_tail_reaches_exactly_zero() {
        for line in 0..LINES.len() {
            let heard = render(44100.0, &[line], 4, PITCH.default, DECAY.default, 66150);
            let end = silent_from(&heard).unwrap();
            assert!((1..heard.len()).contains(&end), "line {line}: {end}");
        }
    }

    #[test]
    fn every_level_and_extreme_stays_finite_and_within_30_dbfs() {
        let bound = 10.0_f32.powf(30.0 / 20.0);
        // A thread a line: the metal lines' renders are long.
        std::thread::scope(|scope| {
            for line in 0..LINES.len() {
                scope.spawn(move || {
                    for (fs, level) in RATES.into_iter().flat_map(|fs| (1..=4).map(move |level| (fs, level))) {
                        for (pitch, decay) in [
                            (PITCH.min, DECAY.min),
                            (PITCH.min, DECAY.max),
                            (PITCH.max, DECAY.min),
                            (PITCH.max, DECAY.max),
                        ] {
                            let heard = render(fs, &[line], level, pitch, decay, (0.5 * fs) as usize);
                            let peak = heard.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                            assert!(
                                heard.iter().all(|x| x.is_finite()) && (peak > 0.0) && (peak <= bound),
                                "line {line}, level {level}, Pitch {pitch}, Decay {decay} at {fs} Hz: {peak}"
                            );
                        }
                    }
                });
            }
        });
    }

    #[test]
    fn every_line_together_stays_finite_and_within_36_dbfs() {
        let bound = 10.0_f32.powf(36.0 / 20.0);
        let every: Vec<usize> = (0..LINES.len()).collect();
        // A thread a rate and extreme: the metal lines' renders are long.
        std::thread::scope(|scope| {
            for fs in RATES {
                for (pitch, decay) in [
                    (PITCH.min, DECAY.min),
                    (PITCH.min, DECAY.max),
                    (PITCH.max, DECAY.min),
                    (PITCH.max, DECAY.max),
                ] {
                    let every = &every;
                    scope.spawn(move || {
                        let heard = render(fs, every, 4, pitch, decay, (0.5 * fs) as usize);
                        let peak = heard.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                        assert!(
                            heard.iter().all(|x| x.is_finite()) && (peak <= bound),
                            "Pitch {pitch}, Decay {decay} at {fs} Hz: {peak}"
                        );
                    });
                }
            }
        });
    }
}
