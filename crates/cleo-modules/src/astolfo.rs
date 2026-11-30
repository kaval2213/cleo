//! Astolfo: a 16-voice wavetable synthesizer. Its oscillators read families of four waves, each
//! wave a list of harmonics played band-limited at any pitch.

use crate::astolfo_waves::{FAMILIES, MODELLED};
use cleo_dsp::{BAND_EDGE, Kernel, fixed_point};
use realfft::RealFftPlanner;
use realfft::num_complex::Complex;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;

const WAVES: usize = 60;
const HARMONICS: usize = 255;
const LEVELS: usize = 85;
/// The highest frequency a level may hold, in cycles a sample: `Blep`'s band edge.
const EDGE: f64 = BAND_EDGE / 2.0;

/// Waves 50 to 59: organ registrations and bells, in sine phase, amplitudes in thousandths.
const REGISTRATIONS: [&[(u8, u16)]; 10] = [
    &[(1, 828), (2, 427), (6, 1000)],
    &[(1, 1000), (2, 408), (12, 890)],
    &[(1, 1000), (4, 377), (10, 150), (16, 465)],
    &[(1, 528), (2, 683), (3, 1000), (4, 79), (6, 13), (8, 67)],
    &[
        (1, 1000),
        (2, 874),
        (3, 714),
        (4, 675),
        (5, 28),
        (6, 652),
        (7, 45),
        (8, 635),
        (9, 50),
        (10, 549),
        (11, 45),
        (12, 455),
        (13, 42),
        (14, 28),
        (15, 36),
        (16, 310),
        (17, 26),
        (18, 10),
    ],
    &[
        (1, 776),
        (2, 944),
        (3, 193),
        (4, 1000),
        (5, 51),
        (6, 172),
        (7, 37),
        (8, 54),
        (9, 40),
        (10, 79),
        (11, 30),
        (12, 192),
        (14, 26),
        (16, 16),
        (17, 12),
        (18, 22),
        (19, 13),
        (20, 68),
    ],
    &[(7, 500), (11, 1000), (13, 300), (17, 450)],
    &[(3, 700), (7, 500), (11, 1000), (13, 300), (17, 450)],
    &[(5, 1000), (11, 500), (17, 300), (23, 200)],
    &[
        (7, 900),
        (11, 800),
        (13, 1000),
        (17, 200),
        (19, 700),
        (23, 100),
    ],
];

/// Wave `wave`'s harmonics 1 to 255, amplitudes and phases in turns of a sine.
fn harmonics(wave: usize) -> [(f64, f64); HARMONICS] {
    let mut spectrum = [(0.0, 0.0); HARMONICS];
    let mut law = |amplitude: &dyn Fn(f64) -> f64| {
        for (n, harmonic) in (1..).zip(spectrum.iter_mut()) {
            harmonic.0 = amplitude(f64::from(n)) / f64::from(n);
        }
    };
    let pulse = |width: f64| move |n: f64| (std::f64::consts::PI * n * width).sin().abs();
    let every = |k: f64| move |n: f64| f64::from(u8::from(n % k == 0.0));
    match wave {
        1..=4 => spectrum[wave - 1].0 = 1.0,
        5 => law(&|_| 1.0),
        // a saw plus the saw an octave up
        6 => law(&|n| 1.0 + 2.0 * every(2.0)(n)),
        7 => law(&every(2.0)),
        8 => law(&every(3.0)),
        9 => law(&every(4.0)),
        10 => law(&pulse(1.0 / 16.0)),
        11 => law(&pulse(1.0 / 8.0)),
        12 => law(&pulse(1.0 / 4.0)),
        13 => law(&pulse(1.0 / 2.0)),
        14..50 => {
            for &(n, amplitude, phase) in MODELLED[wave - 14] {
                spectrum[usize::from(n) - 1] = (f64::from(amplitude), f64::from(phase));
            }
        }
        50..WAVES => {
            for &(n, thousandths) in REGISTRATIONS[wave - 50] {
                spectrum[usize::from(n) - 1].0 = f64::from(thousandths) / 1000.0;
            }
        }
        _ => {}
    }
    spectrum
}

/// Level `k`'s harmonic count: as many as stay under the band edge at its top frequency.
fn level_harmonics(k: usize) -> usize {
    ((HARMONICS as f64) * (-(k as f64) / 12.0).exp2()).floor() as usize
}

/// Level `k`'s top frequency in cycles a sample, a semitone above level `k − 1`'s.
fn level_top(k: usize) -> f64 {
    EDGE / HARMONICS as f64 * (k as f64 / 12.0).exp2()
}

