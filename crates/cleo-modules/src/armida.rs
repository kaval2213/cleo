//! Armida: an 8-voice chord synthesizer. Each voice mixes two band-limited oscillators and a
//! shared noise into a multimode filter, under two envelopes, two LFOs and a modulation matrix;
//! the sound is a preset, played through six pad pages and the cutoff and resonance knobs.

use crate::note_block::NotePattern;
use crate::{PATTERNS, Pattern, State};
use cleo_module::{Block, Kind, Module, ModuleType, ParamDesc, Setup, Steps, Unit};
use serde::{Deserialize, Serialize};
use std::any::Any;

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
        position("bell-gain", "armida-bell-gain", 0.5),
        position("osc1-fine", "armida-osc1-fine", 0.5),
        position("osc1-coarse", "armida-osc1-coarse", 0.5),
        position("amp-decay", "armida-amp-decay", 0.5),
        position("amp-sustain", "armida-amp-sustain", 1.0),
        position("mod-attack", "armida-mod-attack", 0.5),
        position("mod-decay", "armida-mod-decay", 0.5),
        position("mod-sustain", "armida-mod-sustain", 0.5),
        position("mod-release", "armida-mod-release", 0.5),
        position("mod-start", "armida-mod-start", 0.5),
        position("mod-peak", "armida-mod-peak", 1.0),
        position("mod-end", "armida-mod-end", 0.0),
        position("lfo2-rate", "armida-lfo2-rate", 0.5),
        position("lfo1-rate", "armida-lfo1-rate", 0.5),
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
        route("mod-env-osc2-width", "armida-mod-env-osc2-width"),
        route("mod-env-osc2-level", "armida-mod-env-osc2-level"),
        route("mod-env-osc2-shape", "armida-mod-env-osc2-shape"),
        route("mod-env-cutoff", "armida-mod-env-cutoff"),
        route("mod-env-resonance", "armida-mod-env-resonance"),
        route("lfo1-osc1-width", "armida-lfo1-osc1-width"),
        route("lfo1-osc1-level", "armida-lfo1-osc1-level"),
        route("lfo1-osc1-shape", "armida-lfo1-osc1-shape"),
        route("lfo1-osc2-width", "armida-lfo1-osc2-width"),
        route("lfo1-osc2-level", "armida-lfo1-osc2-level"),
        route("lfo1-osc2-shape", "armida-lfo1-osc2-shape"),
        route("lfo1-resonance", "armida-lfo1-resonance"),
        route("lfo1-lfo2-rate", "armida-lfo1-lfo2-rate"),
        route("lfo1-lfo2-width", "armida-lfo1-lfo2-width"),
        route("lfo2-osc1-pitch", "armida-lfo2-osc1-pitch"),
        route("lfo2-osc1-width", "armida-lfo2-osc1-width"),
        route("lfo2-osc1-level", "armida-lfo2-osc1-level"),
        route("lfo2-osc1-shape", "armida-lfo2-osc1-shape"),
        route("lfo2-osc2-pitch", "armida-lfo2-osc2-pitch"),
        route("lfo2-osc2-width", "armida-lfo2-osc2-width"),
        route("lfo2-osc2-level", "armida-lfo2-osc2-level"),
        route("lfo2-osc2-shape", "armida-lfo2-osc2-shape"),
        route("lfo2-cutoff", "armida-lfo2-cutoff"),
        route("lfo2-resonance", "armida-lfo2-resonance"),
        route("lfo2-lfo1-rate", "armida-lfo2-lfo1-rate"),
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
        pad("mix-balance", "armida-mix-balance", 0.5),
        pad("mix-noise", "armida-mix-noise", 0.0),
        pad("osc2-fine", "armida-osc2-fine", 0.5),
        pad("osc2-coarse", "armida-osc2-coarse", 0.5),
        pad("amp-release", "armida-amp-release", 0.5),
        pad("amp-attack", "armida-amp-attack", 0.5),
        pad("lfo1-cutoff", "armida-lfo1-cutoff", 0.0),
        pad("lfo1-pitch", "armida-lfo1-pitch", 0.0),
        pad("osc1-shape", "armida-osc1-shape", 0.5),
        pad("osc1-width", "armida-osc1-width", 0.5),
        pad("osc2-shape", "armida-osc2-shape", 0.5),
        pad("osc2-width", "armida-osc2-width", 0.5),
        ParamDesc {
            unit: Some(Unit::Hz),
            shown: Some(cutoff_hz),
            ..knob("cutoff", "armida-cutoff", 1.0)
        },
        knob("resonance", "armida-resonance", 0.0),
    ],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: true,
    presets: &[],
};

const PARAMS: usize = 81;

/// The cutoff knob's Hz, even in pitch from 30 Hz to 20 kHz.
fn cutoff_hz(position: f32) -> f32 {
    30.0 * (2000.0_f32 / 3.0).powf(position)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArmidaState {
    #[serde(skip)]
    // boxed: 81 parameters would make it the largest `ModuleState` by far
    params: Box<[f32; PARAMS]>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<NotePattern>,
}

impl Default for ArmidaState {
    fn default() -> Self {
        Self {
            params: Box::new(std::array::from_fn(|i| ARMIDA.params[i].default)),
            patterns: vec![NotePattern::default(); usize::from(PATTERNS)],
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

    fn build(&self, _setup: &Setup) -> Box<dyn Module> {
        Box::new(Armida {
            patterns: self.patterns.clone(),
        })
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Armida(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Armida(NotePattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Armida(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }
}

// shortcut: it keeps its patterns and sounds nothing, until its voices are written.
struct Armida {
    patterns: Vec<NotePattern>,
}

impl Module for Armida {
    fn process(&mut self, block: &mut Block<'_>) {
        for output in &mut block.outputs {
            output.fill(0.0);
        }
    }

    /// The edit is the state's `(index, pattern)`; it goes back holding the pattern it replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, NotePattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        }
        Some(edit)
    }

    fn stop(&mut self) {}
}
