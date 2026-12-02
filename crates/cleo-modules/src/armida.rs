//! Armida: an 8-voice chord synthesizer. Each voice mixes two band-limited oscillators and a
//! shared noise into a multimode filter, under two envelopes, two LFOs and a modulation matrix;
//! the sound is a preset, played through six pad pages and the cutoff and resonance knobs.

use crate::angelica::{BankOscillator, RollOff, bank_oscillators};
use crate::note_block::{
    BARS, KEYS, MIDDLE, Note, NotePattern, NotePlayer, Play, STEPS_A_BAR, Slot, Turn, VoicePolicy,
    shifted,
};
use crate::rodomonte::key_hz;
use crate::{PATTERNS, Pattern, PatternNote, PatternNotes, State};
use cleo_dsp::{
    AttackDecay, AttackDecayRates, BAND_EDGE, BlepTable, Noise, Response, Smoother, Svf, time,
};
use cleo_module::{
    Block, Chord, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::{LN_10, PI, TAU};
use std::ops::{Range, RangeInclusive};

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

/// A pad page's axis showing its value in `unit`.
const fn shown_pad(
    id: &'static str,
    name: &'static str,
    default: f32,
    unit: Unit,
    shown: fn(f32) -> f32,
) -> ParamDesc {
    ParamDesc {
        unit: Some(unit),
        shown: Some(shown),
        ..pad(id, name, default)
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
        position("bell-gain", "armida-bell-gain", 0.9453),
        position("osc1-fine", "armida-osc1-fine", 0.5),
        position("osc1-coarse", "armida-osc1-coarse", 0.5),
        position("amp-decay", "armida-amp-decay", 0.5703),
        position("amp-sustain", "armida-amp-sustain", 0.6719),
        position("mod-attack", "armida-mod-attack", 0.0),
        position("mod-decay", "armida-mod-decay", 0.625),
        position("mod-sustain", "armida-mod-sustain", 0.2177),
        position("mod-release", "armida-mod-release", 0.4297),
        position("mod-start", "armida-mod-start", 0.0081),
        position("mod-peak", "armida-mod-peak", 1.0),
        position("mod-end", "armida-mod-end", 0.0),
        position("lfo2-rate", "armida-lfo2-rate", 0.0484),
        position("lfo1-rate", "armida-lfo1-rate", 0.3828),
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
        position("mod-env-osc2-width", "armida-mod-env-osc2-width", 0.4297),
        route("mod-env-osc2-level", "armida-mod-env-osc2-level"),
        route("mod-env-osc2-shape", "armida-mod-env-osc2-shape"),
        route("mod-env-cutoff", "armida-mod-env-cutoff"),
        route("mod-env-resonance", "armida-mod-env-resonance"),
        position("lfo1-osc1-width", "armida-lfo1-osc1-width", 0.2734),
        position("lfo1-osc1-level", "armida-lfo1-osc1-level", 0.4688),
        position("lfo1-osc1-shape", "armida-lfo1-osc1-shape", 0.2969),
        position("lfo1-osc2-width", "armida-lfo1-osc2-width", 0.7578),
        position("lfo1-osc2-level", "armida-lfo1-osc2-level", 0.5625),
        route("lfo1-osc2-shape", "armida-lfo1-osc2-shape"),
        route("lfo1-resonance", "armida-lfo1-resonance"),
        route("lfo1-lfo2-rate", "armida-lfo1-lfo2-rate"),
        route("lfo1-lfo2-width", "armida-lfo1-lfo2-width"),
        position("lfo2-osc1-pitch", "armida-lfo2-osc1-pitch", 0.5078),
        position("lfo2-osc1-width", "armida-lfo2-osc1-width", 0.6406),
        position("lfo2-osc1-level", "armida-lfo2-osc1-level", 0.5312),
        position("lfo2-osc1-shape", "armida-lfo2-osc1-shape", 0.6406),
        route("lfo2-osc2-pitch", "armida-lfo2-osc2-pitch"),
        position("lfo2-osc2-width", "armida-lfo2-osc2-width", 0.6172),
        route("lfo2-osc2-level", "armida-lfo2-osc2-level"),
        position("lfo2-osc2-shape", "armida-lfo2-osc2-shape", 0.6484),
        position("lfo2-cutoff", "armida-lfo2-cutoff", 0.8672),
        route("lfo2-resonance", "armida-lfo2-resonance"),
        position("lfo2-lfo1-rate", "armida-lfo2-lfo1-rate", 0.5078),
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
        shown_pad(
            "mix-balance",
            "armida-mix-balance",
            0.5078,
            Unit::Percent,
            percent,
        ),
        shown_pad("mix-noise", "armida-mix-noise", 0.0484, Unit::Db, noise_db),
        shown_pad(
            "osc2-fine",
            "armida-osc2-fine",
            0.5859,
            Unit::Cents,
            fine_cents,
        ),
        shown_pad(
            "osc2-coarse",
            "armida-osc2-coarse",
            0.5078,
            Unit::Semitones,
            coarse_semitones,
        ),
        shown_pad(
            "amp-release",
            "armida-amp-release",
            0.7734,
            Unit::Ms,
            time_ms,
        ),
        shown_pad("amp-attack", "armida-amp-attack", 0.6875, Unit::Ms, time_ms),
        shown_pad(
            "lfo1-cutoff",
            "armida-lfo1-cutoff",
            0.1935,
            Unit::Semitones,
            lfo1_cutoff_semitones,
        ),
        shown_pad(
            "lfo1-pitch",
            "armida-lfo1-pitch",
            0.0,
            Unit::Semitones,
            lfo1_pitch_semitones,
        ),
        shown_pad(
            "osc1-shape",
            "armida-osc1-shape",
            1.0,
            Unit::Percent,
            percent,
        ),
        shown_pad(
            "osc1-width",
            "armida-osc1-width",
            0.6875,
            Unit::Percent,
            width_percent,
        ),
        shown_pad(
            "osc2-shape",
            "armida-osc2-shape",
            0.5234,
            Unit::Percent,
            percent,
        ),
        shown_pad(
            "osc2-width",
            "armida-osc2-width",
            0.4766,
            Unit::Percent,
            width_percent,
        ),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(cutoff_hz),
            ..knob("cutoff", "armida-cutoff", 0.6457)
        },
        knob("resonance", "armida-resonance", 0.0866),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const PARAMS: usize = 81;

/// The cutoff knob's Hz, even in pitch from 30 Hz to 20 kHz.
fn knob_hz(position: f64) -> f64 {
    30.0 * (2000.0_f64 / 3.0).powf(position)
}

fn cutoff_hz(position: f32) -> f32 {
    knob_hz(f64::from(position)) as f32
}

/// Osc 1's share, or a wave's shape as the pulse's share.
fn percent(position: f32) -> f32 {
    100.0 * position
}

fn noise_db(y: f32) -> f32 {
    100.0 * (y - 1.0)
}

fn fine_cents(position: f32) -> f32 {
    (1200.0 * fine(position).log2()) as f32
}

fn coarse_semitones(position: f32) -> f32 {
    ((48.0 * f64::from(position.clamp(0.0, 1.0))).floor() - 24.0) as f32
}

fn time_ms(position: f32) -> f32 {
    (1000.0 * time_s(position)) as f32
}

/// LFO 1's swing of the cutoff at its peaks, ±4 octaves at most.
fn lfo1_cutoff_semitones(x: f32) -> f32 {
    (48.0 * broken_line(&AMOUNT_POINTS, f64::from(x))) as f32
}

/// LFO 1's swing of both pitches at its peaks, ±2 octaves at most.
fn lfo1_pitch_semitones(y: f32) -> f32 {
    (24.0 * broken_line(&AMOUNT_POINTS, f64::from(y))) as f32
}

/// The width's share of the period, 0 to 50 %, before the bank's clamps.
fn width_percent(y: f32) -> f32 {
    50.0 * y
}

/// A chord's mode: the first three set its rows, Auto snaps an edit to the nearest chord type,
/// Custom keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChordMode {
    #[default]
    Major,
    DominantSeventh,
    MajorSeventh,
    Auto,
    Custom,
}

impl ChordMode {
    /// The rows Major, Dominant 7th and Major 7th set on row 0; the others set none.
    pub fn rows(self) -> Option<u16> {
        match self {
            Self::Major => Some(0b1001_0001),
            Self::DominantSeventh => Some(0b100_1001_0001),
            Self::MajorSeventh => Some(0b1000_1001_0001),
            Self::Auto | Self::Custom => None,
        }
    }
}

/// The 12 rows' bits, row `r` the semitone `r` above the key.
const ROWS: u16 = 0xfff;

/// A chord of the pattern; the edge rule clamps a file's values where they are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "ChordFile", from = "ChordFile")]
pub struct ArmidaChord {
    /// In sixteenths from the pattern's start.
    pub start: u16,
    pub length: u16,
    /// Bit `r` for row `r`.
    pub rows: u16,
    pub mode: ChordMode,
    /// 0–4: octave 2 puts row 0 at key 60.
    pub octave: u8,
    pub inversion: u8,
    /// The octaves below the chord that row 0's bass sounds, 0 for none (0–2).
    pub bass: u8,
}

/// The chord a press on an empty step adds.
impl Default for ArmidaChord {
    fn default() -> Self {
        Self {
            start: 0,
            length: 1,
            rows: 0b1001_0001,
            mode: ChordMode::Major,
            octave: 2,
            inversion: 0,
            bass: 0,
        }
    }
}

impl ArmidaChord {
    /// Over C, ascending: the set rows from `12 (octave + 3)`, those below the inversion an
    /// octave up; a bass adds row 0's pitch class `bass` octaves under them and, in a chord of
    /// more than three rows, leaves row 0's own key out.
    pub fn keys(&self) -> Vec<u8> {
        let rows: Vec<u8> = (0..12).filter(|row| self.rows & (1 << row) != 0).collect();
        if rows.is_empty() {
            return Vec::new();
        }
        let root = 12 * (self.octave.min(4) + 3);
        let bass = self.bass.min(2);
        let inversion = usize::from(self.inversion).min(rows.len() - 1);
        let row_0_left_out = (bass > 0) && (rows.len() > 3);
        let mut keys: Vec<u8> = (rows.iter().enumerate())
            .filter(|&(_, &row)| !(row_0_left_out && (row == 0)))
            .map(|(i, &row)| root + row + if i < inversion { 12 } else { 0 })
            .collect();
        if bass > 0 {
            keys.push(root - 12 * bass);
        }
        keys.sort_unstable();
        keys
    }

    /// The inversion follows the rows down to the highest one they have.
    pub fn set_rows(&mut self, rows: u16) {
        self.rows = rows & ROWS;
        let highest = (self.rows.count_ones() as u8).saturating_sub(1);
        self.inversion = self.inversion.min(highest);
    }
}

/// The mode by its name, since `ron::Value` keeps no variant's name.
const MODE_NAMES: [(ChordMode, &str); 5] = [
    (ChordMode::Major, "major"),
    (ChordMode::DominantSeventh, "dominant-7th"),
    (ChordMode::MajorSeventh, "major-7th"),
    (ChordMode::Auto, "auto"),
    (ChordMode::Custom, "custom"),
];

/// A chord in a file: its rows as a list and its mode by name.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct ChordFile {
    start: u16,
    length: u16,
    rows: Vec<u8>,
    mode: String,
    octave: u8,
    inversion: u8,
    bass: u8,
}

impl Default for ChordFile {
    fn default() -> Self {
        ArmidaChord::default().into()
    }
}

impl From<ArmidaChord> for ChordFile {
    fn from(chord: ArmidaChord) -> Self {
        let (_, mode) = (MODE_NAMES.iter())
            .find(|&&(mode, _)| mode == chord.mode)
            .expect("every mode named");
        Self {
            start: chord.start,
            length: chord.length,
            rows: (0..12).filter(|row| chord.rows & (1 << row) != 0).collect(),
            mode: (*mode).to_owned(),
            octave: chord.octave,
            inversion: chord.inversion,
            bass: chord.bass,
        }
    }
}

