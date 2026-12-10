//! Korg's KORG35, a thick-film Sallen–Key VCF, as the board around it wires it (Stinchcombe 2006,
//! "A Study of the Korg MS10 & MS20 Filters"; Zavalishin, "The Art of VA Filter Design" rev.
//! 2.1.0, §5.8 and §6.3). Inside: Q2 and Q3 in series from pin 3 through pin 4 to pin 5, in
//! reverse saturation as the Sallen–Key's two resistors, their bases on one node fed from +15 V
//! through R3 470k; Q1's junction from that node to the control node, which R1 47k ties to pin 1
//! and R2 680 Ω to pin 2; a unity buffer from pin 5 to pin 7. Each transistor is Ebers–Moll, the
//! three junctions with one `I_S`, so the bases' drive `G = I_S e^(V_B / V_T)` is R3's current
//! split between Q1's junction and the four junctions at the signal pins, the exponential
//! converter without its approximation. Outside: the capacitors on pins 4 and 5, a non-inverting
//! op amp behind pin 7 with back-to-back diodes across its feedback resistor and a capacitor
//! under its ground leg, and PEAK's divider from its output through a resistor with a capacitor
//! across into the feedback node under pin 4's capacitor. As a low pass the input is pin 3; as a
//! high pass pin 3 is grounded and the input drives pin 5's capacitor from below.
//!
//! Newton per sample over pin 4, pin 5, the op amp's output and its diodes' voltage, the feedback
//! node and its capacitor solved linearly inside each iteration; trapezoidal; each step limited
//! to `2 V_T` on the junctions and backtracked until the residual falls. The op amp is an
//! integrator at its unity-gain frequency. The transistors' noise enters pin 3.

use crate::Noise;
use crate::math::exp;
use std::f64::consts::PI;

const VT: f64 = 25.7e-3;
/// The `2SC1623`'s `PSpice` model.
const BETA_F: f64 = 206.7;
const BETA_R: f64 = 4.21;
const I_S: f64 = 1e-14;
const R1: f64 = 47e3;
const R2: f64 = 680.0;
const R3: f64 = 470e3;
const RAIL_V: f64 = 15.0;
const KB: f64 = 1.0 / BETA_F + 1.0 / BETA_R;
const KAPPA: f64 = 2.0 + KB;
/// The four junctions' share of `G`'s denominator with every pin at 0 V.
const JUNCTIONS: f64 = 1.0 / BETA_R + KB + 1.0 / BETA_F;
/// The nominal corner is held below this times the circuit's rate.
const CORNER_LIMIT: f64 = 0.3;
const NOISE_V: f64 = 1e-6;
const ITERATIONS: usize = 60;
const BACKTRACKS: usize = 30;
/// Newton stops once the scaled residuals' squares sum below this.
const MERIT: f64 = 1e-24;

/// The board's parts around one chip.
#[derive(Clone, Copy, Debug)]
pub struct Korg35Parts {
    /// Pin 4's capacitor to the feedback node, pin 5's to the high pass's input.
    pub c4: f64,
    pub c5: f64,
    /// The feedback node's resistor to ground; the resistor from PEAK's wiper, with its
    /// capacitor across.
    pub r_feedback_down: f64,
    pub r_feedback: f64,
    pub c_feedback: f64,
    /// The op amp's feedback resistor, with the diodes across it; its ground leg's resistor and
    /// capacitor.
    pub r_gain_top: f64,
    pub r_gain: f64,
    pub c_gain: f64,
    /// The diodes' saturation current and emission coefficient.
    pub diode_amps: f64,
    pub diode_n: f64,
    pub unity_hz: f64,
    /// PEAK's pot from the op amp's output to ground, and the resistor from the output to its
    /// wiper.
    pub peak_pot: f64,
    pub r_peak: f64,
    /// Pin 2's divider as a source.
    pub pin2_v: f64,
    pub pin2_ohms: f64,
}

