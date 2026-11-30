//! Two small modules whose output shows what reached them: an instrument sounding a constant
//! level while a note is held, and an effect passing its input through.

use crate::{Line, LineState, PATTERNS, Pattern, PatternHits, PatternNote, PatternNotes, State};
use cleo_module::{
    Block, EventKind, FactoryPreset, Kind, Midi, Module, ModuleType, ParamDesc, SampleData,
    Samples, Setup, Steps,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::any::Any;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

const LEVEL: ParamDesc = ParamDesc {
    id: "level",
    name: "probe-level",
    min: 0.0,
    max: 1.0,
    default: 0.5,
    steps: Steps::Count(128),
    unit: None,
    smoothing_ms: None,
    automated: true,
};

/// Does nothing: a few labelled positions for the widgets' tests.
const SHAPE: ParamDesc = ParamDesc {
    id: "shape",
    name: "probe-shape",
    min: 0.0,
    max: 2.0,
    default: 0.0,
    steps: Steps::Labels(&["probe-shape-sine", "probe-shape-square", "probe-shape-saw"]),
    unit: None,
    smoothing_ms: None,
    automated: false,
};

pub(crate) static PROBE: ModuleType = ModuleType {
    id: "probe",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[LEVEL, SHAPE],
    indicators: &[],
    uses_patterns: true,
    sequences: true,
    presets: &[
        FactoryPreset {
            group: "Levels",
            name: "Quiet",
            values: &[("level", 0.25)],
        },
        FactoryPreset {
            group: "Levels",
            name: "Loud saw",
            values: &[("level", 1.0), ("shape", 2.0)],
        },
    ],
};

pub(crate) static PROBE_EFFECT: ModuleType = ModuleType {
    id: "probe-effect",
    kind: Kind::Effect,
    inputs: 2,
    params: &[LEVEL],
    indicators: &[],
    uses_patterns: false,
    sequences: false,
    presets: &[],
};

pub const STEPS: usize = 16;
/// A step's note velocity, which the pattern does not store.
const VELOCITY: u8 = 100;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbeState {
    #[serde(skip)]
    params: [f32; 2],
    /// A value or none a step, for the clipboard's and undo's tests.
    #[serde(with = "patterns")]
    pub patterns: Vec<[Option<u8>; STEPS]>,
    pub sample: Option<u32>,
    lines: [LineState; LINES.len()],
}

impl Default for ProbeState {
    fn default() -> Self {
        Self {
            params: [LEVEL.default, SHAPE.default],
            patterns: vec![[None; STEPS]; usize::from(PATTERNS)],
            sample: None,
            lines: [LineState::Normal; LINES.len()],
        }
    }
}

/// A step's value is a note's key, one step long.
impl PatternNotes for [Option<u8>; STEPS] {
    fn notes(&self) -> Vec<PatternNote> {
        (self.iter().enumerate())
            .filter_map(|(step, key)| {
                key.map(|key| PatternNote {
                    step: step as u16,
                    key,
                    length: 1,
                    velocity: VELOCITY,
                    flags: 0,
                })
            })
            .collect()
    }

    fn steps(&self) -> u16 {
        STEPS as u16
    }

    fn keys(&self) -> RangeInclusive<u8> {
        0..=127
    }

    /// A step holds one key; the note's length and velocity are dropped.
    fn add(&mut self, note: PatternNote) {
        if let Some(step) = self.get_mut(usize::from(note.step)) {
            *step = Some(note.key);
        }
    }

    fn move_note(&mut self, from: (u16, u8), (step, key): (u16, u8)) {
        if self.get(usize::from(from.0)) == Some(&Some(from.1)) {
            self.delete(from);
            self.add(PatternNote {
                step,
                key,
                length: 1,
                velocity: VELOCITY,
                flags: 0,
            });
        }
    }

    /// Every note is one step long.
    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, _at: (u16, u8), _velocity: u8) {}

    fn delete(&mut self, (step, key): (u16, u8)) {
        if let Some(held) = self.get_mut(usize::from(step))
            && *held == Some(key)
        {
            *held = None;
        }
    }
}

/// Probe's drum lines, for the drum grid's tests.
const LINES: &[Line] = &[
    Line {
        name: "Kick",
        key: 36,
    },
    Line {
        name: "Snare",
        key: 38,
    },
    Line {
        name: "Hat",
        key: 42,
    },
];

/// A step holds one line's key; a hit's level is dropped, so a hit reads as level 4.
impl PatternHits for [Option<u8>; STEPS] {
    fn lines(&self) -> &'static [Line] {
        LINES
    }

    fn steps(&self) -> u16 {
        STEPS as u16
    }

    fn level(&self, step: u16, line: usize) -> u8 {
        if self[usize::from(step)] == Some(LINES[line].key) {
            4
        } else {
            0
        }
    }

    fn set_level(&mut self, step: u16, line: usize, level: u8) {
        let key = LINES[line].key;
        let held = &mut self[usize::from(step)];
        if level > 0 {
            *held = Some(key);
        } else if *held == Some(key) {
            *held = None;
        }
    }
}

/// A pattern module's patterns in a file: every one but the empty ones, by its index.
// shortcut: here while the probe is the only pattern module; the first real one moves it to the
// crate's root, which without the test module has no user of it.
mod patterns {
    use super::{BTreeMap, Deserialize, Deserializer, PATTERNS, Serialize, Serializer};

    pub fn serialize<S: Serializer, P: Serialize + Default + PartialEq>(
        patterns: &[P],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let empty = P::default();
        serializer
            .collect_map((patterns.iter().enumerate()).filter(|(_, pattern)| **pattern != empty))
    }

