//! A drum machine of circuit lines: each hit a fresh circuit at rest, run at a multiple of the
//! rate and decimated, its output in volts under the line's decay envelope and gain; a line's
//! older sound fading out by a raised cosine, a choke group's higher ranks faded, each line a
//! voice group of its own, the lines summed unclipped. The machine's one noise generator feeds
//! every line. Also the synthesizers' circuit blocks that are no voice of their own.

use crate::LineState;
use crate::drum_line::{Choke, FADE_S, Front, Hits, Kit, Strike, decay_tau_s, fade_gain};
use cleo_dsp::math::exp;
use cleo_dsp::{END_LEVEL, MAX_FACTOR, Noise, Oversampler, Response, Svf, time};
use cleo_module::{Block, Module, Setup, VoiceGroup};
use std::any::Any;
use std::f64::consts::LN_10;
use std::ops::Range;

/// A line's circuit, its states `f64`.
pub(crate) trait Voice: Send {
    /// Back at rest, for a hit whose accent input stands at `accent` volts, each step `dt`
    /// seconds of the circuit's time.
    fn start(&mut self, accent: f64, dt: f64);
    /// The output in volts one step on, the machine's noise generator at `noise` (uniform in ±1 at
    /// the fitted rate, the same step for every line).
    fn tick(&mut self, noise: f64) -> f64;
}

/// The rate the circuits' settings were fitted at.
pub(crate) const FITTED_RATE: f64 = 8.0 * 44100.0;
const NOISE_SEED: u32 = 2463534242;

/// A circuit runs at `2^k fs`, the lowest at or above `FITTED_RATE`, so it sounds as fitted: 8
/// times at 44100 and 48000 Hz, 4 at 96000 Hz.
pub(crate) fn factor_log2(fs: f64) -> u32 {
    ((FITTED_RATE / fs).log2().ceil() as u32).clamp(1, 3)
}

/// An A (audio) taper's resistance share from the wiper to its low end: exponential, 15 % at the
/// middle.
pub(crate) fn taper_a(p: f64) -> f64 {
    let k = (1.0_f64 / 0.15 - 1.0).powi(2);
    (k.powf(p) - 1.0) / (k - 1.0)
}

/// An unbuffered pot's wiper, `share` of its `pot_ohms` from its low end, as a share of the
/// voltage across it with `load_ohms` from the wiper to the low end.
pub(crate) fn loaded(share: f64, pot_ohms: f64, load_ohms: f64) -> f64 {
    share / (1.0 + pot_ohms * share * (1.0 - share) / load_ohms)
}

/// A first-order RC high pass of the pole `e^(−1 / RC fs)`; `state` its last input and output.
pub(crate) fn high_pass(state: &mut (f64, f64), pole: f64, x: f64) -> f64 {
    let (last, y) = state;
    *y = pole * (*y + x - *last);
    *last = x;
    *y
}

/// A nonlinear block of `N` inputs at 4 times the rate (`times` for another factor), at every
/// rate: each input band-limited
/// to `Oversampler`'s pass band by a fourth-order Butterworth low pass, so no image of the band
/// above it enters the nonlinear stages.
pub(crate) struct Oversampled<const N: usize> {
    band: [[Svf; 2]; N],
    /// The first also takes the block's output back down.
    oversamplers: [Oversampler; N],
}

pub(crate) const OVERSAMPLE_LOG2: u32 = 2;
const BAND_HZ: f64 = 20e3;
const BUTTERWORTH_Q: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_376_5];

/// `Oversampled`'s band limit for one input, its two sections run in turn.
pub(crate) fn band_limit(fs: f64) -> [Svf; 2] {
    BUTTERWORTH_Q.map(|q| Svf::new(Response::LowPass, BAND_HZ, q, fs))
}

impl<const N: usize> Oversampled<N> {
    pub(crate) fn new(fs: f64) -> Self {
        Self::times(OVERSAMPLE_LOG2, fs)
    }

    /// At `2^factor_log2` times the rate.
    pub(crate) fn times(factor_log2: u32, fs: f64) -> Self {
        Self {
            band: std::array::from_fn(|_| band_limit(fs)),
            oversamplers: std::array::from_fn(|_| Oversampler::new(factor_log2, fs)),
        }
    }

    /// The block's rate.
    pub(crate) fn rate(&self, fs: f64) -> f64 {
        self.oversamplers[0].factor() as f64 * fs
    }

