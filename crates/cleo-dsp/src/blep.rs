use std::cmp::Ordering;
use std::f64::consts::{PI, TAU};

use crate::interpolator::bessel_i0;

const TAPS: usize = 24;
const PHASES: usize = 128;
const BETA: f64 = 9.0;
// The grid the residuals are integrated on, in points a sample; a multiple of PHASES.
const GRAIN: usize = 1024;
const BUFFER: usize = 64;

/// The output's lag behind the naive waveform, in samples.
pub const LATENCY: usize = TAPS / 2;

/// The sinc's cutoff, the band edge of every band-limited wave, as a fraction of the Nyquist
/// frequency.
pub const BAND_EDGE: f64 = 0.85;

/// The residuals of a band-limited step (Stilson and Smith 1996, "Alias-Free Digital Synthesis of
/// Classic Analog Waveforms"), of a band-limited ramp (Välimäki and Huovilainen 2007,
/// "Antialiasing Oscillators in Subtractive Synthesis") and of a band-limited parabola: a
/// linear-phase Kaiser-windowed sinc's running sum less the unit step, its integral and that
/// one's integral, tabulated at 128 phases of 24 taps and read linearly between them. Built once
/// and shared by every voice.
#[derive(Debug)]
pub struct BlepTable {
    // PHASES + 1 rows of TAPS, so the phase after the last is at hand.
    step: Vec<f32>,
    ramp: Vec<f32>,
    parabola: Vec<f32>,
}

impl Default for BlepTable {
    fn default() -> Self {
        Self::new()
    }
}

impl BlepTable {
    pub fn new() -> Self {
        let half = (TAPS / 2) as f64;
        let points = TAPS * GRAIN + 1;
        let t = |k: usize| k as f64 / GRAIN as f64 - half;
        let kernel: Vec<f64> = (0..points)
            .map(|k| {
                let x = PI * BAND_EDGE * t(k);
                let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                let window = bessel_i0(BETA * (1.0 - (t(k) / half).powi(2)).max(0.0).sqrt());
                BAND_EDGE * sinc * window
            })
            .collect();
        // Both integrals by the trapezoid, the unit step's value at 0 its midpoint, so the ramp's
        // residual ends at 0.
        let mut step = vec![0.0; points];
        for k in 1..points {
            step[k] = step[k - 1] + f64::midpoint(kernel[k - 1], kernel[k]);
        }
        let total = step[points - 1];
        for s in &mut step {
            *s /= total;
        }
        let middle = points / 2;
        let unit = |k: usize| match k.cmp(&middle) {
            Ordering::Less => 0.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 1.0,
        };
        let mut ramp = vec![0.0; points];
        for k in 1..points {
            let residuals = step[k - 1] - unit(k - 1) + step[k] - unit(k);
            ramp[k] = ramp[k - 1] + residuals / 2.0 / GRAIN as f64;
        }
        // The parabola's residual tends to half the kernel's second moment (0.0011) past the
        // kernel; less that times the band-limited step it ends at 0, leaving the parabola a
        // band-limited offset instead of a step at the kernel's end.
        let mut parabola = vec![0.0; points];
        for k in 1..points {
            parabola[k] = parabola[k - 1] + f64::midpoint(ramp[k - 1], ramp[k]) / GRAIN as f64;
        }
        let tail = parabola[points - 1];
        for (p, s) in parabola.iter_mut().zip(&step) {
            *p -= tail * s;
        }
        // Tap i of row p is the sample i - 12 + p / 128 after the edge: the taps from 12 on
        // have taken the unit step, so each tap's residual is continuous over its phases.
        let rows = |value: &dyn Fn(usize, usize) -> f64| -> Vec<f32> {
            (0..=PHASES)
                .flat_map(|p| {
                    (0..TAPS).map(move |i| value(i * GRAIN + p * (GRAIN / PHASES), i) as f32)
                })
                .collect()
        };
        Self {
            step: rows(&|k, i| step[k] - if i < TAPS / 2 { 0.0 } else { 1.0 }),
            ramp: rows(&|k, _| ramp[k]),
            parabola: rows(&|k, _| parabola[k]),
        }
    }
}

