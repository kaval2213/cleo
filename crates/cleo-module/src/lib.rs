//! The interface between Cleo's engine and its modules: one trait for instruments and effects,
//! their descriptors, the block they process with its events, and the sample data they share
//! with the file readers.

mod block;
mod sample;

pub use block::{Block, Chord, Event, EventKind, Midi, Transport};
pub use sample::{Depth, SampleData, SampleSettings, Samples};

use std::any::Any;
use std::sync::Arc;

/// What the engine and the UI know of a module before building one.
#[derive(Debug)]
pub struct ModuleType {
    pub id: &'static str,
    pub kind: Kind,
    /// Audio inputs: 0, or 2 for an effect or a module that records.
    pub inputs: usize,
    pub params: &'static [ParamDesc],
    pub indicators: &'static [IndicatorDesc],
    /// Whether the module plays a pattern score and shows its patterns in the bars.
    pub uses_patterns: bool,
    /// Whether it can follow Beatrice: its track then takes her chords.
    pub follows: bool,
    /// Whether its track takes MIDI sequences.
    pub sequences: bool,
    /// The module's own presets, a group's together; a song names one by its index here.
    pub presets: &'static [FactoryPreset],
}

/// A preset built into the binary.
#[derive(Debug)]
pub struct FactoryPreset {
    /// The preset menu's submenu.
    pub group: &'static str,
    pub name: &'static str,
    /// By parameter id; the module's other parameters keep their values.
    pub values: &'static [(&'static str, f32)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Its track has a MIDI channel.
    Instrument,
    Effect,
}

#[derive(Debug)]
pub struct ParamDesc {
    /// Saved in songs, so it never changes.
    pub id: &'static str,
    /// The string catalogue's key of the shown name.
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub steps: Steps,
    pub unit: Option<Unit>,
    pub smoothing_ms: Option<f32>,
    /// The value in `unit` a 128-step control shows at a value, where its module maps the value
    /// by a curve (a pluck's corner in Hz from a position 0–127).
    pub shown: Option<fn(f32) -> f32>,
    /// Whether it has a control lane and can be learned.
    pub automated: bool,
}

impl ParamDesc {
    /// The time a module's `Smoother` glides a new value over, 20 ms unless the descriptor says.
    pub fn smoothing_s(&self) -> f64 {
        f64::from(self.smoothing_ms.unwrap_or(20.0)) / 1000.0
    }

    /// A lane entry or a controller's value 0–127 over the range, on its steps.
    pub fn from_midi(&self, value: u8) -> f32 {
        let t = f32::from(value.min(127)) / 127.0;
        let (step, last) = match self.steps {
            Steps::Continuous => return self.min + (self.max - self.min) * t,
            Steps::Count(count) => on_steps(t, usize::from(count)),
            Steps::Labels(labels) => on_steps(t, labels.len()),
        };
        // the step's index divided last, so an integer range's steps are exact
        self.min + (self.max - self.min) * step / last
    }

    /// The lane entry 0–127 nearest `value`, which `from_midi` maps back onto it.
    pub fn to_midi(&self, value: f32) -> u8 {
        let t = (value - self.min) / (self.max - self.min);
        (t * 127.0).round().clamp(0.0, 127.0) as u8
    }
}

/// The step nearest `t` (0–1) and the last step's index.
fn on_steps(t: f32, steps: usize) -> (f32, f32) {
    let last = steps.saturating_sub(1).max(1) as f32;
    ((t * last).round(), last)
}

/// What a value is in; the widgets' value text and typed value read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Hz,
    Ms,
    Db,
    Semitones,
    Cents,
    /// The value itself, 0–100 for a full share.
    Percent,
    /// A filter's quality factor.
    Q,
    /// −100 fully left to +100 fully right.
    Pan,
    /// A count of bars, 0 off.
    Bars,
    /// A panel position 0–1 on a machine's scale, shown 0.0–10.0.
    Position,
    /// A MIDI key, named in Yamaha's octaves (key 60 C3).
    Key,
}