    /// The inputs through the band limit, up to the block's rate, each instant through `block`,
    /// and back.
    pub(crate) fn tick(&mut self, inputs: [f64; N], mut block: impl FnMut([f64; N]) -> f64) -> f32 {
        let factor = self.oversamplers[0].factor();
        let mut high = [[0.0; MAX_FACTOR]; N];
        for (((x, band), oversampler), high) in (inputs
            .into_iter()
            .zip(&mut self.band)
            .zip(&mut self.oversamplers))
        .zip(&mut high)
        {
            let x = (band.iter_mut()).fold(x, |x, svf| svf.tick(x));
            oversampler.up(x as f32, &mut high[..factor]);
        }
        let mut out = [0.0; MAX_FACTOR];
        for (k, y) in out[..factor].iter_mut().enumerate() {
            *y = block(std::array::from_fn(|i| f64::from(high[i][k]))) as f32;
        }
        self.oversamplers[0].down(&out[..factor])
    }
}

/// A function on a uniform grid, read linearly between points and along the end segments past
/// the ends, with its slope.
pub(crate) struct Table {
    values: Vec<f64>,
    low: f64,
    per_volt: f64,
}

impl Table {
    pub(crate) fn new(f: impl Fn(f64) -> f64, low: f64, high: f64, points: usize) -> Self {
        let per_volt = (points - 1) as f64 / (high - low);
        Self {
            values: (0..points).map(|k| f(low + k as f64 / per_volt)).collect(),
            low,
            per_volt,
        }
    }

    pub(crate) fn at(&self, x: f64) -> (f64, f64) {
        let position = (x - self.low) * self.per_volt;
        let k = (position.max(0.0) as usize).min(self.values.len() - 2);
        let rise = self.values[k + 1] - self.values[k];
        (
            self.values[k] + (position - k as f64) * rise,
            rise * self.per_volt,
        )
    }
}

/// The thermal voltage at 25 °C, as the CEM and CA3280 data sheets give their figures.
pub(crate) const VT_25C: f64 = 25.7e-3;
/// A small-signal transistor's saturation current, the 2N4250's and the 2SC1815's ("check":
/// their sheets give none).
const EMITTER_IS: f64 = 1e-14;

/// A V-to-I converter: `volts` through `ohms` into the emitter of a transistor whose base is at
/// ground, `R I + V_T ln(1 + I / I_s) = V` solved for `I` by bisecting the junction's voltage;
/// 0 for no positive `volts`.
pub(crate) fn grounded_emitter(volts: f64, ohms: f64, vt: f64) -> f64 {
    let current = |junction: f64| EMITTER_IS * (exp(junction / vt) - 1.0);
    let (mut low, mut high) = (0.0, volts.max(0.0));
    for _ in 0..64 {
        let mid = f64::midpoint(low, high);
        if ohms * current(mid) + mid > volts {
            high = mid;
        } else {
            low = mid;
        }
    }
    current(f64::midpoint(low, high))
}

/// A circuit line as its machine states it.
pub(crate) struct CircuitLine {
    pub voice: fn() -> Box<dyn Voice>,
    /// The accent input's volts at levels 1–4.
    pub accents: [f64; 4],
    /// `G`, on the voice's volts.
    pub gain: f64,
    /// The level gain in dB at levels 1–4 on top of `G`, for a circuit that hardly hears its
    /// accent; 0 dB for the others.
    pub level_gains_db: [f64; 4],
    pub choke: Option<Choke>,
}

impl CircuitLine {
    /// A hit's accent volts and gain: a step's its level's, a MIDI velocity's
    /// `E_1 + (E_4 − E_1)(v − 1) / 126`, its level gain likewise in dB.
    fn accent_and_gain(&self, strike: &Strike) -> (f64, f64) {
        let at = |levels: [f64; 4]| match strike.velocity {
            Some(velocity) => {
                let share = f64::from(velocity.saturating_sub(1)) / 126.0;
                levels[0] + (levels[3] - levels[0]) * share
            }
            None => levels[usize::from(strike.level - 1)],
        };
        let db = at(self.level_gains_db);
        (at(self.accents), self.gain * exp(db * LN_10 / 20.0))
    }
}

struct Sound {
    voice: Box<dyn Voice>,
    sounding: bool,
    /// Its hit's `G` and level gain.
    gain: f64,
    envelope: f64,
    decay: f64,
    /// Circuit steps of its fade gone, `None` while it sounds whole.
    faded: Option<u32>,
}

impl Sound {
    /// One circuit step's output times the gain, the envelope and the fade; ends the sound at the
    /// envelope's end or the fade's.
    fn tick(&mut self, noise: f64, fade_len: u32) -> f64 {
        let y =
            self.voice.tick(noise) * self.gain * self.envelope * fade_gain(self.faded, fade_len);
        self.envelope *= self.decay;
        if self.envelope < f64::from(END_LEVEL) {
            self.sounding = false;
        }
        if let Some(faded) = &mut self.faded {
            *faded += 1;
            if *faded >= fade_len {
                self.sounding = false;
            }
        }
        y
    }
}

