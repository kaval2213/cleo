//! Margutte's filter: a diode ladder low-pass whose resonance loop runs through a differential
//! amplifier, an emitter follower and a current-limiting transistor, with the network that sets
//! its current from CUTOFF, ENV MOD and the filter envelope.
//!
//! The ladder in differential form (T. E. Stinchcombe, "Analysis of the Moog Transistor Ladder
//! and Derivative Filters", 2008, its diode ladder): each junction pair passes
//! `I_f tanh(v / 2 V_T)` of its differential voltage `v`, the arms' sum `I_f` on every segment
//! (matched junctions, base currents left out). One Newton per sample over the loop's ten nodes,
//! every capacitor by the trapezoidal rule, from the previous sample's solution.

use crate::margutte_control::taper_a;
use cleo_dsp::math::{exp, tanh};
use cleo_dsp::nodal::{BJT_IS, VT, gauss};
use std::sync::LazyLock;

const VCC: f64 = 12.0;
/// IC16's reference.
const REF: f64 = 5.333;
const BETA_F: f64 = 400.0;
const BETA_R: f64 = 5.0;
/// C18, C19, C24, C28: the ladder's rungs, bottom to top.
const C_RUNG: [f64; 4] = [0.018e-6, 0.033e-6, 0.033e-6, 0.033e-6];
/// Q12's bases' bias: R68 2.2k from 5.333 V, C16 10 µF.
const VB: f64 = REF;
/// Q21's bases' bias: R116 10k from 5.333 V onto R112 and R109, 20k; C29 1 µF.
const VQ: f64 = REF * 20e3 / 30e3;
/// TM3 (470k) as the service notes' adjustment sets it: the ring at RESONANCE full and CUTOFF
/// at its middle 2 ms.
const TM3: f64 = 101.2e3;
/// Q40 and Q41's `V_be` at Q39's drain current: the MEG line is C62 less it.
pub(crate) const MEG_DROP: f64 = 1.19;
/// R71: Q10's base from node E.
const R71: f64 = 2.2e3;

/// The ladder's current `I_f` (Q11's collector) from the CUTOFF (VR3, 50k A) and ENV MOD (VR5,
/// 50k A) positions 0–1, C62's voltage and the accent sweep's current `i72` into Q10's base.
///
/// Q9 holds node E one `V_eb` above its base (R65, R64: 2.667 V) and sinks the whole network.
/// VR3 runs from +12 V to R47 10k at E, its wiper feeds Q10's emitter through TM3 and R73 100k;
/// VR5 runs from the MEG line to R61 10k at E, its wiper feeds Q10's base through R63 220k onto
/// R71 2.2k from E. Q10 follows its base into Q11's, so
/// `I_f = I_e10 exp(R71 (I_R63 + i72 − I_b10) / V_T)`. Solved as the loaded dividers by a fixed
/// point, to 1e-12 of `I_f` (nine to thirteen rounds). Returns `I_f` and Q10's base less R72's
/// own drop across R71, the node the accent's network holds behind R71.
pub(crate) fn cutoff_current(cutoff: f64, env_mod: f64, meg: f64, i72: f64) -> (f64, f64) {
    let line = (meg - MEG_DROP).max(0.0);
    let below_cutoff = (50e3 * taper_a(cutoff)).max(1.0) + 10e3;
    let above_cutoff = (50e3 - 50e3 * taper_a(cutoff)).max(1.0);
    let below_env_mod = (50e3 * taper_a(env_mod)).max(1.0) + 10e3;
    let above_env_mod = (50e3 - 50e3 * taper_a(env_mod)).max(1.0);
    let r_w = TM3 + 100e3;
    let (mut e, mut m, mut b) = (3.25, 3.25, 3.8);
    let mut i_f = 0.0;
    for _ in 0..40 {
        let w3 = (VCC / above_cutoff + e / below_cutoff + b / r_w)
            / (1.0 / above_cutoff + 1.0 / below_cutoff + 1.0 / r_w);
        let ie10 = ((w3 - b) / r_w).max(1e-12);
        let w5 = (line / above_env_mod + e / below_env_mod + m / 220e3)
            / (1.0 / above_env_mod + 1.0 / below_env_mod + 1.0 / 220e3);
        let i63 = (w5 - m) / 220e3;
        m = e + R71 * (i63 + i72 - ie10 / (BETA_F + 1.0));
        b = m + VT * (ie10 / BJT_IS + 1.0).ln();
        let previous = i_f;
        i_f = BJT_IS * exp((b - e) / VT);
        if (i_f - previous).abs() <= 1e-12 * i_f {
            break;
        }
        let i9 = i_f + ie10 + (w3 - e) / below_cutoff + (w5 - e) / below_env_mod + (m - e) / R71;
        e = REF / 2.0 + VT * (i9.max(1e-9) / BJT_IS + 1.0).ln();
    }
    (i_f, m - R71 * i72)
}