#[derive(Debug)]
pub enum Steps {
    Continuous,
    /// Equal steps over the range: 128 for the classic 0–127 controls.
    Count(u16),
    /// One catalogue key a step.
    Labels(&'static [&'static str]),
}

/// A read-only value the engine publishes for the panel: a meter, the playing step or pattern,
/// a gain reduction.
#[derive(Debug)]
pub struct IndicatorDesc {
    pub id: &'static str,
}

/// What a module is built with. A module is built for one rate; a rate change rebuilds it.
#[derive(Clone, Debug)]
pub struct Setup {
    pub fs: f64,
    pub max_block: usize,
    /// The samples the module's state names, in its order.
    pub samples: Vec<Arc<SampleData>>,
    /// Each sample's settings, in `samples`' order.
    pub settings: Vec<SampleSettings>,
}

pub trait Module: Send {
    /// Renders `block.frames()` frames, at most the setup's largest block.
    fn process(&mut self, block: &mut Block<'_>);
    /// Swaps in data the UI changed, of the module's own types; returns what it replaced, for
    /// dropping off the audio thread.
    fn edit(&mut self, edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>>;
    /// All notes off and every voice freed.
    fn stop(&mut self);
    /// A module whose voices render on several workers: the engine calls `begin`, then every
    /// group's `render`, then `end`, in place of `process`. The others keep the defaults.
    fn groups(&mut self) -> &mut [Box<dyn VoiceGroup>] {
        &mut []
    }
    fn begin(&mut self, _block: &mut Block<'_>) {}
    fn end(&mut self, _block: &mut Block<'_>) {}
}

/// Voices that render into their own bus and touch nothing else of the module; the module reads
/// the buses in `end` through `&dyn Any`'s downcast to its own group type.
pub trait VoiceGroup: Any + Send {
    fn render(&mut self, frames: usize);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(min: f32, max: f32, steps: Steps) -> ParamDesc {
        ParamDesc {
            id: "p",
            name: "p",
            min,
            max,
            default: min,
            steps,
            unit: None,
            smoothing_ms: None,
            shown: None,
            automated: true,
        }
    }

    #[test]
    fn midi_values_span_the_range_on_its_steps() {
        let continuous = param(-1.0, 1.0, Steps::Continuous);
        assert_eq!(continuous.from_midi(0), -1.0);
        assert_eq!(continuous.from_midi(127), 1.0);
        assert_eq!(continuous.from_midi(200), 1.0, "past 127 is 127");
        let classic = param(0.0, 127.0, Steps::Count(128));
        let values: Vec<f32> = (0..=127).map(|value| classic.from_midi(value)).collect();
        let exact: Vec<f32> = (0..=127_u8).map(f32::from).collect();
        assert_eq!(values, exact, "the classic controls keep their values");
        let modes = param(0.0, 3.0, Steps::Labels(&["a", "b", "c", "d"]));
        let values: Vec<f32> = [0, 21, 22, 63, 64, 127]
            .into_iter()
            .map(|value| modes.from_midi(value))
            .collect();
        assert_eq!(values, [0.0, 0.0, 1.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn values_map_back_onto_their_lane_entries() {
        let classic = param(0.0, 127.0, Steps::Count(128));
        let entries: Vec<u8> = (0..=127_u8)
            .map(|entry| classic.to_midi(classic.from_midi(entry)))
            .collect();
        assert_eq!(entries, (0..=127).collect::<Vec<u8>>());
        let modes = param(0.0, 3.0, Steps::Labels(&["a", "b", "c", "d"]));
        for value in [0.0, 1.0, 2.0, 3.0] {
            assert_eq!(modes.from_midi(modes.to_midi(value)), value);
        }
        let continuous = param(-1.0, 1.0, Steps::Continuous);
        assert_eq!(continuous.to_midi(-2.0), 0, "below the range is 0");
        assert_eq!(continuous.to_midi(2.0), 127, "above the range is 127");
    }
}