/// A row past 11 is dropped; an unknown mode is Custom, which keeps the rows as saved.
impl From<ChordFile> for ArmidaChord {
    fn from(file: ChordFile) -> Self {
        Self {
            start: file.start,
            length: file.length,
            rows: (file.rows.into_iter())
                .filter(|&row| row < 12)
                .fold(0, |set, row| set | (1 << row)),
            mode: (MODE_NAMES.iter())
                .find(|&&(_, name)| name == file.mode)
                .map_or(ChordMode::Custom, |&(mode, _)| mode),
            octave: file.octave,
            inversion: file.inversion,
            bass: file.bass,
        }
    }
}

/// Chords that do not overlap, their keys derived as they play; a chord past the pattern's end
/// is kept and hidden.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArmidaPattern {
    /// 1, 2, 4 or 8.
    pub bars: u8,
    pub chords: Vec<ArmidaChord>,
}

impl Default for ArmidaPattern {
    fn default() -> Self {
        Self {
            bars: 1,
            chords: Vec::new(),
        }
    }
}

impl ArmidaPattern {
    /// What the module plays: each chord's keys over its span at velocity 127, as the original
    /// wrote them.
    fn played(&self) -> NotePattern {
        let notes = (self.chords.iter())
            .flat_map(|chord| {
                chord.keys().into_iter().map(|key| Note {
                    step: chord.start,
                    key,
                    length: chord.length,
                    velocity: 127,
                    cutoff: MIDDLE,
                    balance: MIDDLE,
                })
            })
            .collect();
        NotePattern {
            bars: self.bars,
            notes,
        }
    }
}

/// The chords' keys over C, read-only: the chord view edits the chords.
impl PatternNotes for ArmidaPattern {
    fn notes(&self) -> Vec<PatternNote> {
        self.played().notes()
    }

    fn steps(&self) -> u16 {
        u16::from(self.bars.clamp(1, 8)) * STEPS_A_BAR
    }

    fn keys(&self) -> RangeInclusive<u8> {
        KEYS
    }

    fn lengths(&self) -> bool {
        true
    }

    fn bars(&self) -> Option<&'static [u8]> {
        Some(&BARS)
    }

    fn set_steps(&mut self, steps: u16) {
        self.bars = (steps / STEPS_A_BAR).clamp(1, 8) as u8;
    }

    fn add(&mut self, _note: PatternNote) {}

    fn move_note(&mut self, _from: (u16, u8), _to: (u16, u8)) {}

    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, _at: (u16, u8), _velocity: u8) {}

    fn delete(&mut self, _at: (u16, u8)) {}
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArmidaState {
    #[serde(skip)]
    // boxed: 81 parameters would make it the largest `ModuleState` by far
    params: Box<[f32; PARAMS]>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<ArmidaPattern>,
}

