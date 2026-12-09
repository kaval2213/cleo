//! Roland's IR3109, a four-pole low pass of OTA integrators: each OTA into its capacitor and a
//! buffer, each OTA's input a node of `R_g` to ground fed through `R_s` by the stage before and by
//! its own buffer. A stage is `C v̇_k = −I_c tanh(n_k / 2 V_T)` with `n_k = a (v_(k−1) + v_k)`,
//! `a = (R_g ∥ R_s ∥ R_s) / R_s`; small-signal `−1 / (1 + s / ω)`, `ω = I_c a / (2 V_T C)`. The OTA
//! is Köper, Holters, Esqueda and Parker's ("A Virtual Analog Model of the EDP Wasp VCF", the
//! 2020 Digital Audio Effects conference, eq. 35); the buffers are ideal. The first stage's input
//! node is the board's.

use crate::math::tanh;
use crate::nodal::VT;
use std::f64::consts::PI;

/// The corner is held below this times the rate: at 0.38 the trapezoidal loop at full resonance
/// runs away.
pub(crate) const CORNER_LIMIT: f64 = 0.3;
const ITERATIONS: usize = 20;
/// Newton stops after a step under this, in volts.
const TOLERANCE: f64 = 1e-9;

/// The first stage's input node at the stages' outputs `v1` and `v4`, with its derivatives.
pub struct FirstNode {
    pub volts: f64,
    pub d_v1: f64,
    pub d_v4: f64,
}

#[derive(Clone, Debug)]
pub struct Ir3109 {
    /// The stages' outputs.
    v: [f64; 4],
    /// Each stage's `v̇` at the last sample, the trapezoid's history.
    slopes: [f64; 4],
    /// `a` of stages 2 to 4.
    weight: f64,
    rate: f64,
}

impl Ir3109 {
    pub fn new(weight: f64, rate: f64) -> Self {
        Self {
            v: [0.0; 4],
            slopes: [0.0; 4],
            weight,
            rate,
        }
    }

    /// One sample with the stages' corner at `corner_hz`; returns `v4`. The trapezoidal rule is
    /// prewarped at the corner; Newton starts from the last sample's solution.
    pub fn tick(&mut self, corner_hz: f64, first: impl Fn(f64, f64) -> FirstNode) -> f64 {
        let hz = corner_hz.min(CORNER_LIMIT * self.rate);
        let omega = 2.0 * PI * hz;
        let half_step = (PI * hz / self.rate).tan() / omega;
        // each stage's v̇ at the OTA's full current, I_c / C
        let full_slope = omega * 2.0 * VT / self.weight;
        let g = half_step * full_slope;
        let start: [f64; 4] = std::array::from_fn(|k| self.v[k] + half_step * self.slopes[k]);
        let a = self.weight;
        let mut v = self.v;
        for _ in 0..ITERATIONS {
            let node = first(v[0], v[3]);
            let t = [
                tanh(node.volts / (2.0 * VT)),
                tanh(a * (v[0] + v[1]) / (2.0 * VT)),
                tanh(a * (v[1] + v[2]) / (2.0 * VT)),
                tanh(a * (v[2] + v[3]) / (2.0 * VT)),
            ];
            let residual: [f64; 4] = std::array::from_fn(|k| v[k] - start[k] + g * t[k]);
            let d: [f64; 4] = t.map(|t| g * (1.0 - t * t) / (2.0 * VT));
            let step = solve_ladder(
                residual,
                [
                    1.0 + d[0] * node.d_v1,
                    1.0 + d[1] * a,
                    1.0 + d[2] * a,
                    1.0 + d[3] * a,
                ],
                [d[1] * a, d[2] * a, d[3] * a],
                d[0] * node.d_v4,
            );
            for (v, e) in v.iter_mut().zip(step) {
                *v += e;
            }
            if step.iter().all(|e| e.abs() < TOLERANCE) {
                break;
            }
        }
        let node = first(v[0], v[3]);
        self.slopes = [
            -full_slope * tanh(node.volts / (2.0 * VT)),
            -full_slope * tanh(a * (v[0] + v[1]) / (2.0 * VT)),
            -full_slope * tanh(a * (v[1] + v[2]) / (2.0 * VT)),
            -full_slope * tanh(a * (v[2] + v[3]) / (2.0 * VT)),
        ];
        self.v = v;
        v[3]
    }

