//! The inputs and measures of the DSP tests, which every block passes at each of [`RATES`].

use crate::Noise;
use std::f64::consts::TAU;

pub const RATES: [f64; 3] = [44100.0, 48000.0, 96000.0];
pub const AMPLITUDE: f32 = 0.5;
pub const LEFT_SEED: u32 = 2463534242;
pub const RIGHT_SEED: u32 = 88675123;

pub fn sine(frequency_hz: f64, fs: f64, len: usize, amplitude: f32) -> Vec<f32> {
    (0..len)
        .map(|i| (f64::from(amplitude) * (TAU * frequency_hz * i as f64 / fs).sin()) as f32)
        .collect()
}

/// A sweep from 20 Hz to 20 kHz, exponential in time.
pub fn log_sweep(fs: f64, seconds: f64, amplitude: f32) -> Vec<f32> {
    let k = 1000.0_f64.ln() / (fs * seconds);
    (0..crate::time::samples(seconds, fs))
        .map(|i| {
            let phase = TAU * 20.0 * (k * i as f64).exp_m1() / (k * fs);
            (f64::from(amplitude) * phase.sin()) as f32
        })
        .collect()
}

pub fn noise(seed: u32, len: usize, amplitude: f32) -> Vec<f32> {
    Noise::new(seed).take(len).map(|x| x * amplitude).collect()
}

pub fn impulse(len: usize) -> Vec<f32> {
    let mut signal = vec![0.0; len];
    signal[0] = 1.0;
    signal
}

/// The magnitude and the phase in radians of an impulse response at `frequency_hz`.
pub fn response(impulse_response: &[f32], frequency_hz: f64, fs: f64) -> (f64, f64) {
    let omega = TAU * frequency_hz / fs;
    let (re, im) = impulse_response
        .iter()
        .enumerate()
        .fold((0.0, 0.0), |(re, im), (n, &h)| {
            let (sin, cos) = (omega * n as f64).sin_cos();
            (re + f64::from(h) * cos, im - f64::from(h) * sin)
        });
    (re.hypot(im), im.atan2(re))
}

pub fn rms_db(signal: &[f32]) -> f64 {
    10.0 * (energy(signal) / signal.len() as f64).log10()
}

/// The frequency from the mean period between the first and the last rising zero crossing
/// (around the mean, between samples linearly); `None` below two crossings.
pub fn period_frequency(signal: &[f32], fs: f64) -> Option<f64> {
    let mean = signal.iter().map(|&x| f64::from(x)).sum::<f64>() / signal.len() as f64;
    let mut crossings = signal.windows(2).enumerate().filter_map(|(i, pair)| {
        let (a, b) = (f64::from(pair[0]) - mean, f64::from(pair[1]) - mean);
        ((a < 0.0) && (b >= 0.0)).then(|| i as f64 + a / (a - b))
    });
    let first = crossings.next()?;
    let (count, last) = crossings.fold((0, first), |(count, _), t| (count + 1, t));
    (count > 0).then(|| f64::from(count) * fs / (last - first))
}

// Albrecht 2001, "Tailoring of Minimum Sidelobe Cosine-Sum Windows for High-Resolution
// Measurements", the 7-term window: sidelobes under −180 dB, its main lobe 7 bins each side.
const WINDOW: [f64; 7] = [
    0.27105140069342,
    0.43329793923448,
    0.21812299954311,
    0.06592544638803,
    0.01081174209837,
    0.00077658482522,
    0.00001388721735,
];
const LOBE_BINS: f64 = 8.0;

