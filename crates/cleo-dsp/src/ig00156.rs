//! Yamaha's IG00156, a two-pole VCF (the CS-80 service manual's pin list; the chip's inside is not
//! drawn). A loop of two OTA integrators, Zavalishin's state-variable filter ("The Art of VA
//! Filter Design", 2012) of the outputs the pins name: `hp = x − lp − bp / Q`,
//! `ḃp = ω V_s tanh(hp / V_s)`, `l̇p = ω V_s tanh(bp / V_s)`, 12 dB an octave either side and
//! `|H(f_c)| = Q` at HP and LP. The cutoff is linear in KV and exponential in Vf, 1 kHz at KV
//! 0.25 V and Vf 5 V; Q is 5 at VQ 0 V and 0.5 at 10 V. Trapezoidal, prewarped at `ω`, three
//! Newton steps a sample over `bp` and `lp` from the last sample's. `N` lanes run side by side in
//! plain loops, each lane the same arithmetic as a lone filter's.

use crate::math::{exp, tanh};
use std::f64::consts::{LN_2, LN_10, PI};

/// The OTAs' tanh scale referred to the input, in volts (not given).
const V_S: f64 = 5.0;
const ITERATIONS: usize = 3;
/// The cutoff's ceiling, a share of the circuit's rate.
const CEILING: f64 = 0.45;

/// The cutoff at the KV and Vf pins: 1 kHz at 0.25 V and 5 V, linear in KV, an octave a volt of
/// Vf.
pub fn ig00156_hz(kv_v: f64, vf_v: f64) -> f64 {
    1000.0 * (kv_v / 0.25) * exp((vf_v - 5.0) * LN_2)
}

/// Q at the VQ pin: 5 at 0 V, 0.5 at 10 V, exponential between.
pub fn ig00156_q(vq_v: f64) -> f64 {
    5.0 * exp(-vq_v / 10.0 * LN_10)
}

/// A sample's outputs, each lane's.
#[derive(Clone, Copy, Debug)]
pub struct Ig00156Out<const N: usize> {
    pub hp: [f64; N],
    pub lp: [f64; N],
}

#[derive(Clone, Debug)]
pub struct Ig00156<const N: usize> {
    rate: f64,
    bp: [f64; N],
    lp: [f64; N],
    /// `ḃp` and `l̇p` at the last sample, the trapezoid's history.
    bp_slopes: [f64; N],
    lp_slopes: [f64; N],
}

impl<const N: usize> Ig00156<N> {
    pub const fn new(rate: f64) -> Self {
        Self {
            rate,
            bp: [0.0; N],
            lp: [0.0; N],
            bp_slopes: [0.0; N],
            lp_slopes: [0.0; N],
        }
    }

    /// One sample of each lane's input `x` at its cutoff `hz` and its `q`.
    pub fn tick(&mut self, x: [f64; N], hz: [f64; N], q: [f64; N]) -> Ig00156Out<N> {
        self.solve(x, hz, q, ITERATIONS)
    }

