/// White noise in −1 … 1: Marsaglia's xorshift32 (Marsaglia 2003, "Xorshift RNGs"), the same
/// sequence for the same seed.
#[derive(Clone, Debug)]
pub struct Noise {
    state: u32,
}

impl Noise {
    pub fn new(seed: u32) -> Self {
        assert_ne!(seed, 0, "xorshift32 never leaves a zero state");
        Self { state: seed }
    }
}

impl Iterator for Noise {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        Some((f64::from(x) / 2147483648.0 - 1.0) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::LEFT_SEED;

    #[test]
    fn the_sequence_is_marsaglias() {
        let first: Vec<f32> = Noise::new(LEFT_SEED).take(2).collect();
        let expected = [
            723471715.0 / 2147483648.0 - 1.0,
            2497366906.0 / 2147483648.0 - 1.0,
        ];
        assert!((f64::from(first[0]) - expected[0]).abs() < 1e-7);
        assert!((f64::from(first[1]) - expected[1]).abs() < 1e-7);
    }

    #[test]
    fn the_noise_is_white_and_centred() {
        let noise: Vec<f64> = Noise::new(LEFT_SEED).take(1 << 18).map(f64::from).collect();
        let mean = noise.iter().sum::<f64>() / noise.len() as f64;
        let power = noise.iter().map(|x| x * x).sum::<f64>() / noise.len() as f64;
        let lag_1 = noise.windows(2).map(|w| w[0] * w[1]).sum::<f64>() / noise.len() as f64;
        assert!(mean.abs() < 0.01, "mean {mean}");
        assert!((power - 1.0 / 3.0).abs() < 0.01, "power {power}");
        assert!(
            (lag_1 / power).abs() < 0.01,
            "lag-1 correlation {}",
            lag_1 / power
        );
        assert!(noise.iter().all(|x| (-1.0..1.0).contains(x)));
    }
}
