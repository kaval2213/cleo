use std::f64::consts::PI;
use std::sync::OnceLock;

const BASE_TAPS: usize = 32;
const BASE_CUTOFF: f64 = 0.94;
const BETA: f64 = 10.0;
const PHASES: usize = 256;
const STEPS_PER_OCTAVE: f64 = 24.0;
const KERNELS: usize = 62;
const LANES: usize = 16;
const MAX_TAPS: usize = 192;

/// A frame count in the 32.32 fixed point of read positions and increments.
pub fn fixed_point(frames: f64) -> u64 {
    (frames * 4294967296.0).round() as u64
}

/// The band-limited reading of a signal between its samples (Smith, "Digital Audio Resampling
/// Home Page", CCRMA): a bank of Kaiser-windowed sincs, one for each read rate `r_j = 2^(j/24)`,
/// built once and shared.
#[derive(Debug)]
pub struct Interpolator {
    kernels: Vec<Kernel>,
}

/// A windowed sinc tabulated at 256 phases, read linearly between them.
#[derive(Debug)]
pub struct Kernel {
    taps: usize,
    cutoff: f64,
    // PHASES + 1 rows of `taps`, so the phase after the last is at hand.
    rows: Vec<f32>,
}

impl Default for Interpolator {
    fn default() -> Self {
        Self::new()
    }
}

impl Interpolator {
    pub fn new() -> Self {
        let kernels = (0..KERNELS)
            .map(|j| Kernel::new((j as f64 / STEPS_PER_OCTAVE).exp2()))
            .collect();
        Self { kernels }
    }

    /// The bank every reader shares, built at the first call: call it where a module is built,
    /// never first on the audio thread.
    pub fn shared() -> &'static Self {
        static BANK: OnceLock<Interpolator> = OnceLock::new();
        BANK.get_or_init(Self::new)
    }

    /// The kernel for reading `ratio` source frames a sample: the one of the smallest `r_j` at
    /// least `ratio`, the last above the bank's top.
    pub fn kernel(&self, ratio: f64) -> &Kernel {
        let j = (STEPS_PER_OCTAVE * ratio.log2() - 1e-9).ceil();
        &self.kernels[j.clamp(0.0, (KERNELS - 1) as f64) as usize]
    }
}

impl Kernel {
    /// The kernel for reading `stretch` source frames a sample; 1 reads the band under 0.94 of
    /// the source's Nyquist frequency.
    pub fn new(stretch: f64) -> Self {
        let taps = (BASE_TAPS as f64 * stretch / LANES as f64).ceil() as usize * LANES;
        let cutoff = BASE_CUTOFF / stretch;
        let half = taps as f64 / 2.0;
        let window_scale = 1.0 / bessel_i0(BETA);
        let rows = (0..=PHASES)
            .flat_map(|phase| {
                (0..taps).map(move |i| {
                    let t = i as f64 - (half - 1.0) - phase as f64 / PHASES as f64;
                    let window = bessel_i0(BETA * (1.0 - (t / half).powi(2)).max(0.0).sqrt());
                    let x = PI * cutoff * t;
                    let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                    (cutoff * sinc * window * window_scale) as f32
                })
            })
            .collect();
        Self { taps, cutoff, rows }
    }

    pub fn taps(&self) -> usize {
        self.taps
    }

    /// The cutoff as a fraction of the source's Nyquist frequency.
    pub fn cutoff(&self) -> f64 {
        self.cutoff
    }

