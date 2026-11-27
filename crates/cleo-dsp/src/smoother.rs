use crate::time;

/// A parameter value that moves to each new target linearly over a fixed time, per sample.
#[derive(Clone, Debug)]
pub struct Smoother {
    value: f32,
    target: f32,
    step: f32,
    remaining: u32,
    ramp_samples: u32,
}

impl Smoother {
    pub fn new(value: f32, ramp_s: f64, fs: f64) -> Self {
        Self {
            value,
            target: value,
            step: 0.0,
            remaining: 0,
            ramp_samples: u32::try_from(time::samples(ramp_s, fs)).unwrap_or(u32::MAX),
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
        self.remaining = self.ramp_samples;
        if self.remaining == 0 {
            self.value = target;
        } else {
            self.step = (target - self.value) / self.remaining as f32;
        }
    }

    /// Takes `value` at once, as a new voice takes the current values.
    pub fn jump(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.remaining = 0;
    }

    pub fn tick(&mut self) -> f32 {
        if self.remaining > 0 {
            self.remaining -= 1;
            self.value = if self.remaining == 0 {
                self.target
            } else {
                self.value + self.step
            };
        }
        self.value
    }

    pub fn is_moving(&self) -> bool {
        self.remaining > 0
    }

    pub fn value(&self) -> f32 {
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::RATES;

    #[test]
    fn a_ramp_is_linear_and_ends_exactly_on_its_target_after_its_time() {
        for fs in RATES {
            let mut smoother = Smoother::new(0.25, 0.02, fs);
            smoother.set_target(0.75);
            let n = time::samples(0.02, fs) as usize;
            let ramp: Vec<f32> = (0..2 * n).map(|_| smoother.tick()).collect();
            assert!(ramp[n - 2] < 0.75, "{fs} Hz");
            assert_eq!(ramp[n - 1..], vec![0.75; n + 1], "{fs} Hz");
            let midpoint = ramp[n / 2 - 1];
            assert!((midpoint - 0.5).abs() < 1e-3, "{fs} Hz: {midpoint}");
            assert!(ramp.windows(2).all(|pair| pair[1] >= pair[0]), "{fs} Hz");
            assert!(!smoother.is_moving());
        }
    }

    #[test]
    fn a_new_target_during_a_ramp_starts_from_the_current_value() {
        let mut smoother = Smoother::new(0.0, 0.02, 48000.0);
        smoother.set_target(1.0);
        let reached = (0..480).map(|_| smoother.tick()).last().unwrap();
        smoother.set_target(0.0);
        let next = smoother.tick();
        assert!(
            next < reached && reached - next < 1e-3,
            "{reached} then {next}"
        );
    }

    #[test]
    fn a_jump_and_a_ramp_time_of_zero_take_the_value_at_once() {
        let mut smoother = Smoother::new(0.0, 0.02, 44100.0);
        smoother.set_target(1.0);
        smoother.jump(0.5);
        assert_eq!(smoother.tick(), 0.5);
        assert!(!smoother.is_moving());
        let mut instant = Smoother::new(0.0, 0.0, 44100.0);
        instant.set_target(1.0);
        assert_eq!(instant.tick(), 1.0);
    }
}