    /// An index past the module's patterns is ignored.
    pub fn deserialize<'de, D: Deserializer<'de>, P: Deserialize<'de> + Default + Clone>(
        deserializer: D,
    ) -> Result<Vec<P>, D::Error> {
        let mut patterns = vec![P::default(); usize::from(PATTERNS)];
        for (index, pattern) in BTreeMap::<usize, P>::deserialize(deserializer)? {
            if let Some(slot) = patterns.get_mut(index) {
                *slot = pattern;
            }
        }
        Ok(patterns)
    }
}

/// Not empty, so that reset differs from clear: the first step holds the pattern's index.
fn factory_pattern(index: u8) -> [Option<u8>; STEPS] {
    let mut steps = [None; STEPS];
    steps[0] = Some(index);
    steps
}

impl State for ProbeState {
    fn module_type(&self) -> &'static ModuleType {
        &PROBE
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(Probe {
            level: self.params[0],
            effect: false,
            held: 0,
            velocity: 0,
            sample: setup.samples.first().cloned(),
        })
    }

    fn sample_ids(&self) -> Vec<u32> {
        self.sample.into_iter().collect()
    }

    fn drop_sample(&mut self, id: u32) -> Option<Box<dyn Any + Send>> {
        if self.sample != Some(id) {
            return None;
        }
        self.sample = None;
        Some(Box::new(SampleEdit(None)))
    }

    fn sample_loaded(&self, id: u32, data: Arc<SampleData>) -> Option<Box<dyn Any + Send>> {
        (self.sample == Some(id)).then(|| Box::new(SampleEdit(Some(data))) as Box<dyn Any + Send>)
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Probe(self.patterns[usize::from(index)]))
    }

    fn factory_pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Probe(factory_pattern(index)))
    }

    fn line_states(&self) -> &[LineState] {
        &self.lines
    }

    /// The probe plays no pattern, so the states reach its module unread.
    fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        self.lines.copy_from_slice(states);
        Box::new(self.lines)
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Probe(steps) = pattern;
        self.patterns[usize::from(index)] = steps;
        Box::new((index, steps))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbeEffectState {
    #[serde(skip)]
    params: [f32; 1],
}

impl Default for ProbeEffectState {
    fn default() -> Self {
        Self {
            params: [LEVEL.default],
        }
    }
}

impl State for ProbeEffectState {
    fn module_type(&self) -> &'static ModuleType {
        &PROBE_EFFECT
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, _setup: &Setup) -> Box<dyn Module> {
        Box::new(Probe {
            level: self.params[0],
            effect: true,
            held: 0,
            velocity: 0,
            sample: None,
        })
    }
}

/// The probe's sample edit: the new sample in, the old one back out in the same box.
struct SampleEdit(Option<Arc<SampleData>>);

/// The instrument plays `level × velocity / 127` while any key is held, or with a sample
/// `level ×` the sample's first value; the effect its input times `level`.
struct Probe {
    level: f32,
    effect: bool,
    /// One bit a key, on any channel.
    held: u128,
    /// The last note on's.
    velocity: u8,
    sample: Option<Arc<SampleData>>,
}

fn first_value(sample: &SampleData) -> Option<f32> {
    match sample.samples() {
        Samples::I16 { channels, scale } => Some(f32::from(*channels.first()?.first()?) * scale),
        Samples::F32(channels) => channels.first()?.first().copied(),
    }
}

impl Probe {
    fn render(&self, block: &mut Block<'_>, frames: std::ops::Range<usize>) {
        for channel in 0..2 {
            let output = &mut block.outputs[channel][frames.clone()];
            if self.effect {
                let input = &block.inputs[channel][frames.clone()];
                for (out, &x) in output.iter_mut().zip(input) {
                    *out = self.level * x;
                }
            } else {
                let level = if self.held == 0 {
                    0.0
                } else {
                    let source = (self.sample.as_deref().and_then(first_value))
                        .unwrap_or(f32::from(self.velocity) / 127.0);
                    self.level * source
                };
                output.fill(level);
            }
        }
    }
}

impl Module for Probe {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.render(block, start..event.frame);
            start = event.frame;
            match event.kind {
                EventKind::Param { index: 0, value } => self.level = value,
                EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => {
                    self.held |= 1 << key;
                    self.velocity = velocity;
                }
                EventKind::Midi(Midi::NoteOff { key, .. }) => self.held &= !(1 << key),
                EventKind::Stop => self.stop(),
                _ => {}
            }
        }
        self.render(block, start..block.frames());
    }

    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some(SampleEdit(sample)) = edit.downcast_mut() {
            std::mem::swap(sample, &mut self.sample);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.held = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_module::{Event, Transport};

    fn note(frame: usize, on: bool) -> Event {
        let (channel, key, velocity) = (0, 60, 127);
        let midi = if on {
            Midi::NoteOn {
                channel,
                key,
                velocity,
            }
        } else {
            Midi::NoteOff {
                channel,
                key,
                velocity,
            }
        };
        Event {
            frame,
            kind: EventKind::Midi(midi),
        }
    }

    #[test]
    fn probe_sounds_its_level_while_a_note_is_held() {
        let setup = Setup {
            fs: 48000.0,
            max_block: 16,
            samples: Vec::new(),
        };
        let mut module = ProbeState::default().build(&setup);
        let mut events = [note(4, true), note(10, false)];
        let (mut left, mut right) = ([1.0; 16], [1.0; 16]);
        module.process(&mut Block::new(
            &[],
            [&mut left, &mut right],
            Transport::default(),
            &mut events,
            &mut [None],
            &mut [],
        ));
        let mut expected = [0.0; 16];
        expected[4..10].fill(LEVEL.default);
        assert_eq!(left, expected);
        assert_eq!(right, expected);
    }
}