impl Korg35Parts {
    /// The control node's volts and R3's current from pin 1's volts (the bases' share of R3's
    /// current left out).
    pub fn control_node(&self, pin1_v: f64) -> (f64, f64) {
        let pin2_ohms = R2 + self.pin2_ohms;
        let g = 1.0 / R1 + 1.0 / pin2_ohms;
        let mut amps = (RAIL_V - 0.5) / R3;
        let mut volts = 0.0;
        for _ in 0..4 {
            volts = (pin1_v / R1 + self.pin2_v / pin2_ohms + amps) / g;
            amps = (RAIL_V - volts - VT * (amps / I_S).ln()) / R3;
        }
        (volts, amps)
    }

    /// The control at pin 1's volts for a chip at `rate`.
    pub fn control(&self, rate: f64, pin1_v: f64) -> Korg35Control {
        let (volts, i_ref) = self.control_node(pin1_v);
        let g_max = 2.0 * PI * CORNER_LIMIT * rate * (self.c4 * self.c5).sqrt() * VT;
        Korg35Control {
            e0: exp(-volts / VT).max(i_ref / g_max - JUNCTIONS),
            i_ref,
        }
    }

    /// PEAK at `p`: its wiper's share of the op amp's output and its resistance.
    pub fn peak_divider(&self, p: f64) -> (f64, f64) {
        let down = self.peak_pot * p;
        let top = self.r_peak * (self.peak_pot - down) / (self.r_peak + self.peak_pot - down);
        (down / (down + top), down * top / (down + top))
    }
}

/// The control as a sample uses it: `e^(−V_in / V_T)`, raised where the nominal corner would
/// pass its limit, and R3's current.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Korg35Control {
    e0: f64,
    i_ref: f64,
}

#[derive(Clone, Debug)]
pub struct Korg35 {
    parts: Korg35Parts,
    rate: f64,
    /// Pin 4, pin 5, the diodes' voltage, the op amp's output and the gain capacitor's volts.
    b: f64,
    c: f64,
    r: f64,
    v: f64,
    w: f64,
    /// The trapezoid's histories: pin 4's, pin 5's and the feedback capacitor's.
    h1: f64,
    h2: f64,
    h27: f64,
    noise: Option<Noise>,
    unconverged: u64,
}

/// Q2's net current into pin 4 and Q3's into pin 5 with their slopes in pins 3, 4 and 5; `x_n`
/// is `e^(−v_n / V_T)`.
fn currents(xa: f64, xb: f64, xc: f64, e0: f64, i_ref: f64) -> ([f64; 4], [f64; 4]) {
    let d = e0 + xa / BETA_R + xb * KB + xc / BETA_F;
    let g = i_ref / d;
    let dg = [
        g / d * xa / (BETA_R * VT),
        g / d * KB * xb / VT,
        g / d * xc / (BETA_F * VT),
    ];
    let m1 = KAPPA * xb - xa - xc;
    let m2 = (1.0 + 1.0 / BETA_F) * xc - xb;
    (
        [
            g * m1,
            dg[0] * m1 + g * xa / VT,
            dg[1] * m1 - g * KAPPA * xb / VT,
            dg[2] * m1 + g * xc / VT,
        ],
        [
            g * m2,
            dg[0] * m2,
            dg[1] * m2 + g * xb / VT,
            dg[2] * m2 - g * (1.0 + 1.0 / BETA_F) * xc / VT,
        ],
    )
}

/// Pins 4 and 5 at rest: they rise until Q2 and Q3 carry back to pin 3 the base currents their
/// junctions put into them.
fn rest(e0: f64, i_ref: f64) -> (f64, f64) {
    let (mut b, mut c) = (0.0, 0.0);
    for _ in 0..50 {
        let (n1, n2) = currents(1.0, exp(-b / VT), exp(-c / VT), e0, i_ref);
        let det = n1[2] * n2[3] - n1[3] * n2[2];
        let db = (-n1[0] * n2[3] + n1[3] * n2[0]) / det;
        let dc = (-n2[0] * n1[2] + n2[2] * n1[0]) / det;
        (b, c) = (b + db, c + dc);
        if db.abs().max(dc.abs()) < 1e-12 {
            break;
        }
    }
    (b, c)
}

fn sinh(x: f64) -> f64 {
    let e = exp(x);
    (e - 1.0 / e) / 2.0
}