    /// The signal at the 32.32 `position`; samples outside `signal` read as 0. An `i16` signal
    /// reads in its own units, for the caller's scale.
    pub fn read<S: Copy + Into<f32>>(&self, signal: &[S], position: u64) -> f32 {
        let frame = (position >> 32) as usize;
        let fraction = position as u32;
        let phase = (fraction >> 24) as usize;
        let blend = (fraction & 0x00ff_ffff) as f32 / 16777216.0;
        let row = &self.rows[phase * self.taps..(phase + 2) * self.taps];
        let (row, next) = row.split_at(self.taps);
        let reach_back = self.taps / 2 - 1;
        let end = frame.saturating_add(self.taps / 2 + 1);
        if (frame >= reach_back) && (end <= signal.len()) {
            return dot(&signal[frame - reach_back..end], row, next, blend);
        }
        let mut window = [0.0; MAX_TAPS];
        for (i, sample) in window[..self.taps].iter_mut().enumerate() {
            if let Some(&x) = (frame + i)
                .checked_sub(reach_back)
                .and_then(|index| signal.get(index))
            {
                *sample = x.into();
            }
        }
        dot(&window[..self.taps], row, next, blend)
    }
}

fn dot<S: Copy + Into<f32>>(samples: &[S], row: &[f32], next: &[f32], blend: f32) -> f32 {
    let mut lanes = [0.0_f32; LANES];
    for ((x, h0), h1) in samples
        .as_chunks::<LANES>()
        .0
        .iter()
        .zip(row.as_chunks::<LANES>().0)
        .zip(next.as_chunks::<LANES>().0)
    {
        for (((lane, &x), &h0), &h1) in lanes.iter_mut().zip(x).zip(h0).zip(h1) {
            *lane += x.into() * (h0 + blend * (h1 - h0));
        }
    }
    lanes.iter().map(|&lane| f64::from(lane)).sum::<f64>() as f32
}

