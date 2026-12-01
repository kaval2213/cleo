use crate::Noise;

/// An LFO's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoWave {
    Sine,
    /// −1 for the first half of the period, then 1.
    Square,
    /// From 1 down to −1.
    Falling,
    /// From −1 up to 1.
    Rising,
    /// A level uniform in −1 … 1 held for 1 to 63 256ths of a period, uniformly.
    Random,
}

impl LfoWave {
    /// The waves in their switches' order.
    pub const ALL: [Self; 5] = [
        Self::Sine,
        Self::Square,
        Self::Falling,
        Self::Rising,
        Self::Random,
    ];
}

/// A low-frequency oscillator: an `f64` phase free-running from 0, and the random wave's
/// sample-and-hold from a seeded generator, the same for the same seed. The hold runs whichever
/// wave is read, so switching to the random wave finds it mid-step.
#[derive(Clone, Debug)]
pub struct Lfo {
    phase: f64,
    noise: Noise,
    level: f64,
    /// What is left of the held level, in periods.
    hold: f64,
}

impl Lfo {
    pub fn new(seed: u32) -> Self {
        let mut lfo = Self {
            phase: 0.0,
            noise: Noise::new(seed),
            level: 0.0,
            hold: 0.0,
        };
        lfo.next_step();
        lfo
    }

    fn next_step(&mut self) {
        self.level = f64::from(self.noise.next().expect("endless"));
        let uniform = f64::midpoint(f64::from(self.noise.next().expect("endless")), 1.0);
        self.hold += (1.0 + (63.0 * uniform).floor()) / 256.0;
    }

    /// The wave at the current phase, −1 to 1; then the phase moves on by `cycles`, the rate over
    /// the sample rate (0 to 1).
    pub fn tick(&mut self, wave: LfoWave, cycles: f64) -> f64 {
        let value = match wave {
            LfoWave::Sine => (std::f64::consts::TAU * self.phase).sin(),
            LfoWave::Square => {
                if self.phase < 0.5 {
                    -1.0
                } else {
                    1.0
                }
            }
            LfoWave::Falling => 1.0 - 2.0 * self.phase,
            LfoWave::Rising => 2.0 * self.phase - 1.0,
            LfoWave::Random => self.level,
        };
        self.phase = (self.phase + cycles).fract();
        self.hold -= cycles;
        while self.hold <= 0.0 {
            self.next_step();
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{LEFT_SEED, RATES};

    #[test]
    fn waves_take_their_shapes_from_phase_0() {
        let cycles = 1.0 / 8.0;
        let expected = [
            (
                LfoWave::Sine,
                [0.0, 0.5_f64.sqrt(), 1.0, 0.5_f64.sqrt(), 0.0],
            ),
            (LfoWave::Square, [-1.0, -1.0, -1.0, -1.0, 1.0]),
            (LfoWave::Falling, [1.0, 0.75, 0.5, 0.25, 0.0]),
            (LfoWave::Rising, [-1.0, -0.75, -0.5, -0.25, 0.0]),
        ];
        for (wave, values) in expected {
            let mut lfo = Lfo::new(LEFT_SEED);
            for (i, value) in values.into_iter().enumerate() {
                let read = lfo.tick(wave, cycles);
                assert!((read - value).abs() < 1e-12, "{wave:?} at {i}: {read}");
            }
        }
    }

    #[test]
    fn the_period_is_the_rate() {
        for fs in RATES {
            for hz in [0.05, 0.9, 20.0] {
                let mut lfo = Lfo::new(LEFT_SEED);
                let len = (3.0 * fs / hz) as usize;
                let rising: Vec<f64> = (0..len)
                    .map(|_| lfo.tick(LfoWave::Rising, hz / fs))
                    .collect();
                let wraps: Vec<usize> = (1..len).filter(|&i| rising[i] < rising[i - 1]).collect();
                assert_eq!(wraps.len(), 2, "{hz} Hz at {fs} Hz");
                let period_hz = fs / (wraps[1] - wraps[0]) as f64;
                assert!((period_hz / hz - 1.0).abs() < 1e-3, "{hz} Hz at {fs} Hz");
            }
        }
    }

    #[test]
    fn random_steps_hold_uniform_levels_for_1_to_63_256ths() {
        let cycles = 1.0 / 2560.0;
        let mut lfo = Lfo::new(LEFT_SEED);
        let values: Vec<f64> = (0..2_000_000)
            .map(|_| lfo.tick(LfoWave::Random, cycles))
            .collect();
        let changes: Vec<usize> = (1..values.len())
            .filter(|&i| values[i].to_bits() != values[i - 1].to_bits())
            .collect();
        let lengths: Vec<f64> = changes
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) as f64 * cycles * 256.0)
            .collect();
        assert!(lengths.len() > 2000, "{} steps", lengths.len());
        for length in &lengths {
            let steps = length.round();
            assert!((length - steps).abs() < 0.02, "{length}");
            assert!((1.0..=63.0).contains(&steps), "{steps}");
        }
        let mean_steps = lengths.iter().sum::<f64>() / lengths.len() as f64;
        assert!((mean_steps - 32.0).abs() < 1.0, "mean {mean_steps}");
        let levels: Vec<f64> = changes.iter().map(|&i| values[i]).collect();
        assert!(levels.iter().all(|level| (-1.0..1.0).contains(level)));
        let mean = levels.iter().sum::<f64>() / levels.len() as f64;
        let power = levels.iter().map(|x| x * x).sum::<f64>() / levels.len() as f64;
        assert!(mean.abs() < 0.05, "mean {mean}");
        assert!((power - 1.0 / 3.0).abs() < 0.03, "power {power}");
        let mut again = Lfo::new(LEFT_SEED);
        let replayed: Vec<f64> = (0..1000)
            .map(|_| again.tick(LfoWave::Random, cycles))
            .collect();
        assert_eq!(values[..1000], replayed, "the same seed, the same steps");
    }
}