/// The energy from 20 Hz to 20 kHz outside the harmonics of `fundamental_hz`, in dB under the
/// energy there: a windowed spectrum of the longest power-of-two start of
/// `signal`.
pub fn alias_db(signal: &[f32], fundamental_hz: f64, fs: f64) -> f64 {
    let n = 1 << signal.len().ilog2();
    let bin_hz = fs / n as f64;
    assert!(
        fundamental_hz / bin_hz > 4.0 * LOBE_BINS,
        "{n} samples cannot part the harmonics of {fundamental_hz} Hz",
    );
    let mut re: Vec<f64> = signal[..n]
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let phase = TAU * i as f64 / n as f64;
            let window: f64 = (0..WINDOW.len())
                .map(|k| WINDOW[k] * (k as f64 * phase).cos() * if k % 2 == 0 { 1.0 } else { -1.0 })
                .sum();
            f64::from(x) * window
        })
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let (mut harmonics, mut others) = (0.0, 0.0);
    for k in 1..n / 2 {
        let frequency_hz = k as f64 * bin_hz;
        if (frequency_hz < 20.0) || (frequency_hz > 20000.0) {
            continue;
        }
        let power = re[k] * re[k] + im[k] * im[k];
        let harmonic_hz = (frequency_hz / fundamental_hz).round().max(1.0) * fundamental_hz;
        if (frequency_hz - harmonic_hz).abs() <= LOBE_BINS * bin_hz {
            harmonics += power;
        } else {
            others += power;
        }
    }
    10.0 * (others / (harmonics + others)).log10()
}

/// THD+N: the energy left after the best fitting sine at `frequency_hz`, in dB under that sine's.
pub fn thd_n_db(signal: &[f32], frequency_hz: f64, fs: f64) -> f64 {
    let omega = TAU * frequency_hz / fs;
    let basis = |i: usize| (omega * i as f64).sin_cos();
    let (mut ss, mut sc, mut cc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, &x) in signal.iter().enumerate() {
        let (s, c) = basis(i);
        let x = f64::from(x);
        ss += s * s;
        sc += s * c;
        cc += c * c;
        xs += x * s;
        xc += x * c;
    }
    let determinant = ss * cc - sc * sc;
    let a = (xs * cc - xc * sc) / determinant;
    let b = (xc * ss - xs * sc) / determinant;
    let (mut fitted, mut rest) = (0.0, 0.0);
    for (i, &x) in signal.iter().enumerate() {
        let (s, c) = basis(i);
        let y = a * s + b * c;
        fitted += y * y;
        rest += (f64::from(x) - y) * (f64::from(x) - y);
    }
    10.0 * (rest / fitted).log10()
}

/// Where the signal's final run of exact zeros starts; `None` when its last sample is not 0.0.
pub fn silent_from(signal: &[f32]) -> Option<usize> {
    match signal.iter().rposition(|&x| x != 0.0) {
        None => Some(0),
        Some(last) if last + 1 < signal.len() => Some(last + 1),
        Some(_) => None,
    }
}

fn energy(signal: &[f32]) -> f64 {
    signal.iter().map(|&x| f64::from(x) * f64::from(x)).sum()
}

