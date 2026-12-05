use crate::{Interpolator, Kernel, fixed_point, written_buffer};
use std::cmp::Ordering;
use std::f64::consts::TAU;

const LANES: usize = 16;
const FRAME: f64 = 4294967296.0;
const DECIMATION: usize = 4;
/// The bank's top read ratio, `2^(61/24)`; a larger ratio clamps to it.
const MAX_RATIO: f64 = 5.82;
/// The source rate the search's buffers are sized for; a faster source searches ±1920 frames.
const MAX_SOURCE_FS: f64 = 192000.0;

/// How a grain's lag is searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Search {
    /// Every lag of the range.
    Full,
    /// Every fourth lag on the sum decimated by 4, then the nine lags around the best.
    Decimated,
}

/// The time stretch by waveform-similarity overlap-add (Verhelst and Roelands 1993, "An
/// Overlap-Add Technique Based on Waveform Similarity (WSOLA) for High Quality Time-Scale
/// Modification of Speech", ICASSP 1993), each grain resampled for its pitch (Moulines and
/// Laroche 1995, "Non-parametric techniques for pitch-scale and time-scale modification of
/// speech", Speech Communication 16): grains of 40 ms under a periodic Hann window every 20 ms,
/// each starting within 10 ms of the target where it best continues the last.
#[derive(Debug)]
pub struct Stretch {
    search: Search,
    hop: usize,
    // The window's rising half; its falling half is `1 - rising`, so two halves sum to 1.
    rising: Vec<f32>,
    current: Option<Grain>,
    previous: Option<Grain>,
    elapsed: usize,
    interpolator: &'static Interpolator,
    candidates: Vec<f32>,
    reference: Vec<f32>,
    coarse_candidates: Vec<f32>,
    coarse_reference: Vec<f32>,
}

#[derive(Clone, Copy, Debug)]
struct Grain {
    position: u64,
    increment: u64,
    kernel: &'static Kernel,
}

impl Stretch {
    /// Takes the shared kernel bank and its buffers, so call it off the audio thread.
    pub fn new(fs: f64, search: Search) -> Self {
        let hop = (0.020 * fs).round() as usize;
        let rising = (0..hop)
            .map(|n| (0.5 - 0.5 * (TAU * n as f64 / (2 * hop) as f64).cos()) as f32)
            .collect();
        let overlap = (MAX_RATIO * hop as f64).ceil() as usize;
        let lags = 2 * max_delta(MAX_SOURCE_FS) + 1;
        Self {
            search,
            hop,
            rising,
            current: None,
            previous: None,
            elapsed: 0,
            interpolator: Interpolator::shared(),
            candidates: written_buffer(lags + overlap),
            reference: written_buffer(overlap),
            coarse_candidates: written_buffer((lags + overlap) / DECIMATION + 1),
            coarse_reference: written_buffer(overlap / DECIMATION + 1),
        }
    }

    /// Ends the read: the next sample starts a new one at its target.
    pub fn stop(&mut self) {
        self.current = None;
        self.previous = None;
    }

    /// The next output sample of the source `left`, `right` (one slice twice for a mono source)
    /// of rate `source_fs`, read towards source frame `target` at `ratio` source frames a sample.
    /// A read starts at its target with its first grain's rising half flat, so the source starts
    /// as it begins; samples outside the source read as 0.
    pub fn tick<S: Copy + Into<f32>>(
        &mut self,
        left: &[S],
        right: &[S],
        source_fs: f64,
        target: f64,
        ratio: f64,
    ) -> (f32, f32) {
        let target = target.max(0.0);
        let ratio = ratio.clamp(0.0, MAX_RATIO);
        match self.current {
            None => {
                self.current = Some(self.grain(fixed_point(target), ratio));
                self.elapsed = 0;
            }
            Some(current) if self.elapsed == self.hop => {
                let natural = current.position;
                let start = if (natural as f64 / FRAME - target).abs() <= 1.0 {
                    natural
                } else {
                    let delta = max_delta(source_fs.min(MAX_SOURCE_FS)) as f64;
                    let overlap = ((ratio * self.hop as f64).round() as usize).max(1);
                    self.search_start(left, right, natural, target, delta, overlap)
                };
                self.previous = Some(current);
                self.current = Some(self.grain(start, ratio));
                self.elapsed = 0;
            }
            Some(_) => {}
        }
        let rise = if self.previous.is_some() {
            self.rising[self.elapsed]
        } else {
            1.0
        };
        let mut out = (0.0, 0.0);
        for (grain, weight) in [(&mut self.current, rise), (&mut self.previous, 1.0 - rise)] {
            if let Some(grain) = grain {
                out.0 += weight * grain.kernel.read(left, grain.position);
                out.1 += weight * grain.kernel.read(right, grain.position);
                grain.position += grain.increment;
            }
        }
        self.elapsed += 1;
        out
    }