/// Q21's bases' difference over which its table runs, ± volts.
const Q21_SPAN: f64 = 0.5;
const Q21_POINTS: usize = 5001;
const Q21_STEP: f64 = 2.0 * Q21_SPAN / (Q21_POINTS - 1) as f64;

/// Q21 (with Q20's tail) and Q19's base as a static map of Q21's bases' difference `w`: Q21's
/// right collector on R110 22k, and its slope.
struct Q21 {
    collector: Vec<f64>,
    slope: Vec<f64>,
}

static Q21_TABLE: LazyLock<Q21> = LazyLock::new(Q21::new);

/// Ebers–Moll: the collector and base currents.
fn bjt(vb: f64, vc: f64, ve: f64) -> (f64, f64) {
    let (fe, fc) = (exp((vb - ve) / VT), exp((vb - vc) / VT));
    let ic = BJT_IS * (fe - fc) - BJT_IS / BETA_R * (fc - 1.0);
    let ib = BJT_IS / BETA_F * (fe - 1.0) + BJT_IS / BETA_R * (fc - 1.0);
    (ic, ib)
}

impl Q21 {
    /// Solved point by point outwards from `w` 0 by Newton with a numerical Jacobian.
    fn new() -> Self {
        // Q20: its base at VQ / 2 (R112, R109 10k), its emitter on R108 2.2k.
        let mut tail = 1e-3;
        for _ in 0..50 {
            tail = (VQ / 2.0 - VT * (tail / BJT_IS + 1.0).ln()) / 2.2e3;
        }
        let rest = [VQ - 0.62, VCC - 22e3 * tail / 2.0, VCC - 22e3 * tail / 2.0];
        let residual = |w: f64, [ve, vcl, vcr]: [f64; 3]| {
            let (icl, ibl) = bjt(VQ + w / 2.0, vcl, ve);
            let (icr, ibr) = bjt(VQ - w / 2.0, vcr, ve);
            [
                icl + ibl + icr + ibr - tail,
                (VCC - vcl) / 22e3 - icl,
                (VCC - vcr) / 22e3 - icr,
            ]
        };
        let middle = Q21_POINTS / 2;
        let mut collector = vec![0.0; Q21_POINTS];
        let mut x = rest;
        for k in (middle..Q21_POINTS).chain((0..middle).rev()) {
            if k == middle - 1 {
                x = rest;
            }
            let w = -Q21_SPAN + k as f64 * Q21_STEP;
            for _ in 0..100 {
                let f0 = residual(w, x);
                let mut jacobian = [[0.0; 3]; 3];
                for j in 0..3 {
                    let mut moved = x;
                    moved[j] += 1e-7;
                    let f = residual(w, moved);
                    for i in 0..3 {
                        jacobian[i][j] = (f[i] - f0[i]) / 1e-7;
                    }
                }
                let mut step = f0.map(|f| -f);
                gauss(&mut jacobian, &mut step);
                let largest = step.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
                let scale = (0.05 / largest.max(1e-30)).min(1.0);
                for (x, s) in x.iter_mut().zip(step) {
                    *x += scale * s;
                }
                if largest < 1e-12 {
                    break;
                }
            }
            collector[k] = x[2];
        }
        let slope = (0..Q21_POINTS)
            .map(|k| {
                let (a, b) = (k.saturating_sub(1), (k + 1).min(Q21_POINTS - 1));
                (collector[b] - collector[a]) / ((b - a) as f64 * Q21_STEP)
            })
            .collect();
        Self { collector, slope }
    }

    /// The collector's voltage and its slope at `w`, linearly between points, held past the ends.
    fn at(&self, w: f64) -> (f64, f64) {
        let position = ((w + Q21_SPAN) / Q21_STEP).clamp(0.0, (Q21_POINTS - 1) as f64);
        let k = (position as usize).min(Q21_POINTS - 2);
        let t = position - k as f64;
        let lerp = |v: &[f64]| v[k] + t * (v[k + 1] - v[k]);
        (lerp(&self.collector), lerp(&self.slope))
    }
}

/// The ladder's natural frequency, from the `s⁴` term of Stinchcombe's denominator.
#[cfg(test)]
pub(crate) fn ladder_hz(i_f: f64) -> f64 {
    i_f / (8.0 * std::f64::consts::PI * VT * (C_RUNG[0] * C_RUNG[1].powi(3)).powf(0.25))
}

