//! Two small modules whose output shows what reached them: an instrument sounding a constant
//! level while a note is held, and an effect passing its input through.

use crate::{PATTERNS, Pattern, State};
use cleo_module::{Block, EventKind, Kind, Midi, Module, ModuleType, ParamDesc, Setup, Steps};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::any::Any;
use std::collections::BTreeMap;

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

pub(crate) static PROBE: ModuleType = ModuleType {
    id: "probe",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[LEVEL],
    indicators: &[],
    uses_patterns: true,
};

pub(crate) static PROBE_EFFECT: ModuleType = ModuleType {
    id: "probe-effect",
    kind: Kind::Effect,
    inputs: 2,
    params: &[LEVEL],
    indicators: &[],
    uses_patterns: false,
};

pub const STEPS: usize = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbeState {
    #[serde(skip)]
    params: [f32; 1],
    /// A value or none a step, for the clipboard's and undo's tests.
    #[serde(with = "patterns")]
    pub patterns: Vec<[Option<u8>; STEPS]>,
    pub sample: Option<u32>,
}

impl Default for ProbeState {
    fn default() -> Self {
        Self {
            params: [LEVEL.default],
            patterns: vec![[None; STEPS]; usize::from(PATTERNS)],
            sample: None,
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

    fn build(&self, _setup: &Setup) -> Box<dyn Module> {
        Box::new(Probe {
            level: self.params[0],
            effect: false,
            held: 0,
            velocity: 0,
        })
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Probe(self.patterns[usize::from(index)]))
    }

    fn factory_pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Probe(factory_pattern(index)))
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
        })
    }
}

/// The instrument plays `level × velocity / 127` while any key is held, the effect its input
/// times `level`.
struct Probe {
    level: f32,
    effect: bool,
    /// One bit a key, on any channel.
    held: u128,
    /// The last note on's.
    velocity: u8,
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
                    self.level * f32::from(self.velocity) / 127.0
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

    fn edit(&mut self, edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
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