/// Pin 4, pin 5, the diodes' voltage and the op amp's output.
#[derive(Clone, Copy)]
struct Unknowns {
    b: f64,
    c: f64,
    r: f64,
    v: f64,
}

impl Unknowns {
    fn plus(self, scale: f64, step: Self) -> Self {
        Self {
            b: scale.mul_add(step.b, self.b),
            c: scale.mul_add(step.c, self.c),
            r: scale.mul_add(step.r, self.r),
            v: scale.mul_add(step.v, self.v),
        }
    }
}

/// The residuals at a guess, their merit and what the Jacobian needs.
struct Trial {
    residual: [f64; 4],
    merit: f64,
    n1: [f64; 4],
    n2: [f64; 4],
    sinh: f64,
}

/// One sample's constants.
struct Sample {
    parts: Korg35Parts,
    xa: f64,
    cap_v: f64,
    control: Korg35Control,
    /// Pin 4's and pin 5's capacitors' trapezoidal conductances.
    g1: f64,
    g2: f64,
    /// The op amp's integrator step, `π f_T / rate`.
    kt: f64,
    /// The feedback node's conductance to ground, and its branch's from PEAK's wiper.
    a_f: f64,
    y_f: f64,
    alpha: f64,
    /// The resistance of the feedback node's linear loop.
    k_f: f64,
    /// Pin 4's capacitor current's slopes in pin 4 and the output.
    di1_db: f64,
    di1_dv: f64,
    h1: f64,
    h2: f64,
    h27: f64,
    w: f64,
    v_prev: f64,
    e_prev: f64,
}

impl Sample {
    /// The current from PEAK's wiper into the feedback node.
    fn feedback_amps(&self, b: f64, v: f64) -> f64 {
        (self.alpha * v - self.h27 / self.y_f - (self.g1 * b - self.h1) / self.a_f) / self.k_f
    }

    fn trial(&self, x: Unknowns) -> Trial {
        let Unknowns { b, c, r, v } = x;
        let p = &self.parts;
        let (n1, n2) = currents(
            self.xa,
            exp(-b / VT),
            exp(-c / VT),
            self.control.e0,
            self.control.i_ref,
        );
        let i1 =
            self.g1 * (b - (self.g1 * b - self.h1 + self.feedback_amps(b, v)) / self.a_f) - self.h1;
        let sinh = sinh(r / (p.diode_n * VT));
        let residual = [
            -(n1[0] - i1),
            -(n2[0] - (self.g2 * (c - self.cap_v) - self.h2)),
            -(r / p.r_gain_top + 2.0 * p.diode_amps * sinh - (v - r - self.w) / p.r_gain),
            -(v - self.v_prev - self.kt * (c - v + r + self.e_prev)),
        ];
        let merit = (residual[0] / self.g1).powi(2)
            + (residual[1] / self.g2).powi(2)
            + (residual[2] * p.r_gain).powi(2)
            + residual[3].powi(2);
        Trial {
            residual,
            merit,
            n1,
            n2,
            sinh,
        }
    }

    /// Newton's step from `now`, solved in closed form.
    fn step(&self, now: &Trial) -> Unknowns {
        let p = &self.parts;
        let [r1, r2, r3, r4] = now.residual;
        let (n1, n2) = (now.n1, now.n2);
        let kt = self.kt;
        let (j11, j12, j14) = (n1[2] - self.di1_db, n1[3], -self.di1_dv);
        let (j21, j22) = (n2[2], n2[3] - self.g2);
        let j33 = 1.0 / p.r_gain_top
            + 2.0 * p.diode_amps * now.sinh.mul_add(now.sinh, 1.0).sqrt() / (p.diode_n * VT)
            + 1.0 / p.r_gain;
        let j34 = -1.0 / p.r_gain;
        // row 3 gives dr from dv, row 4 then dv = p + q dc, row 2 dc from db, row 1 db
        let den = 1.0 + kt + kt * j34 / j33;
        let (p_v, q_v) = ((r4 + kt * r3 / j33) / den, kt / den);
        let k12 = j12 + j14 * q_v;
        let b = (r1 - j14 * p_v - k12 * r2 / j22) / (j11 - k12 * j21 / j22);
        let c = (r2 - j21 * b) / j22;
        let v = p_v + q_v * c;
        Unknowns {
            b,
            c,
            r: (r3 - j34 * v) / j33,
            v,
        }
    }

