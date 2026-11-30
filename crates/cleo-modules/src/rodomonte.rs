//! Rodomonte: a monophonic bass line synthesizer, one band-limited oscillator through an
//! amplitude envelope and a resonant low-pass whose cutoff a second envelope moves.

use crate::{Lane, PATTERNS, Pattern, PatternNote, PatternNotes, State};
use cleo_module::{Block, Kind, Module, ModuleType, ParamDesc, Setup, Steps};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::ops::RangeInclusive;

/// A knob of positions 0–127, which the module maps by its curve.
const fn position(id: &'static str, name: &'static str, default: f32) -> ParamDesc {
    ParamDesc {
        id,
        name,
        min: 0.0,
        max: 127.0,
        default,
        steps: Steps::Count(128),
        unit: None,
        smoothing_ms: None,
        automated: true,
    }
}

const WAVE: ParamDesc = ParamDesc {
    id: "wave",
    name: "rodomonte-wave",
    min: 0.0,
    max: 1.0,
    default: 0.0,
    steps: Steps::Labels(&["rodomonte-wave-saw", "rodomonte-wave-pulse"]),
    unit: None,
    smoothing_ms: None,
    automated: true,
};

pub(crate) static RODOMONTE: ModuleType = ModuleType {
    id: "rodomonte",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        WAVE,
        position("width", "rodomonte-width", 0.0),
        position("attack", "rodomonte-attack", 0.0),
        position("decay", "rodomonte-decay", 64.0),
        position("cutoff", "rodomonte-cutoff", 48.0),
        position("resonance", "rodomonte-resonance", 64.0),
        position("amount", "rodomonte-amount", 64.0),
        position("mod-attack", "rodomonte-mod-attack", 0.0),
        position("mod-decay", "rodomonte-mod-decay", 64.0),
    ],
    indicators: &[],
    uses_patterns: true,
    sequences: true,
    presets: &[],
};

pub const STEPS: usize = 16;
/// A pattern's notes span three octaves from its lowest.
const NOTES: u8 = 36;
const OCTAVES: u8 = 3;
const LEVELS: u8 = 4;

/// A step's note: semitones above the pattern's lowest key, its level 1–4, and whether it
/// glides from the note before it with the gate held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub note: u8,
    pub level: u8,
    pub slide: bool,
}

/// The edge rule: a value out of range read from a file is clamped where it is used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RodomontePattern {
    pub steps: [Option<Step>; STEPS],
    /// 0–3; 1 plays a step's note 0 at key 24.
    pub octave: u8,
}

impl Default for RodomontePattern {
    fn default() -> Self {
        Self {
            steps: [None; STEPS],
            octave: 1,
        }
    }
}

/// A level's velocity, its share of 127.
fn velocity(level: u8) -> u8 {
    (127.0 * f32::from(level.clamp(1, LEVELS)) / f32::from(LEVELS)).round() as u8
}

/// The level nearest the velocity's share of 127.
fn level(velocity: u8) -> u8 {
    ((f32::from(velocity) * f32::from(LEVELS) / 127.0).round() as u8).clamp(1, LEVELS)
}

impl RodomontePattern {
    fn lowest(&self) -> u8 {
        12 + 12 * self.octave.min(OCTAVES)
    }

    fn step_mut(&mut self, (step, key): (u16, u8)) -> Option<&mut Step> {
        let lowest = self.lowest();
        (self.steps.get_mut(usize::from(step))?.as_mut())
            .filter(|held| lowest + held.note.min(NOTES) == key)
    }
}

/// A note is one step long; a step holds one note.
impl PatternNotes for RodomontePattern {
    fn notes(&self) -> Vec<PatternNote> {
        let lowest = self.lowest();
        (self.steps.iter().enumerate())
            .filter_map(|(step, held)| {
                held.map(|held| PatternNote {
                    step: step as u16,
                    key: lowest + held.note.min(NOTES),
                    length: 1,
                    velocity: velocity(held.level),
                    flags: if held.slide { PatternNote::SLIDE } else { 0 },
                })
            })
            .collect()
    }

    fn steps(&self) -> u16 {
        STEPS as u16
    }

    fn keys(&self) -> RangeInclusive<u8> {
        let lowest = self.lowest();
        lowest..=lowest + NOTES
    }

