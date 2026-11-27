//! Times as per-sample factors and counts at the device rate `fs`.

/// The factor `a` of a one-pole `y += (x − y) a` with the time constant `tau_s`.
pub fn one_pole_factor(tau_s: f64, fs: f64) -> f64 {
    -(-1.0 / (tau_s * fs)).exp_m1()
}

/// The multiplier `d` of a decay `y *= d` with the time constant `tau_s`.
pub fn decay_multiplier(tau_s: f64, fs: f64) -> f64 {
    (-1.0 / (tau_s * fs)).exp()
}

pub fn samples(time_s: f64, fs: f64) -> u64 {
    (time_s * fs).round() as u64
}

pub fn sixteenths_s(count: f64, tempo_bpm: f64) -> f64 {
    count * 15.0 / tempo_bpm
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::RATES;

    #[test]
    fn a_one_pole_and_a_decay_fall_to_one_over_e_in_their_time_constant() {
        for fs in RATES {
            let n = samples(0.01, fs) as i32;
            let one_pole_rest = (1.0 - one_pole_factor(0.01, fs)).powi(n);
            let decay_rest = decay_multiplier(0.01, fs).powi(n);
            assert!((one_pole_rest - (-1.0_f64).exp()).abs() < 1e-12, "{fs} Hz");
            assert!((decay_rest - (-1.0_f64).exp()).abs() < 1e-12, "{fs} Hz");
        }
    }

    #[test]
    fn a_time_constant_of_zero_jumps() {
        assert!((one_pole_factor(0.0, 44100.0) - 1.0).abs() < 1e-15);
        assert!(decay_multiplier(0.0, 44100.0).abs() < 1e-15);
    }

    #[test]
    fn a_sixteenth_at_120_bpm_is_an_eighth_of_a_second() {
        assert!((sixteenths_s(1.0, 120.0) - 0.125).abs() < 1e-15);
        assert!((sixteenths_s(0.5, 60.0) - 0.125).abs() < 1e-15);
    }
}