#[derive(Clone, Copy)]
enum Cue {
    Hit {
        accent: f64,
        gain: f64,
        rho: f64,
        decay: f32,
    },
    Fade,
}

/// A line's sounds, the one sounding and the one fading out, rendering the block's cues into
/// its mono bus.
struct Group {
    line: CircuitLine,
    sounds: [Sound; 2],
    oversampler: Oversampler,
    /// The circuit's rate.
    rate: f64,
    fade_len: u32,
    /// The block's hits and choke fades at their frames, in order; at most a block's frames.
    cues: Vec<(usize, Cue)>,
    /// The machine's noise for the block, a value a circuit step.
    noise: Vec<f32>,
    bus: Vec<f32>,
}

impl Group {
    fn new(line: CircuitLine, fs: f64, max_block: usize) -> Self {
        let oversampler = Oversampler::new(factor_log2(fs), fs);
        let rate = fs * oversampler.factor() as f64;
        let sound = || Sound {
            voice: (line.voice)(),
            sounding: false,
            gain: 0.0,
            envelope: 0.0,
            decay: 0.0,
            faded: None,
        };
        Self {
            sounds: [sound(), sound()],
            noise: vec![0.0; max_block * oversampler.factor()],
            oversampler,
            rate,
            fade_len: time::samples(FADE_S, rate) as u32,
            cues: Vec::with_capacity(max_block),
            bus: vec![0.0; max_block],
            line,
        }
    }

    /// A cue past a block's frames' count is dropped.
    fn cue(&mut self, frame: usize, cue: Cue) {
        if self.cues.len() < self.cues.capacity() {
            self.cues.push((frame, cue));
        }
    }

    fn silent(&self) -> bool {
        self.sounds.iter().all(|sound| !sound.sounding)
    }

    fn fade(&mut self) {
        for sound in self.sounds.iter_mut().filter(|sound| sound.sounding) {
            sound.faded.get_or_insert(0);
        }
    }

    /// A fresh circuit in the free slot, else in the older fading sound's.
    fn hit(&mut self, accent: f64, gain: f64, rho: f64, decay: f32) {
        if self.silent() {
            self.oversampler.reset();
        }
        self.fade();
        let slot = match &self.sounds {
            [first, _] if !first.sounding => 0,
            [_, second] if !second.sounding => 1,
            [first, second] => usize::from(first.faded < second.faded),
        };
        let sound = &mut self.sounds[slot];
        sound.voice.start(accent, rho / self.rate);
        sound.sounding = true;
        sound.gain = gain;
        sound.envelope = 1.0;
        sound.decay = time::decay_multiplier(decay_tau_s(decay), self.rate);
        sound.faded = None;
    }

    fn run(&mut self, frames: Range<usize>) {
        let factor = self.oversampler.factor();
        for frame in frames {
            if self.silent() {
                self.bus[frame] = 0.0;
                continue;
            }
            let mut high = [0.0; MAX_FACTOR];
            let noise = &self.noise[frame * factor..][..factor];
            for (x, &noise) in high[..factor].iter_mut().zip(noise) {
                let mut sum = 0.0;
                for sound in self.sounds.iter_mut().filter(|sound| sound.sounding) {
                    sum += sound.tick(f64::from(noise), self.fade_len);
                }
                *x = sum as f32;
            }
            self.bus[frame] = self.oversampler.down(&high[..factor]);
        }
    }
}

impl VoiceGroup for Group {
    fn render(&mut self, frames: usize) {
        let mut start = 0;
        for index in 0..self.cues.len() {
            let (frame, cue) = self.cues[index];
            self.run(start..frame);
            start = frame;
            match cue {
                Cue::Hit {
                    accent,
                    gain,
                    rho,
                    decay,
                } => self.hit(accent, gain, rho, decay),
                Cue::Fade => self.fade(),
            }
        }
        self.cues.clear();
        self.run(start..frames);
    }
}

fn group_mut(group: &mut Box<dyn VoiceGroup>) -> &mut Group {
    (group.as_mut() as &mut dyn Any)
        .downcast_mut()
        .expect("a circuit machine's own groups")
}

/// A drum machine playing its patterns' hits and MIDI notes on circuit lines, a voice group a
/// line.
pub(crate) struct CircuitMachine<K: Kit> {
    front: Front<K>,
    /// A `Group` a line of `K::LINES`.
    groups: Vec<Box<dyn VoiceGroup>>,
    chokes: Vec<Option<Choke>>,
    noise: Noise,
    /// White at the circuit's rate, so its level in the audio band is the fitted rate's.
    noise_scale: f32,
}

