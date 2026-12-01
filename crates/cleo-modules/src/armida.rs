//! Armida: an 8-voice chord synthesizer. Each voice mixes two band-limited oscillators and a
//! shared noise into a multimode filter, under two envelopes, two LFOs and a modulation matrix;
//! the sound is a preset, played through six pad pages and the cutoff and resonance knobs.

use crate::angelica::{BankOscillator, RollOff, bank_oscillators};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy, shifted};
use crate::rodomonte::key_hz;
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::{AttackDecay, AttackDecayRates, BAND_EDGE, BlepTable, Noise, Smoother, time};
use cleo_module::{
    Block, Chord, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::ops::Range;

/// A position 0 to 1 the preset sets, without a control or a lane.
const fn position(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 1.0,
        default,
        steps: Steps::Continuous,
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: false,
    }
}

/// A matrix route's amount, at its centre 0 by default.
const fn route(id: &'static str, name: &'static str) -> ParamDesc {
    position(id, name, 0.5)
}

/// A switch the preset sets.
const fn switch(
    id: &'static str,
    name: &'static str,
    labels: &'static [&'static str],
) -> ParamDesc {
    ParamDesc {
        min: 0.0,
        max: (labels.len() - 1) as f32,
        default: 0.0,
        steps: Steps::Labels(labels),
        ..position(id, name, 0.0)
    }
}

/// A pad page's axis, played and automated.
const fn pad(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        automated: true,
        ..position(id, name, default)
    }
}

/// A knob of 128 positions over 0 to 1.
const fn knob(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        steps: Steps::Count(128),
        ..pad(id, name, default)
    }
}

const OFF_ON: [&str; 2] = ["armida-off", "armida-on"];
const FILTER_MODES: [&str; 6] = [
    "armida-filter-low-pass",
    "armida-filter-high-pass",
    "armida-filter-band-pass",
    "armida-filter-bell",
    "armida-filter-notch",
    "armida-filter-ladder",
];
const ENVELOPE_MODES: [&str; 3] = [
    "armida-envelope-hold",
    "armida-envelope-loop",
    "armida-envelope-one-shot",
];
const LFO_SHAPES: [&str; 5] = [
    "armida-lfo-sine",
    "armida-lfo-falling",
    "armida-lfo-rising",
    "armida-lfo-square",
    "armida-lfo-logistic",
];