/// The sum of the residuals of a waveform's edges, added to its naive samples `LATENCY` samples
/// late. Edges may lie closer than the kernel: their residuals add.
#[derive(Clone, Debug)]
pub struct BlepEdges {
    // The window from `output` holds the samples from LATENCY before the current one to
    // LATENCY - 1 after it.
    buffer: [f32; BUFFER],
    output: usize,
}

impl Default for BlepEdges {
    fn default() -> Self {
        Self::new()
    }
}

impl BlepEdges {
    pub const fn new() -> Self {
        Self {
            buffer: [0.0; BUFFER],
            output: 0,
        }
    }

    /// An edge `before` samples (0 to 1) before the current sample: the waveform jumps by `jump`
    /// and its slope, a sample, changes by `slope`. The current naive sample is the one after it.
    pub fn add(&mut self, table: &BlepTable, before: f64, jump: f32, slope: f32) {
        let x = before * PHASES as f64;
        let row = (x as usize).min(PHASES - 1);
        let blend = (x - row as f64) as f32;
        let (step, step_next) = table.step[row * TAPS..(row + 2) * TAPS].split_at(TAPS);
        let (ramp, ramp_next) = table.ramp[row * TAPS..(row + 2) * TAPS].split_at(TAPS);
        for ((((y, &s0), &s1), &r0), &r1) in self.buffer[self.output..self.output + TAPS]
            .iter_mut()
            .zip(step)
            .zip(step_next)
            .zip(ramp)
            .zip(ramp_next)
        {
            *y += jump * (s0 + blend * (s1 - s0)) + slope * (r0 + blend * (r1 - r0));
        }
    }

    /// An edge as [`add`](Self::add)'s where the second derivative, a sample squared, changes by
    /// `curve`: the residual that leaves a curved rise band-limited where a ramp's would not.
    pub fn add_curve(&mut self, table: &BlepTable, before: f64, curve: f32) {
        let x = before * PHASES as f64;
        let row = (x as usize).min(PHASES - 1);
        let blend = (x - row as f64) as f32;
        let (now, next) = table.parabola[row * TAPS..(row + 2) * TAPS].split_at(TAPS);
        for ((y, &p0), &p1) in self.buffer[self.output..self.output + TAPS]
            .iter_mut()
            .zip(now)
            .zip(next)
        {
            *y += curve * (p0 + blend * (p1 - p0));
        }
    }

    /// Takes the current naive sample, after its edges; gives the sample `LATENCY` before it.
    pub fn push(&mut self, naive: f32) -> f32 {
        self.buffer[self.output + LATENCY] += naive;
        let y = self.buffer[self.output];
        self.output += 1;
        if self.output + TAPS > BUFFER {
            self.buffer.copy_within(self.output.., 0);
            self.buffer[BUFFER - self.output..].fill(0.0);
            self.output = 0;
        }
        y
    }
}

/// A naive waveform of the phase, from -1 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wave {
    Saw,
    /// High for the first `width` (0 to 1) of the period.
    Pulse(f64),
    /// Rising from -1 at the start of the period to 1 at its half.
    Triangle,
    /// `−cos 2πφ`: its only edges are a restart's.
    Sine,
}

// An edge at `phase`: the jump, the change of slope a sample, the phase after it.
struct Edge {
    phase: f64,
    jump: f32,
    slope: f32,
    next_phase: f64,
}

impl Wave {
    fn level(self, phase: f64) -> f32 {
        let level = match self {
            Self::Saw => 2.0 * phase - 1.0,
            Self::Pulse(width) => {
                if phase < width {
                    1.0
                } else {
                    -1.0
                }
            }
            Self::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            Self::Sine => -(TAU * phase).cos(),
        };
        level as f32
    }

    fn slope(self, phase: f64, increment: f64) -> f32 {
        let slope = match self {
            Self::Saw => 2.0 * increment,
            Self::Pulse(_) => 0.0,
            Self::Triangle if phase < 0.5 => 4.0 * increment,
            Self::Triangle => -4.0 * increment,
            Self::Sine => TAU * (TAU * phase).sin() * increment,
        };
        slope as f32
    }