impl<K: Kit> CircuitMachine<K> {
    pub(crate) fn new(
        patterns: Vec<Hits<K>>,
        states: &[LineState],
        params: &[f32],
        lines: Vec<CircuitLine>,
        setup: &Setup,
    ) -> Self {
        let chokes = lines.iter().map(|line| line.choke).collect();
        let groups = (lines.into_iter())
            .map(|line| {
                Box::new(Group::new(line, setup.fs, setup.max_block)) as Box<dyn VoiceGroup>
            })
            .collect();
        let factor = f64::from(1_u32 << factor_log2(setup.fs));
        Self {
            front: Front::new(patterns, states, params),
            groups,
            chokes,
            noise: Noise::new(NOISE_SEED),
            noise_scale: (setup.fs * factor / FITTED_RATE).sqrt() as f32,
        }
    }
}

impl<K: Kit> Module for CircuitMachine<K> {
    fn process(&mut self, block: &mut Block<'_>) {
        self.begin(block);
        for group in &mut self.groups {
            group.render(block.frames());
        }
        self.end(block);
    }

    /// The edit is the front's.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        self.front.edit(&mut edit);
        Some(edit)
    }

    fn stop(&mut self) {
        for group in &mut self.groups {
            let group = group_mut(group);
            group.cues.clear();
            for sound in &mut group.sounds {
                sound.sounding = false;
            }
        }
    }

    fn groups(&mut self) -> &mut [Box<dyn VoiceGroup>] {
        &mut self.groups
    }

    /// Hands each line the block's noise and its hits and choke fades at their frames.
    fn begin(&mut self, block: &mut Block<'_>) {
        let mut groups = self.groups.iter_mut().map(group_mut);
        let first = groups.next().expect("a line");
        let steps = block.frames() * first.oversampler.factor();
        for x in &mut first.noise[..steps] {
            *x = self.noise_scale * self.noise.next().expect("endless");
        }
        for group in groups {
            group.noise[..steps].copy_from_slice(&first.noise[..steps]);
        }
        for i in 0..block.events().len() {
            let event = block.events()[i];
            let (groups, chokes) = (&mut self.groups, &self.chokes);
            self.front.event(event.kind, |strike| {
                let Some(group) = groups.get_mut(strike.line) else {
                    return;
                };
                let group = group_mut(group);
                let (accent, gain) = group.line.accent_and_gain(&strike);
                let cue = Cue::Hit {
                    accent,
                    gain,
                    rho: (f64::from(strike.pitch) / 12.0).exp2(),
                    decay: strike.decay,
                };
                group.cue(event.frame, cue);
                let Some(choke) = chokes[strike.line] else {
                    return;
                };
                for (other, own) in groups.iter_mut().zip(chokes) {
                    if own.is_some_and(|own| (own.group == choke.group) && (own.rank > choke.rank))
                    {
                        group_mut(other).cue(event.frame, Cue::Fade);
                    }
                }
            });
        }
    }

    /// The lines' buses summed onto both outputs.
    fn end(&mut self, block: &mut Block<'_>) {
        let frames = block.frames();
        for output in &mut block.outputs {
            output.fill(0.0);
        }
        for group in &self.groups {
            let group = (group.as_ref() as &dyn Any)
                .downcast_ref::<Group>()
                .expect("a circuit machine's own groups");
            for output in &mut block.outputs {
                for (y, x) in output.iter_mut().zip(&group.bus[..frames]) {
                    *y += x;
                }
            }
        }
    }
}

/// The attack's asymptote over the peak (the circuit descriptions' curve of the chip).
const OVERSHOOT: f64 = 1.5;

/// An `Ir3r01`'s factors a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ir3r01Rates {
    attack: f64,
    decay: f64,
    release: f64,
    sustain: f64,
}

impl Ir3r01Rates {
    /// The attack `attack_s` from 0 to the peak, the decay and the release each `decay_s` and
    /// `release_s` to −60 dB, the sustain `sustain` of the peak.
    pub(crate) fn new(attack_s: f64, decay_s: f64, release_s: f64, sustain: f64, fs: f64) -> Self {
        let to_peak = (OVERSHOOT / (OVERSHOOT - 1.0)).ln();
        let to_60_db = 1000.0_f64.ln();
        Self {
            attack: time::one_pole_factor(attack_s / to_peak, fs),
            decay: time::one_pole_factor(decay_s / to_60_db, fs),
            release: time::one_pole_factor(release_s / to_60_db, fs),
            sustain,
        }
    }
}