/// The loop's unknowns, in this order: the rungs' voltages bottom to top, Q19's emitter,
/// RESONANCE's top and wiper, Q18's collector, base and emitter.
#[cfg(test)]
const D4: usize = 3;
#[cfg(test)]
const OUT: usize = 4;
const UNKNOWNS: usize = 10;

/// R97 10k and R98 2.2k: C23's path into Q12's right base.
const R23: f64 = 12.2e3;
/// R121 220k and R124 2.2k: C21's path into the VCA's input.
const R21: f64 = 222.2e3;
/// R122 100k and R124 2.2k: C20's path into the VCA's input.
const R20: f64 = 102.2e3;
/// R113, R114 100k: Q21's bases' load, through C27 and C25 (0.1 µF) taken as one state.
const R_LOAD: f64 = 100e3;
const TAU_X: f64 = R_LOAD * 0.1e-6;
/// Q19's emitter current's saturation current, its base current included.
const IS19: f64 = BJT_IS * (1.0 + 1.0 / BETA_F);

/// The capacitors' trapezoidal histories: each one's voltage and current at the last sample.
#[derive(Clone, Copy, Default)]
struct History {
    d: [f64; 4],
    f: [f64; 4],
    x: f64,
    w: f64,
    v14: f64,
    i14: f64,
    v15: f64,
    i15: f64,
    v21: f64,
    i21: f64,
    v20: f64,
    i20: f64,
    v23: f64,
    i23: f64,
    c22: f64,
    j22: f64,
}

/// What a solve leaves besides the unknowns: the branch currents the histories advance by.
#[derive(Clone, Copy, Default)]
struct Branches {
    i23: f64,
    w: f64,
    i14: f64,
    i15: f64,
    i21: f64,
    i20: f64,
    c22: f64,
    f: [f64; 4],
    br: f64,
}

pub(crate) struct Vcf {
    dt: f64,
    /// The input's high-pass, C17 into R62 and R70: its pole, output and last input.
    a17: f64,
    high_passed: f64,
    last_input: f64,
    y: [f64; UNKNOWNS],
    history: History,
    /// Q12's bases' difference at the last sample.
    u: f64,
}

impl Vcf {
    /// At its operating point for the input's voltage `v_rest`, `I_f` and RESONANCE's position,
    /// running at `rate`.
    pub(crate) fn new(rate: f64, v_rest: f64, i_f: f64, resonance: f64) -> Self {
        let mut vcf = Self {
            dt: 1.0 / rate,
            a17: (-1.0 / (rate * 1e-6 * 222.2e3)).exp(),
            high_passed: 0.0,
            last_input: v_rest,
            y: [
                0.0,
                0.0,
                0.0,
                0.0,
                Q21_TABLE.at(0.0).0 - 0.6,
                0.0,
                0.0,
                0.5,
                0.55,
                0.1,
            ],
            history: History::default(),
            u: 0.0,
        };
        // Every capacitor open: an endless step with no history.
        let branches = vcf.solve(1e9, VB, i_f, resonance);
        let [d1, d2, d3, d4, o, a, wp, q, _, e] = vcf.y;
        vcf.history = History {
            d: [d1, d2, d3, d4],
            x: -d4,
            v14: o - a,
            v15: wp - q,
            v21: a,
            v20: wp,
            v23: e - VB,
            c22: branches.c22,
            ..History::default()
        };
        vcf
    }

    /// The ladder's top rung.
    #[cfg(test)]
    fn top(&self) -> f64 {
        self.y[D4]
    }

    /// Q19's emitter, the loop's output.
    #[cfg(test)]
    fn out(&self) -> f64 {
        self.y[OUT]
    }

    /// Advances a sample from the VCO's volts, `I_f` and RESONANCE's position 0–1 (VR4, 50k B);
    /// returns the VCA's input in volts.
    pub(crate) fn tick(&mut self, v_in: f64, i_f: f64, resonance: f64) -> f64 {
        self.high_passed = self.a17 * (self.high_passed + v_in - self.last_input);
        self.last_input = v_in;
        let left_base = VB + self.high_passed * 2.2e3 / 222.2e3;
        let b = self.solve(self.dt, left_base, i_f, resonance);
        self.u = left_base - b.br;
        self.advance(&b);
        2.2e3 * (b.i21 + b.i20)
    }