    fn grain(&self, position: u64, ratio: f64) -> Grain {
        Grain {
            position,
            increment: fixed_point(ratio),
            kernel: self.interpolator.kernel(ratio),
        }
    }

    /// The start within `delta` frames of `target`, a whole number of frames from the natural
    /// continuation, whose `overlap` frames of the left and right sum differ least from the
    /// continuation's in squares; a tie takes the start nearest the target.
    fn search_start<S: Copy + Into<f32>>(
        &mut self,
        left: &[S],
        right: &[S],
        natural: u64,
        target: f64,
        delta: f64,
        overlap: usize,
    ) -> u64 {
        let fraction = f64::from(natural as u32) / FRAME;
        let lowest = (target - delta - fraction).ceil().max(0.0) as usize;
        let highest = (target + delta - fraction).floor() as usize;
        let lags = highest - lowest + 1;
        let candidates = &mut self.candidates[..lags + overlap];
        let reference = &mut self.reference[..overlap];
        fill_sum(candidates, left, right, lowest);
        fill_sum(reference, left, right, (natural >> 32) as usize);
        let distance = |lag: usize| ((lowest + lag) as f64 + fraction - target).abs();
        let lag = match self.search {
            Search::Full => best_lag(candidates, reference, 0..lags, distance),
            Search::Decimated => {
                let coarse_len = (lags + overlap).div_ceil(DECIMATION);
                let coarse_candidates =
                    decimate(candidates, &mut self.coarse_candidates[..coarse_len]);
                let coarse_reference = decimate(
                    reference,
                    &mut self.coarse_reference[..overlap / DECIMATION],
                );
                let coarse = best_lag(
                    coarse_candidates,
                    coarse_reference,
                    0..lags.div_ceil(DECIMATION),
                    |q| distance(q * DECIMATION),
                ) * DECIMATION;
                let refined =
                    coarse.saturating_sub(DECIMATION)..(coarse + DECIMATION + 1).min(lags);
                best_lag(candidates, reference, refined, distance)
            }
        };
        (((lowest + lag) as u64) << 32) | u64::from(natural as u32)
    }
}

/// `round(0.010 s)` frames, the search's reach either side of the target.
fn max_delta(source_fs: f64) -> usize {
    (0.010 * source_fs).round() as usize
}

/// `buffer[i]` is the source's left plus right at frame `start + i`, 0 outside it.
fn fill_sum<S: Copy + Into<f32>>(buffer: &mut [f32], left: &[S], right: &[S], start: usize) {
    for (frame, sum) in (start..).zip(buffer.iter_mut()) {
        *sum = match (left.get(frame), right.get(frame)) {
            (Some(&l), Some(&r)) => l.into() + r.into(),
            _ => 0.0,
        };
    }
}

/// Fills `coarse` with the sums of `signal`'s consecutive groups of 4 and returns it.
fn decimate<'a>(signal: &[f32], coarse: &'a mut [f32]) -> &'a [f32] {
    for (sum, group) in coarse.iter_mut().zip(signal.chunks(DECIMATION)) {
        *sum = group.iter().sum();
    }
    coarse
}