pub(crate) fn bessel_i0(x: f64) -> f64 {
    let quarter_square = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..100 {
        term *= quarter_square / f64::from(k * k);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{RATES, response, rms_db};
    use std::f64::consts::TAU;

    // A read every `step` frames from frame 100 on, against the sine's exact value there.
    fn read_error_db(kernel: &Kernel, frequency_hz: f64, fs: f64, step: f64) -> f64 {
        let omega = TAU * frequency_hz / fs;
        let signal: Vec<f32> = (0..4000)
            .map(|i| (0.5 * (omega * f64::from(i)).sin()) as f32)
            .collect();
        let (mut error, mut exact) = (Vec::new(), Vec::new());
        let mut position = fixed_point(100.0);
        let increment = fixed_point(step);
        while position < fixed_point(3800.0) {
            let t = position as f64 / 4294967296.0;
            let expected = 0.5 * (omega * t).sin();
            error.push((f64::from(kernel.read(&signal, position)) - expected) as f32);
            exact.push(expected as f32);
            position += increment;
        }
        rms_db(&error) - rms_db(&exact)
    }

    #[test]
    fn a_read_is_within_80_db_of_the_exact_value_up_to_16_khz() {
        for fs in RATES {
            for frequency_hz in [1000.0, 5000.0, 10000.0, 16000.0] {
                let error_db =
                    read_error_db(Interpolator::shared().kernel(1.0), frequency_hz, fs, 0.37);
                assert!(
                    error_db < -80.0,
                    "{frequency_hz} Hz at {fs} Hz: {error_db} dB"
                );
            }
        }
    }

    #[test]
    fn a_stretched_kernel_reads_the_band_under_its_cutoff() {
        for ratio in [1.5, 2.0, 4.0] {
            let fs = 48000.0;
            let kernel = Interpolator::shared().kernel(ratio);
            let frequency_hz = 0.6 * kernel.cutoff() * fs / 2.0;
            let error_db = read_error_db(kernel, frequency_hz, fs, ratio);
            assert!(error_db < -80.0, "r {ratio}: {error_db} dB");
        }
    }

    #[test]
    fn the_bank_has_62_kernels_of_32_to_192_taps_each_a_multiple_of_16() {
        let taps: Vec<usize> = Interpolator::shared()
            .kernels
            .iter()
            .map(Kernel::taps)
            .collect();
        assert_eq!(taps.len(), 62);
        assert_eq!((taps[0], taps[61]), (32, 192));
        assert!(taps.iter().all(|&n| n % LANES == 0));
        assert!(taps.windows(2).all(|pair| pair[0] <= pair[1]));
        let bytes: usize = Interpolator::shared()
            .kernels
            .iter()
            .map(|kernel| kernel.rows.len() * 4)
            .sum();
        assert!((6_000_000..6_200_000).contains(&bytes), "{bytes}");
    }

    #[test]
    fn a_reads_cutoff_lies_between_0913_and_094_over_its_ratio() {
        let fs = 48000.0;
        let mut ratio: f64 = 1.0;
        while ratio <= 5.82 {
            let kernel = Interpolator::shared().kernel(ratio);
            let cutoff = kernel.cutoff();
            assert!(
                (cutoff >= 0.913 / ratio) && (cutoff <= 0.94 / ratio + 1e-12),
                "r {ratio}: {cutoff}"
            );
            let half_gain = response(&kernel.rows[..kernel.taps], cutoff * fs / 2.0, fs).0;
            assert!((half_gain - 0.5).abs() < 0.03, "r {ratio}: {half_gain}");
            ratio *= 1.01;
        }
        assert!((Interpolator::shared().kernel(0.25).cutoff() - 0.94).abs() < 1e-12);
        let top_cutoff = 0.94 / (61.0_f64 / 24.0).exp2();
        assert!((Interpolator::shared().kernel(100.0).cutoff() - top_cutoff).abs() < 1e-12);
    }

    #[test]
    fn a_tone_above_the_read_rates_nyquist_is_rejected() {
        let fs = 48000.0;
        for ratio in [1.5_f64, 2.0, 4.0] {
            let frequency_hz = (1.3 / ratio).min(0.99) * fs / 2.0;
            let omega = TAU * frequency_hz / fs;
            let signal: Vec<f32> = (0..8000)
                .map(|i| (0.5 * (omega * f64::from(i)).sin()) as f32)
                .collect();
            let kernel = Interpolator::shared().kernel(ratio);
            let increment = fixed_point(ratio);
            let mut position = fixed_point(200.0);
            let mut output = Vec::new();
            while position < fixed_point(7800.0) {
                output.push(kernel.read(&signal, position));
                position += increment;
            }
            let rejection_db = rms_db(&output) - rms_db(&signal);
            assert!(rejection_db < -80.0, "r {ratio}: {rejection_db} dB");
        }
    }

    #[test]
    fn samples_outside_the_signal_read_as_zero() {
        let kernel = Interpolator::shared().kernel(1.0);
        let signal: Vec<f32> = (0..40).map(|i| ((i * 7919) % 13) as f32 - 6.0).collect();
        let mut padded = vec![0.0; 100];
        padded[30..70].copy_from_slice(&signal);
        for frame in 0..60_u64 {
            for fraction in [0, 1 << 31, 0xdead_beef] {
                let position = (frame << 32) | fraction;
                let inside = kernel.read(&padded, position + (30 << 32));
                assert_eq!(kernel.read(&signal, position), inside, "{frame} {fraction}");
            }
        }
        assert_eq!(kernel.read(&signal, (40 + 16) << 32), 0.0);
        assert_eq!(kernel.read(&signal, u64::MAX), 0.0);
    }

    #[test]
    fn an_i16_signal_reads_as_its_values_in_f32() {
        let kernel = Interpolator::shared().kernel(1.3);
        let signal: Vec<i16> = (0..200)
            .map(|i| ((i * 7919) % 2001 - 1000) as i16)
            .collect();
        let as_f32: Vec<f32> = signal.iter().map(|&x| f32::from(x)).collect();
        for position in [0, fixed_point(0.4), fixed_point(57.25), fixed_point(199.9)] {
            assert_eq!(
                kernel.read(&signal, position),
                kernel.read(&as_f32, position)
            );
        }
    }
}
