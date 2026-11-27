use cleo_theory::pitch_detect::{cents, frequency};
use std::f32::consts::TAU;

const WINDOW: usize = 8192;
const BOUND_CENTS: f64 = 4.0;

fn key_frequency(key: u8) -> f32 {
    440.0 * 2f32.powf((f32::from(key) - 69.0) / 12.0)
}

fn render(key: u8, sample_rate: f32, harmonics: u8) -> Vec<f32> {
    let fundamental = key_frequency(key);
    let step = fundamental / sample_rate;
    let mut phase = 0.0_f32;
    (0..WINDOW)
        .map(|_| {
            let sample = (1..=harmonics)
                .map(f32::from)
                .filter(|harmonic| harmonic * fundamental < sample_rate / 2.0)
                .map(|harmonic| (TAU * (harmonic * phase).fract()).sin() / harmonic)
                .sum();
            phase = (phase + step).fract();
            sample
        })
        .collect()
}

#[test]
fn sines_and_sawtooths_are_detected_within_the_bound() {
    for sample_rate in [44100.0, 48000.0] {
        for harmonics in [1, 20] {
            for key in (24..=96).step_by(12) {
                let detected =
                    frequency(&render(key, sample_rate, harmonics), f64::from(sample_rate))
                        .expect("a periodic signal has a pitch");
                let error = cents(detected, f64::from(key_frequency(key)));
                assert!(
                    error.abs() < BOUND_CENTS,
                    "key {key}, {harmonics} harmonics at {sample_rate} Hz: {error} cents",
                );
            }
        }
    }
}

#[test]
fn silence_and_short_input_have_no_pitch() {
    assert_eq!(frequency(&[0.0; 1024], 44100.0), None);
    assert_eq!(frequency(&[0.5; 1024], 44100.0), None);
    assert_eq!(frequency(&[0.5, -0.5], 44100.0), None);
    assert_eq!(frequency(&[], 44100.0), None);
}

#[test]
fn cents_are_signed_hundredths_of_a_semitone() {
    assert!((cents(880.0, 440.0) - 1200.0).abs() < 1e-9);
    assert!((cents(440.0, 466.163_761_518_089_9) + 100.0).abs() < 1e-6);
}
