use std::f64::consts::PI;

/// The Audio EQ Cookbook's responses (Bristow-Johnson, W3C note 2021), `BandPass` with a 0 dB
/// peak, and Zölzer's peak filter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Response {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    AllPass,
    Bell {
        gain_db: f64,
    },
    LowShelf {
        gain_db: f64,
    },
    HighShelf {
        gain_db: f64,
    },
    /// Zölzer 2008, "Digital Audio Signal Processing", 2nd ed., the second-order peak filter: a
    /// boost keeps the band's Q, a cut mirrors the boost.
    Peak {
        gain_db: f64,
    },
}

/// The trapezoidal state-variable filter (Simper 2013, "Linear Trapezoidal Integrated SVF"),
/// its response a mix of the input, band-pass and low-pass outputs.
#[derive(Clone, Debug)]
pub struct Svf {
    ic1: f64,
    ic2: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    m0: f64,
    m1: f64,
    m2: f64,
}

impl Svf {
    pub fn new(response: Response, cutoff_hz: f64, q: f64, fs: f64) -> Self {
        let mut svf = Self {
            ic1: 0.0,
            ic2: 0.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            m0: 0.0,
            m1: 0.0,
            m2: 0.0,
        };
        svf.set(response, cutoff_hz, q, fs);
        svf
    }