/// The lag in `lags` whose window of `candidates` has the least squared difference from
/// `reference`; a tie takes the smallest `distance`. Least squares rather than the normalised
/// correlation: against a silent reference every correlation is 0, and the tie repeated clicks.
fn best_lag(
    candidates: &[f32],
    reference: &[f32],
    lags: std::ops::Range<usize>,
    distance: impl Fn(usize) -> f64,
) -> usize {
    let len = reference.len();
    let mut energy = dot(
        &candidates[lags.start..lags.start + len],
        &candidates[lags.start..lags.start + len],
    );
    let mut best = (f64::NEG_INFINITY, f64::INFINITY, lags.start);
    for lag in lags {
        let window = &candidates[lag..lag + len];
        // The reference's energy less the squared difference.
        let score = 2.0 * dot(window, reference) - energy;
        let nearness = distance(lag);
        let better = match score.total_cmp(&best.0) {
            Ordering::Greater => true,
            Ordering::Equal => nearness < best.1,
            Ordering::Less => false,
        };
        if better {
            best = (score, nearness, lag);
        }
        let leaving = f64::from(candidates[lag]);
        let entering = candidates.get(lag + len).map_or(0.0, |&x| f64::from(x));
        energy += entering * entering - leaving * leaving;
    }
    best.2
}

