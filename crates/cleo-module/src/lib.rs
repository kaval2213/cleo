//! The interface between Cleo's engine and its modules: one trait for instruments and effects,
//! their descriptors, the block they process with its events, and the sample data they share
//! with the file readers.

mod block;
mod sample;

pub use block::{Block, Chord, Event, EventKind, Midi, Transport};
pub use sample::{SampleData, Samples};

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
    pub unit: Option<&'static str>,
    pub smoothing_ms: Option<f32>,
    /// Whether it has a control lane and can be learned.
    pub automated: bool,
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

/// Voices that render into their own bus and touch nothing else of the module.
pub trait VoiceGroup: Send {
    fn render(&mut self, frames: usize);
}
