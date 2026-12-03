use std::f64::consts::PI;

const PASSBAND_HZ: f64 = 20000.0;
const STOPBAND_DB: f64 = 100.0;
pub const MAX_FACTOR: usize = 8;

/// Up by `2^k` and down again through cascaded half-band polyphase IIR all-pass stages
/// (Regalia, Mitra and Vaidyanathan 1988, "The Digital All-Pass Filter: A Versatile Signal
/// Processing Building Block"): each passes to 20 kHz and stops 100 dB from its input rate's
/// Nyquist frequency less 20 kHz.
#[derive(Clone, Debug)]
pub struct Oversampler {
    up: Vec<HalfBand>,
    down: Vec<HalfBand>,
}

impl Oversampler {
    /// `factor_log2` is 1, 2 or 3: 2, 4 or 8 times.
    pub fn new(factor_log2: u32, fs: f64) -> Self {
        assert!((1..=3).contains(&factor_log2), "the factor is 2, 4 or 8");
        let stages: Vec<HalfBand> = (1..=factor_log2)
            .map(|stage| HalfBand::new(&half_band_coefficients(f64::from(1 << stage) * fs)))
            .collect();
        Self {
            up: stages.clone(),
            down: stages,
        }
    }

    pub fn factor(&self) -> usize {
        1 << self.up.len()
    }

    /// Back at rest, as built.
    pub fn reset(&mut self) {
        for stage in self.up.iter_mut().chain(&mut self.down) {
            for all_pass in stage.direct.iter_mut().chain(&mut stage.delayed) {
                (all_pass.x1, all_pass.y1) = (0.0, 0.0);
            }
        }
    }

    /// Writes `factor()` samples at the high rate into `out`.
    pub fn up(&mut self, x: f32, out: &mut [f32]) {
        let mut low = [0.0; MAX_FACTOR];
        out[0] = x;
        let mut len = 1;
        for stage in &mut self.up {
            low[..len].copy_from_slice(&out[..len]);
            for (&x, pair) in low[..len].iter().zip(out.as_chunks_mut::<2>().0) {
                (pair[0], pair[1]) = stage.up(x);
            }
            len *= 2;
        }
    }

    /// Takes `factor()` samples at the high rate from `input`.
    pub fn down(&mut self, input: &[f32]) -> f32 {
        let mut high = [0.0; MAX_FACTOR];
        let mut len = self.factor();
        high[..len].copy_from_slice(&input[..len]);
        for stage in self.down.iter_mut().rev() {
            len /= 2;
            for i in 0..len {
                high[i] = stage.down(high[2 * i], high[2 * i + 1]);
            }
        }
        high[0]
    }
}

#[derive(Clone, Debug)]
struct AllPass {
    a: f32,
    x1: f32,
    y1: f32,
}

impl AllPass {
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.a * (x - self.y1) + self.x1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

// H(z) = (A0(z²) + z⁻¹ A1(z²)) / 2, the coefficients alternating between the two branches.
#[derive(Clone, Debug)]
struct HalfBand {
    direct: Vec<AllPass>,
    delayed: Vec<AllPass>,
}

impl HalfBand {
    fn new(coefficients: &[f64]) -> Self {
        let branch = |first: usize| {
            coefficients
                .iter()
                .skip(first)
                .step_by(2)
                .map(|&a| AllPass {
                    a: a as f32,
                    x1: 0.0,
                    y1: 0.0,
                })
                .collect()
        };
        Self {
            direct: branch(0),
            delayed: branch(1),
        }
    }

    fn up(&mut self, x: f32) -> (f32, f32) {
        (chain(&mut self.direct, x), chain(&mut self.delayed, x))
    }