pub(crate) static ARMIDA: ModuleType = ModuleType {
    id: "armida",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        // The preset's parameters.
        position("bell-gain", "armida-bell-gain", 0.5),
        position("osc1-fine", "armida-osc1-fine", 0.5),
        position("osc1-coarse", "armida-osc1-coarse", 0.5),
        position("amp-decay", "armida-amp-decay", 0.5),
        position("amp-sustain", "armida-amp-sustain", 1.0),
        position("mod-attack", "armida-mod-attack", 0.5),
        position("mod-decay", "armida-mod-decay", 0.5),
        position("mod-sustain", "armida-mod-sustain", 0.5),
        position("mod-release", "armida-mod-release", 0.5),
        position("mod-start", "armida-mod-start", 0.5),
        position("mod-peak", "armida-mod-peak", 1.0),
        position("mod-end", "armida-mod-end", 0.0),
        position("lfo2-rate", "armida-lfo2-rate", 0.5),
        position("lfo1-rate", "armida-lfo1-rate", 0.5),
        position("lfo2-width", "armida-lfo2-width", 0.5),
        position("lfo1-width", "armida-lfo1-width", 0.5),
        route("amp-env-osc1-pitch", "armida-amp-env-osc1-pitch"),
        route("amp-env-osc1-width", "armida-amp-env-osc1-width"),
        route("amp-env-osc1-level", "armida-amp-env-osc1-level"),
        route("amp-env-osc1-shape", "armida-amp-env-osc1-shape"),
        route("amp-env-osc2-pitch", "armida-amp-env-osc2-pitch"),
        route("amp-env-osc2-width", "armida-amp-env-osc2-width"),
        route("amp-env-osc2-level", "armida-amp-env-osc2-level"),
        route("amp-env-osc2-shape", "armida-amp-env-osc2-shape"),
        route("amp-env-cutoff", "armida-amp-env-cutoff"),
        route("amp-env-resonance", "armida-amp-env-resonance"),
        route("velocity-levels", "armida-velocity-levels"),
        route("velocity-cutoff", "armida-velocity-cutoff"),
        route("mod-env-osc1-pitch", "armida-mod-env-osc1-pitch"),
        route("mod-env-osc1-width", "armida-mod-env-osc1-width"),
        route("mod-env-osc1-level", "armida-mod-env-osc1-level"),
        route("mod-env-osc1-shape", "armida-mod-env-osc1-shape"),
        route("mod-env-osc2-pitch", "armida-mod-env-osc2-pitch"),
        route("mod-env-osc2-width", "armida-mod-env-osc2-width"),
        route("mod-env-osc2-level", "armida-mod-env-osc2-level"),
        route("mod-env-osc2-shape", "armida-mod-env-osc2-shape"),
        route("mod-env-cutoff", "armida-mod-env-cutoff"),
        route("mod-env-resonance", "armida-mod-env-resonance"),
        route("lfo1-osc1-width", "armida-lfo1-osc1-width"),
        route("lfo1-osc1-level", "armida-lfo1-osc1-level"),
        route("lfo1-osc1-shape", "armida-lfo1-osc1-shape"),
        route("lfo1-osc2-width", "armida-lfo1-osc2-width"),
        route("lfo1-osc2-level", "armida-lfo1-osc2-level"),
        route("lfo1-osc2-shape", "armida-lfo1-osc2-shape"),
        route("lfo1-resonance", "armida-lfo1-resonance"),
        route("lfo1-lfo2-rate", "armida-lfo1-lfo2-rate"),
        route("lfo1-lfo2-width", "armida-lfo1-lfo2-width"),
        route("lfo2-osc1-pitch", "armida-lfo2-osc1-pitch"),
        route("lfo2-osc1-width", "armida-lfo2-osc1-width"),
        route("lfo2-osc1-level", "armida-lfo2-osc1-level"),
        route("lfo2-osc1-shape", "armida-lfo2-osc1-shape"),
        route("lfo2-osc2-pitch", "armida-lfo2-osc2-pitch"),
        route("lfo2-osc2-width", "armida-lfo2-osc2-width"),
        route("lfo2-osc2-level", "armida-lfo2-osc2-level"),
        route("lfo2-osc2-shape", "armida-lfo2-osc2-shape"),
        route("lfo2-cutoff", "armida-lfo2-cutoff"),
        route("lfo2-resonance", "armida-lfo2-resonance"),
        route("lfo2-lfo1-rate", "armida-lfo2-lfo1-rate"),
        route("lfo2-lfo1-width", "armida-lfo2-lfo1-width"),
        switch("filter-mode", "armida-filter-mode", &FILTER_MODES),
        switch("sync", "armida-sync", &OFF_ON),
        switch("amp-mode", "armida-amp-mode", &ENVELOPE_MODES),
        switch("mod-mode", "armida-mod-mode", &ENVELOPE_MODES),
        switch("lfo2-shape", "armida-lfo2-shape", &LFO_SHAPES),
        switch("lfo1-shape", "armida-lfo1-shape", &LFO_SHAPES),
        switch("key-tracking", "armida-key-tracking", &OFF_ON),
        switch("tempo-sync", "armida-tempo-sync", &OFF_ON),
        // The pad pages, in the switch's order.
        pad("mix-balance", "armida-mix-balance", 0.5),
        pad("mix-noise", "armida-mix-noise", 0.0),
        pad("osc2-fine", "armida-osc2-fine", 0.5),
        pad("osc2-coarse", "armida-osc2-coarse", 0.5),
        pad("amp-release", "armida-amp-release", 0.5),
        pad("amp-attack", "armida-amp-attack", 0.5),
        pad("lfo1-cutoff", "armida-lfo1-cutoff", 0.0),
        pad("lfo1-pitch", "armida-lfo1-pitch", 0.0),
        pad("osc1-shape", "armida-osc1-shape", 0.5),
        pad("osc1-width", "armida-osc1-width", 0.5),
        pad("osc2-shape", "armida-osc2-shape", 0.5),
        pad("osc2-width", "armida-osc2-width", 0.5),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(cutoff_hz),
            ..knob("cutoff", "armida-cutoff", 1.0)
        },
        knob("resonance", "armida-resonance", 0.0),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const PARAMS: usize = 81;