/// The level a wave at `cycles` a sample reads: the lowest whose top is at least `|cycles|`, so
/// none of its harmonics passes the band edge; none above the edge.
fn level(cycles: f64) -> Option<usize> {
    let cycles = cycles.abs();
    if cycles > EDGE {
        return None;
    }
    let k = (12.0 * (cycles / level_top(0)).log2()).ceil();
    Some(k.clamp(0.0, (LEVELS - 1) as f64) as usize)
}

/// Every wave of Astolfo's families as 85 band-limited levels a semitone apart, from 255
/// harmonics to one. The levels' harmonics and sizes do not depend on the rate, only the level a
/// frequency picks does, so one table serves every instance at every rate.
pub struct Wavetable {
    kernel: Kernel,
    /// Each level's start in a wave's samples and its cycle's length.
    levels: [(usize, usize); LEVELS],
    /// Per wave every level's cycle with `lead` samples of its end before it and the kernel's
    /// reach after it, so a read never leaves it.
    waves: Vec<Box<[f32]>>,
    lead: usize,
}

impl Wavetable {
    /// The table every Astolfo shares, built at the first call (about 4.5 MB): call it off the
    /// audio thread.
    pub fn shared() -> &'static Self {
        static TABLE: OnceLock<Wavetable> = OnceLock::new();
        TABLE.get_or_init(Self::new)
    }

    fn new() -> Self {
        let kernel = Kernel::new(1.0);
        let lead = kernel.taps() / 2;
        let tail = lead + 2;
        let mut levels = [(0, 0); LEVELS];
        let mut start = 0;
        for (k, level) in levels.iter_mut().enumerate() {
            // 2.2 samples a harmonic keep the top harmonic under the kernel's band of 0.94
            let size = ((2.2 * level_harmonics(k) as f64).ceil() as usize)
                .next_power_of_two()
                .max(64);
            *level = (start + lead, size);
            start += lead + size + tail;
        }
        let mut planner = RealFftPlanner::<f64>::new();
        let waves = (0..WAVES)
            .map(|wave| {
                let spectrum = harmonics(wave);
                let cycles: Vec<Vec<f64>> = (0..LEVELS)
                    .map(|k| {
                        let size = levels[k].1;
                        let inverse = planner.plan_fft_inverse(size);
                        let mut bins = inverse.make_input_vec();
                        // a sin(θ + 2πp) is the real part of a e^(i(θ + 2πp − π/2))
                        for (bin, &(amplitude, phase)) in
                            bins[1..].iter_mut().zip(&spectrum[..level_harmonics(k)])
                        {
                            *bin = Complex::from_polar(amplitude / 2.0, TAU * phase - FRAC_PI_2);
                        }
                        let mut cycle = inverse.make_output_vec();
                        inverse
                            .process(&mut bins, &mut cycle)
                            .expect("the bins fit the plan");
                        cycle
                    })
                    .collect();
                let peak = cycles[0].iter().fold(0.0_f64, |peak, x| peak.max(x.abs()));
                let gain = if peak > 0.0 { 1.0 / peak } else { 0.0 };
                let mut samples = vec![0.0; start];
                for (cycle, &(begin, size)) in cycles.iter().zip(&levels) {
                    for (i, sample) in samples[begin - lead..begin + size + tail]
                        .iter_mut()
                        .enumerate()
                    {
                        *sample = (gain * cycle[(i + size - lead) % size]) as f32;
                    }
                }
                samples.into_boxed_slice()
            })
            .collect();
        Self {
            kernel,
            levels,
            waves,
            lead,
        }
    }

    /// Family `family`'s sound at pad place `place` (0 to 1: waves 1–2, 2–3 and 3–4 crossfaded
    /// on its thirds), at `cycles` a sample and phase `phase` (0 to 1).
    pub fn read(&self, family: usize, place: f32, cycles: f64, phase: f64) -> f32 {
        let Some(level) = level(cycles) else {
            return 0.0;
        };
        let waves = FAMILIES[family].1;
        let third = ((3.0 * place) as usize).min(2);
        let mix = 3.0 * place - third as f32;
        let first = self.wave(waves[third], level, phase);
        if mix == 0.0 {
            return first;
        }
        first + mix * (self.wave(waves[third + 1], level, phase) - first)
    }

    fn wave(&self, wave: u8, level: usize, phase: f64) -> f32 {
        let (start, size) = self.levels[level];
        let samples = &self.waves[usize::from(wave)][start - self.lead..];
        self.kernel
            .read(samples, fixed_point(self.lead as f64 + phase * size as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_dsp::test_util::{RATES, alias_db, rms_db};

    fn key_hz(key: f64) -> f64 {
        440.0 * ((key - 69.0) / 12.0).exp2()
    }

    fn family_of(wave: u8) -> (usize, f32) {
        FAMILIES
            .iter()
            .enumerate()
            .find_map(|(family, &(_, waves))| {
                [(0, 0.0), (3, 1.0)]
                    .into_iter()
                    .find(|&(i, _)| waves[i] == wave)
                    .map(|(_, place)| (family, place))
            })
            .expect("the wave starts or ends a family")
    }

    fn render(family: usize, place: f32, cycles: impl Fn(usize) -> f64, len: usize) -> Vec<f32> {
        let table = Wavetable::shared();
        let mut phase = 0.0;
        (0..len)
            .map(|i| {
                let c = cycles(i);
                let y = table.read(family, place, c, phase);
                phase = (phase + c).rem_euclid(1.0);
                y
            })
            .collect()
    }

    #[test]
    fn waves_stay_band_limited_from_key_21_to_108() {
        let fs = 44100.0;
        for wave in [1, 5, 10, 13, 56] {
            let (family, place) = family_of(wave);
            let lowest = (1..)
                .zip(harmonics(wave.into()))
                .find_map(|(n, (amplitude, _))| (amplitude > 0.0).then_some(f64::from(n)))
                .expect("the wave sounds");
            for key in (21..=108).step_by(3) {
                let hz = key_hz(f64::from(key));
                let y = render(family, place, |_| hz / fs, 1 << 16);
                if lowest * hz > EDGE * fs {
                    assert!(y.iter().all(|&x| x == 0.0), "wave {wave} key {key}");
                    continue;
                }
                let alias = alias_db(&y, hz, fs);
                assert!(alias < -80.0, "wave {wave} key {key}: {alias:.1} dB");
            }
        }
    }

    #[test]
    fn the_level_picked_per_sample_holds_no_harmonic_above_the_edge_under_a_12_semitone_lfo() {
        for fs in RATES {
            for key in [21.0, 60.0, 96.0, 120.0] {
                for i in 0..(fs as usize) {
                    let lfo = (TAU * 5.0 * i as f64 / fs).sin();
                    let cycles = key_hz(key) * lfo.exp2() / fs;
                    let k = level(cycles).expect("under the band edge");
                    assert!(
                        level_harmonics(k) as f64 * cycles <= EDGE * (1.0 + 1e-12),
                        "{fs} Hz key {key}: level {k} at {cycles}"
                    );
                    assert!(
                        (k == 0) || (level_top(k - 1) < cycles),
                        "{fs} Hz key {key}: level {k} at {cycles} is not the lowest"
                    );
                }
            }
        }
        assert_eq!(level(-0.01), level(0.01));
        assert_eq!(level(EDGE * 1.001), None);
        assert_eq!(Wavetable::shared().read(5, 0.0, EDGE * 1.001, 0.3), 0.0);
    }

    #[test]
    fn the_pad_crossfade_is_the_two_waves_weighted_sum() {
        let table = Wavetable::shared();
        let family = 8;
        let waves = FAMILIES[family].1;
        let cycles = key_hz(57.0) / 48000.0;
        let level = level(cycles).expect("under the band edge");
        for place in [0.0, 1.0 / 6.0, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0] {
            let (mut error, mut expected) = (Vec::new(), Vec::new());
            for i in 0..1000 {
                let phase = f64::from(i) / 1000.0;
                let sum: f32 = (0..4)
                    .map(|j| {
                        let weight = (1.0 - (3.0 * place - j as f32).abs()).max(0.0);
                        weight * table.wave(waves[j], level, phase)
                    })
                    .sum();
                error.push(table.read(family, place, cycles, phase) - sum);
                expected.push(sum);
            }
            let error_db = rms_db(&error) - rms_db(&expected);
            assert!(error_db < -100.0, "place {place}: {error_db:.1} dB");
        }
    }

    #[test]
    fn every_wave_peaks_at_1_and_the_sine_starts_at_0() {
        let table = Wavetable::shared();
        for wave in 1..WAVES {
            let (start, size) = table.levels[0];
            let peak = table.waves[wave][start..start + size]
                .iter()
                .fold(0.0_f32, |peak, x| peak.max(x.abs()));
            assert!((peak - 1.0).abs() < 1e-6, "wave {wave}: {peak}");
        }
        assert!(table.wave(1, 0, 0.0).abs() < 1e-4);
        assert!((table.wave(1, 0, 0.25) - 1.0).abs() < 1e-4);
    }
}