    /// The second derivative a sample squared: the sine's only.
    fn curvature(self, phase: f64, increment: f64) -> f32 {
        match self {
            Self::Sine => (TAU * TAU * (TAU * phase).cos() * increment * increment) as f32,
            Self::Saw | Self::Pulse(_) | Self::Triangle => 0.0,
        }
    }

    fn next_edge(self, phase: f64, increment: f64) -> Edge {
        let wrap = |jump: f32, slope: f64| Edge {
            phase: 1.0,
            jump,
            slope: slope as f32,
            next_phase: 0.0,
        };
        match self {
            Self::Saw => wrap(-2.0, 0.0),
            Self::Pulse(width) if (phase < width) && (width < 1.0) => Edge {
                phase: width,
                jump: -2.0,
                slope: 0.0,
                next_phase: width,
            },
            Self::Pulse(width) => wrap(
                if (width > 0.0) && (width < 1.0) {
                    2.0
                } else {
                    0.0
                },
                0.0,
            ),
            Self::Triangle if phase < 0.5 => Edge {
                phase: 0.5,
                jump: 0.0,
                slope: (-8.0 * increment) as f32,
                next_phase: 0.5,
            },
            Self::Triangle => wrap(0.0, 8.0 * increment),
            Self::Sine => wrap(0.0, 0.0),
        }
    }
}

/// The band-limited oscillator: a naive waveform of an `f64` phase plus, at each edge, the band
/// limited residuals at its sub-sample time (`BlepEdges`); hard sync (Brandt 2001, "Hard Sync
/// Without Aliasing") restarts the phase at the master's wrap. Its output lags by `LATENCY`.
#[derive(Clone, Debug, Default)]
pub struct Blep {
    phase: f64,
    wrap: Option<f64>,
    edges: BlepEdges,
}

impl Blep {
    pub const fn new() -> Self {
        Self {
            phase: 0.0,
            wrap: None,
            edges: BlepEdges::new(),
        }
    }

    /// Starts at `phase`, 0 to 1, rather than at the period's start.
    pub const fn at_phase(phase: f64) -> Self {
        Self {
            phase,
            ..Self::new()
        }
    }

    /// The next sample. `increment` is the frequency over the rate for this sample, 0 to 0.5; the
    /// edges within it are solved from the phase before and after. `sync` restarts the phase that
    /// many samples (0 to 1) before this one: a master's `wrap()`.
    pub fn tick(
        &mut self,
        table: &BlepTable,
        increment: f64,
        wave: Wave,
        sync: Option<f64>,
    ) -> f32 {
        self.wrap = None;
        let mut elapsed = 0.0;
        let mut sync_at = sync.map(|before| 1.0 - before);
        loop {
            let edge = wave.next_edge(self.phase, increment);
            // Compared by phase, so rounding neither loses an edge at the sample's end nor puts
            // a restart at an edge's time after it.
            if let Some(at) = sync_at {
                let restart = self.phase + increment * (at - elapsed);
                if restart < edge.phase {
                    let jump = wave.level(0.0) - wave.level(restart);
                    let slope = wave.slope(0.0, increment) - wave.slope(restart, increment);
                    self.edges.add(table, 1.0 - at, jump, slope);
                    let curve = wave.curvature(0.0, increment) - wave.curvature(restart, increment);
                    if curve != 0.0 {
                        self.edges.add_curve(table, 1.0 - at, curve);
                    }
                    self.phase = 0.0;
                    elapsed = at;
                    sync_at = None;
                    continue;
                }
            }
            let end = self.phase + increment * (1.0 - elapsed);
            if end < edge.phase {
                self.phase = end;
                break;
            }
            let edge_at = (elapsed + (edge.phase - self.phase) / increment).min(1.0);
            self.edges.add(table, 1.0 - edge_at, edge.jump, edge.slope);
            self.phase = edge.next_phase;
            elapsed = edge_at;
            if edge.next_phase == 0.0 {
                self.wrap = Some(1.0 - edge_at);
            }
        }
        self.edges.push(wave.level(self.phase))
    }

    /// How many samples (0 to 1) before the last sample the phase wrapped within it, for a
    /// synced oscillator's `sync`.
    pub fn wrap(&self) -> Option<f64> {
        self.wrap
    }

