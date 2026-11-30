//! Astolfo: a 16-voice wavetable synthesizer. Its oscillators read families of four waves, each
//! wave a list of harmonics played band-limited at any pitch.

use crate::astolfo_waves::{FAMILIES, MODELLED};
use crate::note_block::{NotePattern, NotePlayer, Play};
use crate::rodomonte::{CHUNK_S, attack_s, decay_tau_s, log_curve};
use crate::{PATTERNS, Pattern, State, exp_curve};
use cleo_dsp::{BAND_EDGE, Kernel, fixed_point};
use cleo_module::{Block, EventKind, Kind, Module, ModuleType, ParamDesc, Setup, Steps, Unit};
use realfft::RealFftPlanner;
use realfft::num_complex::Complex;
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

/// A control of positions 0–127 the module maps by a curve.
const fn curve(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 127.0,
        default,
        steps: Steps::Count(128),
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: true,
    }
}

/// A `curve` showing its value in `unit`.
const fn shown(
    id: &'static str,
    name: &'static str,
    default: f32,
    shown: fn(f32) -> f32,
    unit: Unit,
) -> ParamDesc {
    ParamDesc {
        unit: Some(unit),
        shown: Some(shown),
        ..curve(id, name, default)
    }
}

/// A switch the preset sets, without a lane.
const fn switch(
    id: &'static str,
    name: &'static str,
    labels: &'static [&'static str],
) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: (labels.len() - 1) as f32,
        default: 0.0,
        steps: Steps::Labels(labels),
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: false,
    }
}

/// A place on the wave pad, 0 to 1.
const fn pad(id: &'static str, name: &'static str) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default: 0.0,
        steps: Steps::Continuous,
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: true,
    }
}

/// `FAMILIES`' names in the catalogue.
const FAMILY_LABELS: [&str; FAMILIES.len()] = [
    "astolfo-family-noise",
    "astolfo-family-sines",
    "astolfo-family-saws",
    "astolfo-family-saw-octaves",
    "astolfo-family-pulses",
    "astolfo-family-organ",
    "astolfo-family-bells",
    "astolfo-family-registrations",
    "astolfo-family-strings-1",
    "astolfo-family-strings-2",
    "astolfo-family-strings-3",
    "astolfo-family-voices-1",
    "astolfo-family-voices-2",
    "astolfo-family-fm-1",
    "astolfo-family-fm-2",
    "astolfo-family-fm-3",
    "astolfo-family-fm-4",
    "astolfo-family-bass-1",
    "astolfo-family-bass-2",
];
const OFF_ON: [&str; 2] = ["astolfo-off", "astolfo-on"];
const MODES: [&str; 4] = [
    "astolfo-mode-low-pass",
    "astolfo-mode-band-pass",
    "astolfo-mode-high-pass",
    "astolfo-mode-notch",
];
const LFO_WAVES: [&str; 5] = [
    "astolfo-lfo-sine",
    "astolfo-lfo-square",
    "astolfo-lfo-falling",
    "astolfo-lfo-rising",
    "astolfo-lfo-random",
];
const LFO1_DESTINATIONS: [&str; 5] = [
    "astolfo-destination-cutoff",
    "astolfo-destination-volume",
    "astolfo-destination-osc2-pitch",
    "astolfo-destination-wave-x",
    "astolfo-destination-fm",
];
const LFO2_DESTINATIONS: [&str; 5] = [
    "astolfo-destination-both-pitches",
    "astolfo-destination-balance",
    "astolfo-destination-osc1-pitch",
    "astolfo-destination-wave-y",
    "astolfo-destination-lfo1-rate",
];

const fn family(id: &'static str, name: &'static str) -> ParamDesc {
    ParamDesc {
        default: 2.0,
        ..switch(id, name, &FAMILY_LABELS)
    }
}