/// The IR3R01 envelope chip by its behaviour, as the service notes give no inside: the attack
/// charges toward `OVERSHOOT` times the peak and ends at the peak, the decay falls toward the
/// sustain and the release toward 0, each exponential; a gate's rise restarts the attack from
/// where the level stands. A release ends at exactly 0 below `END_LEVEL`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ir3r01 {
    level: f64,
    attacking: bool,
    held: bool,
}

impl Ir3r01 {
    pub(crate) fn tick(&mut self, rates: &Ir3r01Rates, gate: bool) -> f64 {
        if gate && !self.held {
            self.attacking = true;
        }
        self.held = gate;
        if gate && self.attacking {
            self.level += (OVERSHOOT - self.level) * rates.attack;
            if self.level >= 1.0 {
                self.level = 1.0;
                self.attacking = false;
            }
        } else if gate {
            self.level += (rates.sustain - self.level) * rates.decay;
        } else {
            self.level -= self.level * rates.release;
            if self.level < f64::from(END_LEVEL) {
                self.level = 0.0;
            }
        }
        self.level
    }

    /// The attack again from where the level stands, for a new note whose gate never fell.
    pub(crate) const fn retrigger(&mut self) {
        self.attacking = true;
    }
}

/// A ramp core's direction: an ideal ramp over its period, its phase 0 to 1, with an instant
/// reset.
#[derive(Clone, Copy)]
pub(crate) enum Ramp {
    Rising,
    Falling,
}

/// Each time within the sample (0 to 1 after its start) at which a phase starting at `phase` and
/// advancing `increment` passes `at` or a whole number of periods on.
pub(crate) fn passes(phase: f64, increment: f64, at: f64, mut edge: impl FnMut(f64)) {
    let mut cycle = (phase - at).floor() + 1.0;
    loop {
        let t = (at + cycle - phase) / increment;
        if t > 1.0 {
            return;
        }
        edge(t);
        cycle += 1.0;
    }
}

/// A comparator high while the ramp is below its value at the phase `at` (0 to 1): a falling
/// ramp's from `at` to the period's end, a rising ramp's from the reset to `at`. The times within
/// the sample and the directions of its edges, in order, for a phase starting at `phase`.
pub(crate) fn comparator_edges(
    ramp: Ramp,
    phase: f64,
    increment: f64,
    at: f64,
) -> impl Iterator<Item = (f64, bool)> {
    // the periods counted apart, so rounding never gives an edge twice
    let mut up = (phase - at).floor() + 1.0;
    let mut down = phase.floor() + 1.0;
    std::iter::from_fn(move || {
        let at_crossing = at + up < down;
        let next = if at_crossing { at + up } else { down };
        let t = (next - phase) / increment;
        (t <= 1.0).then(|| {
            if at_crossing {
                up += 1.0;
            } else {
                down += 1.0;
            }
            (t, at_crossing == matches!(ramp, Ramp::Falling))
        })
    })
}

/// A monophonic keyboard's held keys. The lowest or the highest sounds; with single trigger only a
/// key struck with none held triggers, a retriggering keyboard also triggers at every change of
/// the sounding key.
#[derive(Default)]
pub(crate) struct HeldKeys {
    held: u128,
}

impl HeldKeys {
    /// Whether the key triggers (single trigger).
    pub(crate) const fn press(&mut self, key: u8) -> bool {
        let triggers = self.held == 0;
        self.held |= 1 << key;
        triggers
    }

    pub(crate) const fn release(&mut self, key: u8) {
        self.held &= !(1 << key);
    }

    /// Whether the key triggers with the highest key sounding: struck with none held or above them.
    pub(crate) fn press_retriggering(&mut self, key: u8) -> bool {
        let before = self.highest();
        self.held |= 1 << key;
        self.highest() != before
    }

    /// Whether the release triggers with the highest key sounding: the fall back to a lower held
    /// key.
    pub(crate) fn release_retriggering(&mut self, key: u8) -> bool {
        let before = self.highest();
        self.release(key);
        let after = self.highest();
        after.is_some() && (after != before)
    }

    pub(crate) fn lowest(&self) -> Option<u8> {
        (self.held != 0).then(|| self.held.trailing_zeros() as u8)
    }

    pub(crate) fn highest(&self) -> Option<u8> {
        (self.held != 0).then(|| 127 - self.held.leading_zeros() as u8)
    }