    /// The phase, 0 to 1, at the last sample's end; the output lags it by `LATENCY`.
    pub fn phase(&self) -> f64 {
        self.phase
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{RATES, alias_db};

    const SETTLE: usize = 4096;
    const LEN: usize = 1 << 16;

    fn key_hz(key: u8) -> f64 {
        440.0 * ((f64::from(key) - 69.0) / 12.0).exp2()
    }

    fn render(len: usize, mut tick: impl FnMut(usize) -> f32) -> Vec<f32> {
        (0..SETTLE + len).map(&mut tick).skip(SETTLE).collect()
    }

    #[test]
    fn residuals_vanish_at_the_kernels_ends() {
        let table = BlepTable::new();
        // Row 0's first tap and the last row's last are 12 samples before and after the edge.
        let last = (PHASES + 1) * TAPS - 1;
        for residual in [
            table.step[0],
            table.ramp[0],
            table.parabola[0],
            table.step[last],
            table.ramp[last],
            table.parabola[last],
        ] {
            assert!(residual.abs() < 1e-6, "{residual}");
        }
    }

    #[test]
    fn an_edge_at_a_samples_end_is_the_next_samples_start() {
        let table = BlepTable::new();
        let mut at_end = BlepEdges::new();
        let mut at_start = BlepEdges::new();
        // A unit step and a unit ramp from sample 20, the naive waveform's first sample after
        // them 21 for the edge just before it, 20 for the edge on it.
        let naive = |n: usize, first: usize| {
            if n < first {
                0.0
            } else {
                1.0 + (n - 20) as f32
            }
        };
        for n in 0..40 {
            if n == 20 {
                at_start.add(&table, 0.0, 1.0, 1.0);
            }
            if n == 21 {
                at_end.add(&table, 1.0 - 1e-9, 1.0, 1.0);
            }
            let (a, b) = (at_end.push(naive(n, 21)), at_start.push(naive(n, 20)));
            assert!((a - b).abs() < 1e-5, "sample {n}: {a} and {b}");
        }
    }

    #[test]
    fn waves_stay_band_limited_to_c8() {
        let table = BlepTable::new();
        for fs in RATES {
            for wave in [
                Wave::Saw,
                Wave::Pulse(0.5),
                Wave::Pulse(0.1),
                Wave::Triangle,
                Wave::Sine,
            ] {
                for key in (36..=108).step_by(12) {
                    let increment = key_hz(key) / fs;
                    let mut blep = Blep::new();
                    let y = render(LEN, |_| blep.tick(&table, increment, wave, None));
                    let alias = alias_db(&y, key_hz(key), fs);
                    assert!(
                        alias < -80.0,
                        "{wave:?} key {key} at {fs} Hz: {alias:.1} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn a_curvature_change_stays_band_limited() {
        // `p (p − ½)(p − 1)` of the phase: its value and slope go on over the wrap, its second
        // derivative falls from 3 to −3, so only the parabola's residual band-limits it.
        let table = BlepTable::new();
        let cubic = |p: f64| (p * (p - 0.5) * (p - 1.0)) as f32;
        for key in (60..=108).step_by(12) {
            let increment = key_hz(key) / 44100.0;
            let (mut phase, mut edges) = (0.0, BlepEdges::new());
            let y = render(LEN, |_| {
                phase += increment;
                if phase >= 1.0 {
                    phase -= 1.0;
                    let curve = -6.0 * increment * increment;
                    edges.add_curve(&table, phase / increment, curve as f32);
                }
                edges.push(cubic(phase))
            });
            let alias = alias_db(&y, key_hz(key), 44100.0);
            assert!(alias < -100.0, "key {key}: {alias:.1} dB");
        }
    }

    #[test]
    fn edges_on_sample_times_are_kept() {
        let table = BlepTable::new();
        // An increment of 1/64 is exact, so the phase lands on 0.25 and on 1 at samples.
        let mut blep = Blep::new();
        let y = render(LEN, |_| {
            blep.tick(&table, 1.0 / 64.0, Wave::Pulse(0.25), None)
        });
        let mean = y.iter().map(|&x| f64::from(x)).sum::<f64>() / y.len() as f64;
        assert!((mean + 0.5).abs() < 1e-6, "mean {mean}");
    }

    #[test]
    fn a_narrow_pulse_keeps_its_width() {
        let table = BlepTable::new();
        for fs in RATES {
            for width in [0.02, 0.1] {
                let increment = key_hz(108) / fs;
                let mut blep = Blep::new();
                let y = render(LEN, |_| {
                    blep.tick(&table, increment, Wave::Pulse(width), None)
                });
                let mean = y.iter().map(|&x| f64::from(x)).sum::<f64>() / y.len() as f64;
                assert!(
                    (mean - (2.0 * width - 1.0)).abs() < 1e-3,
                    "{width} at {fs} Hz: mean {mean}"
                );
                let alias = alias_db(&y, key_hz(108), fs);
                assert!(alias < -80.0, "{width} at {fs} Hz: {alias:.1} dB");
            }
        }
    }

    #[test]
    fn hard_sync_stays_band_limited() {
        let table = BlepTable::new();
        for fs in RATES {
            for wave in [Wave::Saw, Wave::Pulse(0.3), Wave::Triangle, Wave::Sine] {
                // a synced sine's third and higher derivatives jump too, uncorrected: up to C6
                let keys: &[u8] = if wave == Wave::Sine {
                    &[60, 84]
                } else {
                    &[60, 84, 108]
                };
                for &key in keys {
                    let increment = key_hz(key) / fs;
                    let (mut master, mut slave) = (Blep::new(), Blep::new());
                    let y = render(LEN, |_| {
                        master.tick(&table, increment, Wave::Saw, None);
                        slave.tick(&table, 1.73 * increment, wave, master.wrap())
                    });
                    let alias = alias_db(&y, key_hz(key), fs);
                    assert!(
                        alias < -80.0,
                        "{wave:?} key {key} at {fs} Hz: {alias:.1} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn a_restart_on_an_edge_jumps_from_the_edges_level() {
        let table = BlepTable::new();
        // At 3/128 a sample the phase reaches 1.5, the pulse's fall, at every 64th sample.
        let render = |before: f64| -> Vec<f32> {
            let mut blep = Blep::new();
            (1..=640)
                .map(|n| {
                    let sync = (n % 64 == 0).then_some(before);
                    blep.tick(&table, 3.0 / 128.0, Wave::Pulse(0.5), sync)
                })
                .collect()
        };
        for (n, (on, just_before)) in render(0.0).into_iter().zip(render(1e-9)).enumerate() {
            assert!(
                (on - just_before).abs() < 1e-5,
                "sample {n}: {on} and {just_before}"
            );
        }
    }

    #[test]
    fn frequency_modulated_edges_stay_band_limited() {
        let table = BlepTable::new();
        for fs in RATES {
            for wave in [Wave::Saw, Wave::Pulse(0.5), Wave::Triangle] {
                for key in [60, 84] {
                    // Modulated at its own frequency, the waveform keeps its period. The phase
                    // is linear within a sample, so the edges' timing error grows with the
                    // modulation's depth and rate: 2 % at C6 reads -85 dB at 44100 Hz, edges
                    // timed by the last sample's increment -58 dB.
                    let f = key_hz(key);
                    let mut blep = Blep::new();
                    let y = render(LEN, |n| {
                        let increment =
                            f / fs * (1.0 + 0.02 * (2.0 * PI * f * n as f64 / fs).sin());
                        blep.tick(&table, increment, wave, None)
                    });
                    let alias = alias_db(&y, f, fs);
                    assert!(
                        alias < -80.0,
                        "{wave:?} key {key} at {fs} Hz: {alias:.1} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn output_lags_the_naive_waveform_by_the_latency() {
        let table = BlepTable::new();
        let mut blep = Blep::new();
        let y: Vec<f32> = (0..200)
            .map(|_| blep.tick(&table, 0.01, Wave::Saw, None))
            .collect();
        // The naive saw is -0.98 at sample 0 and rises 0.02 a sample, its wrap at 99 far ahead.
        for n in [LATENCY + 30, LATENCY + 60] {
            let naive = -0.98 + 0.02 * (n - LATENCY) as f32;
            assert!(
                (y[n] - naive).abs() < 1e-5,
                "sample {n}: {} for {naive}",
                y[n]
            );
        }
    }
}
