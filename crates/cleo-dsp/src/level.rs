use crate::{time, written_buffer};

/// The level of silence: lower levels read as this.
pub const SILENCE_DB: f64 = -200.0;

/// A level detector (Giannoulis, Massberg and Reiss 2012, "Digital Dynamic Range Compressor
/// Design"): the mean square over a rectangular window, and a peak follower of the square that
/// takes a higher square at once and falls towards a lower one by its release.
#[derive(Clone, Debug)]
pub struct Level {
    squares: Vec<f64>,
    window: usize,
    index: usize,
    sum: f64,
    peak: f64,
    release: f64,
}

impl Level {
    pub fn new(max_window_s: f64, fs: f64) -> Self {
        let capacity = time::samples(max_window_s, fs).max(1) as usize;
        Self {
            squares: written_buffer(capacity),
            window: capacity,
            index: 0,
            sum: 0.0,
            peak: 0.0,
            release: 1.0,
        }
    }

    /// Clears the window, clamped to 1 sample … the window this level was built for.
    pub fn set_window(&mut self, window_s: f64, fs: f64) {
        self.window = (time::samples(window_s, fs) as usize).clamp(1, self.squares.len());
        self.squares.fill(0.0);
        self.index = 0;
        self.sum = 0.0;
    }

    pub fn set_release(&mut self, tau_s: f64, fs: f64) {
        self.release = time::one_pole_factor(tau_s, fs);
    }

    pub fn tick(&mut self, x: f32) {
        let square = f64::from(x) * f64::from(x);
        if self.index == 0 {
            // A fresh sum once a window, so the running sum's rounding never piles up.
            self.sum = self.squares[..self.window].iter().sum();
        }
        self.sum += square - self.squares[self.index];
        self.squares[self.index] = square;
        self.index = (self.index + 1) % self.window;
        self.peak = if square > self.peak {
            square
        } else {
            self.peak + (square - self.peak) * self.release
        };
    }

    pub fn mean_square_db(&self) -> f64 {
        db(self.sum / self.window as f64)
    }

    pub fn peak_db(&self) -> f64 {
        db(self.peak)
    }
}

fn db(power: f64) -> f64 {
    (10.0 * power.log10()).max(SILENCE_DB)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{AMPLITUDE, LEFT_SEED, RATES, noise, rms_db, sine};

    #[test]
    fn the_mean_square_of_a_sine_is_its_rms() {
        for fs in RATES {
            for window_s in [0.01, 0.1] {
                let mut level = Level::new(0.1, fs);
                level.set_window(window_s, fs);
                let input = sine(997.0, fs, fs as usize, AMPLITUDE);
                for &x in &input {
                    level.tick(x);
                }
                let expected = rms_db(&input);
                let error_db = level.mean_square_db() - expected;
                assert!(error_db.abs() < 0.1, "{fs} Hz, {window_s} s: {error_db} dB");
            }
        }
    }

    #[test]
    fn the_peak_rises_at_once_and_falls_by_its_release() {
        for fs in RATES {
            for tau_s in [0.001, 0.01, 0.1, 1.0] {
                let mut level = Level::new(0.01, fs);
                level.set_release(tau_s, fs);
                level.tick(1.0);
                assert!(level.peak_db().abs() < 1e-12);
                let n = time::samples(tau_s, fs);
                (0..n).for_each(|_| level.tick(0.0));
                let expected_db = -10.0 * std::f64::consts::LOG10_E;
                let error_db = level.peak_db() - expected_db;
                assert!(error_db.abs() < 0.01, "{fs} Hz, {tau_s} s: {error_db} dB");
            }
        }
    }

    #[test]
    fn silence_after_noise_reads_as_silence() {
        let fs = 48000.0;
        let mut level = Level::new(0.05, fs);
        for x in noise(LEFT_SEED, 48000, 1.0) {
            level.tick(x);
        }
        for _ in 0..4800 {
            level.tick(0.0);
        }
        assert!((level.mean_square_db() - SILENCE_DB).abs() < 1e-12);
    }
}
