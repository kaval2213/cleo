//! Fundamental frequency of a rendered note by autocorrelation, for tuning tests.

/// The fundamental frequency of `samples` in hertz, or `None` when the autocorrelation never rises
/// (silence, a constant, fewer than three samples).
#[must_use]
pub fn frequency(samples: &[f32], sample_rate: f64) -> Option<f64> {
    let correlation: Vec<f64> = (0..samples.len())
        .map(|lag| {
            samples
                .iter()
                .zip(&samples[lag..])
                .map(|(&a, &b)| f64::from(a) * f64::from(b))
                .sum()
        })
        .collect();
    let beginning = correlation.windows(2).position(|pair| pair[1] > pair[0])?;
    let peak = beginning
        + correlation[beginning..]
            .iter()
            .enumerate()
            .fold(0, |best, (index, &value)| {
                if value > correlation[beginning + best] {
                    index
                } else {
                    best
                }
            });
    let lag = f64::from(u32::try_from(peak).ok()?);
    if peak + 1 == correlation.len() {
        return Some(sample_rate / lag);
    }
    let (left, middle, right) = (
        correlation[peak - 1],
        correlation[peak],
        correlation[peak + 1],
    );
    Some(sample_rate / (lag + 0.5 * (left - right) / (left - 2.0 * middle + right)))
}

/// The distance from `expected` to `detected` in cents, positive when `detected` is sharp.
#[must_use]
pub fn cents(detected: f64, expected: f64) -> f64 {
    1200.0 * (detected / expected).log2()
}
