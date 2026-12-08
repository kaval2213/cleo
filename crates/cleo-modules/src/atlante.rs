//! Atlante: a 16-voice FM synthesizer whose voice is a bit-level model of an operator chip
//! (`atlante_ops`): each voice's stream at the chip's 49096 Hz, the voices summed after their
//! DACs, the output's two-pole low pass at 16 kHz, read at the device's rate; the control CPU's
//! modulation (`atlante_mod`) and voice rules (`atlante_voices`) on its timer.

use crate::atlante_egs::{Envelopes, FULL, HOLD, LARGEST_BYTE, LevelByte, Registers, key_group};
use crate::atlante_mod::{
    Cpu, LfoRegisters, PitchEg, PitchRegisters, Source, Wave, pitch_bend, scale99,
};
use crate::atlante_ops::{
    DAC_FULL, FS_CHIP, OPERATORS, PITCH_EG_REST, ROMS, Tuning, Voice, dac, voice_word,
};
use crate::atlante_voices::{VOICES, Voices, porta_rate, transposed};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::{PATTERNS, Pattern, PresetLoad, State};
use cleo_dsp::{Interpolator, Kernel, Response, Svf, fixed_point};
use cleo_module::{
    Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps, Unit,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::FRAC_1_SQRT_2;

/// A control on the integers 0 to `top`.
const fn integer(id: &'static str, name: &'static str, top: u16, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: top as f32,
        default,
        steps: Steps::Count(top + 1),
        unit: None,
        smoothing_ms: None,
        shown: None,
        automated: true,
    }
}

/// MASTER TUNE's byte as the voice word's offset `t << 1`, 4096 an octave, in cents.
fn master_tune_cents(tune: f32) -> f32 {
    (2.0 * tune - 256.0) * 1200.0 / 4096.0
}

/// Operator `$k`'s control `$field` on the integers 0 to `$top`.
macro_rules! op {
    ($k:literal, $field:literal, $top:literal, $default:expr) => {
        integer(
            concat!("op", $k, "-", $field),
            concat!("atlante-op", $k, "-", $field),
            $top,
            $default,
        )
    };
}

/// A character of the voice's name, as the LCD takes them; set by a preset, not automated.
const fn name_character(id: &'static str, name: &'static str, default: u8) -> ParamDesc {
    ParamDesc {
        min: 32.0,
        steps: Steps::Count(96),
        automated: false,
        ..integer(id, name, 127, default as f32)
    }
}

/// An off and on switch.
const fn switch(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    integer(id, name, 1, default)
}

const CURVES: Steps = Steps::Labels(&[
    "atlante-minus-lin",
    "atlante-minus-exp",
    "atlante-plus-exp",
    "atlante-plus-lin",
]);

/// Each operator's controls, operator 6 first as the voice's data holds them, then the voice's.
macro_rules! params {
    ($($k:literal),*) => {
        [
            $(
                op!($k, "r1", 99, 99.0),
                op!($k, "r2", 99, 99.0),
                op!($k, "r3", 99, 99.0),
                op!($k, "r4", 99, 99.0),
                op!($k, "l1", 99, 99.0),
                op!($k, "l2", 99, 99.0),
                op!($k, "l3", 99, 99.0),
                op!($k, "l4", 99, 0.0),
                ParamDesc { unit: Some(Unit::Key), shown: Some(|p| p + 21.0), ..op!($k, "breakpoint", 99, 0.0) },
                op!($k, "left-depth", 99, 0.0),
                op!($k, "right-depth", 99, 0.0),
                ParamDesc { steps: CURVES, ..op!($k, "left-curve", 3, 0.0) },
                ParamDesc { steps: CURVES, ..op!($k, "right-curve", 3, 0.0) },
                op!($k, "rate-scaling", 7, 0.0),
                op!($k, "ams", 3, 0.0),
                op!($k, "key-velocity", 7, 0.0),
                op!($k, "output-level", 99, if $k == 1 { 99.0 } else { 0.0 }),
                ParamDesc {
                    steps: Steps::Labels(&["atlante-ratio", "atlante-fixed"]),
                    ..op!($k, "mode", 1, 0.0)
                },
                op!($k, "coarse", 31, 1.0),
                op!($k, "fine", 99, 0.0),
                ParamDesc { shown: Some(|p| p - 7.0), ..op!($k, "detune", 14, 7.0) },
            )*
            integer("pitch-eg-r1", "atlante-pitch-eg-r1", 99, 99.0),
            integer("pitch-eg-r2", "atlante-pitch-eg-r2", 99, 99.0),
            integer("pitch-eg-r3", "atlante-pitch-eg-r3", 99, 99.0),
            integer("pitch-eg-r4", "atlante-pitch-eg-r4", 99, 99.0),
            integer("pitch-eg-l1", "atlante-pitch-eg-l1", 99, 50.0),
            integer("pitch-eg-l2", "atlante-pitch-eg-l2", 99, 50.0),
            integer("pitch-eg-l3", "atlante-pitch-eg-l3", 99, 50.0),
            integer("pitch-eg-l4", "atlante-pitch-eg-l4", 99, 50.0),
            ParamDesc {
                shown: Some(|p| p + 1.0),
                ..integer("algorithm", "atlante-algorithm", 31, 0.0)
            },
            integer("feedback", "atlante-feedback", 7, 0.0),
            switch("osc-key-sync", "atlante-osc-key-sync", 1.0),
            integer("lfo-speed", "atlante-lfo-speed", 99, 35.0),
            integer("lfo-delay", "atlante-lfo-delay", 99, 0.0),
            integer("lfo-pmd", "atlante-lfo-pmd", 99, 0.0),
            integer("lfo-amd", "atlante-lfo-amd", 99, 0.0),
            switch("lfo-key-sync", "atlante-lfo-key-sync", 1.0),
            ParamDesc {
                steps: Steps::Labels(&[
                    "atlante-triangle",
                    "atlante-saw-down",
                    "atlante-saw-up",
                    "atlante-square",
                    "atlante-sine",
                    "atlante-sample-and-hold",
                ]),
                ..integer("lfo-wave", "atlante-lfo-wave", 5, 0.0)
            },
            integer("lfo-pms", "atlante-lfo-pms", 7, 3.0),
            ParamDesc {
                unit: Some(Unit::Key),
                shown: Some(|p| p + 36.0),
                ..integer("transpose", "atlante-transpose", 48, 24.0)
            },
            name_character("name-1", "atlante-name-1", b'I'),
            name_character("name-2", "atlante-name-2", b'N'),
            name_character("name-3", "atlante-name-3", b'I'),
            name_character("name-4", "atlante-name-4", b'T'),
            name_character("name-5", "atlante-name-5", b' '),
            name_character("name-6", "atlante-name-6", b'V'),
            name_character("name-7", "atlante-name-7", b'O'),
            name_character("name-8", "atlante-name-8", b'I'),
            name_character("name-9", "atlante-name-9", b'C'),
            name_character("name-10", "atlante-name-10", b'E'),
            ParamDesc {
                unit: Some(Unit::Cents),
                shown: Some(master_tune_cents),
                ..integer("master-tune", "atlante-master-tune", 255, 128.0)
            },
            ParamDesc {
                steps: Steps::Labels(&["atlante-poly", "atlante-mono"]),
                ..switch("poly-mono", "atlante-poly-mono", 0.0)
            },
            integer("bend-range", "atlante-bend-range", 12, 2.0),
            integer("bend-step", "atlante-bend-step", 12, 0.0),
            ParamDesc {
                steps: Steps::Labels(&["atlante-retain-fingered", "atlante-follow-full-time"]),
                ..switch("portamento-mode", "atlante-portamento-mode", 0.0)
            },
            switch("glissando", "atlante-glissando", 0.0),
            integer("portamento-time", "atlante-portamento-time", 99, 0.0),
            integer("wheel-range", "atlante-wheel-range", 99, 99.0),
            switch("wheel-pitch", "atlante-wheel-pitch", 1.0),
            switch("wheel-amp", "atlante-wheel-amp", 0.0),
            switch("wheel-eg-bias", "atlante-wheel-eg-bias", 0.0),
            integer("foot-range", "atlante-foot-range", 99, 0.0),
            switch("foot-pitch", "atlante-foot-pitch", 0.0),
            switch("foot-amp", "atlante-foot-amp", 0.0),
            switch("foot-eg-bias", "atlante-foot-eg-bias", 0.0),
            integer("breath-range", "atlante-breath-range", 99, 0.0),
            switch("breath-pitch", "atlante-breath-pitch", 0.0),
            switch("breath-amp", "atlante-breath-amp", 0.0),
            switch("breath-eg-bias", "atlante-breath-eg-bias", 0.0),
            integer("aftertouch-range", "atlante-aftertouch-range", 99, 0.0),
            switch("aftertouch-pitch", "atlante-aftertouch-pitch", 0.0),
            switch("aftertouch-amp", "atlante-aftertouch-amp", 0.0),
            switch("aftertouch-eg-bias", "atlante-aftertouch-eg-bias", 0.0),
            $(switch(concat!("op", $k, "-on"), concat!("atlante-op", $k, "-on"), 1.0),)*
        ]
    };
}

