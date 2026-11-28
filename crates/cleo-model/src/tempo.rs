//! The tempo of a loop from the autocorrelation of its energy envelope.

use cleo_module::{SampleData, Samples};

/// Frames analysed from the start: 8 s at 44100 Hz.
const ANALYSED: usize = 352_800;
/// Frames summed into one envelope value.
const WINDOW: usize = 2048;
/// Frames between two envelope values.
const HOP: usize = 128;

/// The sample's tempo in BPM, folded into 75–150; `None` for silence or a sample too short
/// to hold a beat of at least 0.3 s.
pub(crate) fn estimate_tempo(data: &SampleData) -> Option<f32> {
    match data.samples() {
        Samples::I16 { channels, scale } => {
            estimate(channels, data.fs(), |x: i16| f32::from(x) * scale)
        }
        Samples::F32(channels) => estimate(channels, data.fs(), |x: f32| x),
    }
}

fn estimate<T: Copy>(channels: &[Box<[T]>], fs: f64, value: impl Fn(T) -> f32) -> Option<f32> {
    let frames = channels
        .first()
        .map_or(0, |channel| channel.len().min(ANALYSED));
    let power: Vec<f64> = (0..frames)
        .map(|i| {
            let sum: f64 = channels.iter().map(|c| f64::from(value(c[i]))).sum();
            (sum / channels.len() as f64).powi(2)
        })
        .collect();
    let envelope: Vec<f64> = (power.windows(WINDOW).step_by(HOP))
        .map(|window| window.iter().sum())
        .collect();
    let hops_per_second = fs / HOP as f64;
    let lags = (0.3 * hops_per_second) as usize..(hops_per_second as usize);
    let (lag, _) = lags
        .filter(|&lag| lag < envelope.len())
        .map(|lag| {
            let n = (envelope.len() / 2).min(envelope.len() - lag);
            let sum: f64 = (0..n).map(|i| envelope[i] * envelope[i + lag]).sum();
            (lag, sum / n as f64)
        })
        // The first of equal scores, the shortest lag.
        .fold(
            None,
            |best: Option<(usize, f64)>, (lag, score)| match best {
                Some((_, best_score)) if score <= best_score => best,
                _ if score > 0.0 => Some((lag, score)),
                _ => best,
            },
        )?;
    let mut bpm = 60.0 * hops_per_second / lag as f64;
    while bpm < 75.0 {
        bpm *= 2.0;
    }
    while bpm > 150.0 {
        bpm /= 2.0;
    }
    Some(bpm as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_module::Depth;

    /// A click of 5 ms every beat for `seconds`.
    fn clicks(fs: f64, bpm: f64, seconds: f64) -> Vec<f32> {
        let beat = (fs * 60.0 / bpm) as usize;
        let click = (fs * 0.005) as usize;
        (0..(fs * seconds) as usize)
            .map(|i| if i % beat < click { 0.8 } else { 0.0 })
            .collect()
    }

    #[test]
    fn a_120_bpm_click_track_is_120_bpm() {
        let at_44100 = clicks(44100.0, 120.0, 10.0);
        let mono_i16 = SampleData::new(
            44100.0,
            Depth::Int(16),
            Samples::I16 {
                channels: [at_44100.iter().map(|&x| (x * 32768.0) as i16).collect()].into(),
                scale: 1.0 / 32768.0,
            },
        );
        let at_96000: Box<[f32]> = clicks(96000.0, 120.0, 10.0).into();
        let stereo_f32 = SampleData::new(
            96000.0,
            Depth::Float,
            Samples::F32([at_96000.clone(), at_96000].into()),
        );
        for data in [mono_i16, stereo_f32] {
            let bpm = estimate_tempo(&data).expect("a tempo");
            assert!((bpm - 120.0).abs() < 1.0, "{bpm} at {} Hz", data.fs());
        }
    }

    #[test]
    fn tempos_fold_into_75_to_150() {
        for (bpm, folded) in [(70.0, 140.0), (100.0, 100.0), (180.0, 90.0)] {
            let data = SampleData::new(
                48000.0,
                Depth::Float,
                Samples::F32([clicks(48000.0, bpm, 10.0).into()].into()),
            );
            let found = estimate_tempo(&data).expect("a tempo");
            assert!((found - folded).abs() < 1.0, "{bpm} BPM found as {found}");
        }
    }

    #[test]
    fn silence_and_a_short_sample_have_no_tempo() {
        for frames in [44100 * 4, 100] {
            let data = SampleData::new(
                44100.0,
                Depth::Float,
                Samples::F32([vec![0.0; frames].into()].into()),
            );
            assert_eq!(estimate_tempo(&data), None, "{frames} frames");
        }
    }
}