    pub(crate) const fn clear(&mut self) {
        self.held = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drum_line::{DECAY, PITCH};
    use crate::probe_drums::{PROBE_DRUMS, ProbeKit};
    use crate::test_events::{BLOCK, note, process, step};
    use crate::{PATTERNS, PatternHits};
    use cleo_dsp::test_util::{RATES, period_frequency, silent_from};
    use cleo_engine::{Command, Engine, EngineSetup, NodeId};
    use cleo_module::EventKind;
    use std::f64::consts::TAU;
    use std::time::Instant;

    const SINE_HZ: f64 = 1000.0;
    const ACCENTS: [f64; 4] = [1.0, 2.0, 3.0, 4.0];
    /// `ProbeKit`'s lines: a sine, then constants; the last four a choke group ranked 0, 1, 1, 2.
    const SINE: usize = 0;
    const DC: usize = 1;
    const DC_KEY: u8 = 37;
    /// A constant with `LEVEL_GAINS_DB` on top of its accents.
    const GAINED: usize = 2;
    const GAINED_KEY: u8 = 38;
    const LEVEL_GAINS_DB: [f64; 4] = [-12.0, -8.0, -4.0, 0.0];

    /// A sine of `SINE_HZ` (or a constant) at its accent's volts, its phase 0 at the start.
    struct Probe {
        hz: f64,
        accent: f64,
        phase: f64,
        step: f64,
    }

    impl Voice for Probe {
        fn start(&mut self, accent: f64, dt: f64) {
            (self.accent, self.phase, self.step) = (accent, 0.0, self.hz * dt);
        }

        fn tick(&mut self, _noise: f64) -> f64 {
            self.phase += self.step;
            if self.hz == 0.0 {
                return self.accent;
            }
            self.accent * (TAU * self.phase).sin()
        }
    }

    fn sine() -> Box<dyn Voice> {
        Box::new(Probe {
            hz: SINE_HZ,
            accent: 0.0,
            phase: 0.0,
            step: 0.0,
        })
    }

    fn dc() -> Box<dyn Voice> {
        Box::new(Probe {
            hz: 0.0,
            accent: 0.0,
            phase: 0.0,
            step: 0.0,
        })
    }

    fn lines() -> Vec<CircuitLine> {
        let line = |voice, choke| CircuitLine {
            voice,
            accents: ACCENTS,
            gain: 1.0,
            level_gains_db: [0.0; 4],
            choke,
        };
        let gained = CircuitLine {
            level_gains_db: LEVEL_GAINS_DB,
            ..line(dc, None)
        };
        let mut lines = vec![line(sine, None), line(dc, None), gained];
        for rank in [0, 1, 1, 2] {
            lines.push(line(dc, Some(Choke { group: 0, rank })));
        }
        lines
    }

    fn machine(hits: Hits<ProbeKit>, fs: f64) -> CircuitMachine<ProbeKit> {
        let params: Vec<f32> = PROBE_DRUMS.params.iter().map(|desc| desc.default).collect();
        let setup = Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
            settings: Vec::new(),
        };
        let patterns = vec![hits; usize::from(PATTERNS)];
        let states = [LineState::Normal; 7];
        CircuitMachine::new(patterns, &states, &params, lines(), &setup)
    }

    /// `line`'s Pitch and Decay at frame 0, before any hit.
    fn values(line: usize, pitch: f32, decay: f32) -> [(usize, EventKind); 2] {
        let param = |index: usize, value| EventKind::Param {
            index: index as u16,
            value,
        };
        [(0, param(2 * line, pitch)), (0, param(2 * line + 1, decay))]
    }

    fn near(heard: f32, expected: f64, tolerance: f64) -> bool {
        (f64::from(heard) / expected - 1.0).abs() < tolerance
    }

    /// Whether the mean of `frame` and the next, against the decimator's ringing at Nyquist
    /// after a step, is `accent` volts under Decay 127's envelope from `onset`, within 0.2 %.
    fn holds(heard: &[f32], frame: usize, onset: usize, accent: f64) -> bool {
        let mean = f32::midpoint(heard[frame], heard[frame + 1]);
        let t = (frame - onset) as f64 + 0.5;
        let envelope = (-t / (44100.0 * decay_tau_s(DECAY.max))).exp();
        near(mean, accent * envelope, 0.002)
    }

    #[test]
    fn the_highest_key_sounds_and_every_change_of_it_triggers() {
        let mut keys = HeldKeys::default();
        assert!(keys.press_retriggering(60), "a key with none held");
        assert!(keys.press_retriggering(67), "a higher key takes over");
        assert_eq!(keys.highest(), Some(67));
        assert!(!keys.press_retriggering(55), "a lower key changes nothing");
        assert_eq!(keys.highest(), Some(67));
        assert!(keys.release_retriggering(67), "the fall back to 60");
        assert_eq!(keys.highest(), Some(60));
        assert!(!keys.release_retriggering(55), "a key that does not sound");
        assert!(!keys.release_retriggering(60), "the last key up");
        assert_eq!(keys.highest(), None);
        assert!(keys.press_retriggering(48), "a key after all are up");
        // single trigger: a higher key takes over silently
        let mut keys = HeldKeys::default();
        assert!(keys.press(60));
        assert!(!keys.press(67));
        assert_eq!(keys.highest(), Some(67));
    }

