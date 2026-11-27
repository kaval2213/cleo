use crate::time;

/// A pitch in keys (semitones) that slides to a new note linearly in semitones.
#[derive(Clone, Debug)]
pub struct Glide {
    key: f64,
    target: f64,
    step: f64,
    remaining: u64,
}

impl Glide {
    pub fn new(key: f64) -> Self {
        Self {
            key,
            target: key,
            step: 0.0,
            remaining: 0,
        }
    }

    pub fn glide_to(&mut self, key: f64, time_s: f64, fs: f64) {
        self.target = key;
        self.remaining = time::samples(time_s, fs);
        if self.remaining == 0 {
            self.key = key;
        } else {
            self.step = (key - self.key) / self.remaining as f64;
        }
    }

    pub fn jump_to(&mut self, key: f64) {
        self.key = key;
        self.target = key;
        self.remaining = 0;
    }

    pub fn tick(&mut self) -> f64 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.key = if self.remaining == 0 {
                self.target
            } else {
                self.key + self.step
            };
        }
        self.key
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::RATES;

    #[test]
    fn glide_is_linear_in_semitones() {
        for fs in RATES {
            for tempo_bpm in [60.0, 120.0, 180.0] {
                let time_s = time::sixteenths_s(0.5, tempo_bpm);
                let mut glide = Glide::new(57.0);
                glide.glide_to(69.0, time_s, fs);
                let n = time::samples(time_s, fs) as usize;
                let keys: Vec<f64> = (0..2 * n).map(|_| glide.tick()).collect();
                assert!(keys[n - 2] < 69.0, "{fs} Hz, {tempo_bpm} BPM");
                assert_eq!(keys[n - 1..], vec![69.0; n + 1], "{fs} Hz, {tempo_bpm} BPM");
                let error_percent = 100.0 * (n as f64 / fs / time_s - 1.0);
                assert!(error_percent.abs() < 1.0, "{fs} Hz, {tempo_bpm} BPM");
                let midpoint_cents = 100.0 * (keys[n / 2 - 1] - 63.0);
                assert!(midpoint_cents.abs() < 1.0, "{fs} Hz, {tempo_bpm} BPM");
            }
        }
    }

    #[test]
    fn a_glide_down_mirrors_a_glide_up() {
        let mut up = Glide::new(57.0);
        let mut down = Glide::new(69.0);
        up.glide_to(69.0, 0.1, 48000.0);
        down.glide_to(57.0, 0.1, 48000.0);
        for _ in 0..4800 {
            assert!((up.tick() - 57.0 - (69.0 - down.tick())).abs() < 1e-9);
        }
    }

    #[test]
    fn a_note_without_glide_jumps() {
        let mut glide = Glide::new(57.0);
        glide.glide_to(69.0, 0.1, 44100.0);
        glide.tick();
        glide.jump_to(60.0);
        assert_eq!(glide.tick(), 60.0);
        glide.glide_to(64.0, 0.0, 44100.0);
        assert_eq!(glide.tick(), 64.0);
    }
}