    /// Newton from `x`, each step limited on the junctions and backtracked until the residual
    /// falls; the solution and whether it converged.
    fn solve(&self, mut x: Unknowns) -> (Unknowns, bool) {
        let mut now = self.trial(x);
        for _ in 0..ITERATIONS {
            if now.merit < MERIT {
                return (x, true);
            }
            let step = self.step(&now);
            let mut scale = (2.0 * VT / step.b.abs().max(step.c.abs()).max(1e-300)).min(1.0);
            let mut next = self.trial(x.plus(scale, step));
            for _ in 0..BACKTRACKS {
                if next.merit <= now.merit {
                    break;
                }
                scale *= 0.5;
                next = self.trial(x.plus(scale, step));
            }
            x = x.plus(scale, step);
            now = next;
        }
        (x, now.merit < MERIT)
    }
}

impl Korg35 {
    /// At rest under `control` and PEAK `peak`; `seed` `None` leaves out the transistors' noise.
    pub fn new(
        parts: Korg35Parts,
        rate: f64,
        seed: Option<u32>,
        control: Korg35Control,
        peak: f64,
    ) -> Self {
        let (b, c) = rest(control.e0, control.i_ref);
        let (alpha, r_w) = parts.peak_divider(peak);
        let dc_amps = alpha * c / (r_w + parts.r_feedback + parts.r_feedback_down);
        Self {
            parts,
            rate,
            b,
            c,
            r: 0.0,
            v: c,
            w: c,
            h1: 2.0 * parts.c4 * rate * (b - dc_amps * parts.r_feedback_down),
            h2: 2.0 * parts.c5 * rate * c,
            h27: 2.0 * parts.c_feedback * rate * dc_amps * parts.r_feedback,
            noise: seed.map(Noise::new),
            unconverged: 0,
        }
    }

    /// The samples at which Newton ran out of iterations.
    pub const fn unconverged(&self) -> u64 {
        self.unconverged
    }