    fn slides(&self) -> bool {
        true
    }

    fn set_slide(&mut self, at: (u16, u8), on: bool) {
        if let Some(held) = self.step_mut(at) {
            held.slide = on;
        }
    }

    fn lanes(&self) -> &'static [Lane] {
        &[Lane::VELOCITY]
    }

    fn value(&self, at: (u16, u8), _lane: usize) -> u8 {
        (self.notes().into_iter())
            .find(|note| (note.step, note.key) == at)
            .map_or(0, |note| note.velocity)
    }

    fn set_value(&mut self, at: (u16, u8), _lane: usize, value: u8) {
        self.set_velocity(at, value);
    }

    /// The note's length is dropped, its velocity rounded to a level.
    fn add(&mut self, note: PatternNote) {
        let keys = self.keys();
        if let Some(step) = self.steps.get_mut(usize::from(note.step))
            && keys.contains(&note.key)
        {
            *step = Some(Step {
                note: note.key - keys.start(),
                level: level(note.velocity),
                slide: (note.flags & PatternNote::SLIDE) != 0,
            });
        }
    }

    fn move_note(&mut self, from: (u16, u8), to: (u16, u8)) {
        let Some(held) = self.step_mut(from).copied() else {
            return;
        };
        self.delete(from);
        self.add(PatternNote {
            step: to.0,
            key: to.1,
            length: 1,
            velocity: velocity(held.level),
            flags: if held.slide { PatternNote::SLIDE } else { 0 },
        });
    }

    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
        if let Some(held) = self.step_mut(at) {
            held.level = level(velocity);
        }
    }

    fn delete(&mut self, at: (u16, u8)) {
        if self.step_mut(at).is_some() {
            self.steps[usize::from(at.0)] = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RodomonteState {
    #[serde(skip)]
    params: [f32; 9],
    #[serde(with = "crate::patterns")]
    patterns: Vec<RodomontePattern>,
}

impl Default for RodomonteState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| RODOMONTE.params[i].default),
            patterns: vec![RodomontePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for RodomonteState {
    fn module_type(&self) -> &'static ModuleType {
        &RODOMONTE
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, _setup: &Setup) -> Box<dyn Module> {
        Box::new(Rodomonte)
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Rodomonte(
            self.patterns[usize::from(index)].clone(),
        ))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Rodomonte(RodomontePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let pattern = match pattern {
            Pattern::Rodomonte(pattern) => pattern,
            #[cfg(any(test, feature = "test-module"))]
            Pattern::Probe(_) => unreachable!("ModuleState::set_pattern checks the type"),
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

// shortcut: sounds nothing until its DSP lands (the next step of the port).
struct Rodomonte;

impl Module for Rodomonte {
    fn process(&mut self, block: &mut Block<'_>) {
        for output in &mut block.outputs {
            output.fill(0.0);
        }
    }

    fn edit(&mut self, edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        Some(edit)
    }

    fn stop(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_velocities_map_back_and_forth() {
        let velocities: Vec<u8> = (1..=4).map(velocity).collect();
        assert_eq!(velocities, [32, 64, 95, 127]);
        let levels: Vec<u8> = velocities.iter().map(|&v| level(v)).collect();
        assert_eq!(levels, [1, 2, 3, 4]);
        assert_eq!(level(96), 3, "a step editor's new note");
        assert_eq!(level(1), 1);
    }

    #[test]
    fn notes_follow_the_octave_and_stay_in_range() {
        let mut pattern = RodomontePattern::default();
        assert_eq!(pattern.keys(), 24..=60);
        let note = |step, key| PatternNote {
            step,
            key,
            length: 3,
            velocity: 127,
            flags: 0,
        };
        pattern.add(note(0, 24));
        pattern.add(note(1, 61));
        pattern.add(note(16, 30));
        assert_eq!(
            pattern.notes(),
            [PatternNote {
                length: 1,
                ..note(0, 24)
            }]
        );
        pattern.octave = 3;
        assert_eq!(pattern.keys(), 48..=84);
        assert_eq!(pattern.notes()[0].key, 48);
        pattern.move_note((0, 48), (5, 84));
        assert_eq!(
            pattern.notes(),
            [PatternNote {
                step: 5,
                key: 84,
                length: 1,
                ..note(0, 0)
            }]
        );
    }
}
