//! Margutte: a monophonic bass line synthesizer whose voice is a circuit model: a saw or a
//! transistor-shaped square into a diode ladder low-pass, with an accent and an RC slide.

use crate::{Lane, PATTERNS, Pattern, PatternNote, PatternNotes, State};
use cleo_module::{Block, Kind, Module, ModuleType, ParamDesc, Setup, Steps, Unit};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::ops::RangeInclusive;

/// A panel position 0–1, which the circuit maps by its part's taper.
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
        automated: true,
    }
}

pub(crate) static MARGUTTE: ModuleType = ModuleType {
    id: "margutte",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[
        ParamDesc {
            steps: Steps::Labels(&["margutte-waveform-saw", "margutte-waveform-square"]),
            ..position("waveform", "margutte-waveform", 0.0)
        },
        ParamDesc {
            min: -700.0,
            max: 700.0,
            unit: Some(Unit::Cents),
            ..position("tuning", "margutte-tuning", 0.0)
        },
        position("cutoff", "margutte-cutoff", 0.5),
        position("resonance", "margutte-resonance", 0.5),
        position("env-mod", "margutte-env-mod", 0.5),
        position("decay", "margutte-decay", 0.8),
        position("accent", "margutte-accent", 0.5),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

pub const STEPS: usize = 16;
/// A pattern's notes span three octaves from its lowest.
const NOTES: u8 = 36;
const OCTAVES: u8 = 3;
/// MIDI's rule: a velocity from here accents.
const ACCENTED_FROM: u8 = 100;
const ACCENTED_VELOCITY: u8 = 127;
/// The step roll's new note's, so a new note reads unaccented.
const PLAIN_VELOCITY: u8 = 96;

/// A step's note: semitones above the pattern's lowest key, and whether it slides from the
/// note before it with the gate held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub note: u8,
    pub slide: bool,
}

/// The edge rule: a value out of range read from a file is clamped where it is used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MarguttePattern {
    pub steps: [Option<Step>; STEPS],
    /// A step's own, whether it holds a note; a rest plays unaccented.
    pub accents: [bool; STEPS],
    /// 0–3; 1 plays a step's note 0 at key 24.
    pub octave: u8,
}

impl Default for MarguttePattern {
    fn default() -> Self {
        Self {
            steps: [None; STEPS],
            accents: [false; STEPS],
            octave: 1,
        }
    }
}

impl MarguttePattern {
    fn lowest(&self) -> u8 {
        12 + 12 * self.octave.min(OCTAVES)
    }

    fn step_mut(&mut self, (step, key): (u16, u8)) -> Option<&mut Step> {
        let lowest = self.lowest();
        (self.steps.get_mut(usize::from(step))?.as_mut())
            .filter(|held| lowest + held.note.min(NOTES) == key)
    }

    fn velocity(&self, step: usize) -> u8 {
        if self.accents[step] {
            ACCENTED_VELOCITY
        } else {
            PLAIN_VELOCITY
        }
    }
}

/// A note is one step long; a step holds one note; the accent lane is a step's.
impl PatternNotes for MarguttePattern {
    fn notes(&self) -> Vec<PatternNote> {
        let lowest = self.lowest();
        (self.steps.iter().enumerate())
            .filter_map(|(step, held)| {
                held.map(|held| PatternNote {
                    step: step as u16,
                    key: lowest + held.note.min(NOTES),
                    length: 1,
                    velocity: self.velocity(step),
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
        &[Lane::ACCENT]
    }

    fn value(&self, (step, _): (u16, u8), _lane: usize) -> u8 {
        (self.accents.get(usize::from(step))).map_or(0, |&on| u8::from(on))
    }

    fn set_value(&mut self, (step, _): (u16, u8), _lane: usize, value: u8) {
        if let Some(accent) = self.accents.get_mut(usize::from(step)) {
            *accent = value > 0;
        }
    }

    /// The note's length and velocity are dropped; the step keeps its accent.
    fn add(&mut self, note: PatternNote) {
        let keys = self.keys();
        if let Some(step) = self.steps.get_mut(usize::from(note.step))
            && keys.contains(&note.key)
        {
            *step = Some(Step {
                note: note.key - keys.start(),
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
            velocity: PLAIN_VELOCITY,
            flags: if held.slide { PatternNote::SLIDE } else { 0 },
        });
    }

    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
        if self.step_mut(at).is_some() {
            self.accents[usize::from(at.0)] = velocity >= ACCENTED_FROM;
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
pub struct MargutteState {
    #[serde(skip)]
    params: [f32; 7],
    #[serde(with = "crate::patterns")]
    patterns: Vec<MarguttePattern>,
}

impl Default for MargutteState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|i| MARGUTTE.params[i].default),
            patterns: vec![MarguttePattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl State for MargutteState {
    fn module_type(&self) -> &'static ModuleType {
        &MARGUTTE
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, _setup: &Setup) -> Box<dyn Module> {
        Box::new(Margutte {
            patterns: self.patterns.clone(),
        })
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Margutte(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Margutte(MarguttePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Margutte(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

// shortcut: it keeps its patterns and sounds nothing, until its oscillators are written.
struct Margutte {
    patterns: Vec<MarguttePattern>,
}

impl Module for Margutte {
    fn process(&mut self, block: &mut Block<'_>) {
        for output in &mut block.outputs {
            output.fill(0.0);
        }
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, MarguttePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(step: u16, key: u8, velocity: u8) -> PatternNote {
        PatternNote {
            step,
            key,
            length: 1,
            velocity,
            flags: 0,
        }
    }

    #[test]
    fn accents_are_the_steps_own() {
        let mut pattern = MarguttePattern::default();
        pattern.set_value((3, 0), 0, 1);
        assert_eq!(pattern.value((3, 0), 0), 1, "a rest takes an accent");
        pattern.add(note(3, 30, ACCENTED_FROM - 1));
        assert_eq!(
            pattern.notes()[0].velocity,
            ACCENTED_VELOCITY,
            "add keeps it"
        );
        pattern.move_note((3, 30), (5, 31));
        assert_eq!(
            (pattern.value((3, 0), 0), pattern.value((5, 0), 0)),
            (1, 0),
            "the accent stays on its step",
        );
        assert_eq!(pattern.notes()[0].velocity, PLAIN_VELOCITY);
    }

    #[test]
    fn velocities_accent_from_100() {
        let mut pattern = MarguttePattern::default();
        pattern.add(note(0, 24, 0));
        pattern.set_velocity((0, 24), ACCENTED_FROM);
        assert!(pattern.accents[0]);
        pattern.set_velocity((0, 24), ACCENTED_FROM - 1);
        assert!(!pattern.accents[0]);
        pattern.set_velocity((1, 24), ACCENTED_FROM);
        assert!(!pattern.accents[1], "no note there");
    }

    #[test]
    fn notes_follow_the_octave_and_stay_in_range() {
        let mut pattern = MarguttePattern {
            octave: 9,
            ..MarguttePattern::default()
        };
        pattern.steps[0] = Some(Step {
            note: 99,
            slide: true,
        });
        let notes = pattern.notes();
        assert_eq!(pattern.keys(), 48..=84, "the octave clamped to 3");
        assert_eq!((notes[0].key, notes[0].flags), (84, PatternNote::SLIDE));
        pattern.add(note(1, 47, PLAIN_VELOCITY));
        assert_eq!(pattern.notes().len(), 1, "a key below the range is dropped");
    }
}
