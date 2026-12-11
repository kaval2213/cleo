//! ARP's 4072, a four-pole low pass (ARP's schematic of 1975 as Joachim Verghese redrew it, rev. D
//! of 1996). An input pair, the limiter, takes pin 1 against pin 2 on its tail `I_t`; its
//! difference current drives stage 1's node through `R_Q`. Each of four stages is a matched PNP
//! pair into an integrator, `C v̇_k = −I_s tanh(n_k / 2 V_T)` with `n_k = a (v_(k−1) + v_k)` for
//! stages 2 to 4 and `n_1 = R_Q I_t tanh((pin 1 − pin 2) / 2 V_T) + a_1 v_1`; small-signal a stage
//! is `−1 / (1 + s / ω)`, `ω = I_s a / (2 V_T C)`, stage 1's pole `a_1 / a` higher. The output
//! takes `v_4` out at its gain and clips at its swing. One exponential converter sets `I_s`, an
//! octave for each `V_T ln 2 / R28` into pin 3. The input pair's noise enters pin 1.

use crate::Noise;
use crate::ir3109::{CORNER_LIMIT, solve_ladder};
use crate::math::tanh;
use std::f64::consts::{LN_2, PI};

/// The thermal voltage at 25 °C.
const VT: f64 = 25.7e-3;
/// The input pair's noise at pin 1, in volts rms.
const NOISE_RMS_V: f64 = 1e-6;
const ITERATIONS: usize = 30;
/// Newton stops after a step under this, in volts.
const TOLERANCE: f64 = 1e-10;
/// The least share of a Newton step tried.
const MIN_SCALE: f64 = 1.0 / 1024.0;

/// The module's parts around the stages.
#[derive(Clone, Copy, Debug)]
pub struct Arp4072Parts {
    /// Stages 2 to 4's `a`.
    pub weight: f64,
    /// Stage 1's `a_1` on its own output.
    pub first_weight: f64,
    /// The limiter's tail `I_t` and the bases' load `R_Q` its difference current meets.
    pub tail_a: f64,
    pub r_q: f64,
    /// The output's gain on `v_4` and its swing.
    pub output_gain: f64,
    pub swing_v: f64,
    /// The converter's feedback resistor.
    pub r28: f64,
}

impl Arp4072Parts {
    /// Pin 3's octaves an ampere.
    pub fn octaves_per_amp(&self) -> f64 {
        self.r28 / (VT * LN_2)
    }
}

#[derive(Clone, Debug)]
pub struct Arp4072 {
    parts: Arp4072Parts,
    rate: f64,
    /// The stages' outputs.
    v: [f64; 4],
    /// Each stage's `v̇` at the last sample, the trapezoid's history.
    slopes: [f64; 4],
    noise: Noise,
}

impl Arp4072 {
    pub fn new(parts: Arp4072Parts, rate: f64, seed: u32) -> Self {
        Self {
            parts,
            rate,
            v: [0.0; 4],
            slopes: [0.0; 4],
            noise: Noise::new(seed),
        }
    }