impl Default for ArmidaState {
    fn default() -> Self {
        Self {
            params: Box::new(std::array::from_fn(|i| ARMIDA.params[i].default)),
            patterns: vec![ArmidaPattern::default(); usize::from(PATTERNS)],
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
        Some(Pattern::Armida(ArmidaPattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Armida(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        let played = pattern.played();
        self.patterns[usize::from(index)] = pattern;
        Box::new((index, played))
    }
}

const BELL_GAIN: usize = 0;
const OSC1_FINE: usize = 1;
const OSC1_COARSE: usize = 2;
const AMP_DECAY: usize = 3;
const AMP_SUSTAIN: usize = 4;
const MOD_ATTACK: usize = 5;
const MOD_DECAY: usize = 6;
const MOD_SUSTAIN: usize = 7;
const MOD_RELEASE: usize = 8;
const MOD_START: usize = 9;
const MOD_PEAK: usize = 10;
const MOD_END: usize = 11;
/// LFO 1's and LFO 2's.
const LFO_RATES: [usize; 2] = [13, 12];
const LFO_WIDTHS: [usize; 2] = [15, 14];
/// The first of the oscillators' routes from ADSR 1: oscillator 1's pitch, width, level and
/// shape, then oscillator 2's.
const AMP_ENV_ROUTES: usize = 16;
const VELOCITY_LEVELS: usize = 26;
const VELOCITY_CUTOFF: usize = 27;
/// ADSR 2's routes, as ADSR 1's.
const MOD_ENV_ROUTES: usize = 28;
/// LFO 1's routes to oscillator 1's width, level and shape, then oscillator 2's.
const LFO1_OSC_ROUTES: usize = 38;
/// LFO 2's routes, as ADSR 1's.
const LFO2_OSC_ROUTES: usize = 47;
/// A source's routes into the cutoff and the resonance, after its oscillators' eight.
const FILTER_ROUTES: usize = 8;
const LFO1_RESONANCE: usize = 44;
/// The other LFO's routes into LFO 1's and LFO 2's rate, and into their widths.
const LFO_RATE_ROUTES: [usize; 2] = [57, 45];
const LFO_WIDTH_ROUTES: [usize; 2] = [58, 46];
/// Only a preset sets them: a change frees every voice.
const SWITCHES: Range<usize> = 59..67;
const FILTER_MODE: usize = 59;
const SYNC: usize = 60;
const AMP_MODE: usize = 61;
const MOD_MODE: usize = 62;
/// LFO 1's and LFO 2's.
const LFO_SHAPE_SWITCHES: [usize; 2] = [64, 63];
const KEY_TRACKING: usize = 65;
const TEMPO_SYNC: usize = 66;
const MIX_BALANCE: usize = 67;
const MIX_NOISE: usize = 68;
const OSC2_FINE: usize = 69;
const OSC2_COARSE: usize = 70;
const AMP_RELEASE: usize = 71;
const AMP_ATTACK: usize = 72;
/// Page 4's `x`: LFO 1 into the cutoff.
const LFO1_CUTOFF: usize = 73;
/// Page 4's `y`: LFO 1 into both oscillators' pitch.
const LFO1_PITCH: usize = 74;
const OSC1_SHAPE: usize = 75;
const OSC1_WIDTH: usize = 76;
const OSC2_SHAPE: usize = 77;
const OSC2_WIDTH: usize = 78;
const CUTOFF: usize = 79;
const RESONANCE: usize = 80;

const AMP_TIMES: [usize; 3] = [AMP_ATTACK, AMP_DECAY, AMP_RELEASE];
const MOD_TIMES: [usize; 3] = [MOD_ATTACK, MOD_DECAY, MOD_RELEASE];
const MOD_LEVELS: [usize; 4] = [MOD_START, MOD_PEAK, MOD_SUSTAIN, MOD_END];
/// The matrix's sources: ADSR 1's linear level, ADSR 2's, LFO 1, LFO 2 and the velocity.
const SOURCES: usize = 5;
/// An oscillator's destinations: pitch, width, level, shape.
const PITCH: usize = 0;
const LEVEL: usize = 2;

const LOOP: usize = 1;
const ONE_SHOT: usize = 2;

const SINE: usize = 0;
const FALLING: usize = 1;
const RISING: usize = 2;
const SQUARE: usize = 3;

const LOW_PASS: usize = 0;
const HIGH_PASS: usize = 1;
const BAND_PASS: usize = 2;
const BELL: usize = 3;
const NOTCH: usize = 4;
const LADDER: usize = 5;
/// A voice's fade once ADSR 1 has ended.
const FADE_S: f64 = 0.001;
/// The logistic map's step, in periods.
const LOGISTIC_STEP: f64 = 0.4;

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
const AMOUNT_POINTS: [(f64, f64); 5] = [
    (0.0, 0.0),
    (0.2, 0.01),
    (0.4, 0.125),
    (0.6, 0.25),
    (1.0, 1.0),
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
    (f64::from(coarse_semitones(position)) / 12.0).exp2()
}

fn fine(position: f32) -> f64 {
    broken_line(&FINE_POINTS, f64::from(position))
}

/// An envelope segment's time in seconds, 3 ms to 10.002 s.
fn time_s(position: f32) -> f64 {
    (2.0 + 10_f64.powf(4.0 * f64::from(position))) / 1000.0
}

/// A route's amount at its position: odd about the centre, 0 there.
fn amount(position: f32) -> f64 {
    let x = 2.0 * f64::from(position) - 1.0;
    x.signum() * broken_line(&AMOUNT_POINTS, x.abs())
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

/// An envelope's attack, decay and release in samples.
fn segments(params: &[f32; PARAMS], times: [usize; 3], fs: f64) -> [u32; 3] {
    times.map(|index| time::samples(time_s(params[index]), fs) as u32)
}

/// ADSR 1's rates and segments.
fn amp_envelope(params: &[f32; PARAMS], sustain: f32, fs: f64) -> (AttackDecayRates, [u32; 3]) {
    let [attack, decay, release] = AMP_TIMES.map(|index| time_s(params[index]));
    let rates = AttackDecayRates::cut(attack, decay, release, sustain, fs);
    (rates, segments(params, AMP_TIMES, fs))
}

/// A linear envelope's levels and segments.
#[derive(Clone, Copy, Debug)]
struct Linear {
    start: f64,
    peak: f64,
    sustain: f64,
    end: f64,
    samples: [u32; 3],
}

impl Linear {
    /// Each level `2u − 1` of its position; the sustain 0.01 under it, as the original's.
    fn new([start, peak, sustain, end]: [f32; 4], samples: [u32; 3]) -> Self {
        let level = |position: f32| 2.0 * f64::from(position) - 1.0;
        Self {
            start: level(start),
            peak: level(peak),
            sustain: level(sustain) - 0.01,
            end: level(end),
            samples,
        }
    }

    /// ADSR 1 before its curve: from −1 to 1, to its sustain and back to −1.
    fn amp(sustain: f32, samples: [u32; 3]) -> Self {
        Self::new([0.0, 1.0, sustain, 0.0], samples)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Segment {
    Attack,
    Decay,
    Sustain,
    Release,
    #[default]
    Ended,
}

/// Linear segments of a [`Linear`]; it holds the end's level once released.
#[derive(Clone, Debug, Default)]
struct Ramp {
    level: f64,
    segment: Segment,
    step: f64,
    left: u32,
    target: f64,
}

impl Ramp {
    fn at(level: f64) -> Self {
        Self {
            level,
            ..Self::default()
        }
    }

    fn is_attacking(&self) -> bool {
        self.segment == Segment::Attack
    }

    /// The attack from the level it has at the attack's slope; over the attack's whole time when
    /// it has no slope or the level lies farther from the peak than the start.
    fn trigger(&mut self, linear: &Linear) {
        let span = (linear.peak - linear.start).abs();
        let share = if span > 0.0 {
            ((linear.peak - self.level).abs() / span).min(1.0)
        } else {
            1.0
        };
        let samples = (share * f64::from(linear.samples[0])).round() as u32;
        self.begin(Segment::Attack, linear.peak, samples);
    }

    fn begin(&mut self, segment: Segment, target: f64, samples: u32) {
        self.segment = segment;
        self.target = target;
        self.left = samples.max(1);
        self.step = (target - self.level) / f64::from(self.left);
    }

    /// A release falls from the level the gate's end finds.
    fn tick(&mut self, linear: &Linear, gate: bool) -> f64 {
        if !gate
            && matches!(
                self.segment,
                Segment::Attack | Segment::Decay | Segment::Sustain
            )
        {
            self.begin(Segment::Release, linear.end, linear.samples[2]);
        }
        match self.segment {
            Segment::Sustain => self.level = linear.sustain,
            Segment::Ended => {}
            Segment::Attack | Segment::Decay | Segment::Release => {
                self.left -= 1;
                if self.left > 0 {
                    self.level += self.step;
                } else {
                    self.level = self.target;
                    match self.segment {
                        Segment::Attack => {
                            self.begin(Segment::Decay, linear.sustain, linear.samples[1]);
                        }
                        Segment::Decay => self.segment = Segment::Sustain,
                        _ => self.segment = Segment::Ended,
                    }
                }
            }
        }
        self.level
    }
}

/// An envelope's mode: held while the key is, looping attack, decay and release while it is,
/// or released when the decay ends.
#[derive(Clone, Debug, Default)]
struct Cycle {
    /// Samples since the attack ended.
    since: u32,
}

impl Cycle {
    /// The gate the envelope sees, and whether its attack restarts.
    fn gate(
        &mut self,
        attacking: bool,
        samples: [u32; 3],
        mode: usize,
        gate: bool,
    ) -> (bool, bool) {
        self.since = if attacking {
            0
        } else {
            self.since.saturating_add(1)
        };
        let [_, decay, release] = samples;
        match mode {
            LOOP => {
                let again = gate && (self.since >= decay.saturating_add(release));
                if again {
                    self.since = 0;
                }
                (gate && (self.since < decay), again)
            }
            ONE_SHOT => (gate && (self.since < decay), false),
            _ => (gate, false),
        }
    }
}

/// ADSR 1 on its curve, and its linear level for the matrix.
#[derive(Default)]
struct Amp {
    envelope: AttackDecay,
    linear: Ramp,
    cycle: Cycle,
}

impl Amp {
    fn started(linear: &Linear) -> Self {
        let mut amp = Self {
            linear: Ramp::at(linear.start),
            ..Self::default()
        };
        amp.envelope.trigger();
        amp.linear.trigger(linear);
        amp
    }

    /// From the level it has, on the attack's curve, when it loops.
    fn tick(
        &mut self,
        rates: &AttackDecayRates,
        linear: &Linear,
        mode: usize,
        gate: bool,
    ) -> (f32, f64) {
        let attacking = self.envelope.is_attacking();
        let (gate, again) = self.cycle.gate(attacking, linear.samples, mode, gate);
        if again {
            self.envelope.trigger();
            self.linear.trigger(linear);
        }
        (
            self.envelope.tick(rates, gate),
            self.linear.tick(linear, gate),
        )
    }
}

/// ADSR 2: a matrix source only; its end frees nothing.
#[derive(Default)]
struct Modulator {
    ramp: Ramp,
    cycle: Cycle,
}

impl Modulator {
    fn started(linear: &Linear) -> Self {
        let mut ramp = Ramp::at(linear.start);
        ramp.trigger(linear);
        Self {
            ramp,
            cycle: Cycle::default(),
        }
    }

    fn tick(&mut self, linear: &Linear, mode: usize, gate: bool) -> f64 {
        let attacking = self.ramp.is_attacking();
        let (gate, again) = self.cycle.gate(attacking, linear.samples, mode, gate);
        if again {
            self.ramp.trigger(linear);
        }
        self.ramp.tick(linear, gate)
    }
}

/// An LFO, global to the instance, free-running from phase 0.
struct Lfo {
    phase: f64,
    /// Periods since the logistic map's last step.
    since_step: f64,
    logistic: f32,
}

impl Default for Lfo {
    fn default() -> Self {
        Self {
            phase: 0.0,
            since_step: 0.0,
            logistic: 0.5,
        }
    }
}

impl Lfo {
    /// The value at the phase in `shape` at width `w`, then the phase moves on by `increment`
    /// cycles; the logistic map steps every 0.4 period at `r = 0.75 + w / 2`.
    fn tick(&mut self, shape: usize, w: f64, increment: f64) -> f64 {
        let p = self.phase;
        // falls from 1 over the first `w` of the period and from 1 to −1 over the rest
        let falling = || 1.0 - 2.0 * (if p < w { p } else { p - w }) / (1.0 - w);
        let value = match shape {
            SINE => (TAU * p).sin(),
            FALLING => falling(),
            RISING => -falling(),
            SQUARE => {
                if p < w {
                    1.0
                } else {
                    -1.0
                }
            }
            _ => f64::from(self.logistic),
        };
        self.phase = (p + increment).fract();
        self.since_step += increment;
        let four_r = 3.0 + 2.0 * w as f32;
        while self.since_step >= LOGISTIC_STEP {
            self.since_step -= LOGISTIC_STEP;
            self.logistic = four_r * self.logistic * (1.0 - self.logistic);
        }
        value
    }
}

/// LFO `lfo`'s rate in Hz and its width under the other LFO's output `other`; synced to
/// `tempo_bpm`, the free period rounded down to whole sixteenths, at least one, before the
/// other LFO moves it.
fn lfo_motion(now: &[f32; PARAMS], lfo: usize, other: f64, tempo_bpm: Option<f64>) -> (f64, f64) {
    let free_hz = (10_f64.powf(1.5 * f64::from(now[LFO_RATES[lfo]])) - 1.0).min(30.0);
    let hz = match tempo_bpm {
        Some(tempo_bpm) => {
            let sixteenth_s = time::sixteenths_s(1.0, tempo_bpm);
            1.0 / ((1.0 / free_hz / sixteenth_s).floor().max(1.0) * sixteenth_s)
        }
        None => free_hz,
    };
    let factor = (2.0 * amount(now[LFO_RATE_ROUTES[lfo]]) * other).exp2();
    let width =
        f64::from(now[LFO_WIDTHS[lfo]]) / 2.0 + amount(now[LFO_WIDTH_ROUTES[lfo]]) * other / 4.0;
    (hz * factor, width.clamp(0.0, 0.5))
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
    /// LFO 1's and LFO 2's outputs.
    lfos: [f64; 2],
    /// ADSR 1's and ADSR 2's.
    modes: [usize; 2],
    envelopes: [Linear; 2],
    /// Each oscillator's pitch, width, level and shape routes' amounts from each source.
    amounts: [[[f64; SOURCES]; 4]; 2],
    filter: FilterControls,
}

/// What every voice's filter reads this sample.
struct FilterControls {
    mode: usize,
    /// The cutoff knob's.
    knob_hz: f64,
    /// The resonance knob's position.
    resonance: f64,
    bell_db: f64,
    tracking: bool,
    /// The cutoff's and the resonance's amounts from each source.
    amounts: [[f64; SOURCES]; 2],
}

/// The cutoff in Hz at `key` under the cutoff's modulation `m`, ±6 octaves at most; key
/// tracking follows the key from C2 up.
fn cutoff(c: &FilterControls, key: u8, m: f64) -> f64 {
    let tracking = if c.tracking {
        ((f64::from(key) - 36.0).max(0.0) / 12.0).exp2()
    } else {
        1.0
    };
    (c.knob_hz * tracking * (4.0 * m.clamp(-1.5, 1.5)).exp2()).clamp(30.0, 20000.0)
}

/// Q, or the ladder's feedback, under the resonance's modulation `m`.
fn resonance(c: &FilterControls, m: f64) -> f64 {
    let q = (20.0 * c.resonance + 10.0 * m).max(0.0);
    match c.mode {
        BAND_PASS => (q + 0.01).min(20.0),
        LADDER => 3.98 * (c.resonance + m / 2.0).clamp(0.0, 1.0),
        _ => (q + 0.707).min(20.0),
    }
}

/// The linear four-pole ladder solved within the sample (Zavalishin 2012, "The Art of VA Filter
/// Design", ch. 5): four trapezoidal one-poles under the feedback `k`, the output twice the
/// last stage's.
#[derive(Clone, Default)]
struct Ladder {
    states: [f64; 4],
}

impl Ladder {
    fn tick(&mut self, x: f64, cutoff_hz: f64, k: f64, fs: f64) -> f64 {
        // the `Svf`'s edge rule
        let g = (PI * cutoff_hz.min(0.49 * fs) / fs).tan();
        let gain = g / (1.0 + g);
        let held = (self.states.iter()).fold(0.0, |sum, state| sum * gain + state / (1.0 + g));
        let last = (gain.powi(4) * x + held) / (1.0 + k * gain.powi(4));
        let mut input = x - k * last;
        for state in &mut self.states {
            let v = gain * (input - *state);
            input = v + *state;
            *state = input + v;
        }
        2.0 * input
    }
}

/// A voice's filter in one of the six modes; a new voice starts it from 0.
#[derive(Clone)]
struct Filter {
    svf: Svf,
    ladder: Ladder,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            // its coefficients are set every sample
            svf: Svf::new(Response::LowPass, 1000.0, 1.0, 48000.0),
            ladder: Ladder::default(),
        }
    }
}

impl Filter {
    /// `resonance` is Q, or the ladder's feedback.
    fn tick(&mut self, c: &FilterControls, cutoff_hz: f64, resonance: f64, x: f64, fs: f64) -> f64 {
        let response = match c.mode {
            LOW_PASS => Response::LowPass,
            HIGH_PASS => Response::HighPass,
            BAND_PASS => Response::BandPass,
            BELL => Response::Peak { gain_db: c.bell_db },
            NOTCH => Response::Notch,
            _ => return self.ladder.tick(x, cutoff_hz, resonance, fs),
        };
        self.svf.set(response, cutoff_hz, resonance, fs);
        self.svf.tick(x)
    }
}

/// Each oscillator's frequency over the rate at a key, unmodulated.
fn increments(c: &Controls, key: u8, fs: f64) -> [f64; 2] {
    c.pitch.map(|factor| key_hz(f64::from(key)) * factor / fs)
}

/// A destination's modulation: its sources times their amounts.
fn modulate(amounts: &[f64; SOURCES], sources: [f64; SOURCES]) -> f64 {
    (amounts.iter().zip(sources)).map(|(a, s)| a * s).sum()
}

/// Each oscillator's pitch, width, level and shape modulation.
fn modulation(amounts: &[[[f64; SOURCES]; 4]; 2], sources: [f64; SOURCES]) -> [[f64; 4]; 2] {
    amounts.map(|routes| routes.map(|amounts| modulate(&amounts, sources)))
}

/// An oscillator's wave this sample.
#[derive(Debug, PartialEq)]
struct Wave {
    increment: f64,
    width: f64,
    level: f32,
    shape: f32,
}

/// Oscillator `osc` at its unmodulated `increment` under its modulation; the pitch's and the
/// level's clamped to ±1, two octaves and 20 dB.
fn modulated(c: &Controls, osc: usize, increment: f64, modulation: [f64; 4]) -> Wave {
    let [pitch, width, level, shape] = modulation;
    Wave {
        increment: increment * (2.0 * pitch.clamp(-1.0, 1.0)).exp2(),
        width: c.width[osc] + width / 4.0,
        level: c.level[osc] * (level.clamp(-1.0, 1.0) * LN_10).exp() as f32,
        shape: (c.shape[osc] + shape as f32 / 2.0).clamp(0.0, 1.0),
    }
}

#[derive(Clone, Copy, Debug)]
struct VoiceNote {
    key: u8,
    /// `v / 127`, a matrix source.
    velocity: f64,
}

impl VoiceNote {
    fn new(key: u8, velocity: u8) -> Self {
        Self {
            key,
            velocity: f64::from(velocity.min(127)) / 127.0,
        }
    }
}

struct Voice {
    oscillators: [BankOscillator; 2],
    roll_off: RollOff,
    amp: Amp,
    modulator: Modulator,
    filter: Filter,
    fade_samples: u32,
    /// Samples since ADSR 1 ended.
    faded: u32,
}

impl Voice {
    /// The oscillators run on from their phases; the envelopes start from their starts.
    fn start(&mut self, envelopes: &[Linear; 2]) {
        self.amp = Amp::started(&envelopes[0]);
        self.modulator = Modulator::started(&envelopes[1]);
        self.filter = Filter::default();
        self.faded = 0;
    }

    /// Its fade has ended.
    fn is_done(&self) -> bool {
        self.faded >= self.fade_samples
    }

    /// An oscillator above the band edge is silent; oscillator 2 restarts at each of 1's wraps
    /// when synced. Once ADSR 1 has ended, the filter's ring fades out by a raised cosine; a
    /// held loop goes on through an envelope that reached 0.
    fn tick(
        &mut self,
        table: &BlepTable,
        c: &Controls,
        rates: &AttackDecayRates,
        note: VoiceNote,
        gate: bool,
        fs: f64,
    ) -> f32 {
        let (amp, amp_level) = self.amp.tick(rates, &c.envelopes[0], c.modes[0], gate);
        let mod_level = self.modulator.tick(&c.envelopes[1], c.modes[1], gate);
        let sources = [amp_level, mod_level, c.lfos[0], c.lfos[1], note.velocity];
        let modulation = modulation(&c.amounts, sources);
        let increments = increments(c, note.key, fs);
        let mut sum = 0.0;
        let mut wrap = None;
        for (osc, oscillator) in self.oscillators.iter_mut().enumerate() {
            let wave = modulated(c, osc, increments[osc], modulation[osc]);
            if wave.increment >= EDGE {
                continue;
            }
            let sync = if osc == 0 { None } else { wrap };
            sum +=
                wave.level * oscillator.tick(table, wave.increment, wave.width, wave.shape, sync);
            if osc == 0 {
                wrap = oscillator.wrap().filter(|_| c.sync);
            }
        }
        let x = amp * (self.roll_off.tick(sum) + c.noise);
        let [cutoff_m, resonance_m] = c.filter.amounts.map(|amounts| modulate(&amounts, sources));
        let cutoff_hz = cutoff(&c.filter, note.key, cutoff_m);
        let resonance = resonance(&c.filter, resonance_m);
        let y = self
            .filter
            .tick(&c.filter, cutoff_hz, resonance, f64::from(x), fs);
        let ended = self.amp.envelope.is_idle() && !((c.modes[0] == LOOP) && gate);
        if !ended {
            self.faded = 0;
            return y as f32;
        }
        let fade = 0.5 + 0.5 * (PI * f64::from(self.faded) / f64::from(self.fade_samples)).cos();
        self.faded += 1;
        (fade * y) as f32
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
    amp_segments: [u32; 3],
    mod_segments: [u32; 3],
    tempo_bpm: f64,
    lfos: [Lfo; 2],
    /// Their last outputs, which move each other's rate and width.
    lfo_levels: [f64; 2],
    noise: Noise,
    policy: VoicePolicy,
    slots: [Slot<VoiceNote>; VOICES],
    voices: [Voice; VOICES],
}

impl Armida {
    fn new(state: &ArmidaState, fs: f64) -> Self {
        let params = state.params.clone();
        let mut oscillators = bank_oscillators::<{ 2 * VOICES }>().into_iter();
        let (amp_rates, amp_segments) = amp_envelope(&params, params[AMP_SUSTAIN], fs);
        let mod_segments = segments(&params, MOD_TIMES, fs);
        Self {
            fs,
            table: BlepTable::new(),
            patterns: state.patterns.iter().map(ArmidaPattern::played).collect(),
            player: NotePlayer::with_key_map(through_chord),
            smoothers: Box::new(std::array::from_fn(|i| {
                Smoother::new(params[i], ARMIDA.params[i].smoothing_s(), fs)
            })),
            params,
            amp_rates,
            amp_segments,
            mod_segments,
            tempo_bpm: 120.0,
            lfos: Default::default(),
            lfo_levels: [0.0; 2],
            noise: Noise::new(NOISE_SEED),
            policy: VoicePolicy::new(fs),
            slots: std::array::from_fn(|_| Slot::new(VoiceNote::new(0, 0))),
            voices: std::array::from_fn(|_| Voice {
                oscillators: std::array::from_fn(|_| oscillators.next().expect("two a voice")),
                roll_off: RollOff::new(fs),
                amp: Amp::default(),
                modulator: Modulator::default(),
                filter: Filter::default(),
                fade_samples: time::samples(FADE_S, fs) as u32,
                faded: 0,
            }),
        }
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let before = std::mem::replace(&mut self.params[index], value);
        self.smoothers[index].set_target(value);
        if SWITCHES.contains(&index) && ((before as usize) != (value as usize)) {
            self.policy.free_all(&mut self.slots);
        }
        if AMP_TIMES.contains(&index) {
            let sustain = self.smoothers[AMP_SUSTAIN].value();
            (self.amp_rates, self.amp_segments) = amp_envelope(&self.params, sustain, self.fs);
        }
        if MOD_TIMES.contains(&index) {
            self.mod_segments = segments(&self.params, MOD_TIMES, self.fs);
        }
    }

    /// What every voice reads this sample; the smoothed values move on by one.
    fn controls(&mut self) -> Controls {
        let now: [f32; PARAMS] = std::array::from_fn(|index| self.smoothers[index].tick());
        self.amp_rates.sustain = now[AMP_SUSTAIN];
        let tempo_bpm = (self.params[TEMPO_SYNC] >= 0.5).then_some(self.tempo_bpm);
        let others = self.lfo_levels;
        for lfo in 0..2 {
            let (hz, width) = lfo_motion(&now, lfo, others[1 - lfo], tempo_bpm);
            let shape = self.params[LFO_SHAPE_SWITCHES[lfo]] as usize;
            self.lfo_levels[lfo] = self.lfos[lfo].tick(shape, width, hz / self.fs);
        }
        let sync = self.params[SYNC] >= 0.5;
        let balance = now[MIX_BALANCE];
        let at = |index: usize| amount(now[index]);
        // `destination` 0 the cutoff, 1 the resonance
        let filter_route =
            |routes: usize, destination: usize| at(routes + FILTER_ROUTES + destination);
        Controls {
            pitch: [
                coarse(now[OSC1_COARSE]) * fine(now[OSC1_FINE]),
                coarse(now[OSC2_COARSE]) * fine(now[OSC2_FINE]),
            ],
            shape: [now[OSC1_SHAPE], now[OSC2_SHAPE]],
            width: [OSC1_WIDTH, OSC2_WIDTH].map(|index| f64::from(now[index]) / 2.0),
            level: [balance, 1.0 - balance],
            noise: noise_gain(now[MIX_NOISE]) * self.noise.next().expect("endless"),
            sync,
            lfos: self.lfo_levels,
            modes: [AMP_MODE, MOD_MODE].map(|index| self.params[index] as usize),
            envelopes: [
                Linear::amp(now[AMP_SUSTAIN], self.amp_segments),
                Linear::new(MOD_LEVELS.map(|index| now[index]), self.mod_segments),
            ],
            amounts: std::array::from_fn(|osc| {
                std::array::from_fn(|destination| {
                    let route = 4 * osc + destination;
                    let lfo1 = match destination {
                        // synced, LFO 1 keeps off the oscillator the other follows
                        PITCH if sync && (osc == 0) => 0.0,
                        PITCH => broken_line(&AMOUNT_POINTS, f64::from(now[LFO1_PITCH])),
                        _ => at(LFO1_OSC_ROUTES + 3 * osc + destination - 1),
                    };
                    let velocity = if destination == LEVEL {
                        at(VELOCITY_LEVELS)
                    } else {
                        0.0
                    };
                    [
                        at(AMP_ENV_ROUTES + route),
                        at(MOD_ENV_ROUTES + route),
                        lfo1,
                        at(LFO2_OSC_ROUTES + route),
                        velocity,
                    ]
                })
            }),
            filter: FilterControls {
                mode: self.params[FILTER_MODE] as usize,
                knob_hz: knob_hz(f64::from(now[CUTOFF])),
                resonance: f64::from(now[RESONANCE]),
                bell_db: 60.0 * f64::from(now[BELL_GAIN]) - 30.0,
                tracking: self.params[KEY_TRACKING] >= 0.5,
                amounts: [
                    [
                        filter_route(AMP_ENV_ROUTES, 0),
                        filter_route(MOD_ENV_ROUTES, 0),
                        broken_line(&AMOUNT_POINTS, f64::from(now[LFO1_CUTOFF])),
                        filter_route(LFO2_OSC_ROUTES, 0),
                        at(VELOCITY_CUTOFF),
                    ],
                    [
                        filter_route(AMP_ENV_ROUTES, 1),
                        filter_route(MOD_ENV_ROUTES, 1),
                        at(LFO1_RESONANCE),
                        filter_route(LFO2_OSC_ROUTES, 1),
                        0.0,
                    ],
                ],
            },
        }
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: Range<usize>) {
        for i in frames {
            let c = self.controls();
            let mut sum = 0.0;
            for (slot, voice) in self.slots.iter_mut().zip(&mut self.voices) {
                let share = match self.policy.tick(slot) {
                    Turn::Start => {
                        voice.start(&c.envelopes);
                        1.0
                    }
                    Turn::Sound(share) => share,
                };
                if !slot.sounding {
                    continue;
                }
                let (rates, fs) = (&self.amp_rates, self.fs);
                sum += share * voice.tick(&self.table, &c, rates, slot.note, slot.gate, fs);
                slot.sounding = !voice.is_done();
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

fn play_on_voices(policy: &mut VoicePolicy, slots: &mut [Slot<VoiceNote>; VOICES], play: Play) {
    match play {
        Play::On { key, velocity, .. } => policy.note_on(slots, VoiceNote::new(key, velocity)),
        Play::Off { key } => VoicePolicy::release(slots, |note| note.key == key),
    }
}

impl Module for Armida {
    fn process(&mut self, block: &mut Block<'_>) {
        self.tempo_bpm = block.transport.tempo_bpm;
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
            let mut on_voices = |play| play_on_voices(policy, slots, play);
            match event.kind {
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => {
                    policy.note_on(slots, VoiceNote::new(key, velocity));
                }
                EventKind::Midi(Midi::NoteOff { key, .. }) => {
                    VoicePolicy::release(slots, |note| note.key == key);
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

    /// The edit is the state's `(index, played notes)`; it goes back holding the notes it
    /// replaced. An edit of the playing pattern sounds at once.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some(&mut (index, ref mut pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(index)]);
            let Self {
                player,
                patterns,
                policy,
                slots,
                ..
            } = self;
            if index == player.playing() {
                let pattern = &patterns[usize::from(index)];
                player.replace(pattern, &mut |play| play_on_voices(policy, slots, play));
            }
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
    use crate::test_events::{BLOCK, note, note_off, process, step};
    use cleo_dsp::test_util::{
        AMPLITUDE, LEFT_SEED, RATES, alias_db, log_sweep, noise, period_frequency, rms_db,
        silent_from, sine, thd_n_db,
    };

    const POSITIONS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
    /// The envelope times at `POSITIONS`, `2 + 10^(4u)` ms.
    const TIMES_S: [f64; 5] = [0.003, 0.012, 0.102, 1.002, 10.002];
    /// ADSR 1's mode that holds the sustain while the key is.
    const HOLD: usize = 0;

    /// A plain sound: every route and pad axis at its centre, switches at their first label,
    /// the sustains and ADSR 2's peak at 1, its end, the noise, page 4 and the resonance at 0,
    /// the cutoff open; then `params`.
    fn state(params: &[(usize, f32)]) -> ArmidaState {
        let mut state = ArmidaState::default();
        for (value, desc) in state.params.iter_mut().zip(ARMIDA.params) {
            *value = match desc.id {
                "amp-sustain" | "mod-peak" | "cutoff" => 1.0,
                "mod-end" | "mix-noise" | "lfo1-cutoff" | "lfo1-pitch" | "resonance" => 0.0,
                _ if matches!(desc.steps, Steps::Labels(_)) => 0.0,
                _ => 0.5,
            };
        }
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

    /// ADSR 2 at positions of its attack, decay and release, from 0.25 to the peak 1, the
    /// sustain 0.75 and the end 0.
    fn mod_linear(times: [f32; 3], fs: f64) -> Linear {
        let params = state(&[
            (MOD_ATTACK, times[0]),
            (MOD_DECAY, times[1]),
            (MOD_RELEASE, times[2]),
            (MOD_START, 0.25),
            (MOD_PEAK, 1.0),
            (MOD_SUSTAIN, 0.75),
            (MOD_END, 0.0),
        ])
        .params;
        Linear::new(
            MOD_LEVELS.map(|index| params[index]),
            segments(&params, MOD_TIMES, fs),
        )
    }

    /// The largest distance of `levels` from the line from `from` that reaches `to` at their last.
    fn off_line(from: f64, levels: &[f64], to: f64) -> f64 {
        let len = levels.len() as f64;
        (levels.iter().enumerate())
            .map(|(i, level)| (level - (from + (to - from) * (i as f64 + 1.0) / len)).abs())
            .fold(0.0, f64::max)
    }

    /// Each route's id, oscillators, destination (pitch, width, level, shape) and source.
    fn routes() -> Vec<(String, Vec<usize>, usize, usize)> {
        let mut routes = Vec::new();
        for (source, name) in ["amp-env", "mod-env", "lfo1", "lfo2"]
            .into_iter()
            .enumerate()
        {
            for osc in 0..2 {
                for (destination, what) in ["pitch", "width", "level", "shape"].iter().enumerate() {
                    if (name == "lfo1") && (destination == PITCH) {
                        continue;
                    }
                    let id = format!("{name}-osc{}-{what}", osc + 1);
                    routes.push((id, vec![osc], destination, source));
                }
            }
        }
        routes.push(("velocity-levels".to_owned(), vec![0, 1], LEVEL, 4));
        routes
    }

    fn index_of(id: &str) -> usize {
        (ARMIDA.params.iter())
            .position(|param| param.id == id)
            .expect("a parameter")
    }

    /// An LFO's values from phase 0 at `increment` cycles a sample.
    fn lfo_values(shape: usize, w: f64, increment: f64, len: usize) -> Vec<f64> {
        let mut lfo = Lfo::default();
        (0..len).map(|_| lfo.tick(shape, w, increment)).collect()
    }

    fn assert_waves_match(wave: &Wave, stated: &Wave, what: &str) {
        let errors = [
            (wave.increment / stated.increment - 1.0).abs(),
            (wave.width - stated.width).abs(),
            f64::from((wave.level - stated.level).abs()),
            f64::from((wave.shape - stated.shape).abs()),
        ];
        assert!(
            errors.iter().all(|&error| error < 1e-6),
            "{what}: {wave:?}, stated {stated:?}"
        );
    }

    fn sounding(module: &Armida) -> Vec<u8> {
        (module.slots.iter())
            .filter(|slot| slot.sounding)
            .map(|slot| slot.note.key)
            .collect()
    }

    #[test]
    fn indexes_name_their_parameters() {
        for (index, id) in [
            (OSC1_FINE, "osc1-fine"),
            (OSC1_COARSE, "osc1-coarse"),
            (AMP_DECAY, "amp-decay"),
            (AMP_SUSTAIN, "amp-sustain"),
            (MOD_ATTACK, "mod-attack"),
            (MOD_DECAY, "mod-decay"),
            (MOD_SUSTAIN, "mod-sustain"),
            (MOD_RELEASE, "mod-release"),
            (MOD_START, "mod-start"),
            (MOD_PEAK, "mod-peak"),
            (MOD_END, "mod-end"),
            (LFO_RATES[0], "lfo1-rate"),
            (LFO_RATES[1], "lfo2-rate"),
            (LFO_WIDTHS[0], "lfo1-width"),
            (LFO_WIDTHS[1], "lfo2-width"),
            (LFO1_OSC_ROUTES, "lfo1-osc1-width"),
            (LFO2_OSC_ROUTES, "lfo2-osc1-pitch"),
            (LFO_RATE_ROUTES[0], "lfo2-lfo1-rate"),
            (LFO_RATE_ROUTES[1], "lfo1-lfo2-rate"),
            (LFO_WIDTH_ROUTES[0], "lfo2-lfo1-width"),
            (LFO_WIDTH_ROUTES[1], "lfo1-lfo2-width"),
            (LFO_SHAPE_SWITCHES[0], "lfo1-shape"),
            (LFO_SHAPE_SWITCHES[1], "lfo2-shape"),
            (TEMPO_SYNC, "tempo-sync"),
            (LFO1_PITCH, "lfo1-pitch"),
            (SWITCHES.start, "filter-mode"),
            (SYNC, "sync"),
            (AMP_MODE, "amp-mode"),
            (MOD_MODE, "mod-mode"),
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
            (BELL_GAIN, "bell-gain"),
            (VELOCITY_CUTOFF, "velocity-cutoff"),
            (AMP_ENV_ROUTES + FILTER_ROUTES, "amp-env-cutoff"),
            (AMP_ENV_ROUTES + FILTER_ROUTES + 1, "amp-env-resonance"),
            (MOD_ENV_ROUTES + FILTER_ROUTES, "mod-env-cutoff"),
            (MOD_ENV_ROUTES + FILTER_ROUTES + 1, "mod-env-resonance"),
            (LFO1_RESONANCE, "lfo1-resonance"),
            (LFO2_OSC_ROUTES + FILTER_ROUTES, "lfo2-cutoff"),
            (LFO2_OSC_ROUTES + FILTER_ROUTES + 1, "lfo2-resonance"),
            (FILTER_MODE, "filter-mode"),
            (KEY_TRACKING, "key-tracking"),
            (LFO1_CUTOFF, "lfo1-cutoff"),
            (CUTOFF, "cutoff"),
            (RESONANCE, "resonance"),
        ] {
            assert_eq!(ARMIDA.params[index].id, id, "{index}");
        }
        for (mode, label) in [
            (LOW_PASS, "armida-filter-low-pass"),
            (HIGH_PASS, "armida-filter-high-pass"),
            (BAND_PASS, "armida-filter-band-pass"),
            (BELL, "armida-filter-bell"),
            (NOTCH, "armida-filter-notch"),
            (LADDER, "armida-filter-ladder"),
        ] {
            assert_eq!(FILTER_MODES[mode], label);
        }
        assert_eq!(ENVELOPE_MODES[LOOP], "armida-envelope-loop");
        assert_eq!(ENVELOPE_MODES[ONE_SHOT], "armida-envelope-one-shot");
        for (shape, label) in [
            (SINE, "armida-lfo-sine"),
            (FALLING, "armida-lfo-falling"),
            (RISING, "armida-lfo-rising"),
            (SQUARE, "armida-lfo-square"),
        ] {
            assert_eq!(LFO_SHAPES[shape], label);
        }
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

    fn chord(rows: &[u8], octave: u8, inversion: u8, bass: u8) -> ArmidaChord {
        let mut chord = ArmidaChord {
            octave,
            inversion,
            bass,
            mode: ChordMode::Custom,
            ..ArmidaChord::default()
        };
        chord.rows = rows.iter().fold(0, |set, row| set | (1 << row));
        chord
    }

    fn one_chord(chord: ArmidaChord) -> Pattern {
        Pattern::Armida(ArmidaPattern {
            bars: 1,
            chords: vec![chord],
        })
    }

    #[test]
    fn transposed_past_127_is_silent() {
        let mut state = state(&[]);
        let high = ArmidaChord {
            length: 4,
            ..chord(&[10, 11], 4, 1, 0)
        };
        let _ = state.set_pattern(0, one_chord(high));
        let b_an_octave_up = Some(Chord {
            key: 11,
            minor: false,
            octave: true,
        });
        for (chord, keys) in [(b_an_octave_up, vec![95 + 23]), (None, vec![95, 106])] {
            let mut module = Armida::new(&state, 44100.0);
            let events = [
                (0, EventKind::Chord(chord)),
                (0, EventKind::Pattern { index: 0, since: 0 }),
                (0, step(0)),
            ];
            process(&mut module, 1000, BLOCK, &events);
            assert_eq!(sounding(&module), keys, "106 + 23 is past 127: {chord:?}");
        }
    }

    #[test]
    fn chord_keys_follow_the_voicing() {
        for (chord, keys, why) in [
            (
                chord(&[0, 4, 7], 2, 0, 1),
                vec![48, 60, 64, 67],
                "the bass an octave under",
            ),
            (
                chord(&[0, 4, 7], 2, 1, 1),
                vec![48, 64, 67, 72],
                "inversion 1 lifts row 0",
            ),
            (
                chord(&[0, 4, 7, 10], 2, 0, 1),
                vec![48, 64, 67, 70],
                "row 0 only as the bass",
            ),
            (
                chord(&[4, 7], 2, 0, 2),
                vec![36, 64, 67],
                "an unset row 0 still the bass",
            ),
            (
                chord(&[0, 4, 7], 9, 9, 9),
                vec![60, 91, 96, 100],
                "a file's values clamped",
            ),
            (chord(&[], 2, 0, 1), vec![], "no rows sound nothing"),
        ] {
            assert_eq!(chord.keys(), keys, "{why}");
        }
    }

    #[test]
    fn inversion_clamps_when_rows_change() {
        let mut seventh = chord(&[0, 4, 7, 10], 2, 3, 0);
        seventh.set_rows(seventh.rows & !(1 << 10));
        assert_eq!(seventh.inversion, 2);
        assert_eq!(seventh.keys(), [67, 72, 76], "inversion 2 of the triad");
    }

    #[test]
    fn a_files_rows_and_mode_are_read_leniently() {
        let file = ChordFile {
            rows: vec![0, 4, 7, 12, 200],
            mode: "sus4".to_owned(),
            ..ChordFile::default()
        };
        let chord = ArmidaChord::from(file);
        assert_eq!((chord.rows, chord.mode), (0b1001_0001, ChordMode::Custom));
        for (mode, _) in MODE_NAMES {
            let chord = ArmidaChord { mode, ..chord };
            assert_eq!(ArmidaChord::from(ChordFile::from(chord)), chord);
        }
    }

    #[test]
    fn new_armida_sounds_from_its_first_sample() {
        let y = render(&state(&[]), 44100.0, 64, &[(0, note(60, 100))]);
        assert_ne!(y[1], 0.0, "{:?}", &y[..4]);
    }

    #[test]
    fn editing_the_playing_chord_replaces_only_its_notes() {
        let mut state = state(&[(AMP_ATTACK, 0.0)]);
        let triad = ArmidaChord {
            length: 8,
            ..chord(&[0, 4, 7], 2, 0, 0)
        };
        let _ = state.set_pattern(0, one_chord(triad));
        let minor = one_chord(ArmidaChord {
            rows: 0b1000_1001,
            ..triad
        });
        let mut module = Armida::new(&state, 44100.0);
        let start = [
            (0, EventKind::Pattern { index: 0, since: 0 }),
            (0, step(0)),
            (0, note(84, 100)),
            (500, step(1)),
        ];
        process(&mut module, 1000, BLOCK, &start);
        let edit = state.set_pattern(0, minor.clone());
        let _ = module.edit(edit);
        process(&mut module, 1, BLOCK, &[]);
        let mut held: Vec<(u8, bool)> = (module.slots.iter().zip(&module.voices))
            .filter(|(slot, _)| slot.gate)
            .map(|(slot, voice)| (slot.note.key, voice.amp.envelope.is_attacking()))
            .collect();
        held.sort_unstable();
        let only_63_starts = [(60, false), (63, true), (67, false), (84, false)];
        assert_eq!(held, only_63_starts, "64 released, the rest unretriggered");

        process(&mut module, 1, BLOCK, &[(0, EventKind::Stop)]);
        let _ = module.edit(state.set_pattern(0, one_chord(triad)));
        process(&mut module, 1, BLOCK, &[]);
        assert!(
            module.slots.iter().all(|slot| !slot.gate),
            "stopped, silent"
        );
    }

    #[test]
    fn stolen_voice_starts_with_its_own_note() {
        // 3 ms attacks; a voice fades over 44 samples at 44100 Hz
        let mut module = Armida::new(&state(&[(AMP_ATTACK, 0.0)]), 44100.0);
        let mut events: Vec<_> = (60..=67).map(|key| (0, note(key, 100))).collect();
        events.extend([
            (1000, note_off(63)),
            (2000, note(70, 40)),
            (2100, note(71, 90)),
        ]);
        process(&mut module, 2150, BLOCK, &events);
        let keys: Vec<u8> = module.slots.iter().map(|slot| slot.note.key).collect();
        assert_eq!(
            keys,
            [71, 61, 62, 70, 64, 65, 66, 67],
            "the released voice, then the oldest held"
        );
        let velocities: Vec<f64> = (module.slots.iter())
            .map(|slot| slot.note.velocity * 127.0)
            .collect();
        assert_eq!(
            velocities,
            [90.0, 100.0, 100.0, 40.0, 100.0, 100.0, 100.0, 100.0],
            "each taken voice with its own velocity"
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
                let linear = Linear::amp(sustain, segments);
                let mut amp = Amp::started(&linear);
                let mut peak = 0;
                while amp.envelope.is_attacking() {
                    amp.tick(&rates, &linear, HOLD, true);
                    peak += 1;
                }
                let mut tick = |gate| amp.tick(&rates, &linear, HOLD, gate).0;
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
            let linear = Linear::amp(sustain, segments);
            let mut amp = Amp::started(&linear);
            let held = (0..(0.1 * fs) as usize)
                .map(|_| amp.tick(&rates, &linear, HOLD, true).0)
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
                let linear = Linear::amp(0.5, segments);
                let mut amp = Amp::started(&linear);
                let first = amp.tick(&rates, &linear, LOOP, true).0;
                let (mut before, mut largest, mut lowest) = (first, 0.0_f32, 1.0_f32);
                let mut peaks = Vec::new();
                for n in 1.. {
                    let attacking = amp.envelope.is_attacking();
                    let level = amp.tick(&rates, &linear, LOOP, true).0;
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
                // both oscillators two octaves over key 127 pass the band edge: the noise alone,
                // through the bell at 0 dB
                let state = state(&[
                    (OSC1_COARSE, 1.0),
                    (OSC2_COARSE, 1.0),
                    (AMP_ATTACK, 0.0),
                    (MIX_NOISE, y),
                    (FILTER_MODE, BELL as f32),
                ]);
                let out = render(&state, fs, len, &[(0, note(127, 100))]);
                let db = rms_db(&out[skip..]) - rms_db(&source[skip..]);
                let stated = 100.0 * (f64::from(y) - 1.0);
                assert!((db - stated).abs() < 0.1, "y {y} at {fs} Hz: {db:.2} dB");
            }
        }
    }

    #[test]
    fn amounts_follow_their_odd_broken_line() {
        for (position, stated) in [
            (0.0, -1.0),
            (0.1, -0.625),
            (0.2, -0.25),
            (0.3, -0.125),
            (0.4, -0.01),
            (0.5, 0.0),
            (0.6, 0.01),
            (0.7, 0.125),
            (0.8, 0.25),
            (0.9, 0.625),
            (1.0, 1.0),
        ] {
            let amount = amount(position);
            assert!((amount - stated).abs() < 1e-6, "{position}: {amount}");
        }
    }

    #[test]
    fn mod_envelope_is_linear_on_its_times() {
        for fs in RATES {
            for i in 0..POSITIONS.len() {
                // each segment at another position
                let times = [i, (i + 1) % 5, (i + 2) % 5];
                let linear = mod_linear(times.map(|time| POSITIONS[time]), fs);
                let mut envelope = Modulator::started(&linear);
                let mut run = |gate: bool, len: u32| -> Vec<f64> {
                    (0..len)
                        .map(|_| envelope.tick(&linear, HOLD, gate))
                        .collect()
                };
                let [attack, decay, release] = linear.samples;
                let attacked = run(true, attack);
                let decayed = run(true, decay / 2);
                let released = run(false, release);
                let ended = run(false, 100);
                let half_decay = f64::from(decay / 2) / f64::from(decay);
                let found = linear.peak + (linear.sustain - linear.peak) * half_decay;
                for (what, error) in [
                    ("attack", off_line(linear.start, &attacked, linear.peak)),
                    ("decay", off_line(linear.peak, &decayed, found)),
                    ("release", off_line(found, &released, linear.end)),
                ] {
                    assert!(error < 1e-6, "{fs} Hz, {i}: {what} {error}");
                }
                assert_eq!(ended, [linear.end; 100], "holds its end");
                for (samples, time) in linear.samples.into_iter().zip(times) {
                    let error_percent = 100.0 * (f64::from(samples) / fs / TIMES_S[time] - 1.0);
                    assert!(error_percent.abs() < 1.0, "{fs} Hz, {i}: {error_percent} %");
                }
            }
        }
    }

    #[test]
    fn looping_mod_envelope_restarts_from_its_level() {
        let fs = 44100.0;
        // ends at 0, between its start and its peak
        let linear = Linear {
            end: 0.0,
            ..mod_linear([0.25; 3], fs)
        };
        let mut envelope = Modulator::started(&linear);
        let period: u32 = linear.samples.iter().sum();
        let levels: Vec<f64> = (0..2 * period)
            .map(|_| envelope.tick(&linear, LOOP, true))
            .collect();
        let slope = (linear.peak - linear.start) / f64::from(linear.samples[0]);
        let rise = ((linear.peak - linear.end) / slope).round() as usize;
        // the restarted attack takes whole samples
        let tolerance = 1.0 / rise as f64;
        let steps: Vec<f64> = levels.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            steps
                .iter()
                .all(|step| step.abs() <= slope * (1.0 + tolerance)),
            "no step past the attack's"
        );
        let attack = linear.samples[0] as usize;
        let restart = attack
            + steps[attack..]
                .iter()
                .position(|&step| step > 0.0)
                .expect("again");
        assert_eq!(levels[restart], linear.end, "from the end's level");
        assert!(
            steps[restart..restart + rise - 1]
                .iter()
                .all(|step| (step / slope - 1.0).abs() < tolerance),
            "at the attack's slope"
        );
    }

    #[test]
    fn amp_level_for_the_matrix_is_linear_from_minus_1() {
        let fs = 44100.0;
        let (rates, segments) = amp_envelope(&state(&[]).params, 0.5, fs);
        let linear = Linear::amp(0.5, segments);
        let mut amp = Amp::started(&linear);
        let mut run = |gate: bool, len: u32| -> Vec<f64> {
            (0..len)
                .map(|_| amp.tick(&rates, &linear, HOLD, gate).1)
                .collect()
        };
        let [attack, decay, release] = segments;
        let attacked = run(true, attack);
        let decayed = run(true, decay);
        let released = run(false, release);
        let sustain = -0.01;
        for (what, error) in [
            ("attack", off_line(-1.0, &attacked, 1.0)),
            ("decay", off_line(1.0, &decayed, sustain)),
            ("release", off_line(sustain, &released, -1.0)),
        ] {
            assert!(error < 1e-6, "{what} {error}");
        }
    }

    #[test]
    fn each_route_follows_its_law() {
        let sources = [0.6, -0.7, 0.5, -0.4, 0.8];
        let increment = 0.01;
        for (id, oscillators, destination, source) in routes() {
            let index = index_of(&id);
            for (position, amount) in [(0.0, -1.0), (0.5, 0.0), (1.0, 1.0)] {
                let c = Armida::new(&state(&[(index, position)]), 44100.0).controls();
                let modulation = modulation(&c.amounts, sources);
                for (osc, &modulation) in modulation.iter().enumerate() {
                    let m = if oscillators.contains(&osc) {
                        amount * sources[source]
                    } else {
                        0.0
                    };
                    let base = modulated(&c, osc, increment, [0.0; 4]);
                    let stated = match destination {
                        0 => Wave {
                            increment: increment * 4_f64.powf(m),
                            ..base
                        },
                        1 => Wave {
                            width: base.width + m / 4.0,
                            ..base
                        },
                        LEVEL => Wave {
                            level: base.level * 10_f32.powf(m as f32),
                            ..base
                        },
                        _ => Wave {
                            shape: base.shape + m as f32 / 2.0,
                            ..base
                        },
                    };
                    let wave = modulated(&c, osc, increment, modulation);
                    assert_waves_match(&wave, &stated, &format!("{id} at {amount}, osc {osc}"));
                }
            }
        }
    }

    #[test]
    fn pitch_and_level_clamp_at_two_octaves_and_20_db() {
        let increment = 0.01;
        for (position, factor) in [(1.0, 1.0), (0.0, -1.0)] {
            // both envelopes at full amount into oscillator 1's pitch and level, both at 1
            let routes = [
                "amp-env-osc1-pitch",
                "mod-env-osc1-pitch",
                "amp-env-osc1-level",
                "mod-env-osc1-level",
            ];
            let params: Vec<_> = (routes.iter())
                .map(|&id| {
                    (
                        ARMIDA
                            .params
                            .iter()
                            .position(|param| param.id == id)
                            .expect("a route"),
                        position,
                    )
                })
                .collect();
            let c = Armida::new(&state(&params), 44100.0).controls();
            let modulation = modulation(&c.amounts, [1.0, 1.0, 0.0, 0.0, 0.0]);
            let base = modulated(&c, 0, increment, [0.0; 4]);
            let stated = Wave {
                increment: increment * 4_f64.powf(factor),
                level: base.level * 10_f32.powf(factor as f32),
                ..base
            };
            let wave = modulated(&c, 0, increment, modulation[0]);
            assert_waves_match(&wave, &stated, &format!("at {position}"));
        }
    }

    #[test]
    fn page_4_y_moves_both_pitches_and_synced_only_oscillator_2s() {
        let lfo1 = 0.6;
        let increment = 0.01;
        for sync in [false, true] {
            for (y, depth) in [(0.0, 0.0), (0.5, 0.1875), (1.0, 1.0)] {
                let state = state(&[(LFO1_PITCH, y), (SYNC, f32::from(u8::from(sync)))]);
                let c = Armida::new(&state, 44100.0).controls();
                let modulation = modulation(&c.amounts, [0.0, 0.0, lfo1, 0.0, 0.0]);
                for (osc, &modulation) in modulation.iter().enumerate() {
                    let m = if sync && (osc == 0) {
                        0.0
                    } else {
                        depth * lfo1
                    };
                    let base = modulated(&c, osc, increment, [0.0; 4]);
                    let stated = Wave {
                        increment: increment * 4_f64.powf(m),
                        ..base
                    };
                    let wave = modulated(&c, osc, increment, modulation);
                    let what = format!("sync {sync}, y {y}, osc {osc}");
                    assert_waves_match(&wave, &stated, &what);
                }
            }
        }
    }

    #[test]
    fn lfo_shape_2_is_the_rising_saw() {
        for w in [0.0, 0.25, 0.5] {
            let falling = lfo_values(FALLING, w, 1.0 / 64.0, 64);
            let rising = lfo_values(RISING, w, 1.0 / 64.0, 64);
            for (k, (rising, falling)) in rising.iter().zip(&falling).enumerate() {
                assert!((rising + falling).abs() < 1e-12, "width {w}, {k}/64");
            }
        }
        let rising = lfo_values(RISING, 0.0, 1.0 / 64.0, 64);
        for (k, value) in rising.iter().enumerate() {
            let stated = -1.0 + 2.0 * k as f64 / 64.0;
            assert!((value - stated).abs() < 1e-12, "{k}/64: {value}");
        }
    }

    #[test]
    fn each_lfo_shape_follows_its_law_at_widths_0_a_quarter_and_a_half() {
        // (shape, width, phase in 64ths, value)
        let mut stated = Vec::new();
        for w in [0.0, 0.25, 0.5] {
            for (k, value) in [(0, 0.0), (16, 1.0), (32, 0.0), (48, -1.0)] {
                stated.push((SINE, w, k, value));
            }
        }
        stated.extend([
            (FALLING, 0.0, 0, 1.0),
            (FALLING, 0.0, 16, 0.5),
            (FALLING, 0.0, 48, -0.5),
            (FALLING, 0.0, 63, -0.96875),
            (FALLING, 0.25, 0, 1.0),
            (FALLING, 0.25, 8, 2.0 / 3.0),
            (FALLING, 0.25, 15, 0.375),
            (FALLING, 0.25, 16, 1.0),
            (FALLING, 0.25, 40, 0.0),
            (FALLING, 0.25, 63, -23.0 / 24.0),
            (FALLING, 0.5, 0, 1.0),
            (FALLING, 0.5, 16, 0.0),
            (FALLING, 0.5, 31, -0.9375),
            (FALLING, 0.5, 32, 1.0),
            (FALLING, 0.5, 48, 0.0),
            (SQUARE, 0.0, 0, -1.0),
            (SQUARE, 0.0, 32, -1.0),
            (SQUARE, 0.25, 0, 1.0),
            (SQUARE, 0.25, 15, 1.0),
            (SQUARE, 0.25, 16, -1.0),
            (SQUARE, 0.25, 63, -1.0),
            (SQUARE, 0.5, 31, 1.0),
            (SQUARE, 0.5, 32, -1.0),
        ]);
        for (shape, w, k, value) in stated {
            let found = lfo_values(shape, w, 1.0 / 64.0, 64)[k];
            assert!(
                (found - value).abs() < 1e-6,
                "shape {shape}, width {w}, {k}/64: {found}, stated {value}"
            );
        }
    }

    #[test]
    fn logistic_figure_at_4r_3_5_is_the_maps_four_values() {
        // a step every sample; width 0.25 is `4r` 3.5
        let values = lfo_values(4, 0.25, LOGISTIC_STEP, 1004);
        assert_eq!(values[..2], [0.5, 0.875], "from 0.5");
        let mut figure: Vec<f64> = values[1000..].to_vec();
        figure.sort_by(f64::total_cmp);
        for (found, stated) in
            figure
                .iter()
                .zip([0.382_819_7, 0.500_884_2, 0.826_940_7, 0.874_997_3])
        {
            assert!((found - stated).abs() < 1e-6, "{found}, stated {stated}");
        }
    }

    #[test]
    fn both_lfos_run_at_their_rates() {
        let stated_hz = [0.0, 1.371_374, 4.623_413, 12.335_214, 30.0];
        for (lfo, &rate) in LFO_RATES.iter().enumerate() {
            for (&position, stated) in POSITIONS.iter().zip(stated_hz) {
                let now = state(&[(rate, position)]).params;
                let (hz, _) = lfo_motion(&now, lfo, 0.0, None);
                assert!(
                    (hz - stated).abs() <= 1e-6 * stated,
                    "LFO {}, {position}: {hz} Hz",
                    lfo + 1
                );
            }
        }
        // the module's phase moves by the rate over the device rate
        for fs in RATES {
            let mut module = Armida::new(&state(&[(LFO_RATES[1], 0.5)]), fs);
            for _ in 0..fs as usize {
                module.controls();
            }
            let error = (module.lfos[1].phase - stated_hz[2].fract()).abs();
            assert!(error < 1e-6, "{fs} Hz: {error}");
        }
    }

    #[test]
    fn synced_rates_take_whole_sixteenths() {
        for tempo_bpm in [60.0, 120.0, 180.0] {
            let sixteenth_s = 15.0 / tempo_bpm;
            for (lfo, &rate) in LFO_RATES.iter().enumerate() {
                for &position in &POSITIONS[1..] {
                    let now = state(&[(rate, position)]).params;
                    let (free_hz, _) = lfo_motion(&now, lfo, 0.0, None);
                    let (hz, _) = lfo_motion(&now, lfo, 0.0, Some(tempo_bpm));
                    let synced = 1.0 / hz / sixteenth_s;
                    let free = 1.0 / free_hz / sixteenth_s;
                    assert!(
                        (synced - free.floor().max(1.0)).abs() < 1e-9,
                        "{tempo_bpm} BPM, LFO {}, {position}: {synced} sixteenths, free {free}",
                        lfo + 1
                    );
                }
            }
        }
        for (&position, stated) in POSITIONS[1..].iter().zip([1.6, 8.0, 8.0, 8.0]) {
            let now = state(&[(LFO_RATES[0], position)]).params;
            let (hz, _) = lfo_motion(&now, 0, 0.0, Some(120.0));
            assert!((hz - stated).abs() < 1e-9, "{position}: {hz} Hz");
        }
        let (hz, _) = lfo_motion(&state(&[(LFO_RATES[0], 0.0)]).params, 0, 0.0, Some(120.0));
        assert_eq!(hz, 0.0, "a still LFO stays still");
        // the module takes the block's tempo
        let fs = 48000.0;
        let mut module = Armida::new(&state(&[(LFO_RATES[0], 0.5), (TEMPO_SYNC, 1.0)]), fs);
        module.tempo_bpm = 60.0;
        for _ in 0..fs as usize {
            module.controls();
        }
        // 4 Hz: whole periods in a second
        let phase = module.lfos[0].phase;
        assert!(phase.min(1.0 - phase) < 1e-6, "{phase}");
    }

    #[test]
    fn each_lfo_moves_the_others_rate_and_width_by_their_laws() {
        let other = 0.6;
        for lfo in 0..2 {
            for (position, amount) in [(0.0, -1.0), (0.5, 0.0), (1.0, 1.0)] {
                let now = state(&[
                    (LFO_RATES[lfo], 0.5),
                    (LFO_WIDTHS[lfo], 0.4),
                    (LFO_RATE_ROUTES[lfo], position),
                    (LFO_WIDTH_ROUTES[lfo], position),
                ])
                .params;
                let (free_hz, _) =
                    lfo_motion(&state(&[(LFO_RATES[lfo], 0.5)]).params, lfo, 0.0, None);
                let (hz, width) = lfo_motion(&now, lfo, other, None);
                let what = format!("LFO {} at {amount}", lfo + 1);
                let stated_hz = free_hz * 4_f64.powf(amount * other);
                assert!((hz / stated_hz - 1.0).abs() < 1e-6, "{what}: {hz} Hz");
                let stated_width = f64::from(0.4_f32) / 2.0 + amount * other / 4.0;
                assert!((width - stated_width).abs() < 1e-6, "{what}: width {width}");
            }
            // the width clamps to 0 … 0.5
            for (position, stated) in [(1.0, 0.5), (0.0, 0.0)] {
                let now = state(&[
                    (LFO_WIDTHS[lfo], position),
                    (LFO_WIDTH_ROUTES[lfo], position),
                ])
                .params;
                let (_, width) = lfo_motion(&now, lfo, 1.0, None);
                assert_eq!(width, stated, "LFO {} at {position}", lfo + 1);
            }
        }
    }

    fn filter_controls(params: &[(usize, f32)]) -> FilterControls {
        Armida::new(&state(params), 44100.0).controls().filter
    }

    fn mode(mode: usize, bell_db: f64) -> FilterControls {
        FilterControls {
            bell_db,
            ..filter_controls(&[(FILTER_MODE, mode as f32)])
        }
    }

    /// The ladder's response in dB: its states and output are linear in the last states and the
    /// input, `s' = A s + B x`, `y = C s + D x`, so `H(z) = D + C (zI − A)⁻¹ B`, solved as eight
    /// real equations.
    fn ladder_db(cutoff_hz: f64, k: f64, frequency_hz: f64, fs: f64) -> f64 {
        let probe = |states: [f64; 4], x: f64| {
            let mut ladder = Ladder { states };
            let y = ladder.tick(x, cutoff_hz, k, fs);
            (ladder.states, y)
        };
        let (b, d) = probe([0.0; 4], 1.0);
        let columns: [([f64; 4], f64); 4] = std::array::from_fn(|i| {
            let mut unit = [0.0; 4];
            unit[i] = 1.0;
            probe(unit, 0.0)
        });
        let (sin, cos) = (TAU * frequency_hz / fs).sin_cos();
        // [[cos I − A, −sin I], [sin I, cos I − A]] [re; im] = [B; 0]
        let mut m = [[0.0; 9]; 8];
        for (i, (column, _)) in columns.iter().enumerate() {
            for (j, a) in column.iter().enumerate() {
                m[j][i] = -a;
                m[j + 4][i + 4] = -a;
            }
            m[i][i] += cos;
            m[i + 4][i + 4] += cos;
            m[i][i + 4] = -sin;
            m[i + 4][i] = sin;
            m[i][8] = b[i];
        }
        let v = solve(m);
        let re = d
            + (columns.iter().zip(&v[..4]))
                .map(|((_, c), v)| c * v)
                .sum::<f64>();
        let im = (columns.iter().zip(&v[4..]))
            .map(|((_, c), v)| c * v)
            .sum::<f64>();
        20.0 * re.hypot(im).log10()
    }

    /// Gaussian elimination with partial pivoting on an augmented matrix.
    fn solve(mut m: [[f64; 9]; 8]) -> [f64; 8] {
        for col in 0..8 {
            let pivot = (col..8)
                .max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))
                .expect("rows left");
            m.swap(col, pivot);
            let top = m[col];
            for row in &mut m[col + 1..] {
                let factor = row[col] / top[col];
                for (x, t) in row.iter_mut().zip(top).skip(col) {
                    *x -= factor * t;
                }
            }
        }
        let mut v = [0.0; 8];
        for row in (0..8).rev() {
            let known: f64 = (row + 1..8).map(|col| m[row][col] * v[col]).sum();
            v[row] = (m[row][8] - known) / m[row][row];
        }
        v
    }

    #[test]
    fn ladder_is_its_prototype_prewarped_at_the_cutoff() {
        for fs in RATES {
            for cutoff_hz in [30.0, 100.0, 1000.0, 10000.0] {
                for k in [0.0, 2.0, 3.98] {
                    for i in 0..=24 {
                        let frequency_hz = 20.0 * (0.45 * fs / 20.0).powf(f64::from(i) / 24.0);
                        let w = (PI * frequency_hz / fs).tan() / (PI * cutoff_hz / fs).tan();
                        // 2 / ((1 + jw)⁴ + k)
                        let (re, im) = (1.0 - w * w, 2.0 * w);
                        let (re, im) = (re * re - im * im + k, 2.0 * re * im);
                        let stated_db = 20.0 * (2.0 / re.hypot(im)).log10();
                        let db = ladder_db(cutoff_hz, k, frequency_hz, fs);
                        assert!(
                            ((db - stated_db).abs() < 0.01) || (stated_db < -100.0),
                            "{cutoff_hz} Hz, k {k}, at {frequency_hz:.0} Hz at {fs} Hz: \
                             {db:.4} dB, stated {stated_db:.4}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn modes_0_to_4_are_the_svfs_responses() {
        let fs = 48000.0;
        for (mode, response) in [
            (LOW_PASS, Response::LowPass),
            (HIGH_PASS, Response::HighPass),
            (BAND_PASS, Response::BandPass),
            (BELL, Response::Peak { gain_db: 12.0 }),
            (NOTCH, Response::Notch),
        ] {
            let c = self::mode(mode, 12.0);
            let mut filter = Filter::default();
            let mut svf = Svf::new(response, 700.0, 5.0, fs);
            for x in noise(LEFT_SEED, 1000, 1.0) {
                let x = f64::from(x);
                assert_eq!(filter.tick(&c, 700.0, 5.0, x, fs), svf.tick(x), "{mode}");
            }
        }
    }

    #[test]
    fn bell_gain_spans_30_db_each_way() {
        for (position, db) in [(0.0, -30.0), (0.25, -15.0), (0.5, 0.0), (1.0, 30.0)] {
            let c = filter_controls(&[(BELL_GAIN, position)]);
            assert!((c.bell_db - db).abs() < 1e-6, "{position}: {}", c.bell_db);
        }
    }

    #[test]
    fn pad_axes_show_their_laws_at_both_ends() {
        let cases = [
            (MIX_BALANCE, [0.0, 100.0]),
            (MIX_NOISE, [-100.0, 0.0]),
            (OSC2_FINE, [-225.2, 199.3]),
            (OSC2_COARSE, [-24.0, 24.0]),
            (AMP_ATTACK, [3.0, 10002.0]),
            (LFO1_CUTOFF, [0.0, 48.0]),
            (LFO1_PITCH, [0.0, 24.0]),
            (OSC1_SHAPE, [0.0, 100.0]),
            (OSC2_WIDTH, [0.0, 50.0]),
        ];
        for (index, ends) in cases {
            let desc = &ARMIDA.params[index];
            let shown = desc.shown.expect("a value text");
            for (position, end) in [0.0, 1.0].into_iter().zip(ends) {
                let at = shown(position);
                assert!((at - end).abs() < 0.1, "{} at {position}: {at}", desc.id);
            }
        }
        assert_eq!(coarse_semitones(0.5), 0.0);
        assert!(fine_cents(0.5).abs() < 1e-6);
    }

    #[test]
    fn cutoff_knob_is_one_exponential() {
        for u in POSITIONS {
            let c = filter_controls(&[(CUTOFF, u)]);
            let stated = 30.0 * (2000.0_f64 / 3.0).powf(f64::from(u));
            let hz = cutoff(&c, 60, 0.0);
            assert!((hz / stated - 1.0).abs() < 0.01, "{u}: {hz} Hz");
        }
    }

    #[test]
    fn key_tracking_is_one_up_to_c2() {
        for (tracking, factors) in [
            (
                1.0,
                [
                    1.0,
                    1.0,
                    2_f64.powf(1.0 / 12.0),
                    4.0,
                    2_f64.powf(91.0 / 12.0),
                ],
            ),
            (0.0, [1.0; 5]),
        ] {
            let c = filter_controls(&[(CUTOFF, 0.0), (KEY_TRACKING, tracking)]);
            for (key, factor) in [0, 36, 37, 60, 127].into_iter().zip(factors) {
                let hz = cutoff(&c, key, 0.0);
                assert!(
                    (hz / (30.0 * factor) - 1.0).abs() < 0.01,
                    "tracking {tracking}, key {key}: {hz} Hz"
                );
            }
        }
    }

    #[test]
    fn cutoff_modulation_spans_six_octaves_within_30_hz_and_20_khz() {
        let bottom = filter_controls(&[(CUTOFF, 0.0)]);
        let top = filter_controls(&[(CUTOFF, 1.0)]);
        let tracked = filter_controls(&[(CUTOFF, 1.0), (KEY_TRACKING, 1.0)]);
        for (c, key, m, stated) in [
            (&bottom, 60, 1.5, 30.0 * 64.0),
            (&bottom, 60, 2.0, 30.0 * 64.0),
            (&top, 60, -1.5, 20000.0 / 64.0),
            (&top, 60, -2.0, 20000.0 / 64.0),
            (&bottom, 60, -1.0, 30.0),
            (&top, 60, 1.0, 20000.0),
            (&tracked, 127, 0.0, 20000.0),
        ] {
            let hz = cutoff(c, key, m);
            assert!((hz / stated - 1.0).abs() < 0.01, "m {m}: {hz} Hz");
        }
    }

    #[test]
    fn q_follows_the_resonance_knob_and_its_modulation() {
        for u in POSITIONS {
            for m in [-0.5, 0.0, 0.3] {
                let q = (20.0 * f64::from(u) + 10.0 * m).max(0.0);
                for (mode, stated) in [
                    (LOW_PASS, q + 0.707),
                    (HIGH_PASS, q + 0.707),
                    (BELL, q + 0.707),
                    (NOTCH, q + 0.707),
                    (BAND_PASS, q + 0.01),
                ] {
                    let c = filter_controls(&[(FILTER_MODE, mode as f32), (RESONANCE, u)]);
                    let got = resonance(&c, m);
                    assert!(
                        (got - stated.min(20.0)).abs() < 1e-6,
                        "mode {mode}, {u}, m {m}: {got}"
                    );
                }
            }
        }
    }

    #[test]
    fn ladder_feedback_spans_the_knob() {
        for u in POSITIONS {
            for m in [-0.5, 0.0, 0.3, 2.0] {
                let c = filter_controls(&[(FILTER_MODE, LADDER as f32), (RESONANCE, u)]);
                let stated = 3.98 * (f64::from(u) + m / 2.0).clamp(0.0, 1.0);
                let k = resonance(&c, m);
                assert!((k - stated).abs() < 1e-6, "{u}, m {m}: {k}");
            }
        }
    }

    #[test]
    fn cutoff_reaches_its_target() {
        for fs in RATES {
            let mut module = Armida::new(&state(&[(CUTOFF, 0.25)]), fs);
            module.set_param(CUTOFF, 0.75);
            for _ in 0..(0.03 * fs) as usize {
                module.controls();
            }
            let hz = cutoff(&module.controls().filter, 60, 0.0);
            let stated = knob_hz(0.75);
            assert!((hz / stated - 1.0).abs() < 1e-6, "{fs} Hz: {hz} Hz");
        }
    }

    #[test]
    fn each_filter_route_follows_its_law() {
        let sources = [0.6, -0.7, 0.5, -0.4, 0.8];
        let odd = [(0.0, -1.0), (0.5, 0.0), (1.0, 1.0)];
        // page 4's `x` at `f(x)`
        let page_4 = [(0.0, 0.0), (0.5, 0.1875), (1.0, 1.0)];
        for (id, destination, source, depths) in [
            ("amp-env-cutoff", 0, 0, odd),
            ("amp-env-resonance", 1, 0, odd),
            ("velocity-cutoff", 0, 4, odd),
            ("mod-env-cutoff", 0, 1, odd),
            ("mod-env-resonance", 1, 1, odd),
            ("lfo1-cutoff", 0, 2, page_4),
            ("lfo1-resonance", 1, 2, odd),
            ("lfo2-cutoff", 0, 3, odd),
            ("lfo2-resonance", 1, 3, odd),
        ] {
            for (position, depth) in depths {
                let params = [(index_of(id), position), (CUTOFF, 0.5), (RESONANCE, 0.25)];
                let c = filter_controls(&params);
                let [cutoff_m, resonance_m] = c.amounts.map(|amounts| modulate(&amounts, sources));
                let m = depth * sources[source];
                let (stated_cutoff_m, stated_resonance_m) =
                    if destination == 0 { (m, 0.0) } else { (0.0, m) };
                let hz = cutoff(&c, 60, cutoff_m);
                let stated_hz = knob_hz(0.5) * (4.0 * stated_cutoff_m).exp2();
                let q = resonance(&c, resonance_m);
                let stated_q = ((5.0 + 10.0 * stated_resonance_m).max(0.0) + 0.707).min(20.0);
                let what = format!("{id} at {position}");
                assert!((hz / stated_hz - 1.0).abs() < 1e-6, "{what}: {hz} Hz");
                assert!((q - stated_q).abs() < 1e-6, "{what}: Q {q}");
            }
        }
    }

    #[test]
    fn ended_voice_fades_over_1_ms_by_a_raised_cosine() {
        for fs in RATES {
            // a ringing low pass: 300 Hz at Q 20
            let params = [
                (AMP_ATTACK, 0.0),
                (AMP_RELEASE, 0.0),
                (CUTOFF, 0.3),
                (RESONANCE, 1.0),
            ];
            let state = state(&params);
            let c = Armida::new(&state, fs).controls().filter;
            let (cutoff_hz, q) = (cutoff(&c, 60, 0.0), resonance(&c, 0.0));
            let mut module = Armida::new(&state, fs);
            process(
                &mut module,
                (0.05 * fs) as usize,
                BLOCK,
                &[(0, note(60, 100))],
            );
            process(&mut module, 1, BLOCK, &[(0, note_off(60))]);
            let mut fade = None;
            let fade_samples = time::samples(FADE_S, fs) as u32;
            let mut heard = 0.0_f64;
            for _ in 0..(0.1 * fs) as usize {
                let voice = &module.voices[0];
                if fade.is_none() && voice.amp.envelope.is_idle() {
                    fade = Some((voice.filter.clone(), voice.faded));
                }
                let (mut left, mut right) = ([0.0], [0.0]);
                module.render(&mut [&mut left[..], &mut right[..]], 0..1);
                let Some((filter, faded)) = &mut fade else {
                    continue;
                };
                if *faded == fade_samples {
                    assert!(!module.slots[0].sounding, "freed after 1 ms at {fs} Hz");
                    assert_eq!(left[0], 0.0);
                    break;
                }
                let gain = 0.5 + 0.5 * (PI * f64::from(*faded) / f64::from(fade_samples)).cos();
                let stated = gain * filter.tick(&c, cutoff_hz, q, 0.0, fs);
                assert!(
                    (f64::from(left[0]) - stated).abs() < 1e-6,
                    "{faded} at {fs} Hz: {}, stated {stated}",
                    left[0]
                );
                heard = heard.max(stated.abs());
                *faded += 1;
            }
            assert!(fade.is_some(), "ADSR 1 ended at {fs} Hz");
            assert!(heard > 1e-4, "the fade hears the ring at {fs} Hz: {heard}");
        }
    }

    #[test]
    fn low_pass_and_ladder_add_no_distortion_and_their_tails_fall_under_the_floor() {
        for fs in RATES {
            for (mode, resonance) in [(LOW_PASS, 0.707), (LADDER, 0.0)] {
                let c = self::mode(mode, 0.0);
                let mut filter = Filter::default();
                let n = fs as usize;
                let output: Vec<f32> = sine(997.0, fs, n, AMPLITUDE)
                    .into_iter()
                    .map(|x| filter.tick(&c, 1000.0, resonance, f64::from(x), fs) as f32)
                    .collect();
                let thd_n = thd_n_db(&output[n / 2..], 997.0, fs);
                assert!(thd_n < -110.0, "mode {mode} at {fs} Hz: {thd_n} dB");
                let tail: Vec<f32> = (0..n)
                    .map(|_| filter.tick(&c, 1000.0, resonance, 0.0, fs) as f32)
                    .collect();
                let floor_db = rms_db(&tail[n / 2..]);
                assert!(floor_db < -110.0, "mode {mode} at {fs} Hz: {floor_db} dB");
            }
        }
    }

    #[test]
    fn a_full_scale_sweep_stays_under_60_dbfs() {
        for fs in RATES {
            let sweep = log_sweep(fs, 1.0, 1.0);
            for (mode, resonance, bell_db) in [
                (LOW_PASS, 20.0, 0.0),
                (BELL, 20.0, 30.0),
                (LADDER, 3.98, 0.0),
            ] {
                let c = self::mode(mode, bell_db);
                for cutoff_hz in [30.0, 1000.0, 10000.0] {
                    let mut filter = Filter::default();
                    let peak = (sweep.iter())
                        .map(|&x| {
                            filter
                                .tick(&c, cutoff_hz, resonance, f64::from(x), fs)
                                .abs()
                        })
                        .fold(0.0, f64::max);
                    assert!(
                        peak < 1000.0,
                        "mode {mode} at {cutoff_hz} Hz at {fs} Hz: {peak}"
                    );
                }
            }
        }
    }
}