    /// One sample with `pin3_v` at pin 3 (the low pass's input), `cap_v` under pin 5's
    /// capacitor (the high pass's), `control` and PEAK at `peak`; returns the op amp's output.
    pub fn tick(&mut self, pin3_v: f64, cap_v: f64, control: Korg35Control, peak: f64) -> f64 {
        let p = self.parts;
        let rate = self.rate;
        let (g1, g27) = (2.0 * p.c4 * rate, 2.0 * p.c_feedback * rate);
        let a_f = 1.0 / p.r_feedback_down + g1;
        let y_f = 1.0 / p.r_feedback + g27;
        let (alpha, r_w) = p.peak_divider(peak);
        let k_f = r_w + 1.0 / y_f + 1.0 / a_f;
        let pin4_share = (g1 - g1 / (a_f * k_f)) / a_f;
        let noise_v = (self.noise.as_mut()).map_or(0.0, |noise| {
            // shortcut: four uniforms' sum stands for a Gaussian, exact on every platform;
            // upgrade if a test needs its tails
            let sum: f64 = noise.by_ref().take(4).map(f64::from).sum();
            NOISE_V * 0.75_f64.sqrt() * sum
        });
        let sample = Sample {
            parts: p,
            xa: exp(-(pin3_v + noise_v) / VT),
            cap_v,
            control,
            g1,
            g2: 2.0 * p.c5 * rate,
            kt: PI * p.unity_hz / rate,
            a_f,
            y_f,
            alpha,
            k_f,
            di1_db: g1 * (1.0 - pin4_share),
            di1_dv: -g1 * alpha / k_f / a_f,
            h1: self.h1,
            h2: self.h2,
            h27: self.h27,
            w: self.w,
            v_prev: self.v,
            e_prev: self.c - self.v + self.r,
        };
        let start = Unknowns {
            b: self.b,
            c: self.c,
            r: self.r,
            v: self.v,
        };
        let (Unknowns { b, c, r, v }, converged) = sample.solve(start);
        self.unconverged += u64::from(!converged);
        let ifb = sample.feedback_amps(b, v);
        let f = (g1 * b - self.h1 + ifb) / a_f;
        let i1 = g1 * (b - f) - self.h1;
        let i2 = sample.g2 * (c - cap_v) - self.h2;
        let u = (ifb + self.h27) / y_f;
        let i27 = g27 * u - self.h27;
        self.h1 = g1 * (b - f) + i1;
        self.h2 = sample.g2 * (c - cap_v) + i2;
        self.h27 = g27 * u + i27;
        self.w += (v - r - self.w) / (p.c_gain * rate * p.r_gain);
        (self.b, self.c, self.r, self.v) = (b, c, r, v);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{RATES, period_frequency};

    /// The board of the Keio service manual's KLM-127.
    const PARTS: Korg35Parts = Korg35Parts {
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
        pin2_v: -0.203_413_753_832_676_3,
        pin2_ohms: 216.819_973_718_791_06,
    };
    /// Pin 1's volts at CUTOFF 0, 0.25, 0.5, 0.75, 0.9 and 1 on that board.
    const PIN1_V: [f64; 6] = [
        -3.746_742_288_891_109,
        -0.749_157_920_493_470_7,
        2.029_658_217_281_258,
        4.807_622_019_038_863,
        6.562_920_672_178_956,
        7.802_515_718_807_724,
    ];

    fn chip(rate: f64, seed: Option<u32>, pin1_v: f64, peak: f64) -> (Korg35, Korg35Control) {
        let control = PARTS.control(rate, pin1_v);
        (Korg35::new(PARTS, rate, seed, control, peak), control)
    }

    #[test]
    fn the_control_node_moves_1_049_octaves_a_volt() {
        let at = |v: f64| PARTS.control_node(v).0;
        let octaves = (at(1.0) - at(0.0)) / (VT * std::f64::consts::LN_2);
        assert!((octaves / 1.049_129 - 1.0).abs() < 1e-3, "{octaves}");
    }

    type Complex = (f64, f64);

    fn mul(a: Complex, b: Complex) -> Complex {
        (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
    }

    fn div(a: Complex, b: Complex) -> Complex {
        let d = b.0 * b.0 + b.1 * b.1;
        ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
    }

    fn det(mut m: [[f64; 5]; 5]) -> f64 {
        let mut product = 1.0;
        for k in 0..5 {
            let pivot = (k..5)
                .max_by(|&i, &j| m[i][k].abs().total_cmp(&m[j][k].abs()))
                .expect("rows");
            if pivot != k {
                m.swap(pivot, k);
                product = -product;
            }
            product *= m[k][k];
            for i in k + 1..5 {
                let f = m[i][k] / m[k][k];
                for j in k..5 {
                    m[i][j] -= f * m[k][j];
                }
            }
        }
        product
    }

    /// The small-signal poles (rad/s) at rest above the gain capacitor's corner: the
    /// determinant of the nodal equations (pin 4, pin 5, the feedback node, its capacitor's
    /// volts, the op amp's output) is a quartic in `s`, read at five points.
    fn poles(pin1_v: f64, peak: f64) -> [Complex; 4] {
        let (volts, i_ref) = PARTS.control_node(pin1_v);
        let e0 = exp(-volts / VT);
        let (b, c) = rest(e0, i_ref);
        let (n1, n2) = currents(1.0, exp(-b / VT), exp(-c / VT), e0, i_ref);
        let p = PARTS;
        let r_top = 1.0 / (1.0 / p.r_gain_top + 2.0 * p.diode_amps / (p.diode_n * VT));
        let beta = p.r_gain / (p.r_gain + r_top);
        let (alpha, r_w) = p.peak_divider(peak);
        let m0 = [
            [n1[2], n1[3], 0.0, 0.0, 0.0],
            [n2[2], n2[3], 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0 / p.r_feedback_down, 1.0 / p.r_feedback, 0.0],
            [0.0, 0.0, -1.0, -1.0 - r_w / p.r_feedback, alpha],
            [0.0, -1.0, 0.0, 0.0, beta],
        ];
        let m1 = [
            [-p.c4, 0.0, p.c4, 0.0, 0.0],
            [0.0, -p.c5, 0.0, 0.0, 0.0],
            [p.c4, 0.0, -p.c4, p.c_feedback, 0.0],
            [0.0, 0.0, 0.0, -r_w * p.c_feedback, 0.0],
            [0.0, 0.0, 0.0, 0.0, 1.0 / (2.0 * PI * p.unity_hz)],
        ];
        let scale = 2.0 * PI * 1e4;
        let points = [0.0, 1.0, -1.0, 2.0, -2.0];
        // the quartic's coefficients through the five points, lowest first
        let mut a = points.map(|x: f64| [0, 1, 2, 3, 4].map(|k| x.powi(k)));
        let mut y = points.map(|x| {
            det(std::array::from_fn(|i| {
                std::array::from_fn(|j| m0[i][j] + x * scale * m1[i][j])
            }))
        });
        crate::nodal::gauss(&mut a, &mut y);
        // Durand–Kerner on the monic quartic
        let at = |z: Complex| {
            (0..5).rev().fold((0.0, 0.0), |sum, k| {
                let s = mul(sum, z);
                (s.0 + y[k] / y[4], s.1)
            })
        };
        let mut roots: [Complex; 4] = std::array::from_fn(|k| {
            let mut z = (1.0, 0.0);
            for _ in 0..=k {
                z = mul(z, (0.4, 0.9));
            }
            z
        });
        for _ in 0..2000 {
            for k in 0..4 {
                let den = (0..4).filter(|&j| j != k).fold((1.0, 0.0), |d, j| {
                    mul(d, (roots[k].0 - roots[j].0, roots[k].1 - roots[j].1))
                });
                let step = div(at(roots[k]), den);
                roots[k] = (roots[k].0 - step.0, roots[k].1 - step.1);
            }
        }
        roots.map(|(re, im)| (re * scale, im * scale))
    }

    /// The nominal corner (Hz) at PEAK 0: the two audio poles' geometric mean.
    fn corner_hz(pin1_v: f64) -> f64 {
        let mut magnitudes = poles(pin1_v, 0.0).map(|(re, im)| re.hypot(im));
        magnitudes.sort_by(f64::total_cmp);
        (magnitudes[0] * magnitudes[1]).sqrt() / (2.0 * PI)
    }

    #[test]
    fn the_corners_span_7_7_hz_to_25_4_khz() {
        let expected = [7.677_68, 67.621_5, 506.760, 3720.37, 25398.7];
        for (pin1_v, expected) in [0, 1, 2, 3, 5].map(|k| PIN1_V[k]).into_iter().zip(expected) {
            let got = corner_hz(pin1_v);
            assert!((got / expected - 1.0).abs() < 0.005, "{pin1_v} V: {got}");
        }
    }

    #[test]
    fn the_poles_cross_at_peak_0_833() {
        for pin1_v in [PIN1_V[1], PIN1_V[2], PIN1_V[3]] {
            let growing = |peak: f64| {
                poles(pin1_v, peak)
                    .iter()
                    .map(|z| z.0)
                    .fold(f64::NEG_INFINITY, f64::max)
                    > 0.0
            };
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..40 {
                let mid = f64::midpoint(low, high);
                if growing(mid) {
                    high = mid;
                } else {
                    low = mid;
                }
            }
            assert!((low - 0.833).abs() < 0.005, "{pin1_v} V: {low}");
        }
    }

    /// The gain in dB from the input to the op amp's output for a 10 µV sine at `hz`.
    fn gain_db(rate: f64, high_pass: bool, peak: f64, hz: f64) -> f64 {
        let (mut chip, control) = chip(rate, None, PIN1_V[2], peak);
        let amplitude = 1e-5;
        let period = rate / hz;
        let settle = (0.3 * rate) as usize;
        let len = settle + ((0.2 * rate / period).ceil() * period) as usize;
        let (mut re, mut im, mut count) = (0.0, 0.0, 0.0);
        let measured = ((len - settle) as f64 / period).floor() * period;
        for n in 0..len {
            let phase = 2.0 * PI * hz * n as f64 / rate;
            let x = amplitude * phase.sin();
            let (pin3, cap) = if high_pass { (0.0, x) } else { (x, 0.0) };
            let y = chip.tick(pin3, cap, control, peak);
            if (n >= settle) && (((n - settle) as f64) < measured) {
                re += y * phase.cos();
                im += y * phase.sin();
                count += 1.0;
            }
        }
        20.0 * ((re * re + im * im).sqrt() * 2.0 / count / amplitude).log10()
    }

    #[test]
    fn small_signal_follows_the_linearized_circuit_at_cutoff_0_5() {
        let corner = 506.760_154_799_750_64;
        let table = [
            (false, 0.0, [34.831, 31.230, 26.355, 19.189, 9.706]),
            (false, 0.5, [35.011, 36.931, 40.960, 25.215, 11.580]),
            (false, 0.75, [35.001, 37.302, 50.747, 25.686, 11.676]),
            (true, 0.0, [15.726, 26.879, 29.816, 32.385, 34.107]),
            (true, 0.5, [15.905, 32.580, 44.421, 38.412, 35.980]),
            (true, 0.75, [15.896, 32.951, 54.208, 38.882, 36.077]),
        ];
        for fs in RATES {
            for (high_pass, peak, row) in table {
                for (ratio, expected) in [0.1, 0.5, 1.0, 2.0, 4.0].into_iter().zip(row) {
                    let got = gain_db(8.0 * fs, high_pass, peak, ratio * corner);
                    assert!(
                        (got - expected).abs() < 0.05,
                        "{fs} Hz, high pass {high_pass}, PEAK {peak}, {ratio} ×: {got}"
                    );
                }
            }
        }
    }

    /// The chip alone from silence (both inputs grounded, so the low pass and the high pass
    /// alike): the second half's frequency and peak to peak.
    fn self_oscillation(rate: f64, pin1_v: f64, peak: f64, seconds: f64) -> (f64, f64) {
        let (mut chip, control) = chip(rate, Some(3), pin1_v, peak);
        let len = (seconds * rate) as usize;
        let y: Vec<f32> = (0..len)
            .map(|_| chip.tick(0.0, 0.0, control, peak) as f32)
            .skip(len / 2)
            .collect();
        let (low, high) = y
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), &x| (l.min(x), h.max(x)));
        assert_eq!(chip.unconverged(), 0);
        (
            period_frequency(&y, rate).unwrap_or(0.0),
            f64::from(high - low),
        )
    }