    /// One sample with stages 2 to 4's pole at `pole_hz`, pin 1 at `pin1_v` and pin 2 at
    /// `pin2_gain v_4 + pin2_offset`; returns the output. The trapezoidal rule is prewarped at the
    /// pole; Newton starts from the last sample's solution.
    pub fn tick(&mut self, pole_hz: f64, pin1_v: f64, pin2_gain: f64, pin2_offset: f64) -> f64 {
        let Arp4072Parts {
            weight: a,
            first_weight: a1,
            tail_a,
            r_q,
            output_gain,
            swing_v,
            ..
        } = self.parts;
        let limit_v = r_q * tail_a;
        let hz = pole_hz.min(CORNER_LIMIT * self.rate);
        let omega = 2.0 * PI * hz;
        let half_step = (PI * hz / self.rate).tan() / omega;
        // each stage's v̇ at the pair's full current, I_s / C
        let full_slope = omega * 2.0 * VT / a;
        let g = half_step * full_slope;
        // uniform, so its peak is √3 times its rms
        let x =
            pin1_v + NOISE_RMS_V * 3.0_f64.sqrt() * f64::from(self.noise.next().expect("endless"));
        let input_pair = |v4: f64| tanh((x - pin2_gain * v4 - pin2_offset) / (2.0 * VT));
        let drives = |v: [f64; 4], limited: f64| {
            [
                limit_v * limited + a1 * v[0],
                a * (v[0] + v[1]),
                a * (v[1] + v[2]),
                a * (v[2] + v[3]),
            ]
            .map(|n| tanh(n / (2.0 * VT)))
        };
        let start: [f64; 4] = std::array::from_fn(|k| self.v[k] + half_step * self.slopes[k]);
        // the residual at `v`, its squared norm, the limiter's and the stages' tanh
        let at = |v: [f64; 4]| {
            let limited = input_pair(v[3]);
            let t = drives(v, limited);
            let residual: [f64; 4] = std::array::from_fn(|k| v[k] - start[k] + g * t[k]);
            let norm: f64 = residual.iter().map(|r| r * r).sum();
            (residual, norm, limited, t)
        };
        let mut v = self.v;
        let mut here = at(v);
        let mut converged = false;
        for _ in 0..ITERATIONS {
            let (residual, norm, limited, t) = here;
            let d = t.map(|t| g * (1.0 - t * t) / (2.0 * VT));
            let step = solve_ladder(
                residual,
                [
                    1.0 + d[0] * a1,
                    1.0 + d[1] * a,
                    1.0 + d[2] * a,
                    1.0 + d[3] * a,
                ],
                [d[1] * a, d[2] * a, d[3] * a],
                -d[0] * limit_v * (1.0 - limited * limited) * pin2_gain / (2.0 * VT),
            );
            // near the pole's limit with the loop closed a full step can overshoot into a cycle:
            // halve it until the residual falls
            let mut scale = 1.0;
            let mut next = std::array::from_fn(|k| v[k] + step[k]);
            here = at(next);
            while (here.1 >= norm) && (scale > MIN_SCALE) {
                scale *= 0.5;
                next = std::array::from_fn(|k| v[k] + scale * step[k]);
                here = at(next);
            }
            v = next;
            if step.iter().all(|e| (scale * e).abs() < TOLERANCE) {
                converged = true;
                break;
            }
        }
        debug_assert!(
            converged,
            "the 4072's Newton within {ITERATIONS} iterations"
        );
        self.slopes = here.3.map(|t| -full_slope * t);
        self.v = v;
        (output_gain * v[3]).clamp(-swing_v, swing_v)
    }

    /// The stages' outputs at the last sample.
    pub const fn stages(&self) -> [f64; 4] {
        self.v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::RATES;

    const PARTS: Arp4072Parts = Arp4072Parts {
        weight: 0.017_54,
        first_weight: 0.017_86,
        tail_a: 250e-6,
        r_q: 218.0,
        output_gain: 100.0 / 13.0,
        swing_v: 13.5,
        r28: 1.87e3,
    };

    /// The gain in dB of a small sine at `hz` from pin 1, re the DC gain `G R_Q I_t / 2 V_T a_1`.
    fn gain_db(pole_hz: f64, hz: f64, rate: f64) -> f64 {
        let mut chip = Arp4072::new(PARTS, rate, 1);
        let amplitude = 1e-4;
        let len = (rate * (24.0 / hz).max(0.05)) as usize;
        let (mut re, mut im) = (0.0, 0.0);
        for n in 0..len {
            let phase = 2.0 * PI * hz * n as f64 / rate;
            let y = chip.tick(pole_hz, amplitude * phase.sin(), 0.0, 0.0);
            if n >= len / 2 {
                re += y * phase.cos();
                im += y * phase.sin();
            }
        }
        let count = (len - len / 2) as f64;
        let dc = PARTS.output_gain * PARTS.r_q * PARTS.tail_a / (2.0 * VT * PARTS.first_weight);
        20.0 * ((re * re + im * im).sqrt() * 2.0 / count / amplitude / dc).log10()
    }

    #[test]
    fn small_signal_is_three_poles_at_the_pole_and_stage_1s_above() {
        for fs in RATES {
            let rate = 4.0 * fs;
            for (pole_hz, ratio) in [(100.0, 0.5_f64), (1000.0, 1.0), (1000.0, 2.0), (10e3, 0.5)] {
                let first = ratio * PARTS.weight / PARTS.first_weight;
                let expected =
                    -10.0 * (1.0 + first * first).log10() - 30.0 * (1.0 + ratio * ratio).log10();
                let off = gain_db(pole_hz, pole_hz * ratio, rate) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, {pole_hz} Hz × {ratio}: {off}");
            }
        }
    }

    #[test]
    fn the_output_clips_at_its_swing_and_pin_3_gives_an_octave_for_v_t_ln_2_over_r28() {
        let mut chip = Arp4072::new(PARTS, 4.0 * 48000.0, 1);
        let y = (0..4800).fold(0.0, |_, _| chip.tick(1000.0, 1.0, 0.0, 0.0));
        assert_eq!(y, PARTS.swing_v);
        let amps = VT * LN_2 / PARTS.r28;
        assert!((PARTS.octaves_per_amp() * amps - 1.0).abs() < 1e-12);
    }
}