    /// The second stage's output at the last sample, `v2` (the chip's pin 7).
    pub const fn second(&self) -> f64 {
        self.v[1]
    }
}

/// Newton's step `e` of a four-stage ladder, `J e = −residual`, for `J` lower bidiagonal
/// (`diagonal`, and `below[k − 1]` at row `k`, column `k − 1`) plus the loop's `corner` at row 0,
/// column 3: back-substitution with each `e_k` as `α_k + β_k e_3`.
pub fn solve_ladder(
    residual: [f64; 4],
    diagonal: [f64; 4],
    below: [f64; 3],
    corner: f64,
) -> [f64; 4] {
    let mut terms = [(-residual[0] / diagonal[0], -corner / diagonal[0]); 4];
    for k in 1..4 {
        let (alpha, beta) = terms[k - 1];
        terms[k] = (
            (-residual[k] - below[k - 1] * alpha) / diagonal[k],
            -below[k - 1] * beta / diagonal[k],
        );
    }
    let (alpha, beta) = terms[3];
    let last = alpha / (1.0 - beta);
    terms.map(|(alpha, beta)| alpha + beta * last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::RATES;

    #[test]
    fn the_ladder_step_solves_its_system() {
        let residual = [0.3, -1.2, 0.7, 2.5];
        let diagonal = [1.4, 2.0, 1.1, 3.0];
        let below = [0.6, -0.8, 0.9];
        let corner = -0.45;
        let e = solve_ladder(residual, diagonal, below, corner);
        let rows = [
            diagonal[0] * e[0] + corner * e[3],
            below[0] * e[0] + diagonal[1] * e[1],
            below[1] * e[1] + diagonal[2] * e[2],
            below[2] * e[2] + diagonal[3] * e[3],
        ];
        for (row, r) in rows.iter().zip(residual) {
            assert!((row + r).abs() < 1e-12, "{rows:?}");
        }
    }

    /// The gain in dB of a small sine at `hz` through four stages whose first node is
    /// `a (x + v1)`, as the others.
    fn gain_db(corner_hz: f64, hz: f64, rate: f64) -> f64 {
        let weight = 0.008;
        let mut ladder = Ir3109::new(weight, rate);
        let amplitude = 1e-4;
        let len = (rate * (24.0 / hz).max(0.05)) as usize;
        let (mut re, mut im) = (0.0, 0.0);
        for n in 0..len {
            let phase = 2.0 * PI * hz * n as f64 / rate;
            let x = amplitude * phase.sin();
            let y = ladder.tick(corner_hz, |v1, _| FirstNode {
                volts: weight * (x + v1),
                d_v1: weight,
                d_v4: 0.0,
            });
            if n >= len / 2 {
                re += y * phase.cos();
                im += y * phase.sin();
            }
        }
        let count = (len - len / 2) as f64;
        20.0 * ((re * re + im * im).sqrt() * 2.0 / count / amplitude).log10()
    }

    #[test]
    fn small_signal_is_four_poles_at_the_corner() {
        for fs in RATES {
            let rate = 4.0 * fs;
            for (corner_hz, ratio) in [(100.0, 0.5_f64), (1000.0, 1.0), (1000.0, 2.0), (10e3, 0.5)]
            {
                let hz = corner_hz * ratio;
                let expected = -40.0 * (1.0 + ratio * ratio).log10();
                let off = gain_db(corner_hz, hz, rate) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, {corner_hz} Hz × {ratio}: {off}");
            }
        }
    }
}