    #[test]
    fn peak_1_oscillates_at_the_cutoff_at_about_0_46_vpp() {
        let list = [
            (0, 11.2, 0.407),
            (1, 69.9, 0.456),
            (2, 500.0, 0.457),
            (3, 3949.0, 0.456),
            (4, 17030.0, 0.518),
        ];
        for fs in RATES {
            let rate = 8.0 * fs;
            for (k, hz, vpp) in list {
                // at 7.7 Hz the oscillation grows for about a second
                let seconds = if k == 0 { 3.0 } else { 0.5 };
                let (got_hz, got_vpp) = self_oscillation(rate, PIN1_V[k], 1.0, seconds);
                let tolerance = if k == 2 { 0.01 } else { 0.02 };
                assert!(
                    (got_hz / hz - 1.0).abs() < tolerance,
                    "{fs} Hz, {k}: {got_hz} Hz"
                );
                assert!(
                    (got_vpp / vpp - 1.0).abs() < 0.05,
                    "{fs} Hz, {k}: {got_vpp} Vpp"
                );
            }
            let (hz, vpp) = self_oscillation(rate, PIN1_V[2], 0.9, 0.5);
            assert!(
                (hz / 514.0 - 1.0).abs() < 0.02,
                "{fs} Hz, PEAK 0.9: {hz} Hz"
            );
            assert!(
                (vpp / 0.310 - 1.0).abs() < 0.05,
                "{fs} Hz, PEAK 0.9: {vpp} Vpp"
            );
            let (_, vpp) = self_oscillation(rate, PIN1_V[2], 0.8, 0.5);
            assert!(vpp < 0.01, "{fs} Hz, PEAK 0.8: {vpp} Vpp");
        }
    }
}