    /// The trapezoidal histories after a solved sample.
    fn advance(&mut self, b: &Branches) {
        let [d1, d2, d3, d4, o, a, wp, q, base, _] = self.y;
        let h = &self.history;
        let k21 = self.dt / (2.0 * 0.01e-6);
        let k23 = self.dt / (2.0 * 1e-6);
        self.history = History {
            d: [d1, d2, d3, d4],
            f: b.f,
            x: -d4 - b.w,
            w: b.w,
            v14: o - a,
            i14: b.i14,
            v15: wp - q,
            i15: b.i15,
            v21: h.v21 + k21 * (h.i21 + b.i21),
            i21: b.i21,
            v20: h.v20 + k21 * (h.i20 + b.i20),
            i20: b.i20,
            v23: h.v23 + k23 * (h.i23 + b.i23),
            i23: b.i23,
            c22: b.c22,
            j22: (REF + base - 2.0 * b.c22) / 100e3,
        };
    }

    /// Newton over the ten unknowns for a step of `dt` seconds, from the last solution.
    fn solve(&mut self, dt: f64, left_base: f64, i_f: f64, resonance: f64) -> Branches {
        let mut branches = Branches::default();
        for _ in 0..60 {
            let (b, mut step, mut jacobian) = self.residual(dt, left_base, i_f, resonance);
            branches = b;
            step = step.map(|r| -r);
            gauss(&mut jacobian, &mut step);
            let largest = step.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
            let scale = (0.1 / largest.max(1e-30)).min(1.0);
            for (y, s) in self.y.iter_mut().zip(step) {
                *y += scale * s;
            }
            if largest < 1e-10 {
                break;
            }
        }
        branches
    }