pub(crate) static ASTOLFO: ModuleType = ModuleType {
    id: "astolfo",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        family("osc1-family", "astolfo-osc1-family"),
        shown(
            "osc1-coarse",
            "astolfo-osc1-coarse",
            64.0,
            coarse_semitones,
            Unit::Semitones,
        ),
        shown(
            "osc1-fine",
            "astolfo-osc1-fine",
            64.0,
            fine_cents,
            Unit::Cents,
        ),
        switch("osc1-sync", "astolfo-osc1-sync", &OFF_ON),
        family("osc2-family", "astolfo-osc2-family"),
        curve("osc2-fm", "astolfo-osc2-fm", 0.0),
        pad("pad-x", "astolfo-pad-x"),
        pad("pad-y", "astolfo-pad-y"),
        curve("balance", "astolfo-balance", 0.0),
        shown("cutoff", "astolfo-cutoff", 80.0, cutoff_hz, Unit::Hz),
        curve("resonance", "astolfo-resonance", 20.0),
        curve("envelope-amount", "astolfo-envelope-amount", 40.0),
        switch("keyboard", "astolfo-keyboard", &OFF_ON),
        switch("mode", "astolfo-mode", &MODES),
        shown("amp-attack", "astolfo-amp-attack", 0.0, attack_ms, Unit::Ms),
        shown("amp-decay", "astolfo-amp-decay", 64.0, decay_ms, Unit::Ms),
        shown(
            "amp-sustain",
            "astolfo-amp-sustain",
            100.0,
            sustain_percent,
            Unit::Percent,
        ),
        shown(
            "amp-release",
            "astolfo-amp-release",
            40.0,
            release_ms,
            Unit::Ms,
        ),
        shown(
            "filter-attack",
            "astolfo-filter-attack",
            0.0,
            attack_ms,
            Unit::Ms,
        ),
        shown(
            "filter-decay",
            "astolfo-filter-decay",
            50.0,
            decay_ms,
            Unit::Ms,
        ),
        shown(
            "filter-sustain",
            "astolfo-filter-sustain",
            30.0,
            sustain_percent,
            Unit::Percent,
        ),
        shown(
            "filter-release",
            "astolfo-filter-release",
            40.0,
            release_ms,
            Unit::Ms,
        ),
        shown("lfo1-rate", "astolfo-lfo1-rate", 64.0, lfo1_hz, Unit::Hz),
        curve("lfo1-amount", "astolfo-lfo1-amount", 0.0),
        switch("lfo1-wave", "astolfo-lfo1-wave", &LFO_WAVES),
        switch(
            "lfo1-destination",
            "astolfo-lfo1-destination",
            &LFO1_DESTINATIONS,
        ),
        shown("lfo2-rate", "astolfo-lfo2-rate", 64.0, lfo2_hz, Unit::Hz),
        curve("lfo2-amount", "astolfo-lfo2-amount", 0.0),
        switch("lfo2-wave", "astolfo-lfo2-wave", &LFO_WAVES),
        switch(
            "lfo2-destination",
            "astolfo-lfo2-destination",
            &LFO2_DESTINATIONS,
        ),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const PARAMS: usize = 30;

fn t(position: f32) -> f64 {
    f64::from(position) / 127.0
}

/// Oscillator 1's semitones at a coarse position, 0 at 64.
fn coarse_semitones(position: f32) -> f32 {
    (-24.0 + 48.0 * t(position)).floor() as f32
}

/// Oscillator 1's frequency factor `0.98 + 0.04 t` in cents.
fn fine_cents(position: f32) -> f32 {
    (1200.0 * (0.98 + 0.04 * t(position)).log2()) as f32
}

/// The heard cutoff without modulation: the analog `ω` warped as the original's filter at
/// 44100 Hz heard it.
fn cutoff_hz(position: f32) -> f32 {
    let omega = 628.0 + 554_176.94 * exp_curve(t(position), 4.26893);
    (44100.0 / PI * (omega / 88200.0).atan()) as f32
}

/// The rise a chunk at an attack position, 1 at positions 0 and 1.
fn attack_rise(position: f32) -> f64 {
    if position <= 1.0 {
        1.0
    } else {
        (-f64::from(position) / 8.0).exp2()
    }
}

/// From 0 to 0.9, at least the chunk the original's rise of 1 took.
fn attack_ms(position: f32) -> f32 {
    (1000.0 * attack_s(attack_rise(position)).max(CHUNK_S)) as f32
}

fn decay_tau(position: f32) -> f64 {
    decay_tau_s(log_curve(t(position), 0.9, 0.9999, 1.6778e7))
}

fn release_tau(position: f32) -> f64 {
    decay_tau_s(log_curve(t(position), 0.9, 0.9999, 1.0330e7))
}

fn decay_ms(position: f32) -> f32 {
    (1000.0 * decay_tau(position)) as f32
}

fn release_ms(position: f32) -> f32 {
    (1000.0 * release_tau(position)) as f32
}

fn sustain_percent(position: f32) -> f32 {
    (100.0 * exp_curve(t(position), 1.64941)) as f32
}

/// At rest: without LFO 2 on its rate, its factor is 4.0625.
fn lfo1_hz(position: f32) -> f32 {
    ((0.0125 + 4.9875 * exp_curve(t(position), 6.30725)) * 4.0625) as f32
}

fn lfo2_hz(position: f32) -> f32 {
    (0.05 + 19.95 * exp_curve(t(position), 7.02762)) as f32
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AstolfoState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for AstolfoState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| ASTOLFO.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for AstolfoState {
    fn module_type(&self) -> &'static ModuleType {
        &ASTOLFO
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, _setup: &Setup) -> Box<dyn Module> {
        Box::new(Astolfo {
            patterns: self.patterns.clone(),
            player: NotePlayer::new(),
        })
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Astolfo(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Astolfo(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Astolfo(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

// shortcut: it plays its patterns to no voice and sounds nothing, until its voices are written.
struct Astolfo {
    patterns: Vec<NotePattern>,
    player: NotePlayer,
}

impl Module for Astolfo {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut silent = |_: Play| {};
        for i in 0..block.events().len() {
            match block.events()[i].kind {
                EventKind::Step {
                    sixteenth,
                    sequence: false,
                    ..
                } => {
                    let pattern = &self.patterns[usize::from(self.player.playing())];
                    self.player.step(pattern, sixteenth, &mut silent);
                }
                EventKind::Pattern { index, since } => {
                    self.player.pattern(index, since, &mut silent);
                }
                EventKind::Chord(chord) => self.player.chord(chord),
                EventKind::Play | EventKind::Stop => self.player.end_all(&mut silent),
                EventKind::Midi(_) | EventKind::Param { .. } | EventKind::Step { .. } => {}
            }
        }
        for output in &mut block.outputs {
            output.fill(0.0);
        }
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.player.end_all(&mut |_| {});
    }
}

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

    fn param(id: &str) -> (usize, &'static ParamDesc) {
        (ASTOLFO.params.iter().enumerate())
            .find(|(_, desc)| desc.id == id)
            .unwrap_or_else(|| panic!("no parameter {id}"))
    }

    #[test]
    fn lfo2_lanes_are_rate_then_amount() {
        let ((rate, rate_desc), (amount, amount_desc)) = (param("lfo2-rate"), param("lfo2-amount"));
        assert!(rate < amount, "rate, then amount");
        assert_eq!(rate_desc.name, "astolfo-lfo2-rate");
        assert_eq!(amount_desc.name, "astolfo-lfo2-amount");
        assert!(
            rate_desc.automated && amount_desc.automated,
            "each has its lane"
        );
        assert_eq!(
            rate_desc.shown.map(|hz| hz(127.0)),
            Some(20.0),
            "the rate in Hz"
        );
        assert_eq!(amount_desc.unit, None, "the amount is a share");
    }

    #[test]
    fn filter_release_lane_is_named() {
        let (_, desc) = param("filter-release");
        assert_eq!(desc.name, "astolfo-filter-release");
        assert!(desc.automated);
    }

    #[test]
    fn upper_envelope_row_drives_the_amplitude() {
        let upper = ["amp-attack", "amp-decay", "amp-sustain", "amp-release"];
        let lower = upper.map(|id| id.replace("amp", "filter"));
        let indexes = upper.map(|id| param(id).0);
        assert!(
            indexes.windows(2).all(|pair| pair[1] == pair[0] + 1),
            "one row"
        );
        assert!(
            indexes[3] < param(&lower[0]).0,
            "above the filter envelope's row"
        );
        for id in upper {
            assert!(param(id).1.name.starts_with("astolfo-amp-"), "{id}");
        }
    }

    #[test]
    fn oscillator_controls_name_the_oscillator_they_move() {
        for id in ["osc1-family", "osc1-coarse", "osc1-fine", "osc1-sync"] {
            assert_eq!(param(id).1.name, format!("astolfo-{id}"));
        }
        for id in ["osc2-family", "osc2-fm"] {
            assert_eq!(param(id).1.name, format!("astolfo-{id}"));
        }
        // LFO 1 moves oscillator B, LFO 2 oscillator A, by the DSP.
        assert_eq!(LFO1_DESTINATIONS[2], "astolfo-destination-osc2-pitch");
        assert_eq!(LFO2_DESTINATIONS[2], "astolfo-destination-osc1-pitch");
    }

    #[test]
    fn shown_values_follow_the_curves() {
        assert_eq!(coarse_semitones(0.0), -24.0);
        assert_eq!(coarse_semitones(64.0), 0.0);
        assert_eq!(coarse_semitones(127.0), 24.0);
        assert!((fine_cents(0.0) + 35.0).abs() < 0.05);
        assert!((fine_cents(127.0) - 34.3).abs() < 0.05);
        for (position, hz) in [(0.0, 99.9), (64.0, 8427.0), (127.0, 19836.9)] {
            assert!(
                (cutoff_hz(position) - hz).abs() < 0.1 * hz / 100.0,
                "{position}: {hz}"
            );
        }
        for (position, ms) in [
            (0.0, 1.00),
            (1.0, 1.00),
            (2.0, 1.25),
            (32.0, 35.6),
            (64.0, 587.0),
        ] {
            assert!(
                (attack_ms(position) - ms).abs() < 0.005 * ms,
                "attack {position}"
            );
        }
        for (position, decay, sustain, release) in [
            (0.0, 9.470, 0.0, 9.470),
            (2.0, 39.364, 0.63, 38.206),
            (32.0, 118.592, 12.26, 115.160),
            (64.0, 236.189, 30.83, 229.447),
        ] {
            assert!(
                (decay_ms(position) - decay).abs() < 0.001 * decay,
                "decay {position}"
            );
            assert!(
                (sustain_percent(position) - sustain).abs() < 0.01,
                "sustain {position}"
            );
            assert!(
                (release_ms(position) - release).abs() < 0.001 * release,
                "release {position}"
            );
        }
        for (position, lfo2, lfo1) in [
            (0.0, 0.05, 0.0508),
            (64.0, 0.6437, 0.9023),
            (127.0, 20.0, 20.3125),
        ] {
            assert!(
                (lfo2_hz(position) - lfo2).abs() < 0.0005 * lfo2.max(1.0),
                "LFO 2 {position}"
            );
            assert!(
                (lfo1_hz(position) - lfo1).abs() < 0.0005 * lfo1.max(1.0),
                "LFO 1 {position}"
            );
        }
    }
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
