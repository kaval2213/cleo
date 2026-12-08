//! Curtis's CEM3310 envelope (the data sheet of 1979): an ADSR on one timing capacitor charged
//! and discharged through `R_X`, each segment an RC toward its target. The attack rises toward
//! 6.5 V and ends at the 5 V peak; the decay falls toward the sustain voltage, the release toward
//! 0. A segment's time constant is `R_X C_X · 10^(−V / 60 mV)` for its rate pin at `V`. The gate
//! holds the envelope; the boards drive TRIG from the gate through a capacitor, so each rise of
//! the gate starts the attack from where the output stands.

use crate::math::exp;
use std::f64::consts::LN_10;

/// The attack's end.
pub const CEM3310_PEAK_V: f64 = 5.0;
const ASYMPTOTE_V: f64 = 6.5;
const DECADE_V: f64 = 0.060;

/// Each segment's factor a sample, `1 − e^(−1 / (fs τ))`.
#[derive(Clone, Copy, Debug)]
pub struct Cem3310Rates {
    attack: f64,
    decay: f64,
    release: f64,
}

impl Cem3310Rates {
    /// From the segments' time constants in seconds.
    pub fn new(attack_s: f64, decay_s: f64, release_s: f64, fs: f64) -> Self {
        let factor = |tau_s: f64| 1.0 - exp(-1.0 / (fs * tau_s));
        Self {
            attack: factor(attack_s),
            decay: factor(decay_s),
            release: factor(release_s),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cem3310 {
    volts: f64,
    attack: bool,
    gate: bool,
}

impl Cem3310 {
    pub const fn new() -> Self {
        Self {
            volts: 0.0,
            attack: false,
            gate: false,
        }
    }

    /// A segment's time constant for its rate pin at `volts`, `rc_s` the one at 0 V.
    pub fn tau_s(rc_s: f64, volts: f64) -> f64 {
        rc_s * exp(-volts * LN_10 / DECADE_V)
    }

    /// A pulse on TRIG while the gate is held: the attack from where the output stands.
    pub fn trigger(&mut self) {
        self.attack = true;
    }

    /// The output in volts one sample on, the sustain at `sustain_v`.
    pub fn tick(&mut self, gate: bool, rates: &Cem3310Rates, sustain_v: f64) -> f64 {
        if gate && !self.gate {
            self.attack = true;
        }
        self.gate = gate;
        if !gate {
            self.attack = false;
            self.volts -= self.volts * rates.release;
        } else if self.attack {
            self.volts += (ASYMPTOTE_V - self.volts) * rates.attack;
            if self.volts >= CEM3310_PEAK_V {
                (self.volts, self.attack) = (CEM3310_PEAK_V, false);
            }
        } else {
            self.volts += (sustain_v - self.volts) * rates.decay;
        }
        self.volts
    }

    pub const fn volts(&self) -> f64 {
        self.volts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48000.0;

    #[test]
    fn tau_is_rc_at_0_v_and_a_decade_shorter_each_60_mv() {
        assert_eq!(Cem3310::tau_s(1e-3, 0.0), 1e-3);
        for volts in [-0.24, -0.06, 0.06, 0.12] {
            let expected = 1e-3 * 10f64.powf(-volts / 0.06);
            let tau = Cem3310::tau_s(1e-3, volts);
            assert!((tau / expected - 1.0).abs() < 1e-12, "{volts} V: {tau}");
        }
    }

    #[test]
    fn the_attack_reaches_the_peak_in_ln_6_5_over_1_5_tau_then_decays_to_the_sustain() {
        let tau_s = 0.01;
        let rates = Cem3310Rates::new(tau_s, tau_s, tau_s, FS);
        let mut envelope = Cem3310::new();
        let peak_at = (1..u32::MAX)
            .find(|_| envelope.tick(true, &rates, 2.0) >= CEM3310_PEAK_V)
            .unwrap();
        let expected = (6.5_f64 / 1.5).ln() * tau_s * FS;
        assert!((f64::from(peak_at) - expected).abs() <= 1.0, "{peak_at}");
        // one time constant from the peak
        let after: Vec<f64> = (0..(tau_s * FS) as usize)
            .map(|_| envelope.tick(true, &rates, 2.0))
            .collect();
        let left = (after[after.len() - 1] - 2.0) / (CEM3310_PEAK_V - 2.0);
        assert!((left - (-1.0_f64).exp()).abs() < 0.01, "{left}");
        for _ in 0..(20.0 * tau_s * FS) as usize {
            envelope.tick(true, &rates, 2.0);
        }
        assert!((envelope.volts() - 2.0).abs() < 1e-6);
    }

    #[test]
    fn a_new_gate_and_a_trigger_start_the_attack_from_the_standing_level() {
        let rates = Cem3310Rates::new(0.01, 0.01, 0.1, FS);
        let mut envelope = Cem3310::new();
        for _ in 0..4800 {
            envelope.tick(true, &rates, 1.0);
        }
        for _ in 0..4800 {
            envelope.tick(false, &rates, 1.0);
        }
        let standing = envelope.volts();
        assert!((standing - (-1.0_f64).exp()).abs() < 0.01, "{standing}");
        let next = envelope.tick(true, &rates, 1.0);
        let step = 1.0 - (-1.0 / (FS * 0.01)).exp();
        assert!((next - (standing + (6.5 - standing) * step)).abs() < 1e-12);
        for _ in 0..4800 {
            envelope.tick(true, &rates, 1.0);
        }
        let standing = envelope.volts();
        envelope.trigger();
        let next = envelope.tick(true, &rates, 1.0);
        assert!((next - (standing + (6.5 - standing) * step)).abs() < 1e-12);
    }
}