/// The cutoff knob's Hz, even in pitch from 30 Hz to 20 kHz.
fn cutoff_hz(position: f32) -> f32 {
    30.0 * (2000.0_f32 / 3.0).powf(position)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArmidaState {
    #[serde(skip)]
    // boxed: 81 parameters would make it the largest `ModuleState` by far
    params: Box<[f32; PARAMS]>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for ArmidaState {
    fn default() -> Self {
        Self {
            params: Box::new(std::array::from_fn(|i| ARMIDA.params[i].default)),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for ArmidaState {
    fn module_type(&self) -> &'static ModuleType {
        &ARMIDA
    }

    fn params(&self) -> &[f32] {
        &self.params[..]
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params[..]
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Armida::new(self, setup.fs))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Armida(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Armida(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Armida(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

const OSC1_FINE: usize = 1;
const OSC1_COARSE: usize = 2;
const AMP_DECAY: usize = 3;
const AMP_SUSTAIN: usize = 4;
/// Only a preset sets them: a change frees every voice.
const SWITCHES: Range<usize> = 59..67;
const SYNC: usize = 60;
const AMP_MODE: usize = 61;
const MIX_BALANCE: usize = 67;
const MIX_NOISE: usize = 68;
const OSC2_FINE: usize = 69;
const OSC2_COARSE: usize = 70;
const AMP_RELEASE: usize = 71;
const AMP_ATTACK: usize = 72;
const OSC1_SHAPE: usize = 75;
const OSC1_WIDTH: usize = 76;
const OSC2_SHAPE: usize = 77;
const OSC2_WIDTH: usize = 78;

const LOOP: usize = 1;
const ONE_SHOT: usize = 2;

const VOICES: usize = 8;
const NOISE_SEED: u32 = 0x9E37_79B9;
/// The highest frequency an oscillator plays, in cycles a sample: `Blep`'s band edge.
const EDGE: f64 = BAND_EDGE / 2.0;
const FINE_POINTS: [(f64, f64); 8] = [
    (0.0, 0.878),
    (0.2, 0.96),
    (0.3, 0.98),
    (0.45, 0.999),
    (0.55, 1.001),
    (0.7, 1.02),
    (0.8, 1.04),
    (1.0, 1.122),
];

/// The broken line through `points` at `x`, clamped to its ends.
fn broken_line(points: &[(f64, f64)], x: f64) -> f64 {
    let x = x.clamp(points[0].0, points[points.len() - 1].0);
    let i = (points.windows(2))
        .position(|pair| x <= pair[1].0)
        .expect("x within the points");
    let ((x0, y0), (x1, y1)) = (points[i], points[i + 1]);
    y0 + (y1 - y0) * (x - x0) / (x1 - x0)
}

/// −24 to +24 semitones in 49 steps, as a frequency factor.
fn coarse(position: f32) -> f64 {
    let semitones = (48.0 * f64::from(position.clamp(0.0, 1.0))).floor() - 24.0;
    (semitones / 12.0).exp2()
}

fn fine(position: f32) -> f64 {
    broken_line(&FINE_POINTS, f64::from(position))
}

/// An envelope segment's time in seconds, 3 ms to 10.002 s.
fn time_s(position: f32) -> f64 {
    (2.0 + 10_f64.powf(4.0 * f64::from(position))) / 1000.0
}

/// The noise's gain at page 1's `y`, −100 to 0 dB.
fn noise_gain(y: f32) -> f32 {
    10_f32.powf(5.0 * (y - 1.0))
}

/// Kepler's chord on a pattern's key: a major chord raises minor thirds (keys ≡ 3 mod 12), a
/// minor one lowers major thirds (≡ 4); then her root moves it.
fn through_chord(key: u8, chord: Option<Chord>) -> Option<u8> {
    let third = match chord.map(|chord| (chord.minor, key % 12)) {
        Some((false, 3)) => key + 1,
        Some((true, 4)) => key - 1,
        _ => key,
    };
    shifted(third, chord)
}

/// ADSR 1's rates, and its decay's and release's samples for its loop and one shot.
fn amp_envelope(params: &[f32; PARAMS], sustain: f32, fs: f64) -> (AttackDecayRates, [u32; 2]) {
    let [attack, decay, release] =
        [AMP_ATTACK, AMP_DECAY, AMP_RELEASE].map(|index| time_s(params[index]));
    let rates = AttackDecayRates::cut(attack, decay, release, sustain, fs);
    (rates, [decay, release].map(|s| time::samples(s, fs) as u32))
}

/// ADSR 1 in its mode: held while the key is, looping attack, decay and release while it is,
/// or released when the decay ends.
#[derive(Default)]
struct Amp {
    envelope: AttackDecay,
    /// Samples since the attack ended.
    since: u32,
}

impl Amp {
    /// `segments` are the decay's and the release's samples.
    fn tick(
        &mut self,
        rates: &AttackDecayRates,
        segments: [u32; 2],
        mode: usize,
        gate: bool,
    ) -> f32 {
        self.since = if self.envelope.is_attacking() {
            0
        } else {
            self.since.saturating_add(1)
        };
        let [decay, release] = segments;
        let gate = match mode {
            LOOP => {
                if gate && (self.since >= decay.saturating_add(release)) {
                    // from the level it has, on the attack's curve
                    self.envelope.trigger();
                    self.since = 0;
                }
                gate && (self.since < decay)
            }
            ONE_SHOT => gate && (self.since < decay),
            _ => gate,
        };
        self.envelope.tick(rates, gate)
    }
}

/// What every voice reads this sample.
struct Controls {
    /// Each oscillator's frequency factor: coarse and fine.
    pitch: [f64; 2],
    shape: [f32; 2],
    width: [f64; 2],
    level: [f32; 2],
    /// The shared noise at its gain.
    noise: f32,
    sync: bool,
    mode: usize,
}

/// Each oscillator's frequency over the rate at a key.
fn increments(c: &Controls, key: u8, fs: f64) -> [f64; 2] {
    c.pitch.map(|factor| key_hz(f64::from(key)) * factor / fs)
}

struct Voice {
    oscillators: [BankOscillator; 2],
    roll_off: RollOff,
    amp: Amp,
}

impl Voice {
    /// The oscillators run on from their phases; the envelope starts from 0.
    fn start(&mut self) {
        self.amp = Amp::default();
        self.amp.envelope.trigger();
    }

    /// An oscillator above the band edge is silent; oscillator 2 restarts at each of 1's wraps
    /// when synced.
    fn tick(
        &mut self,
        table: &BlepTable,
        c: &Controls,
        increments: [f64; 2],
        envelope: (&AttackDecayRates, [u32; 2]),
        gate: bool,
    ) -> f32 {
        let [one, two] = &mut self.oscillators;
        let mut sum = 0.0;
        let mut wrap = None;
        if increments[0] < EDGE {
            sum += c.level[0] * one.tick(table, increments[0], c.width[0], c.shape[0], None);
            wrap = one.wrap().filter(|_| c.sync);
        }
        if increments[1] < EDGE {
            sum += c.level[1] * two.tick(table, increments[1], c.width[1], c.shape[1], wrap);
        }
        let (rates, segments) = envelope;
        let amp = self.amp.tick(rates, segments, c.mode, gate);
        amp * (self.roll_off.tick(sum) + c.noise)
    }
}

struct Armida {
    fs: f64,
    table: BlepTable,
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    params: Box<[f32; PARAMS]>,
    smoothers: Box<[Smoother; PARAMS]>,
    amp_rates: AttackDecayRates,
    /// ADSR 1's decay and release in samples, for its loop and one shot.
    amp_segments: [u32; 2],
    noise: Noise,
    policy: VoicePolicy,
    /// Each voice's key.
    slots: [Slot<u8>; VOICES],
    voices: [Voice; VOICES],
}

impl Armida {
    fn new(state: &ArmidaState, fs: f64) -> Self {
        let params = state.params.clone();
        let mut oscillators = bank_oscillators::<{ 2 * VOICES }>().into_iter();
        let (amp_rates, amp_segments) = amp_envelope(&params, params[AMP_SUSTAIN], fs);
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.clone(),
            player: NotePlayer::with_key_map(through_chord),
            smoothers: Box::new(std::array::from_fn(|i| {
                Smoother::new(params[i], ARMIDA.params[i].smoothing_s(), fs)
            })),
            params,
            amp_rates,
            amp_segments,
            noise: Noise::new(NOISE_SEED),
            policy: VoicePolicy::new(fs),
            slots: std::array::from_fn(|_| Slot::new(0)),
            voices: std::array::from_fn(|_| Voice {
                oscillators: std::array::from_fn(|_| oscillators.next().expect("two a voice")),
                roll_off: RollOff::new(fs),
                amp: Amp::default(),
            }),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let before = std::mem::replace(&mut self.params[index], value);
        self.smoothers[index].set_target(value);
        if SWITCHES.contains(&index) && ((before as usize) != (value as usize)) {
            self.policy.free_all(&mut self.slots);
        }
        if [AMP_ATTACK, AMP_DECAY, AMP_RELEASE].contains(&index) {
            let sustain = self.smoothers[AMP_SUSTAIN].value();
            (self.amp_rates, self.amp_segments) = amp_envelope(&self.params, sustain, self.fs);
        }
    }

    /// What every voice reads this sample; the smoothed values move on by one.
    fn controls(&mut self) -> Controls {
        let mut value = |index: usize| self.smoothers[index].tick();
        self.amp_rates.sustain = value(AMP_SUSTAIN);
        let balance = value(MIX_BALANCE);
        let gain = noise_gain(value(MIX_NOISE));
        Controls {
            pitch: [
                coarse(value(OSC1_COARSE)) * fine(value(OSC1_FINE)),
                coarse(value(OSC2_COARSE)) * fine(value(OSC2_FINE)),
            ],
            shape: [OSC1_SHAPE, OSC2_SHAPE].map(|index| value(index).clamp(0.0, 1.0)),
            width: [OSC1_WIDTH, OSC2_WIDTH].map(|index| f64::from(value(index)) / 2.0),
            level: [balance, 1.0 - balance],
            noise: gain * self.noise.next().expect("endless"),
            sync: self.params[SYNC] >= 0.5,
            mode: self.params[AMP_MODE] as usize,
        }
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: Range<usize>) {
        for i in frames {
            let c = self.controls();
            let mut sum = 0.0;
            for (slot, voice) in self.slots.iter_mut().zip(&mut self.voices) {
                let share = match self.policy.tick(slot) {
                    Turn::Start => {
                        voice.start();
                        1.0
                    }
                    Turn::Sound(share) => share,
                };
                if !slot.sounding {
                    continue;
                }
                let increments = increments(&c, slot.note, self.fs);
                let envelope = (&self.amp_rates, self.amp_segments);
                sum += share * voice.tick(&self.table, &c, increments, envelope, slot.gate);
                // a held loop goes on through an envelope that reached 0
                slot.sounding = !voice.amp.envelope.is_idle() || ((c.mode == LOOP) && slot.gate);
            }
            outputs[0][i] = sum;
            outputs[1][i] = sum;
        }
    }

    fn end_all(&mut self) {
        self.player.end_all(&mut |_| {});
        VoicePolicy::release_all(&mut self.slots);
    }
}

impl Module for Armida {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            let Self {
                player,
                patterns,
                policy,
                slots,
                ..
            } = self;
            let mut on_voices = |play: Play| match play {
                Play::On { key, .. } => policy.note_on(slots, key),
                Play::Off { key } => VoicePolicy::release(slots, |&note| note == key),
            };
            match event.kind {
                EventKind::Midi(Midi::NoteOn { key, .. }) => policy.note_on(slots, key),
                EventKind::Midi(Midi::NoteOff { key, .. }) => {
                    VoicePolicy::release(slots, |&note| note == key);
                }
                EventKind::Param { index, value } => self.set_param(usize::from(index), value),
                EventKind::Step {
                    sixteenth,
                    sequence: false,
                    ..
                } => {
                    let pattern = &patterns[usize::from(player.playing())];
                    player.step(pattern, sixteenth, &mut on_voices);
                }
                EventKind::Pattern { index, since } => player.pattern(index, since, &mut on_voices),
                EventKind::Chord(chord) => player.chord(chord),
                EventKind::Play | EventKind::Stop => self.end_all(),
                EventKind::Midi(_) | EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.end_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_block::Note;
    use crate::test_events::{BLOCK, note, note_off, process, step};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, rms_db, silent_from};

    const POSITIONS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
    /// The envelope times at `POSITIONS`, `2 + 10^(4u)` ms.
    const TIMES_S: [f64; 5] = [0.003, 0.012, 0.102, 1.002, 10.002];
    /// ADSR 1's mode that holds the sustain while the key is.
    const HOLD: usize = 0;

    fn state(params: &[(usize, f32)]) -> ArmidaState {
        let mut state = ArmidaState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        state
    }

    fn render(state: &ArmidaState, fs: f64, len: usize, events: &[(usize, EventKind)]) -> Vec<f32> {
        process(&mut Armida::new(state, fs), len, BLOCK, events)
    }

    fn param(index: usize, value: f32) -> EventKind {
        EventKind::Param {
            index: index as u16,
            value,
        }
    }

    fn one_sample(module: &mut Armida) {
        let mut outputs = [&mut [0.0][..], &mut [0.0][..]];
        module.render(&mut outputs, 0..1);
    }

    /// Where `levels` first falls through `target`, in samples, linearly between two.
    fn falls_through(levels: &[f32], target: f32) -> f64 {
        let n = (levels.windows(2))
            .position(|pair| pair[1] <= target)
            .expect("falls through the target");
        n as f64 + f64::from((levels[n] - target) / (levels[n] - levels[n + 1]))
    }

    fn sounding(module: &Armida) -> Vec<u8> {
        (module.slots.iter())
            .filter(|slot| slot.sounding)
            .map(|slot| slot.note)
            .collect()
    }

    #[test]
    fn indexes_name_their_parameters() {
        for (index, id) in [
            (OSC1_FINE, "osc1-fine"),
            (OSC1_COARSE, "osc1-coarse"),
            (AMP_DECAY, "amp-decay"),
            (AMP_SUSTAIN, "amp-sustain"),
            (SWITCHES.start, "filter-mode"),
            (SYNC, "sync"),
            (AMP_MODE, "amp-mode"),
            (SWITCHES.end - 1, "tempo-sync"),
            (MIX_BALANCE, "mix-balance"),
            (MIX_NOISE, "mix-noise"),
            (OSC2_FINE, "osc2-fine"),
            (OSC2_COARSE, "osc2-coarse"),
            (AMP_RELEASE, "amp-release"),
            (AMP_ATTACK, "amp-attack"),
            (OSC1_SHAPE, "osc1-shape"),
            (OSC1_WIDTH, "osc1-width"),
            (OSC2_SHAPE, "osc2-shape"),
            (OSC2_WIDTH, "osc2-width"),
        ] {
            assert_eq!(ARMIDA.params[index].id, id, "{index}");
        }
        assert_eq!(ENVELOPE_MODES[LOOP], "armida-envelope-loop");
        assert_eq!(ENVELOPE_MODES[ONE_SHOT], "armida-envelope-one-shot");
    }

    #[test]
    fn thirds_follow_a_major_a_minor_and_no_chord() {
        let chord = |minor| {
            Some(Chord {
                key: 0,
                minor,
                octave: false,
            })
        };
        for (chord, mapped) in [
            (chord(false), [(63, 64), (64, 64), (75, 76), (60, 60)]),
            (chord(true), [(63, 63), (64, 63), (76, 75), (60, 60)]),
            (None, [(63, 63), (64, 64), (75, 75), (60, 60)]),
        ] {
            for (key, heard) in mapped {
                assert_eq!(
                    through_chord(key, chord),
                    Some(heard),
                    "{key} under {chord:?}"
                );
            }
        }
        let d_major = Some(Chord {
            key: 2,
            minor: false,
            octave: true,
        });
        assert_eq!(
            through_chord(63, d_major),
            Some(64 + 14),
            "the third, then her note"
        );
    }

    #[test]
    fn transposed_past_127_is_silent() {
        let mut state = state(&[]);
        state.patterns[0].notes.push(Note {
            step: 0,
            key: 120,
            length: 4,
            velocity: 100,
            cutoff: 64,
            balance: 64,
        });
        let b_an_octave_up = Some(Chord {
            key: 11,
            minor: false,
            octave: true,
        });
        for (chord, sounds) in [(b_an_octave_up, false), (None, true)] {
            let events = [
                (0, EventKind::Chord(chord)),
                (0, EventKind::Pattern { index: 0, since: 0 }),
                (0, step(0)),
            ];
            let y = render(&state, 44100.0, 4410, &events);
            assert_eq!(y.iter().any(|&x| x != 0.0), sounds, "{chord:?}");
        }
    }

    #[test]
    fn stolen_voice_starts_with_its_own_note() {
        // 3 ms attacks; a voice fades over 44 samples at 44100 Hz
        let mut module = Armida::new(&state(&[(AMP_ATTACK, 0.0)]), 44100.0);
        let mut events: Vec<_> = (60..=67).map(|key| (0, note(key, 100))).collect();
        events.extend([
            (1000, note_off(63)),
            (2000, note(70, 100)),
            (2100, note(71, 100)),
        ]);
        process(&mut module, 2150, BLOCK, &events);
        let keys: Vec<u8> = module.slots.iter().map(|slot| slot.note).collect();
        assert_eq!(
            keys,
            [71, 61, 62, 70, 64, 65, 66, 67],
            "the released voice, then the oldest held"
        );
        let attacking: Vec<bool> = (module.voices.iter())
            .map(|voice| voice.amp.envelope.is_attacking())
            .collect();
        let restarted = [true, false, false, true, false, false, false, false];
        assert_eq!(
            attacking, restarted,
            "each taken voice starts its own attack"
        );
        assert!(module.slots.iter().all(|slot| slot.sounding && slot.gate));
    }

    #[test]
    fn ended_voice_leaves_the_others_noise() {
        let fs = 44100.0;
        let state = state(&[(MIX_NOISE, 1.0), (AMP_ATTACK, 0.0), (AMP_RELEASE, 0.0)]);
        let held = [(0, note(60, 100))];
        let with_a_short_note = [held[0], (100, note(72, 100)), (200, note_off(72))];
        let alone = render(&state, fs, 8820, &held);
        let both = render(&state, fs, 8820, &with_a_short_note);
        assert_ne!(both[100..300], alone[100..300], "the short note sounds");
        // its 3 ms release ends within 50 ms
        let ended = 200 + (0.05 * fs) as usize;
        assert_eq!(both[ended..], alone[ended..]);
    }

    #[test]
    fn each_oscillator_sounds_at_its_key_coarse_and_fine() {
        let key_hz = |key: u8| 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
        let mut cases = Vec::new();
        for (coarse, fine) in [(OSC1_COARSE, OSC1_FINE), (OSC2_COARSE, OSC2_FINE)] {
            for step in 0..=48_u8 {
                let position = ((f32::from(step) + 0.5) / 48.0).min(1.0);
                let factor = ((f64::from(step) - 24.0) / 12.0).exp2();
                cases.push((coarse, position, factor));
            }
            for (position, factor) in [
                (0.0, 0.878),
                (0.25, 0.97),
                (0.5, 1.0),
                (0.75, 1.03),
                (1.0, 1.122),
            ] {
                cases.push((fine, position, factor));
            }
        }
        for fs in RATES {
            for &(index, position, factor) in &cases {
                let osc = usize::from(index >= MIX_BALANCE);
                let c = Armida::new(&state(&[(index, position)]), fs).controls();
                for key in 0..=127 {
                    let hz = increments(&c, key, fs)[osc] * fs;
                    let cents = 1200.0 * (hz / (key_hz(key) * factor)).log2();
                    assert!(
                        cents.abs() < 1e-6,
                        "{} at {position}, key {key}: {cents}",
                        ARMIDA.params[index].id
                    );
                }
            }
            // as heard: a square, oscillator 1 at +7 semitones, fine 0.75; oscillator 2 at −12
            let square = [
                (OSC1_SHAPE, 1.0),
                (OSC1_WIDTH, 1.0),
                (OSC2_SHAPE, 1.0),
                (OSC2_WIDTH, 1.0),
            ];
            for (params, stated) in [
                (
                    [
                        (MIX_BALANCE, 1.0),
                        (OSC1_COARSE, 31.5 / 48.0),
                        (OSC1_FINE, 0.75),
                    ],
                    440.0 * (7.0_f64 / 12.0).exp2() * 1.03,
                ),
                (
                    [
                        (MIX_BALANCE, 0.0),
                        (OSC2_COARSE, 12.5 / 48.0),
                        (OSC1_FINE, 0.0),
                    ],
                    220.0,
                ),
            ] {
                let all: Vec<_> = square
                    .iter()
                    .chain(&params)
                    .copied()
                    .chain([(AMP_ATTACK, 0.0)])
                    .collect();
                let y = render(&state(&all), fs, 2048 + 8192, &[(0, note(69, 100))]);
                let heard = period_frequency(&y[2048..], fs).expect("a tone");
                let cents = 1200.0 * (heard / stated).log2();
                assert!(cents.abs() < 1.0, "{params:?} at {fs} Hz: {cents} cents");
            }
        }
    }

    #[test]
    fn no_zero_under_a_note_and_silent_after_a_released_chord() {
        let fs = 44100.0;
        let at = |s: f64| (s * fs) as usize;
        assert!(render(&state(&[]), fs, 4410, &[]).iter().all(|&x| x == 0.0));
        let chord = [60, 64, 67];
        let mut events: Vec<_> = chord.iter().map(|&key| (0, note(key, 100))).collect();
        events.extend(chord.iter().map(|&key| (at(0.3), note_off(key))));
        let y = render(&state(&[]), fs, at(2.0), &events);
        assert!(!y[64..at(0.3)].contains(&0.0), "a 0.0 under the chord");
        // to −60 dB in 6.9 of the release's time constants, `T / 3.6`
        let release_s = time_s(state(&[]).params[AMP_RELEASE]);
        let bound = at(0.3 + 2.0 * 6.9 * release_s / 3.6 + 1.0);
        let silent = silent_from(&y).expect("silent at the end");
        assert!(silent <= bound, "silent from {silent}, bound {bound}");
    }

    #[test]
    fn a_switch_change_frees_every_voice() {
        let mut module = Armida::new(&state(&[]), 44100.0);
        let chord = [(0, note(60, 100)), (0, note(64, 100)), (0, note(67, 100))];
        let unchanged = (2000, param(AMP_MODE, 0.0));
        process(
            &mut module,
            4000,
            BLOCK,
            &[chord[0], chord[1], chord[2], unchanged],
        );
        assert_eq!(
            sounding(&module),
            [60, 64, 67],
            "an unchanged switch frees nothing"
        );
        // a preset's values, then its pattern's note, at one instant
        let recall = [(0, param(SYNC, 1.0)), (0, note(72, 100))];
        let y = process(&mut module, 100, BLOCK, &recall);
        assert_eq!(
            sounding(&module),
            [72],
            "the chord freed over 1 ms, the new note after it"
        );
        assert!(
            y[..44].iter().all(|&x| x != 0.0),
            "the chord fades rather than stops"
        );
    }

    #[test]
    fn width_and_shape_follow_their_pads() {
        for (osc, shape, width) in [(0, OSC1_SHAPE, OSC1_WIDTH), (1, OSC2_SHAPE, OSC2_WIDTH)] {
            for position in POSITIONS {
                let state = state(&[(shape, position), (width, position)]);
                let c = Armida::new(&state, 44100.0).controls();
                assert!((c.shape[osc] - position).abs() < 1e-6, "shape {position}");
                let stated = f64::from(position) / 2.0;
                assert!((c.width[osc] - stated).abs() < 1e-6, "width {position}");
            }
        }
        // the blend is the sum of the saw's and the pulse's shares
        let table = BlepTable::new();
        for fs in RATES {
            let increment = key_hz(69.0) / fs;
            for shape in POSITIONS {
                let [mut blend, mut saw, mut pulse] = [0; 3].map(|_| BankOscillator::at_phase(0.3));
                let (mut error, mut energy) = (0.0, 0.0);
                for _ in 0..8192 {
                    let blended = blend.tick(&table, increment, 0.25, shape, None);
                    let sum = (1.0 - shape) * saw.tick(&table, increment, 0.25, 0.0, None)
                        + shape * pulse.tick(&table, increment, 0.25, 1.0, None);
                    error += f64::from(blended - sum).powi(2);
                    energy += f64::from(sum).powi(2);
                }
                let db = 10.0 * (error / energy).log10();
                assert!(db < -100.0, "shape {shape} at {fs} Hz: {db:.1} dB");
            }
        }
    }

    #[test]
    fn sync_restarts_oscillator_2_at_oscillator_1s_wraps() {
        // oscillator 2 a fifth above wraps once on its own between two restarts
        let state = state(&[(SYNC, 1.0), (OSC2_COARSE, 31.5 / 48.0)]);
        for fs in RATES {
            let mut module = Armida::new(&state, fs);
            process(&mut module, 1, 1, &[(0, note(58, 100))]);
            let voice = module
                .slots
                .iter()
                .position(|slot| slot.sounding)
                .expect("a voice");
            let [one, two] = increments(&Armida::new(&state, fs).controls(), 58, fs);
            let (mut first, mut restarts, mut wraps) = (None, 0, 0);
            for n in 1..(0.2 * fs) as usize {
                one_sample(&mut module);
                // a wrap's time in samples from the first sample's start
                let at = |wrap: Option<f64>| wrap.map(|before| n as f64 + 1.0 - before);
                let [master, synced] = module.voices[voice]
                    .oscillators
                    .each_ref()
                    .map(|o| at(o.wrap()));
                if let Some(t) = master {
                    let first = *first.get_or_insert(t);
                    let periods = ((t - first) * one).round();
                    assert!(
                        (t - first - periods / one).abs() < 1e-9,
                        "{fs} Hz: wrap at {t}"
                    );
                    restarts += 1;
                }
                if let (Some(t), Some(first)) = (synced, first) {
                    let since = t - 1.0 / two - first;
                    let error = since - (since * one).round() / one;
                    assert!(error.abs() < 1e-9, "{fs} Hz: {error} samples off");
                    wraps += 1;
                }
            }
            assert!(
                (f64::from(restarts) - 0.2 * fs * one).abs() <= 1.0,
                "{fs} Hz: {restarts} restarts"
            );
            assert!(
                (wraps == restarts) || (wraps + 1 == restarts),
                "{fs} Hz: {wraps} wraps, {restarts} restarts"
            );
        }
    }

    #[test]
    fn synced_waves_stay_band_limited() {
        for fs in RATES {
            for shape in [0.0, 1.0] {
                // oscillator 2 alone, a fifth above oscillator 1, at width 0.25
                let state = state(&[
                    (SYNC, 1.0),
                    (OSC2_COARSE, 31.5 / 48.0),
                    (MIX_BALANCE, 0.0),
                    (OSC2_SHAPE, shape),
                    (OSC2_WIDTH, 0.5),
                    (AMP_ATTACK, 0.0),
                ]);
                for key in [45, 69] {
                    let skip = 4096;
                    let y = render(&state, fs, skip + (1 << 16), &[(0, note(key, 100))]);
                    let alias = alias_db(&y[skip..], key_hz(f64::from(key)), fs);
                    assert!(
                        alias < -80.0,
                        "shape {shape} key {key} at {fs} Hz: {alias:.1} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn amp_envelope_times_follow_their_curve() {
        let sustain = 0.5;
        for fs in RATES {
            for i in 0..POSITIONS.len() {
                // each segment at another position
                let [attack, decay, release] = [i, (i + 1) % 5, (i + 2) % 5];
                let params = state(&[
                    (AMP_ATTACK, POSITIONS[attack]),
                    (AMP_DECAY, POSITIONS[decay]),
                    (AMP_RELEASE, POSITIONS[release]),
                ])
                .params;
                let (rates, segments) = amp_envelope(&params, sustain, fs);
                let mut amp = Amp::default();
                amp.envelope.trigger();
                let mut peak = 0;
                while amp.envelope.is_attacking() {
                    amp.tick(&rates, segments, HOLD, true);
                    peak += 1;
                }
                let mut tick = |gate| amp.tick(&rates, segments, HOLD, gate);
                let error_percent = 100.0 * (f64::from(peak) / fs / TIMES_S[attack] - 1.0);
                assert!(
                    error_percent.abs() < 1.0,
                    "{fs} Hz, attack {i}: {error_percent} %"
                );
                let len = (2.0 * TIMES_S[decay] * fs) as usize;
                let excess: Vec<f32> = std::iter::once(1.0)
                    .chain((0..len).map(|_| tick(true)))
                    .map(|level| level - sustain)
                    .collect();
                let tau_s = falls_through(&excess, excess[0] / std::f32::consts::E) / fs;
                let error_percent = 100.0 * (tau_s / (TIMES_S[decay] / 3.6) - 1.0);
                assert!(
                    error_percent.abs() < 1.0,
                    "{fs} Hz, decay {i}: {error_percent} %"
                );
                let held = tick(true);
                assert!(
                    20.0 * (held / sustain).log10().abs() < 0.1,
                    "{fs} Hz: held {held}"
                );
                let len = (2.0 * TIMES_S[release] * fs) as usize;
                let levels: Vec<f32> = std::iter::once(held)
                    .chain((0..len).map(|_| tick(false)))
                    .collect();
                let tau_s = falls_through(&levels, held / std::f32::consts::E) / fs;
                let error_percent = 100.0 * (tau_s / (TIMES_S[release] / 3.6) - 1.0);
                assert!(
                    error_percent.abs() < 1.0,
                    "{fs} Hz, release {i}: {error_percent} %"
                );
            }
        }
    }

    #[test]
    fn sustain_holds_its_level() {
        let fs = 44100.0;
        let params = state(&[(AMP_ATTACK, 0.0), (AMP_DECAY, 0.0)]).params;
        for sustain in [0.05, 0.25, 0.5, 0.75, 1.0] {
            let (rates, segments) = amp_envelope(&params, sustain, fs);
            let mut amp = Amp::default();
            amp.envelope.trigger();
            let held = (0..(0.1 * fs) as usize)
                .map(|_| amp.tick(&rates, segments, HOLD, true))
                .last()
                .expect("100 ms");
            let db = 20.0 * (held / sustain).log10();
            assert!(db.abs() < 0.1, "sustain {sustain}: {db} dB");
        }
    }

    #[test]
    fn looping_envelope_repeats_its_three_times_from_the_current_level() {
        for fs in RATES {
            for (position, time_s) in POSITIONS.into_iter().zip(TIMES_S) {
                let state = state(&[
                    (AMP_ATTACK, position),
                    (AMP_DECAY, position),
                    (AMP_RELEASE, position),
                ]);
                let (rates, segments) = amp_envelope(&state.params, 0.5, fs);
                let mut amp = Amp::default();
                amp.envelope.trigger();
                let first = amp.tick(&rates, segments, LOOP, true);
                let (mut before, mut largest, mut lowest) = (first, 0.0_f32, 1.0_f32);
                let mut peaks = Vec::new();
                for n in 1.. {
                    let attacking = amp.envelope.is_attacking();
                    let level = amp.tick(&rates, segments, LOOP, true);
                    largest = largest.max((level - before).abs());
                    if !peaks.is_empty() {
                        lowest = lowest.min(level);
                    }
                    if attacking && !amp.envelope.is_attacking() {
                        peaks.push(n);
                        if peaks.len() == 3 {
                            break;
                        }
                    }
                    before = level;
                }
                let period_s = f64::from(peaks[2] - peaks[1]) / fs;
                let error_percent = 100.0 * (period_s / (3.0 * time_s) - 1.0);
                assert!(
                    error_percent.abs() < 1.0,
                    "{fs} Hz, {time_s} s: period {error_percent} %"
                );
                assert!(
                    largest <= first,
                    "{fs} Hz, {time_s} s: a step of {largest} over the first {first}"
                );
                assert!(
                    lowest > 0.005,
                    "{fs} Hz, {time_s} s: each attack from the release's level, {lowest}"
                );
            }
        }
    }

    #[test]
    fn noise_gain_follows_page_1s_y() {
        for fs in RATES {
            let len = (0.1 * fs) as usize;
            // after the 3 ms attack, at the sustain of 1
            let skip = (0.01 * fs) as usize;
            let source: Vec<f32> = Noise::new(NOISE_SEED).take(len).collect();
            for y in POSITIONS {
                // both oscillators two octaves over key 127 pass the band edge: the noise alone
                let state = state(&[
                    (OSC1_COARSE, 1.0),
                    (OSC2_COARSE, 1.0),
                    (AMP_ATTACK, 0.0),
                    (MIX_NOISE, y),
                ]);
                let out = render(&state, fs, len, &[(0, note(127, 100))]);
                let db = rms_db(&out[skip..]) - rms_db(&source[skip..]);
                let stated = 100.0 * (f64::from(y) - 1.0);
                assert!((db - stated).abs() < 0.1, "y {y} at {fs} Hz: {db:.2} dB");
            }
        }
    }
}