    fn solve(
        &mut self,
        x: [f64; N],
        hz: [f64; N],
        q: [f64; N],
        iterations: usize,
    ) -> Ig00156Out<N> {
        let hz = hz.map(|hz| hz.min(CEILING * self.rate));
        let omega = hz.map(|hz| 2.0 * PI * hz);
        let g = hz.map(|hz| (PI * hz / self.rate).tan());
        let k = q.map(|q| 1.0 / q);
        let bp_start: [f64; N] =
            std::array::from_fn(|i| self.bp[i] + g[i] / omega[i] * self.bp_slopes[i]);
        let lp_start: [f64; N] =
            std::array::from_fn(|i| self.lp[i] + g[i] / omega[i] * self.lp_slopes[i]);
        let (mut b, mut l) = (self.bp, self.lp);
        for _ in 0..iterations {
            for i in 0..N {
                let t1 = tanh((x[i] - l[i] - k[i] * b[i]) / V_S);
                let t2 = tanh(b[i] / V_S);
                let f1 = b[i] - bp_start[i] - g[i] * V_S * t1;
                let f2 = l[i] - lp_start[i] - g[i] * V_S * t2;
                let d1 = g[i] * (1.0 - t1 * t1);
                let d2 = g[i] * (1.0 - t2 * t2);
                let det = 1.0 + d1 * k[i] + d1 * d2;
                b[i] += (d1 * f2 - f1) / det;
                l[i] -= ((1.0 + d1 * k[i]) * f2 + d2 * f1) / det;
            }
        }
        let hp: [f64; N] = std::array::from_fn(|i| x[i] - l[i] - k[i] * b[i]);
        self.bp_slopes = std::array::from_fn(|i| omega[i] * V_S * tanh(hp[i] / V_S));
        self.lp_slopes = std::array::from_fn(|i| omega[i] * V_S * tanh(b[i] / V_S));
        (self.bp, self.lp) = (b, l);
        Ig00156Out { hp, lp: l }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::RATES;

    /// The gain in dB of a 1 mV sine at `hz` through a chip at `cutoff_hz`, its LP or HP.
    fn gain_db(hz: f64, cutoff_hz: f64, q: f64, low: bool, rate: f64) -> f64 {
        let mut chip = Ig00156::<1>::new(rate);
        let amplitude = 1e-3;
        let len = (0.2 * rate) as usize;
        let mut sum = 0.0;
        for n in 0..len {
            let x = amplitude * (2.0 * PI * hz * n as f64 / rate).sin();
            let out = chip.tick([x], [cutoff_hz], [q]);
            let y = if low { out.lp[0] } else { out.hp[0] };
            if n >= len / 2 {
                sum += y * y;
            }
        }
        let rms = (sum / (len - len / 2) as f64).sqrt();
        20.0 * (2.0_f64.sqrt() * rms / amplitude).log10()
    }

    #[test]
    fn the_gain_at_the_cutoff_is_q_and_12_db_an_octave_far_from_it() {
        for fs in RATES {
            let rate = 2.0 * fs;
            for low in [true, false] {
                for q in [0.5, std::f64::consts::FRAC_1_SQRT_2, 5.0] {
                    let off = gain_db(1000.0, 1000.0, q, low, rate) - 20.0 * q.log10();
                    assert!(off.abs() < 0.3, "{fs} Hz, low {low}, Q {q}: {off} dB");
                }
                let (cutoff_hz, hz) = if low {
                    (250.0, 4000.0)
                } else {
                    (4000.0, 250.0)
                };
                let next = if low { 2.0 * hz } else { hz / 2.0 };
                let slope = gain_db(next, cutoff_hz, 0.5, low, rate)
                    - gain_db(hz, cutoff_hz, 0.5, low, rate);
                assert!((slope + 12.0).abs() < 0.5, "{fs} Hz, low {low}: {slope} dB");
            }
        }
    }

    #[test]
    fn the_pins_give_1_khz_at_kv_quarter_volt_and_vf_5_v_and_q_5_to_half() {
        assert!((ig00156_hz(0.25, 5.0) - 1000.0).abs() < 1e-9);
        assert!((ig00156_hz(0.5, 6.0) - 4000.0).abs() < 1e-9);
        assert!((ig00156_q(0.0) - 5.0).abs() < 1e-12);
        assert!((ig00156_q(10.0) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn a_q_5_ring_decays_pi_over_q_nepers_a_period() {
        for fs in RATES {
            let rate = 2.0 * fs;
            let mut chip = Ig00156::<1>::new(rate);
            let y: Vec<f64> = (0..(0.02 * rate) as usize)
                .map(|n| {
                    chip.tick([if n == 10 { 1.0 } else { 0.0 }], [1000.0], [5.0])
                        .lp[0]
                })
                .collect();
            let peak = |ms: f64| {
                let at = |ms: f64| (rate * ms / 1000.0) as usize;
                y[at(ms)..at(ms + 1.0)]
                    .iter()
                    .fold(0.0_f64, |m, y| m.max(y.abs()))
            };
            let per_period = 20.0 * (peak(7.0) / peak(2.0)).log10() / 5.0;
            let expected = 20.0 * (-PI / 5.0).exp().log10();
            assert!(
                (per_period - expected).abs() < 0.5,
                "{fs} Hz: {per_period} dB"
            );
        }
    }

    #[test]
    fn three_newton_steps_are_within_1e_12_v_of_twenty() {
        // the loudest case: a saw at a mixer's node (±0.58 V) into Q 5 at its third harmonic
        for fs in RATES {
            let rate = 2.0 * fs;
            let hz = 261.63;
            let (mut three, mut twenty) = (Ig00156::<1>::new(rate), Ig00156::<1>::new(rate));
            let mut worst = 0.0_f64;
            for n in 0..(0.25 * rate) as usize {
                let x = [3.5 / 3.0 * ((hz * n as f64 / rate).fract() - 0.5)];
                let a = three.solve(x, [3.0 * hz], [5.0], 3).lp[0];
                let b = twenty.solve(x, [3.0 * hz], [5.0], 20).lp[0];
                worst = worst.max((a - b).abs());
            }
            assert!(worst < 1e-12, "{fs} Hz: {worst} V");
        }
    }

    #[test]
    fn eight_lanes_give_eight_lone_filters_bits() {
        let rate = 96000.0;
        let mut lanes = Ig00156::<8>::new(rate);
        let mut lone: [Ig00156<1>; 8] = std::array::from_fn(|_| Ig00156::new(rate));
        let hz: [f64; 8] = std::array::from_fn(|i| 50.0 * f64::from(1 << i));
        let q: [f64; 8] = std::array::from_fn(|i| 0.5 + 0.6 * i as f64);
        for n in 0..2000 {
            let x: [f64; 8] = std::array::from_fn(|i| ((n * (i + 3)) % 17) as f64 / 4.0 - 2.0);
            let together = lanes.tick(x, hz, q);
            for i in 0..8 {
                let alone = lone[i].tick([x[i]], [hz[i]], [q[i]]);
                assert_eq!(together.hp[i].to_bits(), alone.hp[0].to_bits(), "{n}, {i}");
                assert_eq!(together.lp[i].to_bits(), alone.lp[0].to_bits(), "{n}, {i}");
            }
        }
    }
}