    fn down(&mut self, earlier: f32, later: f32) -> f32 {
        f32::midpoint(
            chain(&mut self.direct, later),
            chain(&mut self.delayed, earlier),
        )
    }
}

fn chain(sections: &mut [AllPass], x: f32) -> f32 {
    sections.iter_mut().fold(x, |x, section| section.tick(x))
}

// The elliptic half-band of the least order for the stop band (Valenzuela and Constantinides
// 1983, "Digital signal processing schemes for efficient interpolation and decimation"), at
// the high rate `rate`.
fn half_band_coefficients(rate: f64) -> Vec<f64> {
    let transition = (rate / 2.0 - 2.0 * PASSBAND_HZ) / rate;
    let k = ((1.0 - 2.0 * transition) * PI / 4.0).tan().powi(2);
    let root = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - root) / (1.0 + root);
    let e4 = e.powi(4);
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let stop_power = 10.0_f64.powf(-STOPBAND_DB / 10.0);
    let a = stop_power / (1.0 - stop_power);
    let mut order = ((a * a / 16.0).ln() / q.ln()).ceil() as i32;
    if order % 2 == 0 {
        order += 1;
    }
    let order = order.max(3);
    (1..=(order - 1) / 2)
        .map(|c| {
            let angle = f64::from(c) * PI / f64::from(order);
            let numerator = series(q, |i| i * (i + 1), |i| (f64::from(2 * i + 1) * angle).sin());
            let denominator = series(
                q,
                |i| (i + 1) * (i + 1),
                |i| -(f64::from(2 * (i + 1)) * angle).cos(),
            );
            let w = numerator * q.powf(0.25) / (denominator + 0.5);
            let w2 = w * w;
            let x = ((1.0 - w2 * k) * (1.0 - w2 / k)).sqrt() / (1.0 + w2);
            (1.0 - x) / (1.0 + x)
        })
        .collect()
}

// Σ (−1)^i q^power(i) factor(i), while the powers of q matter.
fn series(q: f64, power: impl Fn(i32) -> i32, factor: impl Fn(i32) -> f64) -> f64 {
    let mut sum = 0.0;
    let mut sign = 1.0;
    for i in 0.. {
        let weight = q.powi(power(i));
        if weight < 1e-100 {
            break;
        }
        sum += sign * weight * factor(i);
        sign = -sign;
    }
    sum
}

/// First-order antiderivative antialiasing (Parker, Zavalishin and Le Bivic 2016, "Reducing the
/// Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution"): the shaper's mean
/// between two inputs, `(F(x_n) − F(x_{n−1})) / (x_n − x_{n−1})`, and the shaper at their
/// midpoint where they lie closer than 2^-20. It delays by half a sample; `F(0)` is 0.
#[derive(Clone, Debug, Default)]
pub struct Adaa1 {
    x1: f64,
    antiderivative1: f64,
}