    /// Keeps the states, so the cutoff and Q may change every sample.
    pub fn set(&mut self, response: Response, cutoff_hz: f64, q: f64, fs: f64) {
        let g = (PI * cutoff_hz.clamp(1.0, 0.49 * fs) / fs).tan();
        let k = 1.0 / q;
        let shelf_a = |gain_db: f64| 10.0_f64.powf(gain_db / 40.0);
        let (g, k, m0, m1, m2) = match response {
            Response::LowPass => (g, k, 0.0, 0.0, 1.0),
            Response::HighPass => (g, k, 1.0, -k, -1.0),
            Response::BandPass => (g, k, 0.0, k, 0.0),
            Response::Notch => (g, k, 1.0, -k, 0.0),
            Response::AllPass => (g, k, 1.0, -2.0 * k, 0.0),
            Response::Bell { gain_db } => {
                let a = shelf_a(gain_db);
                let k = k / a;
                (g, k, 1.0, k * (a * a - 1.0), 0.0)
            }
            Response::LowShelf { gain_db } => {
                let a = shelf_a(gain_db);
                (g / a.sqrt(), k, 1.0, k * (a - 1.0), a * a - 1.0)
            }
            Response::HighShelf { gain_db } => {
                let a = shelf_a(gain_db);
                (g * a.sqrt(), k, a * a, k * (1.0 - a) * a, 1.0 - a * a)
            }
            Response::Peak { gain_db } => {
                let gain = 10.0_f64.powf(gain_db / 20.0);
                let k = k / gain.min(1.0);
                (g, k, 1.0, (gain - 1.0) * k, 0.0)
            }
        };
        self.a1 = 1.0 / (1.0 + g * (g + k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
        (self.m0, self.m1, self.m2) = (m0, m1, m2);
    }

    pub fn tick(&mut self, x: f64) -> f64 {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        self.m0 * x + self.m1 * v1 + self.m2 * v2
    }

    /// Whether both states lie below `level`; then they are set to 0, so a tail of silent input
    /// ends in exact silence.
    pub fn settle(&mut self, level: f64) -> bool {
        let settled = (self.ic1.abs() < level) && (self.ic2.abs() < level);
        if settled {
            (self.ic1, self.ic2) = (0.0, 0.0);
        }
        settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{AMPLITUDE, LEFT_SEED, RATES, noise, response, rms_db, sine, thd_n_db};

    const RESPONSES: [Response; 13] = [
        Response::LowPass,
        Response::HighPass,
        Response::BandPass,
        Response::Notch,
        Response::AllPass,
        Response::Bell { gain_db: 12.0 },
        Response::Bell { gain_db: -12.0 },
        Response::LowShelf { gain_db: 12.0 },
        Response::LowShelf { gain_db: -12.0 },
        Response::HighShelf { gain_db: 12.0 },
        Response::HighShelf { gain_db: -12.0 },
        Response::Peak { gain_db: 12.0 },
        Response::Peak { gain_db: -12.0 },
    ];

    // The magnitude of the cookbook's analog prototype at the normalised frequency `w`.
    fn prototype(response: Response, q: f64, w: f64) -> f64 {
        let poly = |c2: f64, c1: f64, c0: f64| (c0 - c2 * w * w).hypot(c1 * w);
        let a = |gain_db: f64| 10.0_f64.powf(gain_db / 40.0);
        let denominator = poly(1.0, 1.0 / q, 1.0);
        match response {
            Response::LowPass => 1.0 / denominator,
            Response::HighPass => w * w / denominator,
            Response::BandPass => w / q / denominator,
            Response::Notch => poly(1.0, 0.0, 1.0) / denominator,
            Response::AllPass => poly(1.0, -1.0 / q, 1.0) / denominator,
            Response::Bell { gain_db } => {
                let a = a(gain_db);
                poly(1.0, a / q, 1.0) / poly(1.0, 1.0 / (a * q), 1.0)
            }
            Response::LowShelf { gain_db } => {
                let a = a(gain_db);
                a * poly(1.0, a.sqrt() / q, a) / poly(a, a.sqrt() / q, 1.0)
            }
            Response::HighShelf { gain_db } => {
                let a = a(gain_db);
                a * poly(a, a.sqrt() / q, 1.0) / poly(1.0, a.sqrt() / q, a)
            }
            Response::Peak { gain_db } => {
                let gain = 10.0_f64.powf(gain_db / 20.0);
                let damping = 1.0 / (q * gain.min(1.0));
                poly(1.0, gain * damping, 1.0) / poly(1.0, damping, 1.0)
            }
        }
    }

    /// Until both states settle under 1e-13.
    fn impulse_response(svf: &mut Svf) -> Vec<f32> {
        let mut h = vec![svf.tick(1.0) as f32];
        while !svf.settle(1e-13) {
            h.push(svf.tick(0.0) as f32);
        }
        h
    }

    #[test]
    fn each_response_is_the_cookbooks_prewarped() {
        for fs in RATES {
            for cutoff_hz in [30.0, 100.0, 1000.0, 10000.0] {
                for q in [0.707, 5.0, 20.0] {
                    for response_kind in RESPONSES {
                        let mut svf = Svf::new(response_kind, cutoff_hz, q, fs);
                        let h = impulse_response(&mut svf);
                        for frequency_hz in [20.0, 0.5 * cutoff_hz, cutoff_hz, 15000.0, 0.45 * fs] {
                            let w = (PI * frequency_hz / fs).tan() / (PI * cutoff_hz / fs).tan();
                            let expected_db = 20.0 * prototype(response_kind, q, w).log10();
                            let measured_db = 20.0 * response(&h, frequency_hz, fs).0.log10();
                            let error_db = measured_db - expected_db;
                            assert!(
                                (error_db.abs() < 1e-3) || (expected_db < -60.0),
                                "{response_kind:?} {cutoff_hz} Hz Q {q} at {fs} Hz, \
                                 {frequency_hz} Hz: {error_db} dB",
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_sine_through_any_response_has_no_distortion_and_its_tail_falls_under_the_floor() {
        for fs in RATES {
            for cutoff_hz in [100.0, 1000.0, 10000.0] {
                for response_kind in RESPONSES {
                    if response_kind == Response::Notch {
                        continue;
                    }
                    let mut svf = Svf::new(response_kind, cutoff_hz, 0.707, fs);
                    let n = fs as usize;
                    let input = sine(997.0, fs, n, AMPLITUDE);
                    let output: Vec<f32> = input
                        .iter()
                        .map(|&x| svf.tick(f64::from(x)) as f32)
                        .collect();
                    let thd_n = thd_n_db(&output[n / 2..], 997.0, fs);
                    assert!(
                        thd_n < -110.0,
                        "{response_kind:?} {cutoff_hz} Hz at {fs} Hz: {thd_n} dB"
                    );
                    let tail: Vec<f32> = (0..n).map(|_| svf.tick(0.0) as f32).collect();
                    let floor_db = rms_db(&tail[n / 2..]);
                    assert!(
                        floor_db < -110.0,
                        "{response_kind:?} {cutoff_hz} Hz at {fs} Hz: {floor_db} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn a_settled_tail_ends_in_exact_silence() {
        let mut svf = Svf::new(Response::LowPass, 100.0, 20.0, 44100.0);
        svf.tick(1.0);
        assert!(!svf.settle(1e-6));
        let tail = (0..44100)
            .take_while(|_| {
                svf.tick(0.0);
                !svf.settle(1e-6)
            })
            .count();
        assert!(tail < 44100, "the tail settles");
        assert!((0..100).all(|_| svf.tick(0.0) == 0.0));
    }

    #[test]
    fn silence_stays_exactly_silent() {
        let mut svf = Svf::new(Response::Bell { gain_db: 6.0 }, 1000.0, 2.0, 48000.0);
        assert!((0..1000).all(|_| svf.tick(0.0) == 0.0));
    }

    #[test]
    fn a_cutoff_out_of_range_is_clamped_to_1_hz_and_049_fs() {
        for fs in RATES {
            for (out_of_range_hz, clamped_hz) in [(0.0, 1.0), (-5.0, 1.0), (1e9, 0.49 * fs)] {
                let mut svf = Svf::new(Response::LowPass, out_of_range_hz, 0.707, fs);
                let mut expected = Svf::new(Response::LowPass, clamped_hz, 0.707, fs);
                for x in noise(LEFT_SEED, 1000, 1.0) {
                    assert_eq!(svf.tick(f64::from(x)), expected.tick(f64::from(x)));
                }
            }
        }
    }

    #[test]
    fn a_cutoff_and_q_swept_every_sample_between_their_extremes_stay_bounded() {
        for fs in RATES {
            for response_kind in RESPONSES {
                for q in [0.5, 20.0] {
                    let mut svf = Svf::new(response_kind, 1.0, q, fs);
                    for (i, x) in noise(LEFT_SEED, fs as usize, 1.0).into_iter().enumerate() {
                        let position = (i as f64 * 0.01).sin().abs();
                        svf.set(response_kind, 0.49 * fs * position, q, fs);
                        let y = svf.tick(f64::from(x));
                        assert!(
                            y.is_finite() && (y.abs() < 1000.0),
                            "{response_kind:?} Q {q} at {fs} Hz: {y}"
                        );
                    }
                }
            }
        }
    }
}
