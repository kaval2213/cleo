//! Atlante: a 16-voice FM synthesizer whose voice is a bit-level model of an operator chip
//! (`atlante_ops`): each voice's stream at the chip's 49096 Hz, the voices summed after their
//! DACs, the output's two-pole low pass at 16 kHz, read at the device's rate.

use crate::atlante_ops::{
    DAC_FULL, FS_CHIP, LARGEST_ENVELOPE, OPERATORS, PITCH_EG_REST, ROMS, Tuning, Voice, dac,
    voice_word,
};
use crate::note_block::{NotePattern, NotePlayer, Play, Slot, Turn, VoicePolicy};
use crate::{PATTERNS, Pattern, State};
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

/// Each operator's controls, operator 6 first as the voice's data holds them, then the voice's.
macro_rules! params {
    ($($k:literal),*) => {
        [
            $(
                integer(
                    concat!("op", $k, "-output-level"),
                    concat!("atlante-op", $k, "-output-level"),
                    99,
                    if $k == 1 { 99.0 } else { 0.0 },
                ),
                ParamDesc {
                    steps: Steps::Labels(&["atlante-ratio", "atlante-fixed"]),
                    ..integer(
                        concat!("op", $k, "-mode"),
                        concat!("atlante-op", $k, "-mode"),
                        1,
                        0.0,
                    )
                },
                integer(
                    concat!("op", $k, "-coarse"),
                    concat!("atlante-op", $k, "-coarse"),
                    31,
                    1.0,
                ),
                integer(
                    concat!("op", $k, "-fine"),
                    concat!("atlante-op", $k, "-fine"),
                    99,
                    0.0,
                ),
                ParamDesc {
                    shown: Some(|p| p - 7.0),
                    ..integer(
                        concat!("op", $k, "-detune"),
                        concat!("atlante-op", $k, "-detune"),
                        14,
                        7.0,
                    )
                },
            )*
            ParamDesc {
                shown: Some(|p| p + 1.0),
                ..integer("algorithm", "atlante-algorithm", 31, 0.0)
            },
            integer("feedback", "atlante-feedback", 7, 0.0),
            integer("osc-key-sync", "atlante-osc-key-sync", 1, 1.0),
            ParamDesc {
                unit: Some(Unit::Cents),
                shown: Some(master_tune_cents),
                ..integer("master-tune", "atlante-master-tune", 255, 128.0)
            },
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

const OPERATOR_PARAMS: usize = 5;
const OUTPUT_LEVEL: usize = 0;
const MODE: usize = 1;
const COARSE: usize = 2;
const FINE: usize = 3;
const DETUNE: usize = 4;
const ALGORITHM: usize = OPERATORS * OPERATOR_PARAMS;
const FEEDBACK: usize = ALGORITHM + 1;
const OSC_KEY_SYNC: usize = ALGORITHM + 2;
const MASTER_TUNE: usize = ALGORITHM + 3;
const PARAMS: usize = ALGORITHM + 4;

/// Operator `k`'s control `field`.
const fn operator_param(k: usize, field: usize) -> usize {
    (OPERATORS - k) * OPERATOR_PARAMS + field
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AtlanteState {
    #[serde(skip)]
    params: [f32; PARAMS],
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for AtlanteState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| ATLANTE.params[i].default),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for AtlanteState {
    fn module_type(&self) -> &'static ModuleType {
        &ATLANTE
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Atlante::new(self, setup))
    }

    fn module_controls(&self) -> &'static [&'static str] {
        &["master-tune"]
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

const VOICES: usize = 16;
const LOWPASS_HZ: f64 = 16000.0;
/// The low pass's states are written as 0 below this while no voice sounds.
const SETTLED: f64 = 1.0 / 16_777_216.0;
/// A level's attenuation below 20, in 1/32 octave: a curve of 20 points (99 − v from 20 on).
const LOW_LEVELS: [i32; 20] = [
    127, 122, 118, 114, 110, 107, 104, 102, 100, 98, 96, 94, 92, 90, 88, 86, 85, 84, 82, 81,
];

/// The attenuation OUTPUT LEVEL gives at velocity sensitivity 0 and the envelope at its full
/// level: the level's 1/32 octaves doubled into the operator byte's 1/16, 16 envelope steps a
/// byte step counted from 1, so 99 is 256.
// shortcut: the envelope stays at its full level and no velocity or keyboard scaling applies;
// the envelope generator replaces this.
fn fixed_attenuation(output_level: i32) -> i32 {
    let level = match output_level {
        0..20 => LOW_LEVELS[output_level as usize],
        _ => 99 - output_level,
    };
    16 * ((15 + 2 * level).clamp(4, 255) + 1)
}

/// The controls as the chip takes them.
struct Controls {
    tunings: [Tuning; OPERATORS],
    attenuation: [i32; OPERATORS],
    /// MASTER TUNE's offset of the voice word.
    tune: i32,
    algorithm: usize,
    feedback: u32,
    sync: bool,
}

impl Controls {
    fn new(params: &[f32; PARAMS]) -> Self {
        let param = |index: usize| params[index].round() as i32;
        let tunings = std::array::from_fn(|i| Tuning {
            fixed: param(operator_param(i + 1, MODE)) == 1,
            coarse: param(operator_param(i + 1, COARSE)),
            fine: param(operator_param(i + 1, FINE)),
            detune: param(operator_param(i + 1, DETUNE)),
        });
        let attenuation = std::array::from_fn(|i| {
            fixed_attenuation(param(operator_param(i + 1, OUTPUT_LEVEL))).min(LARGEST_ENVELOPE)
        });
        Self {
            tunings,
            attenuation,
            tune: param(MASTER_TUNE) << 1,
            algorithm: param(ALGORITHM) as usize,
            feedback: param(FEEDBACK) as u32,
            sync: param(OSC_KEY_SYNC) == 1,
        }
    }

    /// Sets the voice's words for `key`.
    fn set(&self, voice: &mut Voice, key: u8) {
        let word = voice_word(key, PITCH_EG_REST, self.tune);
        voice.set_f(self.tunings.map(|tuning| tuning.f(word)));
        voice.attenuation = self.attenuation;
    }
}

struct Atlante {
    patterns: Vec<NotePattern>,
    player: NotePlayer,
    params: [f32; PARAMS],
    controls: Controls,
    policy: VoicePolicy,
    slots: [Slot<u8>; VOICES],
    voices: [Voice; VOICES],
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
            params: state.params,
            controls: Controls::new(&state.params),
            policy: VoicePolicy::new(FS_CHIP),
            slots: std::array::from_fn(|_| Slot::new(69)),
            voices: std::array::from_fn(|_| Voice::default()),
            lowpass: Svf::new(Response::LowPass, LOWPASS_HZ, FRAC_1_SQRT_2, FS_CHIP),
            kernel,
            chip: Vec::with_capacity(chip_frames),
            position: 0,
            increment: fixed_point(ratio),
        };
        atlante.retune();
        atlante
    }

    /// Every voice's words from the controls and its key.
    fn retune(&mut self) {
        for (slot, voice) in self.slots.iter().zip(&mut self.voices) {
            self.controls.set(voice, slot.note);
        }
    }

    /// One sample of the chip's stream: the voices' DAC outputs summed, through the low pass.
    fn chip_sample(&mut self) -> f32 {
        let roms = &*ROMS;
        let c = &self.controls;
        let algorithm = &roms.algorithms[c.algorithm];
        let mut sum = 0.0;
        for (slot, voice) in self.slots.iter_mut().zip(&mut self.voices) {
            let share = match self.policy.tick(slot) {
                Turn::Start => {
                    c.set(voice, slot.note);
                    voice.start(c.sync);
                    1.0
                }
                Turn::Sound(share) => share,
            };
            // shortcut: a voice ends at its key off; the envelope generator's release replaces
            // this.
            if !slot.gate {
                slot.sounding = false;
            }
            if !slot.sounding {
                voice.advance();
                continue;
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
        self.retune();
    }

    fn end_all(&mut self) {
        self.player.end_all(&mut |_| {});
        VoicePolicy::release_all(&mut self.slots);
    }
}

/// A pattern's or a MIDI note on the voices.
// shortcut: velocity is not heard yet; the operators' key velocity sensitivity hears it.
fn play(policy: &mut VoicePolicy, slots: &mut [Slot<u8>], play: Play) {
    match play {
        Play::On { key, .. } => policy.note_on(slots, key),
        Play::Off { key } => VoicePolicy::release(slots, |&note| note == key),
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
    use crate::test_events::{BLOCK, note, note_off, process};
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

    /// The chip's stream (through the low pass) with `key` held from the start.
    fn chip(params: &[(usize, f32)], key: u8, samples: usize) -> Vec<f32> {
        let mut atlante = module(params, 44100.0);
        atlante.policy.note_on(&mut atlante.slots, key);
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
                atlante.policy.note_on(&mut atlante.slots, 69);
                let y: Vec<f32> = (0..999).map(|_| atlante.chip_sample()).collect();
                VoicePolicy::release_all(&mut atlante.slots);
                for _ in 0..1000 {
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
}
