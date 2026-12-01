//! Astolfo: a 16-voice wavetable synthesizer. Its oscillators read families of four waves, each
//! wave a list of harmonics played band-limited at any pitch.

use crate::astolfo_waves::{FAMILIES, MODELLED};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::rodomonte::{CHUNK_S, SlewedFilter, attack_s, decay_tau_s, key_hz, log_curve};
use crate::{PATTERNS, Pattern, State, exp_curve};
use cleo_dsp::{
    AttackDecay, AttackDecayRates, BAND_EDGE, BlepEdges, BlepTable, Kernel, Lfo, LfoWave, Noise,
    Response, Smoother, fixed_point,
};
use cleo_module::{
    Block, EventKind, IndicatorDesc, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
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
const fn pad(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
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
            34.0,
            coarse_semitones,
            Unit::Semitones,
        ),
        shown(
            "osc1-fine",
            "astolfo-osc1-fine",
            76.0,
            fine_cents,
            Unit::Cents,
        ),
        switch("osc1-sync", "astolfo-osc1-sync", &OFF_ON),
        family("osc2-family", "astolfo-osc2-family"),
        curve("osc2-fm", "astolfo-osc2-fm", 21.0),
        pad("pad-x", "astolfo-pad-x", 0.21),
        pad("pad-y", "astolfo-pad-y", 0.28),
        curve("balance", "astolfo-balance", 70.0),
        shown("cutoff", "astolfo-cutoff", 22.0, cutoff_hz, Unit::Hz),
        curve("resonance", "astolfo-resonance", 48.0),
        curve("envelope-amount", "astolfo-envelope-amount", 0.0),
        switch("keyboard", "astolfo-keyboard", &OFF_ON),
        ParamDesc {
            default: 2.0,
            ..switch("mode", "astolfo-mode", &MODES)
        },
        shown("amp-attack", "astolfo-amp-attack", 0.0, attack_ms, Unit::Ms),
        shown("amp-decay", "astolfo-amp-decay", 120.0, decay_ms, Unit::Ms),
        shown(
            "amp-sustain",
            "astolfo-amp-sustain",
            127.0,
            sustain_percent,
            Unit::Percent,
        ),
        shown(
            "amp-release",
            "astolfo-amp-release",
            0.0,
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
            2.0,
            decay_ms,
            Unit::Ms,
        ),
        shown(
            "filter-sustain",
            "astolfo-filter-sustain",
            127.0,
            sustain_percent,
            Unit::Percent,
        ),
        shown(
            "filter-release",
            "astolfo-filter-release",
            0.0,
            release_ms,
            Unit::Ms,
        ),
        shown("lfo1-rate", "astolfo-lfo1-rate", 16.0, lfo1_hz, Unit::Hz),
        curve("lfo1-amount", "astolfo-lfo1-amount", 9.0),
        switch("lfo1-wave", "astolfo-lfo1-wave", &LFO_WAVES),
        switch(
            "lfo1-destination",
            "astolfo-lfo1-destination",
            &LFO1_DESTINATIONS,
        ),
        shown("lfo2-rate", "astolfo-lfo2-rate", 82.0, lfo2_hz, Unit::Hz),
        curve("lfo2-amount", "astolfo-lfo2-amount", 54.0),
        switch("lfo2-wave", "astolfo-lfo2-wave", &LFO_WAVES),
        ParamDesc {
            default: 3.0,
            ..switch(
                "lfo2-destination",
                "astolfo-lfo2-destination",
                &LFO2_DESTINATIONS,
            )
        },
    ],
    // the pad's slewed position, in `Astolfo::pad`'s order
    indicators: &[IndicatorDesc { id: "pad-x" }, IndicatorDesc { id: "pad-y" }],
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
fn attack_time_s(position: f32) -> f64 {
    attack_s(attack_rise(position)).max(CHUNK_S)
}

fn attack_ms(position: f32) -> f32 {
    (1000.0 * attack_time_s(position)) as f32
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

/// At rest: without LFO 2 on its rate.
fn lfo1_hz(position: f32) -> f32 {
    (LFO_CURVES[0].rate_hz(position) * lfo1_factor(0.0)) as f32
}

fn lfo2_hz(position: f32) -> f32 {
    LFO_CURVES[1].rate_hz(position) as f32
}

/// LFO 1's rate factor under LFO 2's output `l` on it, 4.0625 at rest.
fn lfo1_factor(l: f64) -> f64 {
    0.125 + 3.9375 * (1.0 + l)
}

/// An LFO's rate and amount curves.
struct LfoCurves {
    lowest_hz: f64,
    span_hz: f64,
    rate_k: f64,
    amount_k: f64,
}

impl LfoCurves {
    fn rate_hz(&self, position: f32) -> f64 {
        self.lowest_hz + self.span_hz * exp_curve(t(position), self.rate_k)
    }

    fn amount(&self, position: f32) -> f64 {
        exp_curve(t(position), self.amount_k)
    }
}

const LFO_CURVES: [LfoCurves; 2] = [
    LfoCurves {
        lowest_hz: 0.0125,
        span_hz: 4.9875,
        rate_k: 6.30725,
        amount_k: 2.76271,
    },
    LfoCurves {
        lowest_hz: 0.05,
        span_hz: 19.95,
        rate_k: 7.02762,
        amount_k: 3.25387,
    },
];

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

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Astolfo::new(self, setup.fs))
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

const OSC1_FAMILY: usize = 0;
const COARSE: usize = 1;
const FINE: usize = 2;
const SYNC: usize = 3;
const OSC2_FAMILY: usize = 4;
const FM: usize = 5;
const PAD_X: usize = 6;
const PAD_Y: usize = 7;
const BALANCE: usize = 8;
const CUTOFF: usize = 9;
const RESONANCE: usize = 10;
const AMOUNT: usize = 11;
const KEYBOARD: usize = 12;
const MODE: usize = 13;
/// Each envelope's attack, decay, sustain and release, the amplitude's first.
const ENVELOPES: [usize; 2] = [14, 18];
const SUSTAIN: usize = 2;
/// Each LFO's rate, amount, wave and destination.
const LFOS: [usize; 2] = [22, 26];
const AMOUNT_OFFSET: usize = 1;
const WAVE_OFFSET: usize = 2;
const DESTINATION_OFFSET: usize = 3;
/// LFO 1's destinations, by its switch.
const TO_CUTOFF: usize = 0;
const TO_VOLUME: usize = 1;
const TO_B_PITCH: usize = 2;
const TO_PAD_X: usize = 3;
const TO_FM: usize = 4;
/// LFO 2's.
const TO_BOTH_PITCHES: usize = 0;
const TO_BALANCE: usize = 1;
const TO_A_PITCH: usize = 2;
const TO_PAD_Y: usize = 3;
const TO_LFO1_RATE: usize = 4;