pub(crate) static ATLANTE: ModuleType = ModuleType {
    id: "atlante",
    kind: Kind::Instrument,
    inputs: 0,
    params: &params!(6, 5, 4, 3, 2, 1),
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const OPERATOR_PARAMS: usize = 21;
const R1: usize = 0;
const L1: usize = 4;
const BREAKPOINT: usize = 8;
const LEFT_DEPTH: usize = 9;
const RIGHT_DEPTH: usize = 10;
const LEFT_CURVE: usize = 11;
const RIGHT_CURVE: usize = 12;
const RATE_SCALING: usize = 13;
const AMS: usize = 14;
const KEY_VELOCITY: usize = 15;
const OUTPUT_LEVEL: usize = 16;
const MODE: usize = 17;
const COARSE: usize = 18;
const FINE: usize = 19;
const DETUNE: usize = 20;
const PITCH_EG_R1: usize = OPERATORS * OPERATOR_PARAMS;
const PITCH_EG_L1: usize = PITCH_EG_R1 + 4;
const ALGORITHM: usize = PITCH_EG_R1 + 8;
const FEEDBACK: usize = ALGORITHM + 1;
const OSC_KEY_SYNC: usize = ALGORITHM + 2;
const LFO_SPEED: usize = ALGORITHM + 3;
const LFO_DELAY: usize = ALGORITHM + 4;
const LFO_PMD: usize = ALGORITHM + 5;
const LFO_AMD: usize = ALGORITHM + 6;
const LFO_KEY_SYNC: usize = ALGORITHM + 7;
const LFO_WAVE: usize = ALGORITHM + 8;
const LFO_PMS: usize = ALGORITHM + 9;
const TRANSPOSE: usize = ALGORITHM + 10;
/// The name's ten characters.
const NAME: usize = TRANSPOSE + 1;
const MASTER_TUNE: usize = NAME + 10;
const POLY_MONO: usize = MASTER_TUNE + 1;
const BEND_RANGE: usize = MASTER_TUNE + 2;
const BEND_STEP: usize = MASTER_TUNE + 3;
const PORTAMENTO_MODE: usize = MASTER_TUNE + 4;
const GLISSANDO: usize = MASTER_TUNE + 5;
const PORTAMENTO_TIME: usize = MASTER_TUNE + 6;
/// The wheel's, foot's, breath's and aftertouch's RANGE, PITCH, AMP and EG BIAS.
const SOURCES: usize = MASTER_TUNE + 7;
/// The operator switches, operator 6 first.
const ON: usize = SOURCES + 16;
const PARAMS: usize = ON + OPERATORS;

/// Operator `k`'s control `field`.
const fn operator_param(k: usize, field: usize) -> usize {
    (OPERATORS - k) * OPERATOR_PARAMS + field
}

/// The DX7's copy of an operator's envelope and scaling (R1–R4, L1–L4, BREAK POINT, the depths,
/// the curves, RATE SCALING): each value's index in operator `from` and in `to` (1–6).
pub fn eg_copy(from: usize, to: usize) -> impl Iterator<Item = (usize, usize)> {
    (R1..=RATE_SCALING).map(move |field| (operator_param(from, field), operator_param(to, field)))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AtlanteState {
    /// Boxed: the largest of the module states by far.
    #[serde(skip)]
    params: Box<[f32; PARAMS]>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for AtlanteState {
    fn default() -> Self {
        Self {
            params: Box::new(std::array::from_fn(|i| ATLANTE.params[i].default)),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for AtlanteState {
    fn module_type(&self) -> &'static ModuleType {
        &ATLANTE
    }

    fn params(&self) -> &[f32] {
        &*self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut *self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Atlante::new(self, setup))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &[
            "master-tune",
            "poly-mono",
            "bend-range",
            "bend-step",
            "portamento-mode",
            "glissando",
            "portamento-time",
            "wheel-range",
            "wheel-pitch",
            "wheel-amp",
            "wheel-eg-bias",
            "foot-range",
            "foot-pitch",
            "foot-amp",
            "foot-eg-bias",
            "breath-range",
            "breath-pitch",
            "breath-amp",
            "breath-eg-bias",
            "aftertouch-range",
            "aftertouch-pitch",
            "aftertouch-amp",
            "aftertouch-eg-bias",
            "op6-on",
            "op5-on",
            "op4-on",
            "op3-on",
            "op2-on",
            "op1-on",
        ]
    }

    /// STEP spans an octave each way; RANGE its semitones.
    fn bend_semitones(&self) -> f32 {
        if self.params[BEND_STEP] >= 0.5 {
            12.0
        } else {
            self.params[BEND_RANGE].round()
        }
    }

    /// Every voice silenced and every operator on, as the firmware loads a voice.
    fn preset_load(&self) -> Option<PresetLoad> {
        const EVERY_OPERATOR_ON: [(usize, f32); OPERATORS] = [
            (ON, 1.0),
            (ON + 1, 1.0),
            (ON + 2, 1.0),
            (ON + 3, 1.0),
            (ON + 4, 1.0),
            (ON + 5, 1.0),
        ];
        Some(PresetLoad {
            edit: Box::new(Silence),
            module_controls: &EVERY_OPERATOR_ON,
        })
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Atlante(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Atlante(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Atlante(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

/// The edit of a preset's load: every voice silent at once.
struct Silence;

const LOWPASS_HZ: f64 = 16000.0;
/// The low pass's states are written as 0 below this while no voice sounds.
const SETTLED: f64 = 1.0 / 16_777_216.0;
/// A voice's note: its key (transposed) and velocity.
#[derive(Clone, Copy, Debug)]
struct Key {
    key: u8,
    velocity: u8,
}

/// The controls as the chips and the CPU take them.
struct Controls {
    tunings: [Tuning; OPERATORS],
    registers: [Registers; OPERATORS],
    levels: [LevelByte; OPERATORS],
    /// Each operator's switch: an operator off takes the largest level byte at key on.
    on: [bool; OPERATORS],
    /// Each operator's AMS, the amplitude byte's shift into its attenuation (none at 0).
    ams: [i32; OPERATORS],
    pitch_eg: PitchRegisters,
    lfo: LfoRegisters,
    bend_range: i32,
    bend_step: i32,
    sources: [Source; 4],
    /// MASTER TUNE's offset of the voice word.
    tune: i32,
    algorithm: usize,
    feedback: u32,
    sync: bool,
}

impl Controls {
    fn new(params: &[f32]) -> Self {
        let param = |index: usize| params[index].round() as i32;
        let field = |i: usize, field: usize| param(operator_param(i + 1, field));
        let tunings = std::array::from_fn(|i| Tuning {
            fixed: field(i, MODE) == 1,
            coarse: field(i, COARSE),
            fine: field(i, FINE),
            detune: field(i, DETUNE),
        });
        let registers = std::array::from_fn(|i| {
            Registers::new(
                std::array::from_fn(|stage| field(i, R1 + stage)),
                std::array::from_fn(|stage| field(i, L1 + stage)),
                field(i, RATE_SCALING),
            )
        });
        let levels = std::array::from_fn(|i| LevelByte {
            output_level: field(i, OUTPUT_LEVEL),
            breakpoint: field(i, BREAKPOINT),
            depths: [field(i, LEFT_DEPTH), field(i, RIGHT_DEPTH)],
            curves: [field(i, LEFT_CURVE), field(i, RIGHT_CURVE)],
            sensitivity: field(i, KEY_VELOCITY),
        });
        let wave = [
            Wave::Triangle,
            Wave::SawDown,
            Wave::SawUp,
            Wave::Square,
            Wave::Sine,
            Wave::SampleAndHold,
        ][param(LFO_WAVE) as usize];
        Self {
            tunings,
            registers,
            levels,
            on: std::array::from_fn(|i| param(ON + OPERATORS - 1 - i) == 1),
            ams: std::array::from_fn(|i| field(i, AMS)),
            pitch_eg: PitchRegisters::new(
                std::array::from_fn(|stage| param(PITCH_EG_R1 + stage)),
                std::array::from_fn(|stage| param(PITCH_EG_L1 + stage)),
            ),
            lfo: LfoRegisters::new(
                [LFO_SPEED, LFO_DELAY, LFO_PMD, LFO_AMD].map(param),
                param(LFO_KEY_SYNC) == 1,
                wave,
                param(LFO_PMS),
            ),
            bend_range: param(BEND_RANGE),
            bend_step: param(BEND_STEP),
            sources: std::array::from_fn(|i| {
                let switch = |offset: usize| param(SOURCES + 4 * i + offset) == 1;
                Source {
                    range: scale99(param(SOURCES + 4 * i)),
                    pitch: switch(1),
                    amp: switch(2),
                    bias: switch(3),
                }
            }),
            tune: param(MASTER_TUNE) << 1,
            algorithm: param(ALGORITHM) as usize,
            feedback: param(FEEDBACK) as u32,
            sync: param(OSC_KEY_SYNC) == 1,
        }
    }

    /// Sets the voice's frequencies from its word and the pitch modulation word.
    fn set(&self, voice: &mut Voice, word: i32, pitch: i32) {
        voice.set_f(self.tunings.map(|tuning| tuning.f(word, pitch)));
    }

    /// A key on: each operator's level byte from the key and velocity, its envelope from
    /// where it stands.
    fn key_on(&self, envelopes: &mut Envelopes, key: Key) {
        let group = key_group(key.key);
        let operators = (envelopes.iter_mut().zip(&self.registers))
            .zip(&self.levels)
            .zip(self.on);
        for (((envelope, registers), level), on) in operators {
            let byte = if on {
                level.byte(group, key.velocity)
            } else {
                LARGEST_BYTE
            };
            envelope.key_on(registers, byte, group);
        }
    }
}

/// One octave in dB.
const OCTAVE_DB: f64 = 6.020_599_913_279_624;

/// The page's drawing of operator `k`'s (1–6) envelope from the module's controls: the stages
/// to L1, L2, L3 and L4, each as (seconds from the stage's start, dB under the full scale) at
/// the key 60 with the operator's RATE SCALING.
pub fn drawn_envelope(params: &[f32], k: usize) -> [Vec<(f64, f64)>; 4] {
    let stages = Controls::new(params).registers[k - 1].drawn();
    stages.map(|points| {
        let db = |e: i32| f64::from(e - FULL) * OCTAVE_DB / 256.0;
        points.into_iter().map(|(t, e)| (t, db(e))).collect()
    })
}

/// The page's drawing of the pitch envelope from the module's controls: the stages to L1, L2,
/// L3 and L4, each as (seconds from the stage's start, cents) at its start and its end.
pub fn drawn_pitch_envelope(params: &[f32]) -> [Vec<(f64, f64)>; 4] {
    let cents = |level: i32| f64::from(level - PITCH_EG_REST) * 1200.0 / 4096.0;
    (Controls::new(params).pitch_eg.drawn())
        .map(|points| points.into_iter().map(|(t, l)| (t, cents(l))).collect())
}

/// The page's drawing of operator `k`'s (1–6) level scaling from the module's controls: each
/// MIDI key's attenuation in dB, OUTPUT LEVEL's included.
pub fn drawn_scaling(params: &[f32], k: usize) -> [f64; 128] {
    (Controls::new(params).levels[k - 1].drawn()).map(|level| f64::from(level) * OCTAVE_DB / 16.0)
}

struct Atlante {
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    params: [f32; PARAMS],
    controls: Controls,
    rules: Voices,
    policy: VoicePolicy,
    slots: [Slot<Key>; VOICES],
    voices: [Voice; VOICES],
    envelopes: [Envelopes; VOICES],
    pitch_egs: [PitchEg; VOICES],
    /// Each voice's word as the CPU last wrote it.
    words: [i32; VOICES],
    cpu: Cpu,
    /// The envelope chip's sample count, shared by every operator.
    count: u32,
    lowpass: Svf,
    kernel: &'static Kernel,
    /// The chip's output not yet read, at `FS_CHIP`.
    chip: Vec<f32>,
    /// The read position in `chip` and its step a sample, in 32.32 fixed point.
    position: u64,
    increment: u64,
}

impl Atlante {
    fn new(state: &AtlanteState, setup: &Setup) -> Self {
        let ratio = FS_CHIP / setup.fs;
        let kernel = Interpolator::shared().kernel(ratio);
        let chip_frames = (setup.max_block as f64 * ratio).ceil() as usize + kernel.taps() + 2;
        let mut atlante = Self {
            patterns: state.patterns.clone(),
            player: NotePlayer::new(),
            params: *state.params,
            controls: Controls::new(&*state.params),
            rules: Voices::default(),
            policy: VoicePolicy::new(FS_CHIP),
            slots: std::array::from_fn(|_| {
                Slot::new(Key {
                    key: 69,
                    velocity: 100,
                })
            }),
            voices: std::array::from_fn(|_| Voice::default()),
            envelopes: [Envelopes::default(); VOICES],
            pitch_egs: [PitchEg::default(); VOICES],
            words: [0; VOICES],
            cpu: Cpu::default(),
            count: 0,
            lowpass: Svf::new(Response::LowPass, LOWPASS_HZ, FRAC_1_SQRT_2, FS_CHIP),
            kernel,
            chip: Vec::with_capacity(chip_frames),
            position: 0,
            increment: fixed_point(ratio),
        };
        for index in [
            POLY_MONO,
            PORTAMENTO_MODE,
            GLISSANDO,
            PORTAMENTO_TIME,
            TRANSPOSE,
        ] {
            atlante.set_rule(index);
        }
        let tune = atlante.controls.tune;
        atlante.words =
            std::array::from_fn(|v| voice_word(atlante.rules.word(v), PITCH_EG_REST, tune));
        atlante.retune();
        atlante
    }

    /// Every voice's frequencies from its word and the pitch modulation word.
    fn retune(&mut self) {
        for (voice, &word) in self.voices.iter_mut().zip(&self.words) {
            self.controls.set(voice, word, self.cpu.pitch);
        }
    }

    /// One sample of the chip's stream: the voices' turns, the CPU's tick if one falls here, the
    /// voices' DAC outputs summed, through the low pass. A released voice sounds until every
    /// operator's envelope is at the hold.
    fn chip_sample(&mut self) -> f32 {
        let roms = &*ROMS;
        let c = &self.controls;
        let algorithm = &roms.algorithms[c.algorithm];
        let count = self.count;
        self.count = count.wrapping_add(1);
        let mut shares = [0.0; VOICES];
        for (v, (slot, voice)) in self.slots.iter_mut().zip(&mut self.voices).enumerate() {
            let pitch_eg = &mut self.pitch_egs[v];
            shares[v] = match self.policy.tick(slot) {
                Turn::Start => {
                    pitch_eg.key_on(&c.pitch_eg);
                    self.words[v] = voice_word(self.rules.word(v), pitch_eg.level, c.tune);
                    c.set(voice, self.words[v], self.cpu.pitch);
                    voice.start(c.sync);
                    c.key_on(&mut self.envelopes[v], slot.note);
                    self.cpu.lfo.key_on(&c.lfo);
                    1.0
                }
                Turn::Sound(share) => share,
            };
            if !slot.gate {
                pitch_eg.key_off();
            }
        }
        if let Some(parity) = self.cpu.sample(&c.lfo, &c.sources) {
            self.rules.step(parity);
            for (v, (voice, pitch_eg)) in
                self.voices.iter_mut().zip(&mut self.pitch_egs).enumerate()
            {
                if parity == 0 {
                    pitch_eg.update(&c.pitch_eg);
                }
                if v / 8 == parity {
                    self.words[v] = voice_word(self.rules.word(v), pitch_eg.level, c.tune);
                }
                c.set(voice, self.words[v], self.cpu.pitch);
            }
        }
        let amplitude = self.cpu.amplitude;
        let mut sum = 0.0;
        let voices = (self.slots.iter_mut())
            .zip(&mut self.voices)
            .zip(&mut self.envelopes)
            .zip(shares);
        for (((slot, voice), envelopes), share) in voices {
            if !slot.sounding {
                voice.advance();
                continue;
            }
            let mut held = true;
            let operators = (envelopes.iter_mut().zip(&c.registers))
                .zip(&mut voice.attenuation)
                .zip(c.ams);
            for (((envelope, registers), attenuation), ams) in operators {
                if !slot.gate {
                    envelope.key_off(registers);
                }
                let e = envelope.tick(count, registers);
                held &= e == HOLD;
                *attenuation = e + if ams == 0 { 0 } else { amplitude << ams };
            }
            if !slot.gate && held {
                slot.sounding = false;
            }
            sum += f64::from(share) * f64::from(dac(voice.tick(roms, algorithm, c.feedback)));
        }
        let y = self.lowpass.tick(sum / DAC_FULL);
        if sum == 0.0 {
            self.lowpass.settle(SETTLED);
        }
        y as f32
    }

    fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let ahead = self.kernel.taps() / 2 + 1;
        for i in frames {
            let frame = (self.position >> 32) as usize;
            while self.chip.len() < frame + ahead {
                let x = self.chip_sample();
                self.chip.push(x);
            }
            let y = self.kernel.read(&self.chip, self.position);
            outputs[0][i] = y;
            outputs[1][i] = y;
            self.position += self.increment;
        }
        let read = ((self.position >> 32) as usize).saturating_sub(ahead - 2);
        self.chip.drain(..read.min(self.chip.len()));
        self.position -= (read as u64) << 32;
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.params[index] = value;
        self.controls = Controls::new(&self.params);
        self.set_rule(index);
        self.retune();
    }

    /// The voice rules' settings from the control at `index`, if it is one.
    fn set_rule(&mut self, index: usize) {
        let value = self.params[index].round() as i32;
        match index {
            POLY_MONO if (value == 1) != self.rules.mono => self.switch_mode(value == 1),
            PORTAMENTO_MODE => self.rules.follow = value == 1,
            GLISSANDO => self.rules.glissando = value == 1,
            PORTAMENTO_TIME => self.rules.rate = porta_rate(value),
            TRANSPOSE => self.rules.transpose = value,
            _ => {}
        }
    }

    /// POLY or MONO: every note released, the words reset.
    fn switch_mode(&mut self, mono: bool) {
        self.rules.reset(mono);
        VoicePolicy::release_all(&mut self.slots);
    }

    /// MIDI's pitch bend (its 7 most significant bits, through BEND RANGE and STEP as they are
    /// now), the wheel, foot and breath controllers, channel aftertouch, PORTAMENTO TIME (CC 5),
    /// the sustain pedal (64), the portamento switch (65), all notes off (123), MONO (126) and
    /// POLY (127).
    fn midi(&mut self, midi: Midi) {
        let c = &self.controls;
        let cpu = &mut self.cpu;
        match midi {
            Midi::PitchBend { value, .. } => {
                cpu.bend = pitch_bend((value >> 7) as u8, c.bend_range, c.bend_step);
            }
            Midi::Control {
                controller, value, ..
            } => match controller {
                1 => cpu.inputs[0] = 2 * i32::from(value),
                4 => cpu.inputs[1] = 2 * i32::from(value),
                2 => cpu.inputs[2] = 2 * i32::from(value),
                5 => self.rules.rate = porta_rate(200 * i32::from(value) / 256),
                64 => {
                    let slots = &mut self.slots;
                    self.rules
                        .sustain_pedal(value >= 64, &mut |v| release(slots, v));
                }
                65 => self.rules.pedals.portamento = value >= 64,
                123 => self.end_all(),
                126 | 127 => self.switch_mode(controller == 126),
                _ => {}
            },
            Midi::ChannelPressure { pressure, .. } => cpu.inputs[3] = 2 * i32::from(pressure),
            _ => {}
        }
    }

    /// Every operator level at the largest byte, then key off, so every voice is at the hold and
    /// not sounding from the next chip sample.
    fn silence(&mut self) {
        self.envelopes = [Envelopes::default(); VOICES];
        VoicePolicy::silence_all(&mut self.slots);
    }

    fn end_all(&mut self) {
        self.player.end_all(&mut |_| {});
        self.rules.release_all();
        VoicePolicy::release_all(&mut self.slots);
    }
}

/// Keys off voice `v`.
fn release(slots: &mut [Slot<Key>], v: usize) {
    VoicePolicy::release(&mut slots[v..=v], |_| true);
}

/// A pattern's or a MIDI note through the voice rules onto the voices; a stolen voice's note
/// fades out over 1 ms first.
// shortcut: a timer tick inside a stolen voice's 1 ms fade gives the fading note the new note's
// word already; hold its word until the new note starts if that jump is ever heard.
fn play(rules: &mut Voices, policy: &mut VoicePolicy, slots: &mut [Slot<Key>], play: Play) {
    match play {
        Play::On { key, velocity, .. } => {
            if let Some((v, stolen)) = rules.note_on(key) {
                let key = transposed(key, rules.transpose);
                policy.take(slots, v, Key { key, velocity }, stolen);
            }
        }
        Play::Off { key } => rules.note_off(key, &mut |v| release(slots, v)),
    }
}

impl Module for Atlante {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            let Self {
                player,
                patterns,
                rules,
                policy,
                slots,
                ..
            } = self;
            let mut on_voices = |kind: Play| play(rules, policy, slots, kind);
            match event.kind {
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => on_voices(Play::On {
                    key,
                    velocity,
                    cutoff: 64,
                    balance: 64,
                }),
                EventKind::Midi(Midi::NoteOff { key, .. }) => on_voices(Play::Off { key }),
                EventKind::Midi(midi) => self.midi(midi),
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
                EventKind::Step { .. } => {}
            }
        }
        let frames = block.frames();
        self.render(&mut block.outputs, start..frames);
    }

    /// The edit is the state's `(index, pattern)`, going back holding the pattern it replaced,
    /// or a preset load's `Silence`.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        } else if edit.is::<Silence>() {
            self.silence();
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
    use crate::atlante_mod::Timer;
    use crate::atlante_ops::key_word;
    use crate::test_events::{BLOCK, atlante_vectors, note, note_off, process};
    use cleo_dsp::test_util::{RATES, alias_db, period_frequency, silent_from};

    fn module(params: &[(usize, f32)], fs: f64) -> Atlante {
        let mut state = AtlanteState::default();
        for &(index, value) in params {
            state.params[index] = value;
        }
        let setup = Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
            settings: Vec::new(),
        };
        Atlante::new(&state, &setup)
    }

    fn held(params: &[(usize, f32)], keys: &[u8], seconds: f64, fs: f64) -> Vec<f32> {
        let len = (seconds * fs) as usize;
        let events: Vec<_> = keys.iter().map(|&key| (0, note(key, 100))).collect();
        process(&mut module(params, fs), len, BLOCK, &events)
    }

    /// A note on at velocity 100, between chip samples.
    fn press(atlante: &mut Atlante, key: u8) {
        let on = Play::On {
            key,
            velocity: 100,
            cutoff: 64,
            balance: 64,
        };
        play(
            &mut atlante.rules,
            &mut atlante.policy,
            &mut atlante.slots,
            on,
        );
    }

    fn lift(atlante: &mut Atlante, key: u8) {
        let off = Play::Off { key };
        play(
            &mut atlante.rules,
            &mut atlante.policy,
            &mut atlante.slots,
            off,
        );
    }

    /// The chip's stream (through the low pass) with `key` held from the start.
    fn chip(params: &[(usize, f32)], key: u8, samples: usize) -> Vec<f32> {
        let mut atlante = module(params, 44100.0);
        press(&mut atlante, key);
        (0..samples).map(|_| atlante.chip_sample()).collect()
    }

    /// Operator 6 alone, a carrier of algorithm 32 with its own feedback.
    fn feedback_alone(feedback: f32) -> [(usize, f32); 4] {
        [
            (operator_param(1, OUTPUT_LEVEL), 0.0),
            (operator_param(6, OUTPUT_LEVEL), 99.0),
            (ALGORITHM, 31.0),
            (FEEDBACK, feedback),
        ]
    }

    #[test]
    fn a4_sounds_at_440_123_hz_at_the_three_rates() {
        for fs in RATES {
            let y = held(&[], &[69], 1.0, fs);
            let hz = period_frequency(&y[(0.2 * fs) as usize..], fs).unwrap();
            assert!((hz - 440.123).abs() < 0.005, "{fs} Hz: {hz} Hz");
        }
    }

    #[test]
    fn master_tune_moves_every_voice_75_cents_down_at_0() {
        let fs = 48000.0;
        let low = held(&[(MASTER_TUNE, 0.0)], &[69], 1.0, fs);
        let hz = period_frequency(&low[(0.2 * fs) as usize..], fs).unwrap();
        let cents = 1200.0 * (hz / 440.123).log2();
        assert!((cents + 75.0).abs() < 1.0, "{cents} cents");
    }

    #[test]
    fn the_read_at_44_1_and_48_khz_adds_at_most_1_db_of_off_harmonic_energy() {
        let c7 = 2093.0;
        for feedback in [0.0, 3.0, 5.0, 6.0, 7.0] {
            let params = feedback_alone(feedback);
            let stream = chip(&params, 96, 1 << 16);
            let at_chip = alias_db(&stream[1 << 15..], c7, FS_CHIP);
            for fs in [44100.0, 48000.0] {
                let y = held(&params, &[96], 1.5, fs);
                let read = alias_db(&y[y.len() - (1 << 15)..], c7, fs);
                assert!(
                    read - at_chip <= 1.0,
                    "FBL {feedback}, {fs} Hz: {read} against {at_chip}"
                );
            }
        }
    }

    #[test]
    fn osc_key_sync_starts_each_note_at_phase_0_and_off_lets_the_phases_run() {
        for (sync, alike) in [(1.0, true), (0.0, false)] {
            let mut atlante = module(&[(OSC_KEY_SYNC, sync)], 44100.0);
            let mut take = || {
                press(&mut atlante, 69);
                // 2048 samples a take: the envelopes' tick patterns at the same phase
                let y: Vec<f32> = (0..1024).map(|_| atlante.chip_sample()).collect();
                lift(&mut atlante, 69);
                for _ in 0..1024 {
                    atlante.chip_sample();
                }
                y
            };
            let first = take();
            assert_eq!(first == take(), alike, "OSC KEY SYNC {sync}");
        }
    }

    #[test]
    fn a_released_note_ends_at_exactly_0() {
        for fs in RATES {
            let len = fs as usize;
            let events = [(0, note(60, 100)), (len / 2, note_off(60))];
            let y = process(&mut module(&[], fs), len, BLOCK, &events);
            let end = silent_from(&y).expect("silent at the end");
            assert!(
                end < len / 2 + (0.01 * fs) as usize,
                "{fs} Hz: silent from {end}"
            );
        }
    }

    fn rms_db(y: &[f32]) -> f64 {
        let power = y.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / y.len() as f64;
        10.0 * power.log10()
    }

    #[test]
    fn key_velocity_7_lowers_velocity_64_by_15_8_db_against_127() {
        let fs = 48000.0;
        let level = |sensitivity: f32, velocity: u8| {
            let params = [(operator_param(1, KEY_VELOCITY), sensitivity)];
            let len = fs as usize / 2;
            let y = process(
                &mut module(&params, fs),
                len,
                BLOCK,
                &[(0, note(69, velocity))],
            );
            rms_db(&y[len / 2..])
        };
        // the bytes 4 (1 held at the floor) and 46: 42 steps of 1/16 octave
        let drop = level(7.0, 127) - level(7.0, 64);
        assert!((drop - 15.80).abs() < 0.1, "{drop} dB");
        assert!(
            (level(0.0, 127) - level(0.0, 64)).abs() < 1e-9,
            "sensitivity 0"
        );
    }

    #[test]
    fn a_released_note_sounds_on_by_r4() {
        let fs = 44100.0;
        let off = fs as usize / 2;
        let params = [(operator_param(1, R1 + 3), 50.0)];
        let events = [(0, note(60, 100)), (off, note_off(60))];
        let y = process(&mut module(&params, fs), 3 * fs as usize, BLOCK, &events);
        // R4 50 takes 1.25 s from full to the hold; the output is 0 from about 3583 on
        let end = (silent_from(&y).expect("silent at the end") - off) as f64 / fs;
        assert!(
            (1.0..1.25).contains(&end),
            "silent {end} s after the key off"
        );
    }

    /// A modulation vectors' case: the settings, the MIDI messages at their samples, and voice
    /// 0's six frequencies and attenuations (while it sounds) as runs.
    fn modulation_case(name: &str) {
        let text = atlante_vectors(name);
        let mut lines =
            (text.lines())
                .filter(|line| !line.starts_with('#'))
                .map(|line| -> Vec<i32> {
                    line.split_whitespace()
                        .map(|x| x.parse().unwrap())
                        .collect()
                });
        let mut line = || lines.next().unwrap();
        let [key, samples, off] = line()[..] else {
            panic!("{name}: the key line")
        };
        let pitch_eg = line();
        let lfo = line();
        let bend = line();
        let mut params: Vec<(usize, i32)> =
            (0..8).map(|i| (PITCH_EG_R1 + i, pitch_eg[i])).collect();
        let lfo_params = [
            LFO_SPEED,
            LFO_DELAY,
            LFO_PMD,
            LFO_AMD,
            LFO_KEY_SYNC,
            LFO_WAVE,
            LFO_PMS,
        ];
        params.extend(lfo_params.into_iter().zip(lfo));
        params.extend([(BEND_RANGE, bend[0]), (BEND_STEP, bend[1])]);
        for source in 0..4 {
            let settings = line();
            params.extend((0..4).map(|i| (SOURCES + 4 * source + i, settings[i])));
        }
        let fields = [OUTPUT_LEVEL, MODE, COARSE, FINE, DETUNE, AMS];
        for k in 1..=OPERATORS {
            let settings = line();
            params.push((operator_param(k, BREAKPOINT), 39));
            params.extend(
                fields
                    .map(|field| operator_param(k, field))
                    .into_iter()
                    .zip(settings),
            );
        }
        let count = line()[0];
        let messages: Vec<Vec<i32>> = (0..count).map(|_| line()).collect();
        let params: Vec<(usize, f32)> = params.into_iter().map(|(i, v)| (i, v as f32)).collect();
        let mut atlante = module(&params, 44100.0);
        press(&mut atlante, key as u8);
        let mut messages = messages.iter().peekable();
        let mut sample = 0;
        for run in lines {
            for _ in 0..run[12] {
                while let Some(m) = messages.next_if(|m| m[0] == sample) {
                    let bytes = [m[1], m[2], m[3]].map(|b| b as u8);
                    atlante.midi(Midi::decode(&bytes).unwrap());
                }
                if sample == off {
                    lift(&mut atlante, key as u8);
                }
                atlante.chip_sample();
                let (word, pitch) = (atlante.words[0], atlante.cpu.pitch);
                let f = atlante.controls.tunings.map(|tuning| tuning.f(word, pitch));
                assert_eq!(f[..], run[..6], "{name}, sample {sample}: F14");
                if atlante.slots[0].sounding {
                    let attenuation = &atlante.voices[0].attenuation;
                    assert_eq!(attenuation[..], run[6..12], "{name}, sample {sample}");
                }
                sample += 1;
            }
        }
        assert_eq!(sample, samples, "{name}");
        assert!(!atlante.slots[0].sounding, "{name}: released to the hold");
    }

    #[test]
    fn the_modulation_streams_equal_the_model_s_vectors() {
        let cases = [
            "mod-pitch-eg",
            "mod-pitch-eg-extremes",
            "mod-vibrato-delay-tremolo",
            "mod-saw-down-free",
            "mod-sample-and-hold",
            "mod-bend-range",
            "mod-bend-step",
            "mod-wheel-everywhere",
            "mod-aftertouch-eg-bias",
        ];
        for name in cases {
            modulation_case(name);
        }
    }

    #[test]
    fn a_bend_at_range_12_moves_a4_an_octave() {
        let fs = 48000.0;
        let len = fs as usize;
        let top = EventKind::Midi(Midi::PitchBend {
            channel: 0,
            value: 16383,
        });
        let events = [(0, note(69, 100)), (0, top)];
        let y = process(&mut module(&[(BEND_RANGE, 12.0)], fs), len, BLOCK, &events);
        let hz = period_frequency(&y[len / 2..], fs).unwrap();
        // 0x3FFF of 16384 an octave: 1023 or 1024 steps of F above A4, the increment's rounding
        let cents = 1200.0 * (hz / 440.123).log2();
        assert!((cents - 1200.0).abs() < 2.0, "{cents} cents");
    }

    #[test]
    fn voices_8_to_15_take_their_word_a_tick_after_voices_0_to_7() {
        let params = [(PITCH_EG_R1, 99.0), (PITCH_EG_L1, 99.0)];
        let mut atlante = module(&params, 44100.0);
        for key in 60..69 {
            press(&mut atlante, key);
        }
        let tune = atlante.controls.tune;
        let stepped = voice_word(key_word(68), PITCH_EG_REST + 255, tune);
        // the first tick falls on the first sample: every pitch EG steps, voices 0–7 written
        atlante.chip_sample();
        assert_eq!(
            atlante.words[0],
            voice_word(key_word(60), PITCH_EG_REST + 255, tune)
        );
        assert_eq!(
            atlante.words[8],
            voice_word(key_word(68), PITCH_EG_REST, tune)
        );
        for _ in 1..128 {
            atlante.chip_sample();
        }
        assert_eq!(
            atlante.words[8],
            voice_word(key_word(68), PITCH_EG_REST, tune)
        );
        atlante.chip_sample();
        assert_eq!(atlante.words[8], stepped, "the second tick, 128 samples on");
    }

    #[test]
    fn sixteen_voices_at_full_in_algorithm_32_at_feedback_7_stay_under_24_dbfs() {
        let mut params: Vec<(usize, f32)> = (1..=OPERATORS)
            .flat_map(|k| {
                let coarse = (operator_param(k, COARSE), k as f32);
                [(operator_param(k, OUTPUT_LEVEL), 99.0), coarse]
            })
            .collect();
        params.extend([(ALGORITHM, 31.0), (FEEDBACK, 7.0)]);
        let keys: Vec<u8> = (0..16).map(|i| 24 + 5 * i).collect();
        let y = held(&params, &keys, 1.0, 44100.0);
        let peak = y.iter().fold(0.0_f32, |peak, x| peak.max(x.abs()));
        assert!(peak.is_finite() && (peak < 15.85), "peak {peak}");
    }

    fn control(controller: u8, value: u8) -> EventKind {
        EventKind::Midi(Midi::Control {
            channel: 0,
            controller,
            value,
        })
    }

    #[test]
    fn the_sustain_pedal_holds_a_released_note_until_it_goes_up() {
        let fs = 48000.0;
        let len = fs as usize;
        let events = [
            (0, control(64, 127)),
            (0, note(60, 100)),
            (len / 4, note_off(60)),
            (len / 2, control(64, 0)),
        ];
        let y = process(&mut module(&[], fs), len, BLOCK, &events);
        let end = silent_from(&y).expect("silent at the end");
        assert!(
            (len / 2..len / 2 + (0.01 * fs) as usize).contains(&end),
            "silent from {end}"
        );
    }

    #[test]
    fn mono_by_cc_126_releases_every_held_note() {
        let fs = 48000.0;
        let len = fs as usize;
        let mut events: Vec<_> = [60, 64, 67].map(|key| (0, note(key, 100))).to_vec();
        events.push((len / 2, control(126, 0)));
        let y = process(&mut module(&[], fs), len, BLOCK, &events);
        let end = silent_from(&y).expect("silent at the end");
        assert!(
            (len / 2..len / 2 + (0.01 * fs) as usize).contains(&end),
            "silent from {end}"
        );
    }

    #[test]
    fn transpose_moves_the_key_and_the_note_off_matches_the_note_played() {
        let fs = 48000.0;
        let len = fs as usize;
        let events = [(0, note(69, 100)), (len / 2, note_off(69))];
        let y = process(&mut module(&[(TRANSPOSE, 36.0)], fs), len, BLOCK, &events);
        let hz = period_frequency(&y[len / 8..len / 2], fs).unwrap();
        assert!((hz - 880.246).abs() < 0.05, "{hz} Hz");
        assert!(silent_from(&y).unwrap() < len / 2 + (0.01 * fs) as usize);
    }

    #[test]
    fn portamento_glides_from_the_last_note_to_the_new_one() {
        let fs = 48000.0;
        let len = fs as usize;
        let at = |ms: usize| ms * len / 1000;
        let events = [
            (0, note(57, 100)),
            (at(100), note_off(57)),
            (at(200), note(81, 100)),
        ];
        let params = [(PORTAMENTO_TIME, 40.0)];
        let y = process(&mut module(&params, fs), len, BLOCK, &events);
        // +24 semitones at TIME 40 take 232 ms
        let gliding = period_frequency(&y[at(220)..at(260)], fs).unwrap();
        assert!(gliding < 800.0, "{gliding} Hz while gliding");
        let landed = period_frequency(&y[at(600)..], fs).unwrap();
        assert!((landed - 880.246).abs() < 0.05, "{landed} Hz");
    }

    /// `tools/atlante.py`'s `INIT_VOICE`, the firmware's VOICE INIT, in the dump's order.
    fn init_voice() -> Vec<f32> {
        let operator: [u8; OPERATOR_PARAMS] = [
            99, 99, 99, 99, 99, 99, 99, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 7,
        ];
        let mut voice = operator.repeat(OPERATORS);
        voice[operator_param(1, OUTPUT_LEVEL)] = 99;
        voice.extend([99; 4]);
        voice.extend([50; 4]);
        voice.extend([0, 0, 1, 35, 0, 0, 0, 1, 0, 3, 24]);
        voice.extend(b"INIT VOICE");
        voice.into_iter().map(f32::from).collect()
    }

    #[test]
    fn the_controls_are_the_dump_s_155_values_then_the_29_module_controls() {
        let params = ATLANTE.params;
        let ids: std::collections::HashSet<_> = params.iter().map(|desc| desc.id).collect();
        assert_eq!(ids.len(), PARAMS, "every control once");
        let module_ids: Vec<_> = params[MASTER_TUNE..].iter().map(|desc| desc.id).collect();
        assert_eq!(AtlanteState::default().module_controls(), module_ids);
        assert_eq!((MASTER_TUNE, module_ids.len()), (155, 29));
        // tools/atlante.py's FIELDS and MODULE_CONTROLS: (top, default) where the voice's
        // defaults are VOICE INIT's
        let operator = [
            99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 3, 3, 7, 3, 7, 99, 1, 31, 99, 14,
        ];
        let voice = [
            99, 99, 99, 99, 99, 99, 99, 99, 31, 7, 1, 99, 99, 99, 99, 1, 5, 7, 48,
        ];
        let mut tops = operator.repeat(OPERATORS);
        tops.extend(voice);
        tops.extend([127; 10]);
        let mut module = vec![
            (255, 128),
            (1, 0),
            (12, 2),
            (12, 0),
            (1, 0),
            (1, 0),
            (99, 0),
        ];
        module.extend([(99, 99), (1, 1), (1, 0), (1, 0)]);
        for _ in 0..3 {
            module.extend([(99, 0), (1, 0), (1, 0), (1, 0)]);
        }
        module.extend([(1, 1); OPERATORS]);
        tops.extend(module.iter().map(|&(top, _)| top));
        let mut defaults = init_voice();
        defaults.extend(module.iter().map(|&(_, default)| f32::from(default as u8)));
        for ((desc, top), default) in params.iter().zip(tops).zip(defaults) {
            let bottom = if desc.id.starts_with("name-") { 32 } else { 0 };
            let count = match desc.steps {
                Steps::Count(count) => usize::from(count),
                Steps::Labels(labels) => labels.len(),
                Steps::Continuous => 0,
            };
            assert_eq!(
                (desc.min, desc.max, count),
                (bottom as f32, top as f32, top - bottom + 1),
                "{}",
                desc.id,
            );
            assert_eq!(desc.default, default, "{}", desc.id);
            assert!(desc.smoothing_ms.is_none(), "{}", desc.id);
        }
    }

    #[test]
    fn a_lane_entry_or_a_learned_controller_sets_an_integer_step() {
        for desc in ATLANTE.params {
            for midi in 0..=127 {
                let value = desc.from_midi(midi);
                assert_eq!(value, value.round(), "{} at {midi}", desc.id);
            }
        }
    }

    #[test]
    fn the_panel_table_s_figures() {
        let cents = [0.0, 127.0, 128.0, 255.0].map(master_tune_cents);
        for (got, want) in cents.into_iter().zip([-75.0, -0.59, 0.0, 74.41]) {
            assert!((got - want).abs() < 0.01, "MASTER TUNE {got} cents");
        }
        let attenuation = |output_level| {
            let byte = LevelByte {
                output_level,
                ..LevelByte::default()
            };
            f64::from(16 * byte.byte(key_group(60), 100))
        };
        let db = [99, 90, 50, 20, 0]
            .map(|level| (attenuation(level) - attenuation(99)) * 6.0206 / 256.0);
        for (got, want) in db.into_iter().zip([0.0, 6.8, 36.9, 59.5, 90.3]) {
            assert!((got - want).abs() < 0.1, "OUTPUT LEVEL {got} dB");
        }
        let a4 = voice_word(key_word(69), PITCH_EG_REST, 0x100);
        let hz = [(0, 0), (1, 0), (2, 0), (31, 0), (1, 50), (1, 99)].map(|(coarse, fine)| {
            let tuning = Tuning {
                fixed: false,
                coarse,
                fine,
                detune: 7,
            };
            f64::from(ROMS.increment(tuning.f(a4, 0))) * FS_CHIP / f64::from(1 << 23)
        });
        let want = [220.06, 440.12, 880.25, 13640.44, 660.18, 875.38];
        for (got, want) in hz.into_iter().zip(want) {
            assert!((got - want).abs() < 0.01, "{got} Hz against {want} Hz");
        }
    }

    #[test]
    fn an_operator_switched_off_is_silent_from_the_next_key_on_not_the_held_note() {
        let samples = 4096;
        let on = chip(&[], 69, 2 * samples);
        let mut atlante = module(&[], 44100.0);
        press(&mut atlante, 69);
        let mut y: Vec<_> = (0..samples).map(|_| atlante.chip_sample()).collect();
        atlante.set_param(ON + OPERATORS - 1, 0.0);
        y.extend((0..samples).map(|_| atlante.chip_sample()));
        assert_eq!(y, on, "the held note sounds on");
        let off = chip(&[(ON + OPERATORS - 1, 0.0)], 69, samples);
        assert!(off.iter().all(|&x| x == 0.0), "operator 1 alone, off");
    }

    #[test]
    fn a_preset_load_puts_every_voice_at_the_hold_in_the_same_sample() {
        let mut atlante = module(&[], 44100.0);
        for key in 50..67 {
            press(&mut atlante, key);
            atlante.chip_sample();
        }
        let silence = atlante.edit(Box::new(Silence));
        assert!(
            silence.is_some_and(|edit| edit.is::<Silence>()),
            "goes back as garbage"
        );
        let free = |slot: &Slot<Key>| (!slot.sounding) && (!slot.held());
        assert!(atlante.slots.iter().all(free));
        assert_eq!(
            atlante.envelopes,
            [Envelopes::default(); VOICES],
            "at the hold"
        );
        let mut tail: Vec<_> = (0..4096).map(|_| atlante.chip_sample()).collect();
        assert!(
            silent_from(&tail).is_some_and(|end| end < 4096),
            "only the low pass's tail"
        );
        press(&mut atlante, 69);
        tail = (0..4096).map(|_| atlante.chip_sample()).collect();
        assert!(silent_from(&tail).is_none(), "a key on sounds again");
    }

    /// The base the edit rule's test changes one control of: voices in every stage of a slow
    /// envelope and pitch envelope, one released, the last gliding, every operator a carrier with
    /// AMS, the LFO in its delay, every controller at work, a bend held.
    fn edit_rule_base() -> Atlante {
        let mut params = vec![
            (ALGORITHM, 31.0),
            (FEEDBACK, 4.0),
            (LFO_PMD, 50.0),
            (LFO_AMD, 50.0),
            (LFO_SPEED, 70.0),
            (LFO_DELAY, 5.0),
            (PORTAMENTO_TIME, 60.0),
        ];
        for k in 1..=OPERATORS {
            let field = |field: usize, value: f32| (operator_param(k, field), value);
            params.extend([
                field(OUTPUT_LEVEL, 90.0),
                field(AMS, 1.0),
                field(COARSE, k as f32),
                field(RATE_SCALING, 3.0),
                field(L1 + 1, 80.0),
                field(L1 + 2, 60.0),
            ]);
            params.extend((R1..R1 + 4).map(|stage| field(stage, 60.0)));
        }
        for stage in 0..4 {
            params.push((PITCH_EG_R1 + stage, [85.0, 80.0, 50.0, 60.0][stage]));
            params.push((PITCH_EG_L1 + stage, [60.0, 40.0, 55.0, 45.0][stage]));
        }
        for source in 0..4 {
            params.push((SOURCES + 4 * source, 50.0));
        }
        // the wheel on PITCH already; the foot on PITCH, breath on EG BIAS, aftertouch on AMP
        params.extend(
            [(1, 1), (2, 3), (3, 2)].map(|(source, switch)| (SOURCES + 4 * source + switch, 1.0)),
        );
        let mut atlante = module(&params, 44100.0);
        for controller in [1, 4, 2] {
            atlante.midi(Midi::Control {
                channel: 0,
                controller,
                value: 100,
            });
        }
        atlante.midi(Midi::ChannelPressure {
            channel: 0,
            pressure: 100,
        });
        atlante.midi(Midi::PitchBend {
            channel: 0,
            value: 12000,
        });
        for (key, samples) in [(84, 20000), (72, 12000), (79, 3000), (91, 600)] {
            press(&mut atlante, key);
            for _ in 0..samples {
                atlante.chip_sample();
            }
        }
        lift(&mut atlante, 84);
        press(&mut atlante, 88);
        for _ in 0..30 {
            atlante.chip_sample();
        }
        atlante
    }

    #[test]
    fn an_edit_sounds_at_once_or_from_the_next_key_on_bend_or_never_by_the_panel_table() {
        // the operator level byte's controls
        let mut later: Vec<usize> = (1..=OPERATORS)
            .flat_map(|k| {
                [
                    OUTPUT_LEVEL,
                    BREAKPOINT,
                    LEFT_DEPTH,
                    RIGHT_DEPTH,
                    LEFT_CURVE,
                    RIGHT_CURVE,
                    KEY_VELOCITY,
                ]
                .map(|field| operator_param(k, field))
            })
            .collect();
        later.extend([OSC_KEY_SYNC, LFO_KEY_SYNC, TRANSPOSE, BEND_RANGE, BEND_STEP]);
        later.extend(
            [PORTAMENTO_MODE]
                .into_iter()
                .chain(NAME..NAME + 10)
                .chain(ON..PARAMS),
        );
        let samples = 4096;
        let mut base = edit_rule_base();
        let unchanged: Vec<_> = (0..samples).map(|_| base.chip_sample()).collect();
        for (index, desc) in ATLANTE.params.iter().enumerate() {
            let mut atlante = edit_rule_base();
            let value = atlante.params[index];
            // the end farther away: a stage's target crossed turns its direction
            let other = if value - desc.min > desc.max - value {
                desc.min
            } else {
                desc.max
            };
            atlante.set_param(index, other);
            let y: Vec<_> = (0..samples).map(|_| atlante.chip_sample()).collect();
            // no key on and no bend in the window
            if later.contains(&index) {
                assert!(y == unchanged, "{} waits", desc.id);
            } else {
                assert!(y != unchanged, "{} sounds at once", desc.id);
            }
        }
    }

    /// Every control at its top or bottom on a tick: each flips every 1, 2, 4 or 8 ticks, so
    /// the controls meet in many combinations.
    fn at_top(tick: usize, index: usize) -> bool {
        ((tick >> (index % 4)) + index) % 2 == 1
    }

    #[test]
    fn every_control_jumping_end_to_end_each_tick_with_16_voices_held_stays_finite_under_24_dbfs() {
        let mut atlante = module(&[], 44100.0);
        let keys: Vec<u8> = (0..16).map(|i| 24 + 5 * i).collect();
        for &key in &keys {
            press(&mut atlante, key);
        }
        for controller in [1, 4, 2] {
            atlante.midi(Midi::Control {
                channel: 0,
                controller,
                value: 127,
            });
        }
        atlante.midi(Midi::ChannelPressure {
            channel: 0,
            pressure: 127,
        });
        // POLY MONO stays POLY: a mode change releases every voice; the name does not sound
        let jumping: Vec<usize> = (0..PARAMS)
            .filter(|&index| (index != POLY_MONO) && !(NAME..NAME + 10).contains(&index))
            .collect();
        let mut timer = Timer::default();
        let mut tick = 0;
        let mut peak = 0.0_f32;
        for _ in 0..FS_CHIP as usize {
            if timer.sample() {
                for &index in &jumping {
                    let desc = &ATLANTE.params[index];
                    let end = if at_top(tick, index) {
                        desc.max
                    } else {
                        desc.min
                    };
                    atlante.set_param(index, end);
                }
                atlante.midi(Midi::PitchBend {
                    channel: 0,
                    value: if tick % 2 == 0 { 16383 } else { 0 },
                });
                // a key played again takes the key on's controls
                let key = keys[tick % keys.len()];
                lift(&mut atlante, key);
                press(&mut atlante, key);
                tick += 1;
            }
            peak = peak.max(atlante.chip_sample().abs());
        }
        assert!(peak.is_finite() && (peak < 15.85), "peak {peak}");
    }
}