    #[test]
    fn circuits_run_at_the_fitted_rate_or_just_above() {
        let factors = [
            (44100.0, 8),
            (48000.0, 8),
            (88200.0, 4),
            (96000.0, 4),
            (192000.0, 2),
        ];
        for (fs, factor) in factors {
            assert_eq!(1 << factor_log2(fs), factor, "{fs} Hz");
        }
    }

    #[test]
    fn a_hit_sounds_first_at_its_frame() {
        let heard = process(
            &mut machine(Hits::default(), 44100.0),
            1000,
            BLOCK,
            &[(300, note(DC_KEY, 127))],
        );
        assert!(heard[..300].iter().all(|&x| x == 0.0));
        assert!(heard[300] != 0.0);
    }

    #[test]
    fn pitch_scales_the_circuits_time() {
        for fs in RATES {
            for position in [0, 64, 127] {
                let pitch = PITCH.from_midi(position);
                let rho = (f64::from(pitch) / 12.0).exp2();
                let [pitch, decay] = values(SINE, pitch, DECAY.max);
                let heard = process(
                    &mut machine(Hits::default(), fs),
                    20000,
                    BLOCK,
                    &[pitch, decay, (0, note(36, 127))],
                );
                let frequency = period_frequency(&heard[200..], fs).unwrap();
                let cents = 1200.0 * (frequency / (rho * SINE_HZ)).log2();
                assert!(cents.abs() < 1.0, "{position} at {fs} Hz: {cents} cents");
            }
        }
    }

    #[test]
    fn decay_follows_its_time_constant() {
        for fs in RATES {
            for position in [0.0, 32.0, 64.0] {
                let tau = decay_tau_s(position);
                let [pitch, decay] = values(DC, 0.0, position);
                let len = (10.0 * tau * fs) as usize;
                let heard = process(
                    &mut machine(Hits::default(), fs),
                    len,
                    BLOCK,
                    &[pitch, decay, (0, note(DC_KEY, 127))],
                );
                // Past the decimator's ringing after the step, each a mean of two frames.
                let from = (fs / 441.0) as usize;
                let to = from + (tau * fs).round() as usize;
                let mean = |frame: usize| f64::from(heard[frame] + heard[frame + 1]);
                let measured = (to - from) as f64 / fs / (mean(from) / mean(to)).ln();
                assert!(
                    (measured / tau - 1.0).abs() < 0.01,
                    "{position} at {fs} Hz: {measured} s against {tau} s"
                );
            }
        }
    }

    #[test]
    fn levels_and_velocities_give_their_accents() {
        let [pitch, decay] = values(DC, 0.0, DECAY.max);
        for level in 1..=4 {
            let mut hits = Hits::<ProbeKit>::default();
            hits.set_level(0, DC, level);
            let heard = process(
                &mut machine(hits, 44100.0),
                100,
                BLOCK,
                &[pitch, decay, (0, step(0))],
            );
            let accent = ACCENTS[usize::from(level - 1)];
            assert!(holds(&heard, 50, 0, accent), "level {level}");
        }
        for (velocity, accent) in [(1, 1.0), (64, 2.5), (127, 4.0)] {
            let heard = process(
                &mut machine(Hits::default(), 44100.0),
                100,
                BLOCK,
                &[pitch, decay, (0, note(DC_KEY, velocity))],
            );
            assert!(holds(&heard, 50, 0, accent), "velocity {velocity}");
        }
    }

    #[test]
    fn level_gains_scale_levels_and_velocities_in_db() {
        let [pitch, decay] = values(GAINED, 0.0, DECAY.max);
        let gain = |db: f64| 10.0_f64.powf(db / 20.0);
        for level in 1..=4 {
            let mut hits = Hits::<ProbeKit>::default();
            hits.set_level(0, GAINED, level);
            let heard = process(
                &mut machine(hits, 44100.0),
                100,
                BLOCK,
                &[pitch, decay, (0, step(0))],
            );
            let index = usize::from(level - 1);
            let expected = ACCENTS[index] * gain(LEVEL_GAINS_DB[index]);
            assert!(holds(&heard, 50, 0, expected), "level {level}");
        }
        for (velocity, expected) in [(1, gain(-12.0)), (64, 2.5 * gain(-6.0)), (127, 4.0)] {
            let heard = process(
                &mut machine(Hits::default(), 44100.0),
                100,
                BLOCK,
                &[pitch, decay, (0, note(GAINED_KEY, velocity))],
            );
            assert!(holds(&heard, 50, 0, expected), "velocity {velocity}");
        }
    }