const VOICES: usize = 16;
/// The family whose B adds noise above pad y 0.75.
const NOISE_FAMILY: usize = 0;
const RESPONSES: [Response; 4] = [
    Response::LowPass,
    Response::BandPass,
    Response::HighPass,
    Response::Notch,
];
/// The pad's fastest move: 0.005 a chunk of the original, per second.
const PAD_SLEW: f64 = 0.005 / CHUNK_S;

fn cutoff(position: f32) -> f64 {
    exp_curve(t(position), 4.26893)
}

fn amount(position: f32) -> f64 {
    exp_curve(t(position), 2.91005)
}

fn q(position: f32) -> f64 {
    0.1 + 99.9 * exp_curve(t(position), 3.90056)
}

/// Oscillator A's frequency factor.
fn fine(position: f32) -> f64 {
    0.98 + 0.04 * t(position)
}

/// The FM depth `D` under LFO 1's output `l` on FM: at rest the knob's times 1.05.
fn fm_depth(position: f32, l: f64) -> f64 {
    16.0 * exp_curve(t(position), 2.95917) * (0.1 + 0.95 * (1.0 + l))
}

fn sustain_level(position: f32) -> f32 {
    exp_curve(t(position), 1.64941) as f32
}

/// The noise's level at pad y `y`, for B's family `family`.
fn noise_level(family: usize, y: f64) -> f32 {
    if (family == NOISE_FAMILY) && (y > 0.75) {
        (4.0 * (y - 0.75)) as f32
    } else {
        0.0
    }
}

/// A's (plus the noise's) and B's weights at a balance `b` of 0 to 1.
fn balance_weights(b: f64) -> (f64, f64) {
    let (sin, cos) = (FRAC_PI_2 * b.clamp(0.0, 1.0)).sin_cos();
    (cos, sin)
}

/// The envelope whose attack is `params[first]`.
fn envelope_rates(params: &[f32; PARAMS], first: usize, fs: f64) -> AttackDecayRates {
    AttackDecayRates::from_times(
        attack_time_s(params[first]),
        decay_tau(params[first + 1]),
        release_tau(params[first + 3]),
        sustain_level(params[first + SUSTAIN]),
        fs,
    )
}

/// A note as a voice plays it.
#[derive(Clone, Copy, Debug)]
struct VoiceNote {
    key: u8,
    /// `v / 127`.
    velocity: f32,
    /// The cutoff byte's `((b − 64) / 64)³` and the balance byte's `(b − 64) / 64`.
    cutoff: f64,
    balance: f64,
}

impl VoiceNote {
    fn new(key: u8, velocity: u8, cutoff: u8, balance: u8) -> Self {
        let offset = |byte: u8| (f64::from(byte.min(127)) - 64.0) / 64.0;
        Self {
            key,
            velocity: f32::from(velocity.min(127)) / 127.0,
            cutoff: offset(cutoff).powi(3),
            balance: offset(balance),
        }
    }
}

/// What every voice reads this sample.
struct Controls {
    fs: f64,
    family: [usize; 2],
    pad: [f32; 2],
    sync: bool,
    /// A's and B's frequency factors: fine and the LFOs.
    pitch: [f64; 2],
    depth: f64,
    noise: f32,
    balance: f64,
    cutoff: f64,
    amount: f64,
    /// The keyboard's share of B's Hz in the cutoff: `1 / 44100` on, else 0.
    keyboard: f64,
    q: f64,
    q_moved: bool,
    response: Response,
    volume: f32,
}

struct Voice {
    /// A's and B's frequencies, before fine.
    hz: [f64; 2],
    /// A's, B's and the sync master's phases in cycles.
    phases: [f64; 3],
    /// A's sync restarts, band-limited.
    edges: BlepEdges,
    noise: Noise,
    amp: AttackDecay,
    filter_envelope: AttackDecay,
    /// Made at the voice's first sample, at its target.
    filter: Option<SlewedFilter>,
}

impl Voice {
    fn new(seed: u32) -> Self {
        Self {
            hz: [0.0; 2],
            phases: [0.0; 3],
            edges: BlepEdges::new(),
            noise: Noise::new(seed),
            amp: AttackDecay::default(),
            filter_envelope: AttackDecay::default(),
            filter: None,
        }
    }

    /// From silence: the phases at 0, both envelopes from 0; A `coarse` semitones off the key.
    fn start(&mut self, key: u8, coarse: f32) {
        self.hz = [
            key_hz(f64::from(key) + f64::from(coarse)),
            key_hz(f64::from(key)),
        ];
        self.phases = [0.0; 3];
        self.edges = BlepEdges::new();
        self.amp = AttackDecay::default();
        self.amp.trigger();
        self.filter_envelope = AttackDecay::default();
        self.filter_envelope.trigger();
        self.filter = None;
    }

    /// A and B. A synced restarts at each wrap of a phase at B's frequency without FM, at the
    /// master's fraction times A's increment over B's; its jump in value and slope there take
    /// `Blep`'s residuals, so A lags its phase by `LATENCY`. B's frequency follows A's output.
    fn oscillators(&mut self, table: &Wavetable, blep: &BlepTable, c: &Controls) -> (f32, f32) {
        let increments = [
            self.hz[0] * c.pitch[0] / c.fs,
            self.hz[1] * c.pitch[1] / c.fs,
        ];
        let before = self.phases[0];
        self.phases[0] += increments[0];
        self.phases[2] += increments[1];
        if self.phases[2] >= 1.0 {
            self.phases[2] -= 1.0;
            if c.sync {
                let read = |phase: f64| {
                    table.read(c.family[0], c.pad[0], increments[0], phase.rem_euclid(1.0))
                };
                // A's slope a sample, by a central difference over a hundredth of a sample
                let step = 0.01 * increments[0];
                let slope = |phase: f64| (read(phase + step) - read(phase - step)) / 0.02;
                let after = self.phases[2] / increments[1];
                let wrapped = before + increments[0] * (1.0 - after);
                self.edges.add(
                    blep,
                    after,
                    read(0.0) - read(wrapped),
                    slope(0.0) - slope(wrapped),
                );
                self.phases[0] = after * increments[0];
            }
        }
        self.phases[0] = self.phases[0].rem_euclid(1.0);
        let naive = table.read(c.family[0], c.pad[0], increments[0], self.phases[0]);
        let a = self.edges.push(naive);
        let b_increment = increments[1] * (1.0 + c.depth * f64::from(a));
        self.phases[1] = (self.phases[1] + b_increment).rem_euclid(1.0);
        let b = table.read(c.family[1], c.pad[1], b_increment, self.phases[1]);
        (a, b)
    }

    fn tick(
        &mut self,
        table: &Wavetable,
        blep: &BlepTable,
        c: &Controls,
        rates: &[AttackDecayRates; 2],
        note: &VoiceNote,
        gate: bool,
    ) -> f32 {
        let (a, b) = self.oscillators(table, blep, c);
        let noise = if c.noise > 0.0 {
            c.noise * self.noise.next().expect("endless")
        } else {
            0.0
        };
        let (a_weight, b_weight) = balance_weights(c.balance + note.balance);
        let x = f64::from(a + noise) * a_weight + f64::from(b) * b_weight;
        let e = f64::from(self.filter_envelope.tick(&rates[1], gate));
        let target = c.cutoff + c.amount * e + note.cutoff + c.keyboard * self.hz[1];
        let filter =
            (self.filter).get_or_insert_with(|| SlewedFilter::new(c.response, target, c.q, c.fs));
        let y = filter.tick(x, target, c.q, c.q_moved, c.fs);
        y as f32 * self.amp.tick(&rates[0], gate) * note.velocity * c.volume
    }
}