    /// Each node's current balance at the current unknowns and its Jacobian.
    #[expect(
        clippy::too_many_lines,
        reason = "one row of the circuit's equations a line"
    )]
    fn residual(
        &self,
        dt: f64,
        left_base: f64,
        i_f: f64,
        p: f64,
    ) -> (Branches, [f64; UNKNOWNS], [[f64; UNKNOWNS]; UNKNOWNS]) {
        let st = &self.history;
        let g = C_RUNG.map(|c| 2.0 * c / dt);
        let g14 = 2.0 * 1e-6 / dt;
        let g15 = g14;
        let k21 = dt / (2.0 * 0.01e-6);
        let k20 = k21;
        let k23 = dt / (2.0 * 1e-6);
        let h = dt / (2.0 * TAU_X);
        let kc = dt / (2.0 * 1e-6);
        let r_t = ((1.0 - p) * 50e3).max(1.0);
        let r_b = (p * 50e3).max(1.0);
        let [d1, d2, d3, d4, o, a, wp, q, b, e] = self.y;

        let i23 = (e - VB - st.v23 - k23 * st.i23) / (R23 + k23);
        let br = VB + 2.2e3 * i23;
        let th = [
            tanh((left_base - br) / (2.0 * VT)),
            tanh((d2 - d1) / (2.0 * VT)),
            tanh((d3 - d2) / (2.0 * VT)),
            tanh((d4 - d3) / (2.0 * VT)),
            tanh(-d4 / (2.0 * VT)),
        ];
        // Each segment's differential current, bottom to top, and its slope by its own voltage.
        let dl = th.map(|x| i_f * x);
        let sl = th.map(|x| i_f * (1.0 - x * x) / (2.0 * VT));
        let w = (-d4 - st.x - h * st.w) / (1.0 + h);
        let dw = -1.0 / (1.0 + h);
        let (fv, dfv) = Q21_TABLE.at(w);
        let ex19 = exp(((fv - o) / VT).min(80.0));
        let i19 = IS19 * (ex19 - 1.0);
        let i19_slope = IS19 * ex19 / VT;
        let i14 = g14 * ((o - a) - st.v14) - st.i14;
        let i15 = g15 * ((wp - q) - st.v15) - st.i15;
        let i21 = (a - st.v21 - k21 * st.i21) / (R21 + k21);
        let i20 = (wp - st.v20 - k20 * st.i20) / (R20 + k20);
        let c22 = (st.c22 + kc * (st.j22 + (REF + b) / 100e3)) / (1.0 + 2.0 * kc / 100e3);
        let c22_slope = (kc / 100e3) / (1.0 + 2.0 * kc / 100e3);
        let fe = exp(((b - e) / VT).min(80.0));
        let fc = exp(((b - q) / VT).min(80.0));
        let ic = BJT_IS * (fe - fc) - BJT_IS / BETA_R * (fc - 1.0);
        let ib = BJT_IS / BETA_F * (fe - 1.0) + BJT_IS / BETA_R * (fc - 1.0);
        let (collector_by_emitter_junction, collector_by_collector_junction) =
            (BJT_IS * fe / VT, -BJT_IS * fc / VT * (1.0 + 1.0 / BETA_R));
        let (base_by_emitter_junction, base_by_collector_junction) =
            (BJT_IS * fe / (BETA_F * VT), BJT_IS * fc / (BETA_R * VT));
        let f = [
            (dl[1] - dl[0]) / 2.0,
            (dl[2] - dl[1]) / 2.0,
            (dl[3] - dl[2]) / 2.0,
            (dl[4] - dl[3]) / 2.0 + w / (2.0 * R_LOAD),
        ];
        let rung = |k: usize, v: f64| g[k] * (v - st.d[k]) - st.f[k] - f[k];
        let r = [
            rung(0, d1),
            rung(1, d2),
            rung(2, d3),
            rung(3, d4),
            i19 - o / 10e3 - i14,
            i14 - (a - wp) / r_t - i21,
            (a - wp) / r_t - wp / r_b - i15 - i20,
            i15 - ic - (q - b) / 2.2e3,
            (q - b) / 2.2e3 + (c22 - b) / 100e3 - ib,
            ic + ib - e / 10e3 - i23,
        ];
        let mut j = [[0.0; UNKNOWNS]; UNKNOWNS];
        let d_br_de = 2.2e3 / (R23 + k23);
        j[0][0] = g[0] + sl[1] / 2.0;
        j[0][1] = -sl[1] / 2.0;
        j[0][9] = -sl[0] * d_br_de / 2.0;
        j[1][0] = -sl[1] / 2.0;
        j[1][1] = g[1] + f64::midpoint(sl[1], sl[2]);
        j[1][2] = -sl[2] / 2.0;
        j[2][1] = -sl[2] / 2.0;
        j[2][2] = g[2] + f64::midpoint(sl[2], sl[3]);
        j[2][3] = -sl[3] / 2.0;
        j[3][2] = -sl[3] / 2.0;
        j[3][3] = g[3] + f64::midpoint(sl[3], sl[4]) - dw / (2.0 * R_LOAD);
        j[4][3] = i19_slope * dfv * dw;
        j[4][4] = -i19_slope - 1.0 / 10e3 - g14;
        j[4][5] = g14;
        j[5][4] = g14;
        j[5][5] = -g14 - 1.0 / r_t - 1.0 / (R21 + k21);
        j[5][6] = 1.0 / r_t;
        j[6][5] = 1.0 / r_t;
        j[6][6] = -1.0 / r_t - 1.0 / r_b - g15 - 1.0 / (R20 + k20);
        j[6][7] = g15;
        j[7][6] = g15;
        j[7][7] = -g15 + collector_by_collector_junction - 1.0 / 2.2e3;
        j[7][8] = -(collector_by_emitter_junction + collector_by_collector_junction) + 1.0 / 2.2e3;
        j[7][9] = collector_by_emitter_junction;
        j[8][7] = 1.0 / 2.2e3 + base_by_collector_junction;
        j[8][8] = -1.0 / 2.2e3 + (c22_slope - 1.0) / 100e3
            - (base_by_emitter_junction + base_by_collector_junction);
        j[8][9] = base_by_emitter_junction;
        j[9][7] = -(collector_by_collector_junction + base_by_collector_junction);
        j[9][8] = collector_by_emitter_junction
            + collector_by_collector_junction
            + base_by_emitter_junction
            + base_by_collector_junction;
        j[9][9] = -(collector_by_emitter_junction + base_by_emitter_junction)
            - 1.0 / 10e3
            - 1.0 / (R23 + k23);
        let branches = Branches {
            i23,
            w,
            i14,
            i15,
            i21,
            i20,
            c22,
            f,
            br,
        };
        (branches, r, j)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_dsp::test_util::RATES;
    use cleo_dsp::{Blep, BlepTable, Oversampler, Wave};
    use realfft::RealFftPlanner;
    use std::f64::consts::{PI, TAU};

    const OVERSAMPLE_LOG2: u32 = 2;
    const OVERSAMPLE: f64 = 4.0;

    /// Stinchcombe's transfer function of the core without feedback, from Q12's bases to the top
    /// rung: its gain in dB and phase in degrees.
    fn stinchcombe(hz: f64, i_f: f64) -> (f64, f64) {
        let (c1, c) = (C_RUNG[0], C_RUNG[1]);
        let a = 2.0 * VT / i_f;
        let w = TAU * hz;
        let real = 16.0 * a.powi(4) * c1 * c.powi(3) * w.powi(4)
            - 4.0 * a * a * (10.0 * c1 * c + 5.0 * c * c) * w * w
            + 1.0;
        let imaginary = 2.0 * a * (4.0 * c1 + 6.0 * c) * w
            - 8.0 * a.powi(3) * (6.0 * c1 * c * c + c.powi(3)) * w.powi(3);
        (
            -20.0 * real.hypot(imaginary).log10(),
            (PI - imaginary.atan2(real)).to_degrees(),
        )
    }

    fn degrees_apart(a: f64, b: f64) -> f64 {
        (a - b + 180.0).rem_euclid(360.0) - 180.0
    }

    #[test]
    fn core_without_feedback_matches_stinchcombe() {
        let i_f = 20e-6;
        for rate in RATES.map(|fs| OVERSAMPLE * fs) {
            for multiple in [0.25, 0.5, 1.0, 2.0, 4.0] {
                let hz = ladder_hz(i_f) * multiple;
                let mut vcf = Vcf::new(rate, 0.0, i_f, 0.0);
                let settle = (0.03 * rate) as usize;
                let whole = ((0.03 * hz).floor() * rate / hz).round() as usize;
                let (mut top, mut u) = (vec![], vec![]);
                for k in 0..settle + whole {
                    vcf.tick(0.1 * (TAU * hz * k as f64 / rate).sin(), i_f, 0.0);
                    if k >= settle {
                        top.push(vcf.top());
                        u.push(vcf.u);
                    }
                }
                let mean = top.iter().sum::<f64>() / whole as f64;
                let phasor = |values: &[f64], offset: f64| {
                    values
                        .iter()
                        .enumerate()
                        .fold((0.0, 0.0), |(re, im), (i, v)| {
                            let phase = TAU * hz * (settle + i) as f64 / rate;
                            (
                                re + (v - offset) * phase.cos(),
                                im - (v - offset) * phase.sin(),
                            )
                        })
                };
                let (tr, ti) = phasor(&top, mean);
                let (ur, ui) = phasor(&u, 0.0);
                let gain_db = 20.0 * (tr.hypot(ti) / ur.hypot(ui)).log10();
                let phase = (ti.atan2(tr) - ui.atan2(ur)).to_degrees();
                let (stated_db, stated_phase) = stinchcombe(hz, i_f);
                assert!(
                    (gain_db - stated_db).abs() < 0.5,
                    "{multiple} f_c at {rate} Hz: {gain_db} dB against {stated_db}"
                );
                assert!(
                    degrees_apart(phase, stated_phase).abs() < 2.0,
                    "{multiple} f_c at {rate} Hz: {phase}° against {stated_phase}"
                );
            }
        }
    }

    /// The saw's volts at `hz`, made at `fs` and raised to the filter's rate, without the
    /// up-sampler's first 10 ms: its rise from 0 V would set the loop's 8 Hz peak ringing.
    fn saw_volts(hz: f64, fs: f64, seconds: f64) -> Vec<f64> {
        let warm_up = (0.01 * fs) as usize;
        let table = BlepTable::new();
        let mut saw = Blep::new();
        let mut up = Oversampler::new(OVERSAMPLE_LOG2, fs);
        let mut out = [0.0; 4];
        let mut volts = vec![];
        for k in 0..warm_up + (seconds * fs) as usize {
            let rising = f64::from(saw.tick(&table, hz / fs, Wave::Saw, None));
            up.up((8.75 - 3.25 * rising) as f32, &mut out);
            if k >= warm_up {
                volts.extend(out.iter().map(|&v| f64::from(v)));
            }
        }
        volts
    }

    /// `signal` less its moving mean over `width` samples (zero beyond its ends), centred as
    /// numpy's `convolve(…, 'same')`.
    fn less_moving_mean(signal: &[f64], width: usize) -> Vec<f64> {
        (0..signal.len())
            .map(|i| {
                let last = i + (width - 1) / 2;
                let sum: f64 = (last.saturating_sub(width - 1)..=last)
                    .filter_map(|k| signal.get(k))
                    .sum();
                signal[i] - sum / width as f64
            })
            .collect()
    }

    /// The service notes' adjustment: A1's saw, RESONANCE full, CUTOFF at its middle, ENV MOD at
    /// 0; the ring after a reset at Q19's emitter, its mean period over cycles 2–5 of the period
    /// that starts at the third reset from the end.
    #[test]
    fn ring_at_the_adjustment_lasts_2_ms_a_period() {
        let i_f = cutoff_current(0.5, 0.0, 0.0, 0.0).0;
        for fs in RATES {
            let rate = OVERSAMPLE * fs;
            let hz = 55.0;
            let volts = saw_volts(hz, fs, 0.4);
            let mut vcf = Vcf::new(rate, volts[0], i_f, 1.0);
            let out: Vec<f64> = (volts.iter())
                .map(|&v| {
                    vcf.tick(v, i_f, 1.0);
                    vcf.out()
                })
                .collect();
            let period = (rate / hz).round() as usize;
            let search = out.len() - 3 * period..out.len() - 2 * period;
            let reset = 1 + search
                .max_by(|&a, &b| (volts[a + 1] - volts[a]).total_cmp(&(volts[b + 1] - volts[b])))
                .unwrap();
            let segment = &out[reset..reset + period];
            let width = (rate / 2000.0) as usize;
            let z = less_moving_mean(segment, width);
            let rising: Vec<usize> = (0..z.len() - 1)
                .filter(|&i| (z[i] <= 0.0) && (z[i + 1] > 0.0))
                .filter(|&i| (i > 2 * width) && (i < period - 2 * width))
                .collect();
            let ms = 1e3 * (rising[5] - rising[1]) as f64 / 4.0 / rate;
            assert!((ms - 2.0).abs() <= 0.05, "{ms} ms at {fs} Hz");
        }
    }

    #[test]
    fn cutoff_current_follows_the_table() {
        // CUTOFF, ENV MOD, C62's volts; I_f in µA where stated, else the ladder's Hz.
        let in_ua = [
            (0.0, 3.69),
            (0.25, 4.89),
            (0.5, 7.72),
            (0.75, 14.45),
            (1.0, 32.87),
        ];
        for (cutoff, stated) in in_ua {
            let i_f = cutoff_current(cutoff, 0.0, 0.0, 0.0).0 * 1e6;
            assert!(
                (i_f / stated - 1.0).abs() < 0.01,
                "CUTOFF {cutoff}: {i_f} µA against {stated}"
            );
        }
        let in_hz = [
            (0.0, 0.0, 200.0),
            (0.25, 0.0, 265.0),
            (0.5, 0.0, 419.0),
            (0.75, 0.0, 784.0),
            (1.0, 0.0, 1784.0),
            (0.0, 1.0, 72.0),
            (0.5, 1.0, 149.0),
            (1.0, 1.0, 627.0),
            (0.5, 0.5, 363.0),
        ];
        for (cutoff, env_mod, stated) in in_hz {
            let hz = ladder_hz(cutoff_current(cutoff, env_mod, 0.0, 0.0).0);
            assert!(
                (hz / stated - 1.0).abs() < 0.01,
                "CUTOFF {cutoff} ENV MOD {env_mod}: {hz} Hz against {stated}"
            );
        }
        let at_peak = [
            (0.0, 1.0, 3066.0),
            (0.5, 1.0, 6674.0),
            (1.0, 1.0, 29017.0),
            (0.5, 0.5, 1038.0),
        ];
        for (cutoff, env_mod, stated) in at_peak {
            let hz = ladder_hz(cutoff_current(cutoff, env_mod, 11.3, 0.0).0);
            assert!(
                (hz / stated - 1.0).abs() < 0.01,
                "CUTOFF {cutoff} ENV MOD {env_mod} at C62's peak: {hz} Hz against {stated}"
            );
        }
    }

    /// At RESONANCE full a 1 V step's ring at Q19's emitter (less its moving mean) has died to
    /// at most −80 dB of the step 90 to 140 ms after it: the loop does not oscillate.
    #[test]
    fn full_resonance_rings_out_after_a_step() {
        for fs in RATES {
            let rate = OVERSAMPLE * fs;
            for (cutoff, env_mod, meg) in [
                (0.0, 0.0, 0.0),
                (0.5, 0.0, 0.0),
                (1.0, 0.0, 0.0),
                (1.0, 1.0, 11.3),
            ] {
                let i_f = cutoff_current(cutoff, env_mod, meg, 0.0).0;
                let mut vcf = Vcf::new(rate, 0.0, i_f, 1.0);
                let step = (0.01 * rate) as usize;
                let out: Vec<f64> = (0..(0.2 * rate) as usize)
                    .map(|k| {
                        vcf.tick(if k < step { 0.0 } else { 1.0 }, i_f, 1.0);
                        vcf.out()
                    })
                    .collect();
                let z = less_moving_mean(&out, (64.0 * rate / 176400.0).round() as usize);
                let late = &z[(0.1 * rate) as usize..(0.15 * rate) as usize];
                let db =
                    10.0 * (late.iter().map(|z| z * z).sum::<f64>() / late.len() as f64).log10();
                assert!(
                    db < -80.0,
                    "CUTOFF {cutoff} ENV MOD {env_mod} C62 {meg} V at {fs} Hz: {db} dB"
                );
            }
        }
    }

    /// The VCA's input against the VCO's, small signal, CUTOFF at its middle: one impulse
    /// response a RESONANCE. At 22050 Hz, as the response is the rate's but for the trapezoidal
    /// rule's warping, 0.2 % at the 525 Hz peak there.
    #[test]
    fn small_signal_response_follows_the_resonance_table() {
        const RATE: f64 = 22050.0;
        const LEN: usize = 1 << 17;
        // 10 mV of Q12's bases' difference for a sample: Newton's tolerance leaves a line of a
        // few nV, which a smaller impulse would lift over the falling response.
        const IMPULSE: f64 = 1.0;
        let i_f = cutoff_current(0.5, 0.0, 0.0, 0.0).0;
        let bin_hz = RATE / LEN as f64;
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(LEN);
        // RESONANCE; the gain at 50 Hz in dB; the peaks in 30–3000 Hz and in 3–30 Hz (Hz, dB
        // over 50 Hz); 1 kHz in dB over 50 Hz.
        let table = [
            (0.0, -48.1, (65.0, 0.3), None, -30.0),
            (0.5, -54.9, (180.0, 4.2), None, -20.4),
            (1.0, -61.5, (502.0, 20.8), Some((9.1, 16.4)), -5.7),
        ];
        for (resonance, at_50_db, high, low, at_1k_db) in table {
            let mut vcf = Vcf::new(RATE, 0.0, i_f, resonance);
            let mut response: Vec<f64> = (0..LEN)
                .map(|k| vcf.tick(if k == 0 { IMPULSE } else { 0.0 }, i_f, resonance) / IMPULSE)
                .collect();
            let mut spectrum = fft.make_output_vec();
            fft.process(&mut response, &mut spectrum).unwrap();
            let db: Vec<f64> = spectrum.iter().map(|c| 20.0 * c.norm().log10()).collect();
            let at = |hz: f64| {
                let k = hz / bin_hz;
                let i = k as usize;
                db[i] + (k - i as f64) * (db[i + 1] - db[i])
            };
            let peak = |from_hz: f64, to_hz: f64| {
                let bins = (from_hz / bin_hz) as usize..(to_hz / bin_hz) as usize;
                let k = bins.max_by(|&a, &b| db[a].total_cmp(&db[b])).unwrap();
                (k as f64 * bin_hz, db[k])
            };
            let what = format!("RESONANCE {resonance}");
            let near = |measured: (f64, f64), stated: (f64, f64), band: &str| {
                assert!(
                    (measured.0 / stated.0 - 1.0).abs() < 0.05
                        && (measured.1 - at(50.0) - stated.1).abs() < 1.0,
                    "{what}, the peak in {band}: {measured:?} against {stated:?} over {} dB",
                    at(50.0)
                );
            };
            assert!(
                (at(50.0) - at_50_db).abs() < 1.0,
                "{what}: {} dB at 50 Hz",
                at(50.0)
            );
            near(peak(30.0, 3000.0), high, "30-3000 Hz");
            if let Some(low) = low {
                near(peak(3.0, 30.0), low, "3-30 Hz");
            }
            let over = at(1000.0) - at(50.0);
            assert!(
                (over - at_1k_db).abs() < 1.0,
                "{what}: 1 kHz {over} dB over 50 Hz"
            );
        }
    }

    /// Every control at its ends, C62 rising from 0 to 11.35 V, the saw at C1 and C8.
    #[test]
    fn every_control_end_stays_finite() {
        let fs = 44100.0;
        let rate = OVERSAMPLE * fs;
        let len = (0.05 * rate) as usize;
        for hz in [32.7, 4186.0] {
            for (cutoff, env_mod, resonance) in
                (0..8).map(|k| (f64::from(k & 1), f64::from((k >> 1) & 1), f64::from(k >> 2)))
            {
                let volts = saw_volts(hz, fs, 0.05);
                let i_f = |k: usize| {
                    cutoff_current(cutoff, env_mod, 11.35 * k as f64 / len as f64, 0.0).0
                };
                let mut vcf = Vcf::new(rate, volts[0], i_f(0), resonance);
                for (k, &v) in volts.iter().enumerate() {
                    let pin = vcf.tick(v, i_f(k), resonance);
                    assert!(
                        pin.is_finite() && (0.0..=VCC).contains(&vcf.out()),
                        "{hz} Hz, CUTOFF {cutoff} ENV MOD {env_mod} RESONANCE {resonance}: \
                         sample {k} gives {pin} V, Q19 {} V",
                        vcf.out()
                    );
                }
            }
        }
    }
}