// In-place radix-2 decimation-in-time FFT; the length is a power of two.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -TAU / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (w_im, w_re) = (angle * k as f64).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let t_re = re[b] * w_re - im[b] * w_im;
                let t_im = re[b] * w_im + im[b] * w_re;
                re[b] = re[a] - t_re;
                im[b] = im[a] - t_im;
                re[a] += t_re;
                im[a] += t_im;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cents(detected: f64, expected: f64) -> f64 {
        1200.0 * (detected / expected).log2()
    }

    // A sawtooth from its harmonics below 20 kHz, so nothing in it aliases.
    fn band_limited_saw(frequency_hz: f64, fs: f64, len: usize) -> Vec<f32> {
        let harmonics = (20000.0 / frequency_hz) as u32;
        (0..len)
            .map(|i| {
                let phase = TAU * frequency_hz * i as f64 / fs;
                let saw: f64 = (1..=harmonics)
                    .map(|h| (f64::from(h) * phase).sin() / f64::from(h))
                    .sum();
                (0.5 * saw) as f32
            })
            .collect()
    }

    #[test]
    fn the_rms_of_a_sine_is_its_amplitude_over_root_two() {
        for fs in RATES {
            let level = rms_db(&sine(1000.0, fs, fs as usize, AMPLITUDE));
            assert!((level - 20.0 * (0.5 / 2.0_f64.sqrt()).log10()).abs() < 1e-3);
        }
    }

    #[test]
    fn the_period_measure_is_within_a_hundredth_of_a_cent() {
        for fs in RATES {
            for frequency_hz in [27.5, 440.3, 4186.0] {
                let sine_hz = period_frequency(&sine(frequency_hz, fs, fs as usize, 0.5), fs);
                let saw_hz =
                    period_frequency(&band_limited_saw(frequency_hz, fs, fs as usize / 4), fs);
                for detected in [sine_hz.unwrap(), saw_hz.unwrap()] {
                    let error = cents(detected, frequency_hz);
                    assert!(error.abs() < 0.01, "{frequency_hz} Hz at {fs} Hz: {error}");
                }
            }
        }
        assert_eq!(period_frequency(&[0.0; 100], 44100.0), None);
    }

    #[test]
    fn the_response_of_a_two_point_mean_is_a_half_cosine_and_half_a_sample_late() {
        let fs = 48000.0;
        for frequency_hz in [100.0, 1000.0, 10000.0] {
            let (magnitude, phase) = response(&[0.5, 0.5], frequency_hz, fs);
            let half_omega = TAU * frequency_hz / fs / 2.0;
            assert!((magnitude - half_omega.cos()).abs() < 1e-12);
            assert!((phase + half_omega).abs() < 1e-12);
        }
    }

    #[test]
    fn the_alias_measure_finds_an_inharmonic_tone_and_nothing_in_a_band_limited_saw() {
        for fs in RATES {
            for frequency_hz in [65.4, 4186.0] {
                let saw = band_limited_saw(frequency_hz, fs, 1 << 16);
                let clean = alias_db(&saw, frequency_hz, fs);
                assert!(clean < -100.0, "{frequency_hz} Hz at {fs} Hz: {clean} dB");
                let tone = sine(frequency_hz * 2.5, fs, saw.len(), 1.0);
                let ratio = 10.0_f64.powf(-60.0 / 20.0) * 10.0_f64.powf(rms_db(&saw) / 20.0)
                    / 10.0_f64.powf(rms_db(&tone) / 20.0);
                let mixed: Vec<f32> = saw
                    .iter()
                    .zip(&tone)
                    .map(|(&s, &t)| s + (ratio * f64::from(t)) as f32)
                    .collect();
                let measured = alias_db(&mixed, frequency_hz, fs);
                assert!(
                    (measured + 60.0).abs() < 0.5,
                    "{frequency_hz} Hz at {fs} Hz: {measured}"
                );
            }
        }
    }

    #[test]
    fn the_thd_n_of_a_sine_is_its_added_harmonic() {
        for fs in RATES {
            let clean = sine(997.0, fs, fs as usize, AMPLITUDE);
            assert!(thd_n_db(&clean, 997.0, fs) < -130.0);
            let harmonic = sine(1994.0, fs, clean.len(), 0.5e-3);
            let distorted: Vec<f32> = clean.iter().zip(&harmonic).map(|(a, b)| a + b).collect();
            let measured = thd_n_db(&distorted, 997.0, fs);
            assert!((measured + 60.0).abs() < 0.1, "{fs} Hz: {measured}");
        }
    }

    #[test]
    fn the_sweep_runs_from_20_hz_to_20_khz() {
        let fs = 48000.0;
        let sweep = log_sweep(fs, 2.0, AMPLITUDE);
        assert_eq!(sweep.len(), 96000);
        let start_hz = period_frequency(&sweep[..4800], fs).unwrap();
        let end_hz = period_frequency(&sweep[sweep.len() - 48..], fs).unwrap();
        assert!((20.0..25.0).contains(&start_hz), "{start_hz}");
        assert!((18000.0..20000.0).contains(&end_hz), "{end_hz}");
    }

    #[test]
    fn the_noise_inputs_are_the_two_seeds() {
        let left = noise(LEFT_SEED, 4, AMPLITUDE);
        let right = noise(RIGHT_SEED, 4, AMPLITUDE);
        assert!(left.iter().zip(&right).all(|(l, r)| (l - r).abs() > 1e-6));
        assert!(left.iter().chain(&right).all(|x| x.abs() <= AMPLITUDE));
    }

    #[test]
    fn a_tail_ends_where_its_last_zeros_start() {
        assert_eq!(silent_from(&[0.0; 4]), Some(0));
        assert_eq!(silent_from(&[1.0, 0.0, 2.0, 0.0, 0.0]), Some(3));
        assert_eq!(silent_from(&[0.0, 1e-30]), None);
        assert_eq!(impulse(3), [1.0, 0.0, 0.0]);
    }
}