    #[test]
    fn a_retrigger_fades_the_old_sound_and_a_third_hit_drops_the_older_fade() {
        let [pitch, decay] = values(DC, 0.0, DECAY.max);
        let fade_len = time::samples(FADE_S, 44100.0) as usize;
        let hits = [
            (0, note(DC_KEY, 127)),
            (1000, note(DC_KEY, 1)),
            (1010, note(DC_KEY, 43)),
        ];
        let heard = process(
            &mut machine(Hits::default(), 44100.0),
            2000,
            BLOCK,
            &[pitch, decay, hits[0], hits[1]],
        );
        assert!(holds(&heard, 990, 0, 4.0), "the first hit");
        assert!(
            holds(&heard, 1000 + 2 * fade_len, 1000, 1.0),
            "the second alone"
        );

        let heard = process(
            &mut machine(Hits::default(), 44100.0),
            2000,
            BLOCK,
            &[pitch, decay, hits[0], hits[1], hits[2]],
        );
        // The second hit fading from frame 1010 beside the third, the first gone.
        let fade = |k| fade_gain(Some(k), fade_len as u32);
        let expected = f64::midpoint(fade(5), fade(6)) + 2.0;
        let mean = f32::midpoint(heard[1015], heard[1016]);
        assert!(near(mean, expected, 0.03), "{mean} against {expected}");
        assert!(
            holds(&heard, 1010 + 2 * fade_len, 1010, 2.0),
            "the third alone"
        );
    }

    #[test]
    fn a_choke_fades_the_groups_higher_ranks() {
        let [pitch, decay] = values(6, 0.0, DECAY.max);
        let [own_pitch, own_decay] = values(3, 0.0, DECAY.max);
        let fade_len = time::samples(FADE_S, 44100.0) as usize;
        let heard = process(
            &mut machine(Hits::default(), 44100.0),
            2000,
            BLOCK,
            &[
                pitch,
                decay,
                own_pitch,
                own_decay,
                (0, note(46, 127)),
                (1000, note(42, 1)),
            ],
        );
        assert!(holds(&heard, 990, 0, 4.0), "rank 2 alone");
        assert!(
            holds(&heard, 1000 + 2 * fade_len, 1000, 1.0),
            "rank 0 alone"
        );
    }

    #[test]
    fn the_tail_reaches_exactly_zero() {
        let heard = process(
            &mut machine(Hits::default(), 44100.0),
            44100,
            BLOCK,
            &[(0, note(DC_KEY, 127))],
        );
        let end = silent_from(&heard).unwrap();
        assert!((1..heard.len()).contains(&end), "{end}");
    }

    static PROBE_CIRCUIT: cleo_module::ModuleType = cleo_module::ModuleType {
        id: "probe-circuit",
        ..PROBE_DRUMS
    };

    /// The master of `blocks` blocks of a machine playing a hit on every line each step.
    fn render(workers: usize, blocks: usize) -> Vec<f32> {
        let (mut engine, mut remote) = Engine::new(EngineSetup {
            fs: 48000.0,
            max_block: BLOCK,
            driver_inputs: 0,
            driver_outputs: 2,
            workers,
            realtime: false,
        });
        let mut hits = Hits::<ProbeKit>::default();
        for step in 0..16 {
            for line in 0..7 {
                hits.set_level(step, line, 1 + (step as u8 + line as u8) % 4);
            }
        }
        remote.add_node(NodeId(0), &PROBE_CIRCUIT, Box::new(machine(hits, 48000.0)));
        remote.send(Command::Play);
        let mut master = Vec::new();
        for _ in 0..blocks {
            let mut block = vec![vec![0.0; BLOCK]; 2];
            let mut slices: Vec<&mut [f32]> = block.iter_mut().map(Vec::as_mut_slice).collect();
            engine.process(&[], &mut slices, BLOCK, Instant::now());
            master.extend(block.concat());
        }
        master
    }

    #[test]
    fn lines_render_alike_on_any_worker_count() {
        let alone = render(0, 100);
        assert!(alone.iter().any(|&x| x != 0.0));
        let pooled = render(3, 100);
        assert!(
            alone
                .iter()
                .zip(&pooled)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "3 workers: the same bits as the callback's thread alone"
        );
    }
}