/// The dot product in sixteen `f32` lanes summed into `f64`, which vectorises.
fn dot(a: &[f32], b: &[f32]) -> f64 {
    let (a_chunks, a_rest) = a.as_chunks::<LANES>();
    let (b_chunks, b_rest) = b.as_chunks::<LANES>();
    let mut lanes = [0.0_f32; LANES];
    for (a, b) in a_chunks.iter().zip(b_chunks) {
        for ((lane, &x), &y) in lanes.iter_mut().zip(a).zip(b) {
            *lane += x * y;
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(&x, &y)| x * y).sum();
    lanes.iter().map(|&lane| f64::from(lane)).sum::<f64>() + f64::from(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{LEFT_SEED, RATES, RIGHT_SEED, noise, period_frequency, rms_db, sine};

    struct Render {
        left: Vec<f32>,
        right: Vec<f32>,
        // Each grain's start and its target, in source frames.
        grains: Vec<(f64, f64)>,
    }

    fn render(
        stretch: &mut Stretch,
        source: (&[f32], &[f32]),
        source_fs: f64,
        len: usize,
        target: impl Fn(usize) -> f64,
        ratio: f64,
    ) -> Render {
        let mut render = Render {
            left: Vec::new(),
            right: Vec::new(),
            grains: Vec::new(),
        };
        for t in 0..len {
            let (left, right) = stretch.tick(source.0, source.1, source_fs, target(t), ratio);
            render.left.push(left);
            render.right.push(right);
            if stretch.elapsed == 1 {
                let grain = stretch.current.unwrap();
                let start = (grain.position - grain.increment) as f64 / FRAME;
                render.grains.push((start, target(t)));
            }
        }
        render
    }

    fn assert_grains_within_delta(render: &Render, source_fs: f64, case: &str) {
        let delta = max_delta(source_fs) as f64;
        for &(start, target) in &render.grains {
            assert!(
                (start - target).abs() <= delta + 1e-9,
                "{case}: grain at {start} for {target}"
            );
        }
    }

    // One click every 0.125 s from frame 1000, and their frames.
    fn click_train(fs: f64, len: usize) -> (Vec<f32>, Vec<usize>) {
        let clicks: Vec<usize> = (1000..len).step_by((0.125 * fs) as usize).collect();
        let mut signal = vec![0.0; len];
        for &click in &clicks {
            signal[click] = 1.0;
        }
        (signal, clicks)
    }

    #[test]
    fn a_source_at_its_own_tempo_reads_straight() {
        let cases = RATES.iter().map(|&fs| (fs, fs)).chain([(44100.0, 48000.0)]);
        for (fs, source_fs) in cases {
            let len = (2.0 * source_fs) as usize;
            let left = noise(LEFT_SEED, len, 0.5);
            let right = noise(RIGHT_SEED, len, 0.5);
            let ratio = source_fs / fs;
            let mut stretch = Stretch::new(fs, Search::Full);
            let out_len = (1.5 * fs) as usize;
            let start = 1000.25;
            let render = render(
                &mut stretch,
                (&left, &right),
                source_fs,
                out_len,
                |t| start + ratio * t as f64,
                ratio,
            );
            let kernel = Interpolator::shared().kernel(ratio);
            for (channel, source) in [(&render.left, &left), (&render.right, &right)] {
                let expected: Vec<f32> = (0..out_len as u64)
                    .map(|t| kernel.read(source, fixed_point(start) + t * fixed_point(ratio)))
                    .collect();
                let error: Vec<f32> = channel.iter().zip(&expected).map(|(a, b)| a - b).collect();
                let error_db = rms_db(&error) - rms_db(&expected);
                assert!(
                    error_db < -120.0,
                    "{source_fs} Hz at {fs} Hz: {error_db} dB"
                );
            }
        }
    }

    #[test]
    fn a_stretched_sine_keeps_its_frequency_and_level() {
        for fs in RATES {
            let source = sine(1000.0, fs, (2.6 * fs) as usize, 0.5);
            for stretch_factor in [0.5, 0.8, 1.25, 2.0] {
                let mut stretch = Stretch::new(fs, Search::Full);
                let render = render(
                    &mut stretch,
                    (&source, &source),
                    fs,
                    fs as usize,
                    |t| 1000.0 + stretch_factor * t as f64,
                    1.0,
                );
                let case = format!("{stretch_factor} at {fs} Hz");
                assert_grains_within_delta(&render, fs, &case);
                assert_eq!(render.left, render.right, "{case}");
                let settled = &render.left[2 * stretch.hop..];
                let frequency = period_frequency(settled, fs).unwrap();
                let cents = 1200.0 * (frequency / 1000.0).log2();
                assert!(cents.abs() < 1.0, "{case}: {cents} cents");
                let level_db = rms_db(settled) - rms_db(&source);
                assert!(level_db.abs() < 0.1, "{case}: {level_db} dB");
            }
        }
    }

    #[test]
    fn a_stretched_click_train_keeps_its_clicks_in_place_without_copies() {
        for fs in RATES {
            let (source, clicks) = click_train(fs, (3.0 * fs) as usize);
            for stretch_factor in [0.8, 1.25] {
                let mut stretch = Stretch::new(fs, Search::Full);
                let out_len = (2.0 * fs) as usize;
                let render = render(
                    &mut stretch,
                    (&source, &source),
                    fs,
                    out_len,
                    |t| stretch_factor * t as f64,
                    1.0,
                );
                let case = format!("{stretch_factor} at {fs} Hz");
                assert_grains_within_delta(&render, fs, &case);
                let out = &render.left;
                let reach = (0.010 * fs) as usize;
                let mut places = Vec::new();
                for &click in &clicks {
                    let place = (click as f64 / stretch_factor).round() as usize;
                    if place + reach >= out_len {
                        break;
                    }
                    let window = place.saturating_sub(reach)..place + reach;
                    let peak = window
                        .clone()
                        .max_by(|&a, &b| out[a].abs().total_cmp(&out[b].abs()))
                        .unwrap();
                    assert!(
                        out[peak].abs() > 0.5,
                        "{case}: click {click} missing at {place}"
                    );
                    places.push(peak);
                }
                // The kernel's own taps lie within 16 samples of a click.
                for (t, &x) in out.iter().enumerate() {
                    let nearest = places.iter().min_by_key(|&&p| p.abs_diff(t)).unwrap();
                    assert!(
                        (nearest.abs_diff(t) <= 16) || (x.abs() < 0.1 * out[*nearest].abs()),
                        "{case}: {x} at {t}, the click at {nearest}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_decimated_search_picks_the_full_searchs_lag_on_a_click_train() {
        for fs in RATES {
            let (source, _) = click_train(fs, (3.0 * fs) as usize);
            for stretch_factor in [0.8, 1.25] {
                let grains = [Search::Full, Search::Decimated].map(|search| {
                    let mut stretch = Stretch::new(fs, search);
                    render(
                        &mut stretch,
                        (&source, &source),
                        fs,
                        (2.0 * fs) as usize,
                        |t| stretch_factor * t as f64,
                        1.0,
                    )
                    .grains
                });
                assert_eq!(grains[0], grains[1], "{stretch_factor} at {fs} Hz");
            }
        }
    }

    #[test]
    fn a_read_starts_at_the_sources_level() {
        let source = vec![1.0_f32; 4000];
        let mut stretch = Stretch::new(48000.0, Search::Full);
        let (left, right) = stretch.tick(&source, &source, 48000.0, 1000.0, 1.0);
        assert!((left - 1.0).abs() < 1e-3, "{left}");
        assert_eq!(left, right);
    }
}