struct Astolfo {
    fs: f64,
    table: &'static Wavetable,
    blep: BlepTable,
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    params: [f32; PARAMS],
    fine: Smoother,
    fm: Smoother,
    balance: Smoother,
    cutoff: Smoother,
    resonance: Smoother,
    amount: Smoother,
    sustains: [Smoother; 2],
    rates: [AttackDecayRates; 2],
    pad: [f64; 2],
    lfo_rates: [Smoother; 2],
    lfo_amounts: [Smoother; 2],
    lfos: [Lfo; 2],
    policy: VoicePolicy,
    slots: [Slot<VoiceNote>; VOICES],
    voices: [Voice; VOICES],
}

impl Astolfo {
    fn new(state: &AstolfoState, fs: f64) -> Self {
        let params = state.params;
        let smoother =
            |index: usize| Smoother::new(params[index], ASTOLFO.params[index].smoothing_s(), fs);
        Self {
            fs,
            table: Wavetable::shared(),
            blep: BlepTable::new(),
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            params,
            fine: smoother(FINE),
            fm: smoother(FM),
            balance: smoother(BALANCE),
            cutoff: smoother(CUTOFF),
            resonance: smoother(RESONANCE),
            amount: smoother(AMOUNT),
            sustains: ENVELOPES.map(|first| smoother(first + SUSTAIN)),
            rates: ENVELOPES.map(|first| envelope_rates(&params, first, fs)),
            pad: [PAD_X, PAD_Y].map(|index| f64::from(params[index])),
            lfo_rates: LFOS.map(smoother),
            lfo_amounts: LFOS.map(|first| smoother(first + AMOUNT_OFFSET)),
            // the voices' seeds go on: odd multiples 33 and 35
            lfos: [33, 35].map(|odd| Lfo::new(0x9E37_79B9_u32.wrapping_mul(odd))),
            policy: VoicePolicy::new(fs),
            slots: std::array::from_fn(|_| Slot::new(VoiceNote::new(0, 0, 64, 64))),
            // the golden ratio's odd multiples: a different nonzero seed a voice
            voices: std::array::from_fn(|i| {
                Voice::new(0x9E37_79B9_u32.wrapping_mul(2 * i as u32 + 1))
            }),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        match index {
            FINE => self.fine.set_target(value),
            FM => self.fm.set_target(value),
            BALANCE => self.balance.set_target(value),
            CUTOFF => self.cutoff.set_target(value),
            RESONANCE => self.resonance.set_target(value),
            AMOUNT => self.amount.set_target(value),
            COARSE => {
                for (voice, slot) in self.voices.iter_mut().zip(&self.slots) {
                    voice.hz[0] =
                        key_hz(f64::from(slot.note.key) + f64::from(coarse_semitones(value)));
                }
            }
            MODE => {
                let (response, q) = (self.response(), q(self.resonance.value()));
                for filter in self
                    .voices
                    .iter_mut()
                    .filter_map(|voice| voice.filter.as_mut())
                {
                    filter.set_response(response, q, self.fs);
                }
            }
            _ => {
                for (envelope, &first) in ENVELOPES.iter().enumerate() {
                    if index == first + SUSTAIN {
                        self.sustains[envelope].set_target(value);
                    } else if (first..first + 4).contains(&index) {
                        self.rates[envelope] = envelope_rates(&self.params, first, self.fs);
                    }
                }
                for (lfo, &first) in LFOS.iter().enumerate() {
                    if index == first {
                        self.lfo_rates[lfo].set_target(value);
                    } else if index == first + AMOUNT_OFFSET {
                        self.lfo_amounts[lfo].set_target(value);
                    }
                }
            }
        }
    }

    fn response(&self) -> Response {
        RESPONSES[(self.params[MODE] as usize).min(RESPONSES.len() - 1)]
    }

    /// LFO `lfo`'s output this sample, its rate times `factor`, by a destination's index.
    fn lfo(&mut self, lfo: usize, factor: f64) -> [f64; 5] {
        let first = LFOS[lfo];
        let wave = LfoWave::ALL[(self.params[first + WAVE_OFFSET] as usize).min(4)];
        let curves = &LFO_CURVES[lfo];
        let cycles = curves.rate_hz(self.lfo_rates[lfo].tick()) * factor / self.fs;
        let l = self.lfos[lfo].tick(wave, cycles) * curves.amount(self.lfo_amounts[lfo].tick());
        let mut by_destination = [0.0; 5];
        by_destination[(self.params[first + DESTINATION_OFFSET] as usize).min(4)] = l;
        by_destination
    }

    /// What every voice reads this sample; the knobs, the pad and the LFOs move on by one.
    fn controls(&mut self) -> Controls {
        let slew = PAD_SLEW / self.fs;
        for (pad, index) in self.pad.iter_mut().zip([PAD_X, PAD_Y]) {
            *pad += (f64::from(self.params[index]) - *pad).clamp(-slew, slew);
        }
        for (rates, sustain) in self.rates.iter_mut().zip(&mut self.sustains) {
            rates.sustain = sustain_level(sustain.tick());
        }
        let lfo2 = self.lfo(1, 1.0);
        let lfo1 = self.lfo(0, lfo1_factor(lfo2[TO_LFO1_RATE]));
        let family = [OSC1_FAMILY, OSC2_FAMILY]
            .map(|index| (self.params[index] as usize).min(FAMILIES.len() - 1));
        let pad = [self.pad[0] + lfo1[TO_PAD_X], self.pad[1] + lfo2[TO_PAD_Y]]
            .map(|place| place.clamp(0.0, 1.0));
        let both = 1.0 + lfo2[TO_BOTH_PITCHES] / 2.0;
        let q_moved = self.resonance.is_moving();
        Controls {
            fs: self.fs,
            family,
            pad: pad.map(|place| place as f32),
            sync: self.params[SYNC] >= 0.5,
            pitch: [
                fine(self.fine.tick()) * lfo2[TO_A_PITCH].exp2() * both,
                1.0 + f64::midpoint(lfo1[TO_B_PITCH], lfo2[TO_BOTH_PITCHES]),
            ],
            depth: fm_depth(self.fm.tick(), lfo1[TO_FM]),
            noise: noise_level(family[1], pad[1]),
            balance: t(self.balance.tick()) + lfo2[TO_BALANCE],
            cutoff: cutoff(self.cutoff.tick()) + lfo1[TO_CUTOFF],
            amount: amount(self.amount.tick()),
            keyboard: if self.params[KEYBOARD] >= 0.5 {
                1.0 / 44100.0
            } else {
                0.0
            },
            q: q(self.resonance.tick()),
            q_moved,
            response: self.response(),
            volume: (1.0 + lfo1[TO_VOLUME]) as f32,
        }
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        for i in frames {
            let c = self.controls();
            let mut sum = 0.0;
            for (slot, voice) in self.slots.iter_mut().zip(&mut self.voices) {
                let share = match self.policy.tick(slot) {
                    Turn::Start => {
                        voice.start(slot.note.key, coarse_semitones(self.params[COARSE]));
                        1.0
                    }
                    Turn::Sound(share) => share,
                };
                if !slot.sounding {
                    continue;
                }
                let y = voice.tick(
                    self.table,
                    &self.blep,
                    &c,
                    &self.rates,
                    &slot.note,
                    slot.gate,
                );
                sum += share * y;
                slot.sounding = !voice.amp.is_idle();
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

/// A pattern's or a MIDI note on the voices.
fn play(policy: &mut VoicePolicy, slots: &mut [Slot<VoiceNote>], play: Play) {
    match play {
        Play::On {
            key,
            velocity,
            cutoff,
            balance,
        } => policy.note_on(slots, VoiceNote::new(key, velocity, cutoff, balance)),
        Play::Off { key } => VoicePolicy::release(slots, |note| note.key == key),
    }
}

impl Module for Astolfo {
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
            let mut on_voices = |kind: Play| play(policy, slots, kind);
            match event.kind {
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => on_voices(Play::On {
                    key,
                    velocity,
                    cutoff: 64,
                    balance: 64,
                }),
                EventKind::Midi(Midi::NoteOff { key, .. }) => on_voices(Play::Off { key }),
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
                EventKind::Chord(chord) => player.chord(chord.unwrap_or_default()),
                EventKind::Play | EventKind::Stop => self.end_all(),
                EventKind::Midi(_) | EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
        for (indicator, place) in block.indicators.iter_mut().zip(self.pad) {
            *indicator = place as f32;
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
        self.end_all();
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
struct Wavetable {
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
    fn shared() -> &'static Self {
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
    fn read(&self, family: usize, place: f32, cycles: f64, phase: f64) -> f32 {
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

    use crate::rodomonte::heard_hz;
    use crate::test_events::{BLOCK, attack_ms as rise_ms, note, note_off, process, step, tau_ms};
    use cleo_dsp::test_util::{period_frequency, silent_from};
    use cleo_module::{Event, Transport};

    /// The defaults made plain: oscillator 1 untransposed, no FM, balance or LFOs, the pad at
    /// 0, low pass; then `params`.
    fn state(params: &[(usize, f32)]) -> AstolfoState {
        let plain = [
            (COARSE, 64.0),
            (FINE, 64.0),
            (FM, 0.0),
            (PAD_X, 0.0),
            (PAD_Y, 0.0),
            (BALANCE, 0.0),
            (MODE, 0.0),
            (LFOS[0] + AMOUNT_OFFSET, 0.0),
            (LFOS[1] + AMOUNT_OFFSET, 0.0),
        ];
        let mut state = AstolfoState::default();
        for &(index, value) in plain.iter().chain(params) {
            state.params[index] = value;
        }
        state
    }

    /// The sine on both oscillators, the filter open and flat, the amplitude held at 1.
    fn sine_state(params: &[(usize, f32)]) -> AstolfoState {
        let mut all = vec![
            (OSC1_FAMILY, 1.0),
            (OSC2_FAMILY, 1.0),
            (CUTOFF, 127.0),
            (RESONANCE, 8.0),
            (AMOUNT, 0.0),
            (ENVELOPES[0] + SUSTAIN, 127.0),
        ];
        all.extend_from_slice(params);
        state(&all)
    }

    fn play_notes(
        state: &AstolfoState,
        fs: f64,
        len: usize,
        events: &[(usize, EventKind)],
    ) -> Vec<f32> {
        process(&mut Astolfo::new(state, fs), len, BLOCK, events)
    }

    fn one_sample(module: &mut Astolfo) {
        let mut outputs = [&mut [0.0][..], &mut [0.0][..]];
        module.render(&mut outputs, 0..1);
    }

    fn keys(module: &Astolfo) -> Vec<u8> {
        module.slots.iter().map(|slot| slot.note.key).collect()
    }

    #[test]
    fn indexes_name_their_parameters() {
        for (index, id) in [
            (OSC1_FAMILY, "osc1-family"),
            (COARSE, "osc1-coarse"),
            (FINE, "osc1-fine"),
            (SYNC, "osc1-sync"),
            (OSC2_FAMILY, "osc2-family"),
            (FM, "osc2-fm"),
            (PAD_X, "pad-x"),
            (PAD_Y, "pad-y"),
            (BALANCE, "balance"),
            (CUTOFF, "cutoff"),
            (RESONANCE, "resonance"),
            (AMOUNT, "envelope-amount"),
            (KEYBOARD, "keyboard"),
            (MODE, "mode"),
            (ENVELOPES[0], "amp-attack"),
            (ENVELOPES[0] + SUSTAIN, "amp-sustain"),
            (ENVELOPES[1], "filter-attack"),
            (ENVELOPES[1] + 3, "filter-release"),
        ] {
            assert_eq!(param(id).0, index, "{id}");
        }
    }

    #[test]
    fn each_oscillator_sounds_at_its_key_and_coarse_and_fine_move_a_only() {
        let measure = |state: &AstolfoState, key: u8, fs: f64| {
            let hz = key_hz(f64::from(key));
            let skip = 1024;
            let len = ((8.0 * fs / hz) as usize).max(4096);
            let y = play_notes(state, fs, skip + len, &[(0, note(key, 127))]);
            period_frequency(&y[skip..], fs).expect("a periodic tone")
        };
        let at_rest = fine(64.0);
        for fs in RATES {
            for (balance, factor) in [(0.0, at_rest), (127.0, 1.0)] {
                let state = sine_state(&[(BALANCE, balance)]);
                for key in 0..=127 {
                    let stated = key_hz(f64::from(key)) * factor;
                    let cents = 1200.0 * (measure(&state, key, fs) / stated).log2();
                    assert!(
                        cents.abs() < 1.0,
                        "balance {balance} key {key} at {fs} Hz: {cents} cents"
                    );
                }
            }
            for (coarse, fine_position) in [(0.0, 0.0), (127.0, 127.0), (45.0, 64.0)] {
                for (balance, stated) in [
                    (
                        0.0,
                        key_hz(69.0 + f64::from(coarse_semitones(coarse))) * fine(fine_position),
                    ),
                    (127.0, 440.0),
                ] {
                    let state =
                        sine_state(&[(BALANCE, balance), (COARSE, coarse), (FINE, fine_position)]);
                    let cents = 1200.0 * (measure(&state, 69, fs) / stated).log2();
                    assert!(
                        cents.abs() < 1.0,
                        "coarse {coarse} fine {fine_position} balance {balance} at {fs} Hz: \
                         {cents} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn sync_restarts_at_every_wrap() {
        let state = sine_state(&[(SYNC, 1.0), (COARSE, 45.0), (OSC1_FAMILY, 2.0)]);
        for fs in RATES {
            let mut module = Astolfo::new(&state, fs);
            // 233 Hz: no wrap lands on a sample, where rounding may put it on either side
            process(&mut module, 1, 1, &[(0, note(58, 127))]);
            let a = key_hz(58.0 - 7.0) * fine(64.0) / fs;
            let b = key_hz(58.0) / fs;
            for n in 1..(0.2 * fs) as usize {
                let master = (n as f64 * b).rem_euclid(1.0);
                let expected = (master / b * a).rem_euclid(1.0);
                let error = (module.voices[0].phases[0] - expected + 0.5).rem_euclid(1.0) - 0.5;
                assert!(
                    (error / a).abs() < 1e-9,
                    "sample {n} at {fs} Hz: {} samples off",
                    error / a
                );
                one_sample(&mut module);
            }
        }
    }

    #[test]
    fn synced_smooth_waves_stay_band_limited() {
        let fs = 44100.0;
        // A a fifth under B, so it restarts two thirds through its cycle; the sines, the organ
        // and the strings, smooth at phase 0
        for family in [1.0, 5.0, 8.0] {
            let state = sine_state(&[(SYNC, 1.0), (COARSE, 45.0), (OSC1_FAMILY, family)]);
            for key in [45, 69] {
                let skip = 4096;
                let y = play_notes(&state, fs, skip + (1 << 16), &[(0, note(key, 127))]);
                let alias = alias_db(&y[skip..], key_hz(f64::from(key)), fs);
                assert!(alias < -100.0, "family {family} key {key}: {alias:.1} dB");
            }
        }
    }

    #[test]
    fn fm_moves_b_by_as_output() {
        for (position, stated) in [(0.0, 0.0), (64.0, 3.1635), (127.0, 16.8)] {
            assert!(
                (fm_depth(position, 0.0) - stated).abs() < 1e-4,
                "{position}"
            );
        }
        let (table, blep) = (Wavetable::shared(), BlepTable::new());
        for fs in RATES {
            for position in [0.0, 64.0, 127.0] {
                let c = Controls {
                    fs,
                    family: [1, 2],
                    pad: [0.0, 0.0],
                    sync: false,
                    pitch: [1.0; 2],
                    depth: fm_depth(position, 0.0),
                    noise: 0.0,
                    balance: 0.0,
                    cutoff: 1.0,
                    amount: 0.0,
                    keyboard: 0.0,
                    q: 0.7,
                    q_moved: false,
                    response: Response::LowPass,
                    volume: 1.0,
                };
                let mut voice = Voice::new(1);
                voice.start(57, -12.0);
                let b = key_hz(57.0) / fs;
                for _ in 0..4096 {
                    let before = voice.phases[1];
                    let (a, _) = voice.oscillators(table, &blep, &c);
                    let moved = (voice.phases[1] - before + 0.5).rem_euclid(1.0) - 0.5;
                    let stated = b * (1.0 + c.depth * f64::from(a));
                    assert!(
                        (moved - stated).abs() < 1e-6 * b,
                        "FM {position} at {fs} Hz: {moved} for {stated}"
                    );
                }
            }
        }
    }

    #[test]
    fn balance_and_noise_follow_their_laws() {
        let half = std::f64::consts::FRAC_1_SQRT_2;
        for (b, (a_weight, b_weight)) in [
            (0.0, (1.0, 0.0)),
            (0.5, (half, half)),
            (1.0, (0.0, 1.0)),
            (1.5, (0.0, 1.0)),
        ] {
            let (a, w) = balance_weights(b);
            assert!(
                (a - a_weight).abs() < 1e-6 && (w - b_weight).abs() < 1e-6,
                "{b}"
            );
        }
        for (y, level) in [(0.5, 0.0), (0.75, 0.0), (0.875, 0.5), (1.0, 1.0)] {
            assert!((noise_level(NOISE_FAMILY, y) - level).abs() < 1e-6, "{y}");
            assert_eq!(noise_level(2, y), 0.0);
        }
    }

    #[test]
    fn noise_family_is_named_and_sounds() {
        assert_eq!(FAMILIES[NOISE_FAMILY].0, "Noise");
        let catalogue = include_str!("../../cleo-ui/i18n/en/main.ftl");
        let line = format!("{} = Noise", FAMILY_LABELS[NOISE_FAMILY]);
        assert!(catalogue.lines().any(|l| l == line), "{line}");
        let noise = |osc2_family: f32, y: f32| {
            let state = sine_state(&[
                (OSC1_FAMILY, NOISE_FAMILY as f32),
                (OSC2_FAMILY, osc2_family),
                (PAD_Y, y),
            ]);
            play_notes(&state, 48000.0, 4800, &[(0, note(60, 127))])
        };
        assert!(rms_db(&noise(0.0, 1.0)) > -30.0, "noise at the pad's top");
        assert!(noise(0.0, 0.75).iter().all(|&x| x == 0.0), "none at y 0.75");
        assert!(
            noise(2.0, 1.0).iter().all(|&x| x == 0.0),
            "none for another family"
        );
    }

    #[test]
    fn envelope_times_follow_their_curves() {
        let attack = [
            (0.0, 1.00),
            (2.0, 1.25),
            (32.0, 35.60),
            (64.0, 586.98),
            (96.0, 9409.0),
        ];
        let decay = [
            (0.0, 9.470),
            (2.0, 39.364),
            (32.0, 118.592),
            (64.0, 236.189),
            (127.0, 9976.8),
        ];
        let release = [
            (0.0, 9.470),
            (2.0, 38.206),
            (32.0, 115.160),
            (64.0, 229.447),
            (127.0, 9976.8),
        ];
        let sustain = [(2.0, 0.0063), (32.0, 0.1226), (64.0, 0.3083), (127.0, 1.0)];
        let close = |measured: f64, stated: f64| (measured / stated - 1.0).abs() < 0.01;
        for fs in RATES {
            for first in ENVELOPES {
                let rates = |position: f32| envelope_rates(&[position; PARAMS], first, fs);
                for (position, ms) in attack {
                    let measured = rise_ms(&rates(position), fs);
                    assert!(
                        close(measured, ms),
                        "{first} attack {position} at {fs} Hz: {measured}"
                    );
                }
                for (position, ms) in decay {
                    let measured = tau_ms(rates(position).decay, fs);
                    assert!(close(measured, ms), "{first} decay {position} at {fs} Hz");
                }
                for (position, ms) in release {
                    let measured = tau_ms(rates(position).release, fs);
                    assert!(close(measured, ms), "{first} release {position} at {fs} Hz");
                }
                for (position, level) in sustain {
                    let mut envelope = AttackDecay::default();
                    envelope.trigger();
                    // the attack at once, so the top sustain is reached within the second held
                    let mut params = [position; PARAMS];
                    params[first] = 0.0;
                    let rates = envelope_rates(&params, first, fs);
                    let held = (0..fs as usize).map(|_| envelope.tick(&rates, true)).last();
                    let db = 20.0 * (f64::from(held.unwrap()) / level).log10();
                    assert!(
                        db.abs() < 0.1,
                        "{first} sustain {position} at {fs} Hz: {db} dB"
                    );
                }
                assert_eq!(rates(0.0).sustain, 0.0);
            }
        }
    }

    #[test]
    fn cutoff_is_heard_at_its_curves_hz_and_the_keyboard_adds_twice_bs_hz() {
        let stated = [
            99.9, 990.1, 2492.2, 4921.2, 8427.0, 12471.6, 15977.8, 18407.4, 19836.9,
        ];
        let omega = |params: &[(usize, f32)], key: u8, fs: f64| {
            let mut all = vec![(AMOUNT, 0.0)];
            all.extend_from_slice(params);
            let mut module = Astolfo::new(&state(&all), fs);
            process(&mut module, 1, 1, &[(0, note(key, 127))]);
            module.voices[0].filter.as_ref().expect("sounding").omega()
        };
        for fs in RATES {
            for (i, stated) in stated.into_iter().enumerate() {
                let position = (16 * i).min(127) as f32;
                let hz = heard_hz(omega(&[(CUTOFF, position)], 45, fs));
                assert!(
                    (hz / stated - 1.0).abs() < 0.01,
                    "{position} at {fs} Hz: {hz} Hz"
                );
            }
            for (key, added) in [(45, 1382.3), (69, 5529.2), (93, 22116.8)] {
                let off = omega(&[(CUTOFF, 0.0)], key, fs);
                let on = omega(&[(CUTOFF, 0.0), (KEYBOARD, 1.0)], key, fs);
                assert!(
                    ((on - off) / added - 1.0).abs() < 0.01,
                    "key {key} at {fs} Hz"
                );
            }
        }
    }

    #[test]
    fn cutoff_rises_at_most_its_slew() {
        let state = state(&[(CUTOFF, 0.0), (AMOUNT, 127.0), (ENVELOPES[1], 16.0)]);
        for fs in RATES {
            let mut module = Astolfo::new(&state, fs);
            process(&mut module, 1, 1, &[(0, note(45, 127))]);
            let mut steepest: f64 = 0.0;
            for _ in 0..(0.2 * fs) as usize {
                let omega = |module: &Astolfo| module.voices[0].filter.as_ref().unwrap().omega();
                let before = omega(&module);
                one_sample(&mut module);
                steepest = steepest.max((omega(&module) - before) * fs);
            }
            let error_percent = 100.0 * (steepest / 5.5544e6 - 1.0);
            assert!(error_percent.abs() < 1.0, "{fs} Hz: {steepest} rad/s²");
        }
    }

    #[test]
    fn the_pad_indicator_trails_a_jump_of_x_by_at_most_0_005_a_chunk() {
        let state = state(&[(PAD_X, 0.0), (PAD_Y, 0.25)]);
        for fs in RATES {
            let mut module = Astolfo::new(&state, fs);
            let mut events = vec![Event {
                frame: 0,
                kind: EventKind::Param {
                    index: PAD_X as u16,
                    value: 1.0,
                },
            }];
            let (mut left, mut right) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
            let mut indicators = [0.0; 2];
            for blocks in 1..=(0.25 * fs) as usize / BLOCK {
                module.process(&mut Block::new(
                    &[],
                    [&mut left, &mut right],
                    Transport::default(),
                    &mut events,
                    &mut [],
                    &mut indicators,
                ));
                events.clear();
                let chunks = (blocks * BLOCK) as f64 / fs / CHUNK_S;
                let expected = (0.005 * chunks).min(1.0) as f32;
                assert!(
                    (indicators[0] - expected).abs() < 1e-5,
                    "{fs} Hz, {chunks} chunks: x {} against {expected}",
                    indicators[0],
                );
                assert_eq!(indicators[1], 0.25, "{fs} Hz: y stays");
            }
            assert_eq!(indicators[0], 1.0, "{fs} Hz: x arrives");
        }
    }

    #[test]
    fn sixteen_notes_sound_and_a_seventeenth_takes_the_oldest() {
        let mut module = Astolfo::new(&AstolfoState::default(), 48000.0);
        let held: Vec<_> = (40..56).map(|key| (0, note(key, 127))).collect();
        process(&mut module, BLOCK, BLOCK, &held);
        assert_eq!(keys(&module), (40..56).collect::<Vec<_>>());
        assert!(module.slots.iter().all(|slot| slot.sounding && slot.gate));
        let fade = cleo_dsp::time::samples(0.001, 48000.0) as usize;
        process(&mut module, fade + 1, BLOCK, &[(0, note(70, 127))]);
        assert_eq!(keys(&module)[0], 70, "the oldest held");
        process(
            &mut module,
            fade + 1,
            BLOCK,
            &[(0, note_off(45)), (0, note(71, 127))],
        );
        assert_eq!(keys(&module)[5], 71, "a released one before the held");
    }

    #[test]
    fn stolen_voice_fades_and_chord_starts_together() {
        let fs = 48000.0;
        let mut module = Astolfo::new(&AstolfoState::default(), fs);
        let fade = cleo_dsp::time::samples(0.001, fs) as usize;
        let held: Vec<_> = (40..56).map(|key| (0, note(key, 127))).collect();
        process(&mut module, BLOCK, BLOCK, &held);
        process(
            &mut module,
            BLOCK,
            BLOCK,
            &[(0, note_off(44)), (0, note_off(46))],
        );
        let chord = [60, 64, 67].map(|key| (0, note(key, 127)));
        process(&mut module, 1, 1, &chord);
        // The released voices 4 and 6 and the oldest held, 0, each fade for the chord.
        let mut expected = keys(&module);
        assert_eq!(
            &expected[..7],
            [40, 41, 42, 43, 44, 45, 46],
            "fading, not yet started"
        );
        for _ in 1..fade {
            one_sample(&mut module);
        }
        assert_eq!(keys(&module), expected, "the old notes still fade");
        one_sample(&mut module);
        (expected[4], expected[6], expected[0]) = (60, 64, 67);
        assert_eq!(
            keys(&module),
            expected,
            "all three start at the same sample"
        );
        for index in [0, 4, 6] {
            assert!(module.slots[index].gate && module.slots[index].sounding);
        }
        // A free voice waits for a stolen one of the same instant.
        let mut module = Astolfo::new(&AstolfoState::default(), fs);
        let held: Vec<_> = (40..55).map(|key| (0, note(key, 127))).collect();
        process(&mut module, BLOCK, BLOCK, &held);
        process(
            &mut module,
            fade,
            BLOCK,
            &[(0, note(60, 127)), (0, note(64, 127))],
        );
        assert_eq!((keys(&module)[15], keys(&module)[0]), (0, 40), "both wait");
        one_sample(&mut module);
        assert_eq!(
            (keys(&module)[15], keys(&module)[0]),
            (60, 64),
            "both start"
        );
    }

    #[test]
    fn no_release_tail_is_cut() {
        let state = state(&[(ENVELOPES[0] + 3, 32.0)]);
        let fs = 48000.0;
        let at = |s: f64| (s * fs) as usize;
        let mut module = Astolfo::new(&state, fs);
        let mut events: Vec<_> = (40..56).map(|key| (0, note(key, 127))).collect();
        events.extend((40..56).map(|key| (at(0.1), note_off(key))));
        process(&mut module, at(0.6), BLOCK, &events);
        assert!(
            module.slots.iter().all(|slot| slot.sounding && !slot.gate),
            "all 16 still release"
        );
        let t60_s = release_tau(32.0) * 1000.0_f64.ln();
        process(&mut module, at(2.0 * t60_s + 0.5), BLOCK, &[]);
        assert!(
            module.slots.iter().all(|slot| !slot.sounding),
            "each ends by its envelope"
        );
    }

    #[test]
    fn notes_take_their_bytes_and_midi_the_middle() {
        let mut state = AstolfoState::default();
        state.patterns[0].notes.push(crate::Note {
            step: 0,
            key: 60,
            length: 1,
            velocity: 100,
            cutoff: 127,
            balance: 0,
        });
        let mut module = Astolfo::new(&state, 48000.0);
        let events = [
            (0, EventKind::Pattern { index: 0, since: 0 }),
            (0, step(0)),
            (0, note(72, 32)),
        ];
        process(&mut module, BLOCK, BLOCK, &events);
        let [pattern, midi] = [0, 1].map(|i| module.slots[i].note);
        assert_eq!((pattern.key, pattern.velocity), (60, 100.0 / 127.0));
        assert_eq!(
            (pattern.cutoff, pattern.balance),
            ((63.0_f64 / 64.0).powi(3), -1.0)
        );
        assert_eq!((midi.key, midi.velocity), (72, 32.0 / 127.0));
        assert_eq!((midi.cutoff, midi.balance), (0.0, 0.0));
        process(&mut module, BLOCK, BLOCK, &[(0, step(1))]);
        assert!(!module.slots[0].gate && module.slots[1].gate, "a step long");
        process(&mut module, BLOCK, BLOCK, &[(0, EventKind::Stop)]);
        assert!(!module.slots[1].gate, "a stop ends every note");
    }

    #[test]
    fn velocity_scales_its_voice() {
        let state = sine_state(&[]);
        for fs in RATES {
            let len = (0.1 * fs) as usize;
            let db = |velocity| rms_db(&play_notes(&state, fs, len, &[(0, note(60, velocity))]));
            for velocity in [32, 64] {
                let measured = db(velocity) - db(127);
                let stated = 20.0 * (f64::from(velocity) / 127.0).log10();
                assert!(
                    (measured - stated).abs() < 0.1,
                    "{velocity} at {fs} Hz: {measured} dB"
                );
            }
        }
    }

    #[test]
    fn silent_without_a_note_and_after_a_released_chord() {
        for fs in RATES {
            let y = play_notes(&AstolfoState::default(), fs, fs as usize, &[]);
            assert!(y.iter().all(|&x| x == 0.0));
            for params in [&[][..], &[(CUTOFF, 0.0), (RESONANCE, 127.0)]] {
                let state = state(params);
                let released = (0.125 * fs) as usize;
                let mut events: Vec<_> = [48, 52, 55].map(|key| (0, note(key, 127))).to_vec();
                events.extend([48, 52, 55].map(|key| (released, note_off(key))));
                let release = state.params[ENVELOPES[0] + 3];
                let t60_s = release_tau(release) * 1000.0_f64.ln();
                let bound = released + ((2.0 * t60_s + 1.0) * fs) as usize;
                let y = play_notes(&state, fs, bound + 1, &events);
                let silent = silent_from(&y).expect("the chord ends");
                assert!(silent <= bound, "{params:?} at {fs} Hz: {silent}");
                assert!(y[..silent].iter().any(|&x| x != 0.0), "the chord sounds");
            }
        }
    }

    /// A destination's law on `modulated`'s values, given the LFO's output.
    type Law = fn(&mut [f64; 8], f64);
    // `modulated`'s order
    const CUT: usize = 0;
    const VOL: usize = 1;
    const A: usize = 2;
    const B: usize = 3;
    const X: usize = 4;
    const Y: usize = 5;
    const DEPTH: usize = 6;
    const BAL: usize = 7;

    /// The controls' values the LFOs move.
    fn modulated(c: &Controls) -> [f64; 8] {
        [
            c.cutoff,
            f64::from(c.volume),
            c.pitch[0],
            c.pitch[1],
            f64::from(c.pad[0]),
            f64::from(c.pad[1]),
            c.depth,
            c.balance,
        ]
    }

    fn lfo_state(lfo: usize, wave: f32, amount: f32, destination: f32) -> Vec<(usize, f32)> {
        let first = LFOS[lfo];
        vec![
            (first + WAVE_OFFSET, wave),
            (first + AMOUNT_OFFSET, amount),
            (first + DESTINATION_OFFSET, destination),
        ]
    }

    const SQUARE: f32 = 1.0;
    const FALLING: f32 = 2.0;
    const RISING: f32 = 3.0;
    const SINE: f32 = 0.0;

    #[test]
    fn lfo2_pitch_is_continuous() {
        let mut params = lfo_state(1, SINE, 127.0, TO_A_PITCH as f32);
        params.push((LFOS[1], 127.0));
        let state = sine_state(&params);
        let amount = LFO_CURVES[1].amount(127.0);
        for fs in RATES {
            let mut module = Astolfo::new(&state, fs);
            process(&mut module, 1, 1, &[(0, note(57, 127))]);
            let lfo_cycles = LFO_CURVES[1].rate_hz(127.0) / fs;
            let mut worst: f64 = 0.0;
            for n in 1..(0.1 * fs) as usize {
                let before = module.voices[0].phases[0];
                one_sample(&mut module);
                let moved = (module.voices[0].phases[0] - before).rem_euclid(1.0);
                let l = amount * (TAU * n as f64 * lfo_cycles).sin();
                let stated = key_hz(57.0) * fine(64.0) * l.exp2() / fs;
                worst = worst.max((1200.0 * (moved / stated).log2()).abs());
            }
            assert!(worst < 1.0, "{fs} Hz: {worst} cents");
        }
    }

    #[test]
    fn both_lfos_run_at_their_rates_and_lfo1_under_lfo2() {
        let curve = |t: f64, k: f64| (k * t).exp_m1() / k.exp_m1();
        // a rising ramp at amount 1 moves by twice its cycles a sample
        let measure = |params: &[(usize, f32)], lfo: usize, fs: f64| {
            let mut module = Astolfo::new(&state(params), fs);
            let read = |c: &Controls| if lfo == 0 { c.cutoff } else { c.balance };
            let first = read(&module.controls());
            let amount = LFO_CURVES[lfo].amount(127.0);
            (read(&module.controls()) - first) / (2.0 * amount) * fs
        };
        for fs in RATES {
            for position in [0.0, 32.0, 64.0, 96.0, 127.0] {
                let t = f64::from(position) / 127.0;
                let lfo2_hz = 0.05 + 19.95 * curve(t, 7.02762);
                let lfo1_hz = 0.0125 + 4.9875 * curve(t, 6.30725);
                let mut lfo2 = lfo_state(1, RISING, 127.0, TO_BALANCE as f32);
                lfo2.extend([(LFOS[1], position), (BALANCE, 0.0)]);
                let measured = measure(&lfo2, 1, fs);
                assert!(
                    (measured / lfo2_hz - 1.0).abs() < 0.01,
                    "LFO 2 at {position}, {fs} Hz"
                );
                let mut lfo1 = lfo_state(0, RISING, 127.0, TO_CUTOFF as f32);
                lfo1.extend([(LFOS[0], position), (CUTOFF, 0.0)]);
                let measured = measure(&lfo1, 0, fs);
                assert!(
                    (measured / (lfo1_hz * 4.0625) - 1.0).abs() < 0.01,
                    "LFO 1 at {position}, {fs} Hz"
                );
                // LFO 2 at phase 0: the square at −amount, the falling ramp at +amount
                for (wave, amount, sign) in [(SQUARE, 127.0, -1.0), (FALLING, 64.0, 1.0)] {
                    let mut under = lfo1.clone();
                    under.extend(lfo_state(1, wave, amount, TO_LFO1_RATE as f32));
                    let l = sign * curve(f64::from(amount) / 127.0, 3.25387);
                    let stated = lfo1_hz * (0.125 + 3.9375 * (1.0 + l));
                    let measured = measure(&under, 0, fs);
                    assert!(
                        (measured / stated - 1.0).abs() < 0.01,
                        "LFO 1 at {position} under LFO 2 at {l}, {fs} Hz: {measured}"
                    );
                }
            }
        }
    }

    #[test]
    fn each_lfo_destination_follows_its_law() {
        let knobs = [
            (BALANCE, 64.0),
            (CUTOFF, 64.0),
            (FM, 64.0),
            (PAD_X, 0.5),
            (PAD_Y, 0.25),
        ];
        let at_rest = modulated(&Astolfo::new(&state(&knobs), 48000.0).controls());
        let laws: [[(usize, Law); 4]; 2] = [
            [
                (TO_CUTOFF, |v, l| v[CUT] += l),
                (TO_VOLUME, |v, l| v[VOL] *= 1.0 + l),
                (TO_B_PITCH, |v, l| v[B] *= 1.0 + l / 2.0),
                (TO_PAD_X, |v, l| v[X] = (v[X] + l).clamp(0.0, 1.0)),
            ],
            [
                (TO_BOTH_PITCHES, |v, l| {
                    v[A] *= 1.0 + l / 2.0;
                    v[B] *= 1.0 + l / 2.0;
                }),
                (TO_BALANCE, |v, l| v[BAL] += l),
                (TO_A_PITCH, |v, l| v[A] *= l.exp2()),
                (TO_PAD_Y, |v, l| v[Y] = (v[Y] + l).clamp(0.0, 1.0)),
            ],
        ];
        let fm: Law = |v, l| v[DEPTH] *= (0.1 + 0.95 * (1.0 + l)) / 1.05;
        let mut cases: Vec<(usize, usize, Law)> = (0..2)
            .flat_map(|lfo| laws[lfo].map(|(destination, law)| (lfo, destination, law)))
            .collect();
        cases.push((0, TO_FM, fm));
        for (lfo, destination, law) in cases {
            for (wave, sign) in [(SQUARE, -1.0), (FALLING, 1.0)] {
                for amount in [32.0, 127.0] {
                    let mut params = knobs.to_vec();
                    params.extend(lfo_state(lfo, wave, amount, destination as f32));
                    let measured = modulated(&Astolfo::new(&state(&params), 48000.0).controls());
                    let mut stated = at_rest;
                    law(&mut stated, sign * LFO_CURVES[lfo].amount(amount));
                    for (i, (measured, stated)) in measured.iter().zip(stated).enumerate() {
                        assert!(
                            (measured - stated).abs() < 1e-6,
                            "LFO {} to {destination} at {amount}, sign {sign}: value {i} is \
                             {measured}, not {stated}",
                            lfo + 1
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn control_extremes_stay_finite_and_under_48_dbfs_a_voice_and_72_the_sum() {
        // Q 100 lifts a wave of peak 1 by 40 dB at the cutoff, the volume LFO doubles it, 2 dB
        // for the balance and the noise; 16 voices in phase 24 dB more
        let (voice_ceiling, sum_ceiling) = (10.0_f32.powf(48.0 / 20.0), 10.0_f32.powf(72.0 / 20.0));
        let extremes = |desc: &ParamDesc| match desc.steps {
            Steps::Labels(labels) if labels.len() <= 5 => {
                (0..labels.len()).map(|i| i as f32).collect()
            }
            _ => vec![desc.min, desc.max],
        };
        let loud = [
            (RESONANCE, 127.0),
            (CUTOFF, 16.0),
            (AMOUNT, 127.0),
            (FM, 127.0),
            (LFOS[0], 127.0),
            (LFOS[0] + AMOUNT_OFFSET, 127.0),
            (LFOS[1], 127.0),
            (LFOS[1] + AMOUNT_OFFSET, 127.0),
        ];
        let chord: Vec<_> = (0..16)
            .map(|i| (0, note((8 * i + 7).min(127), 127)))
            .collect();
        for fs in RATES {
            let len = (0.1 * fs) as usize;
            let released = len / 2;
            let render = |state: &AstolfoState, keys: &[(usize, EventKind)]| {
                let mut events = keys.to_vec();
                events.extend(keys.iter().map(|&(_, kind)| {
                    let EventKind::Midi(Midi::NoteOn { key, .. }) = kind else {
                        unreachable!()
                    };
                    (released, note_off(key))
                }));
                let y = play_notes(state, fs, len, &events);
                assert!(y.iter().all(|x| x.is_finite()), "NaN or infinity");
                y.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()))
            };
            for base in [&[][..], &loud] {
                // the voices sum linearly: the chord on each base, each control's ends a voice
                let peak = render(&state(base), &chord);
                assert!(peak < sum_ceiling, "16 voices on {base:?}, {fs} Hz: {peak}");
                for (index, desc) in ASTOLFO.params.iter().enumerate() {
                    for value in extremes(desc) {
                        let mut params = base.to_vec();
                        params.push((index, value));
                        let state = state(&params);
                        for key in [0, 64, 127] {
                            let peak = render(&state, &[(0, note(key, 127))]);
                            assert!(
                                peak < voice_ceiling,
                                "{} at {value} on {base:?}, key {key}, {fs} Hz: {peak}",
                                desc.id
                            );
                        }
                    }
                }
            }
        }
    }
}