impl Adaa1 {
    pub fn tick(
        &mut self,
        x: f64,
        shaper: impl Fn(f64) -> f64,
        antiderivative: impl Fn(f64) -> f64,
    ) -> f64 {
        let antiderivative_x = antiderivative(x);
        let dx = x - self.x1;
        let y = if dx.abs() < 1.0 / 1048576.0 {
            shaper(f64::midpoint(x, self.x1))
        } else {
            (antiderivative_x - self.antiderivative1) / dx
        };
        self.x1 = x;
        self.antiderivative1 = antiderivative_x;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{RATES, alias_db, rms_db, sine, thd_n_db};

    // |H| of a half-band at `frequency` in cycles a sample of its high rate.
    fn half_band_magnitude(coefficients: &[f64], frequency: f64) -> f64 {
        let omega = 2.0 * PI * frequency;
        let all_pass_phase = |first: usize| -> f64 {
            coefficients
                .iter()
                .skip(first)
                .step_by(2)
                .map(|&a| {
                    let a = f64::from(a as f32);
                    // (a + z⁻¹) / (1 + a z⁻¹) at z = e^(2jω): its phase.
                    let w = 2.0 * omega;
                    (-w.sin()).atan2(a + w.cos()) - (-a * w.sin()).atan2(1.0 + a * w.cos())
                })
                .sum()
        };
        (0.5 * (all_pass_phase(1) - omega - all_pass_phase(0)))
            .cos()
            .abs()
    }

    #[test]
    fn each_stage_has_the_designs_coefficient_count() {
        for (fs, counts) in [
            (44100.0, [8, 4, 3]),
            (48000.0, [7, 3, 2]),
            (96000.0, [3, 2, 2]),
        ] {
            for (stage, count) in counts.into_iter().enumerate() {
                let rate = f64::from(2 << stage) * fs;
                assert_eq!(
                    half_band_coefficients(rate).len(),
                    count,
                    "{fs} Hz, stage {stage}"
                );
            }
        }
    }

    #[test]
    fn each_stage_passes_to_20_khz_within_001_db_and_stops_100_db() {
        for fs in RATES {
            for stage in 1..=3 {
                let rate = f64::from(1 << stage) * fs;
                let coefficients = half_band_coefficients(rate);
                for i in 0..=200 {
                    let pass = PASSBAND_HZ * f64::from(i) / 200.0 / rate;
                    let pass_db = 20.0 * half_band_magnitude(&coefficients, pass).log10();
                    assert!(
                        pass_db.abs() < 0.01,
                        "{fs} Hz, stage {stage}, {pass}: {pass_db} dB"
                    );
                    let stop = 0.5 - pass;
                    let stop_db = 20.0 * half_band_magnitude(&coefficients, stop).log10();
                    assert!(
                        stop_db < -STOPBAND_DB,
                        "{fs} Hz, stage {stage}, {stop}: {stop_db} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn a_sine_up_is_clean_at_the_high_rate_and_down_again_keeps_its_level() {
        for fs in RATES {
            for factor_log2 in 1..=3 {
                let mut oversampler = Oversampler::new(factor_log2, fs);
                let factor = oversampler.factor();
                let input = sine(997.0, fs, fs as usize / 2, 0.5);
                let mut high = vec![0.0; input.len() * factor];
                let mut output = Vec::with_capacity(input.len());
                for (&x, block) in input.iter().zip(high.chunks_exact_mut(factor)) {
                    oversampler.up(x, block);
                    output.push(oversampler.down(block));
                }
                let settled = high.len() / 4;
                let high_thd_n = thd_n_db(&high[settled..], 997.0, fs * factor as f64);
                assert!(
                    high_thd_n < -100.0,
                    "{fs} Hz, {factor} times: {high_thd_n} dB"
                );
                let thd_n = thd_n_db(&output[input.len() / 4..], 997.0, fs);
                assert!(thd_n < -100.0, "{fs} Hz, {factor} times: {thd_n} dB");
                let gain_db =
                    rms_db(&output[input.len() / 4..]) - rms_db(&input[input.len() / 4..]);
                assert!(
                    gain_db.abs() < 0.01,
                    "{fs} Hz, {factor} times: {gain_db} dB"
                );
            }
        }
    }

    #[test]
    fn a_tone_that_would_fold_into_the_band_is_stopped_on_the_way_down() {
        for fs in RATES {
            for factor_log2 in 1..=3 {
                let mut oversampler = Oversampler::new(factor_log2, fs);
                let factor = oversampler.factor();
                let high_rate = fs * factor as f64;
                for tone_hz in [fs - PASSBAND_HZ, fs + 3000.0, high_rate / 2.0 - 1000.0] {
                    let high = sine(tone_hz, high_rate, fs as usize / 2 * factor, 1.0);
                    let output: Vec<f32> = high
                        .chunks_exact(factor)
                        .map(|block| oversampler.down(block))
                        .collect();
                    let level_db = rms_db(&output[output.len() / 4..]) - rms_db(&high);
                    assert!(
                        level_db < -STOPBAND_DB,
                        "{fs} Hz, {factor} times, {tone_hz} Hz: {level_db} dB"
                    );
                }
            }
        }
    }

    fn clip(x: f64) -> f64 {
        x.clamp(-1.0, 1.0)
    }

    fn clip_antiderivative(x: f64) -> f64 {
        if x.abs() <= 1.0 {
            0.5 * x * x
        } else {
            x.abs() - 0.5
        }
    }

    #[test]
    fn adaa_of_a_line_is_the_mean_of_two_samples_and_the_shaper_where_they_meet() {
        let mut adaa = Adaa1::default();
        let line = |x: f64| 3.0 * x;
        let line_antiderivative = |x: f64| 1.5 * x * x;
        assert!((adaa.tick(0.5, line, line_antiderivative) - 0.75).abs() < 1e-12);
        assert!((adaa.tick(-0.25, line, line_antiderivative) - 0.375).abs() < 1e-12);
        assert!((adaa.tick(-0.25, line, line_antiderivative) + 0.75).abs() < 1e-12);
    }

    #[test]
    fn adaa_lowers_a_hard_clips_aliasing() {
        for fs in RATES {
            let mut plain = Oversampler::new(3, fs);
            let mut treated = Oversampler::new(3, fs);
            let mut adaa = Adaa1::default();
            let input = sine(997.0, fs, 1 << 17, 1.0);
            let mut block = [0.0; MAX_FACTOR];
            let (mut plain_out, mut treated_out) = (Vec::new(), Vec::new());
            for &x in &input {
                plain.up(2.0 * x, &mut block);
                for y in &mut block {
                    *y = clip(f64::from(*y)) as f32;
                }
                plain_out.push(plain.down(&block));
                treated.up(2.0 * x, &mut block);
                for y in &mut block {
                    *y = adaa.tick(f64::from(*y), clip, clip_antiderivative) as f32;
                }
                treated_out.push(treated.down(&block));
            }
            let plain_db = alias_db(&plain_out, 997.0, fs);
            let treated_db = alias_db(&treated_out, 997.0, fs);
            assert!(
                treated_db < plain_db - 10.0,
                "{fs} Hz: {plain_db} dB, with ADAA {treated_db} dB"
            );
        }
    }
}
