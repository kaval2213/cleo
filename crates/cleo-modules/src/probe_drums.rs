//! A drum machine of synthetic lines, for the drum front's, the model's and the UI's tests: a
//! sine, a click, a line of two layers of three takes, and a choke group of three ranks.

use crate::drum_line::{
    Choke, DrumLine, DrumMachine, Hits, Kit, Players, level_gains, line_names, line_param_ids,
    line_params,
};
use crate::{Line, LineState, PATTERNS, Pattern, State, Takes};
use cleo_module::{Depth, Kind, Module, ModuleType, ParamDesc, SampleData, Samples, Setup};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::f64::consts::TAU;
use std::sync::Arc;

pub(crate) static PROBE_DRUMS: ModuleType = ModuleType {
    id: "probe-drums",
    kind: Kind::Instrument,
    inputs: 0,
    params: &PARAMS,
    indicators: &[],
    uses_patterns: true,
    follows: false,
    sequences: true,
    presets: &[],
};

const LINES: [Line; 7] = [
    Line {
        id: "sine",
        name: "Sine",
        key: 36,
    },
    Line {
        id: "click",
        name: "Click",
        key: 37,
    },
    Line {
        id: "layers",
        name: "Layers",
        key: 38,
    },
    Line {
        id: "closed",
        name: "Closed",
        key: 42,
    },
    Line {
        id: "pedal",
        name: "Pedal",
        key: 44,
    },
    Line {
        id: "half",
        name: "Half",
        key: 45,
    },
    Line {
        id: "open",
        name: "Open",
        key: 46,
    },
];

static PARAMS: [ParamDesc; 2 * LINES.len()] = line_params(&[
    line_param_ids!("sine"),
    line_param_ids!("click"),
    line_param_ids!("layers"),
    line_param_ids!("closed"),
    line_param_ids!("pedal"),
    line_param_ids!("half"),
    line_param_ids!("open"),
]);

pub(crate) const SINE_HZ: f64 = 1000.0;
pub(crate) const SINE_FS: f64 = 48000.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeKit;

impl Kit for ProbeKit {
    const LINES: &'static [Line] = &LINES;
    const NAMES: &'static [&'static str] = &line_names(&LINES);
    type Values = [Option<u8>; 2];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbeDrumsState {
    #[serde(skip)]
    params: [f32; PARAMS.len()],
    #[serde(with = "crate::patterns")]
    patterns: Vec<Hits<ProbeKit>>,
    lines: [LineState; LINES.len()],
}

impl Default for ProbeDrumsState {
    fn default() -> Self {
        Self {
            params: std::array::from_fn(|index| PARAMS[index].default),
            patterns: vec![Hits::default(); usize::from(PATTERNS)],
            lines: [LineState::Normal; LINES.len()],
        }
    }
}

fn take(fs: f64, samples: Samples) -> Arc<SampleData> {
    let depth = match samples {
        Samples::I16 { .. } => Depth::Int(16),
        Samples::F32(_) => Depth::Float,
    };
    Arc::new(SampleData::new(fs, depth, samples))
}

/// `frames` of `value` on each of `channels`.
fn constant(value: f32, frames: usize, channels: usize) -> Arc<SampleData> {
    let channel = vec![value; frames].into_boxed_slice();
    take(44100.0, Samples::F32(vec![channel; channels].into()))
}

/// The lines at gain 1: the sine 1 s of 1 kHz at half scale, 16-bit at 48 kHz; the click one
/// sample of 1; the layers' takes `(3 layer + take + 1) / 8` for 0.25 s, stereo; the choke
/// group's 1 for 1 s.
pub(crate) fn lines() -> Vec<DrumLine> {
    let scale = 1.0 / 32768.0;
    let sine = (0..SINE_FS as usize)
        .map(|i| (16384.0 * (TAU * SINE_HZ * i as f64 / SINE_FS).sin()).round() as i16)
        .collect();
    let sine = take(
        SINE_FS,
        Samples::I16 {
            channels: vec![sine].into(),
            scale,
        },
    );
    let mut click = vec![0.0; 64];
    click[0] = 1.0;
    let click = take(44100.0, Samples::F32(vec![click.into_boxed_slice()].into()));
    let layers = (0..2)
        .map(|layer| {
            (0..3)
                .map(|take| constant((3 * layer + take + 1) as f32 / 8.0, 11025, 2))
                .collect()
        })
        .collect();
    let line = |layers, choke| DrumLine {
        layers,
        gains: level_gains(1.0),
        choke,
    };
    let mut lines = vec![
        line(vec![vec![sine]], None),
        line(vec![vec![click]], None),
        line(layers, None),
    ];
    for rank in [0, 1, 1, 2] {
        let choke = Some(Choke { group: 0, rank });
        lines.push(line(vec![vec![constant(1.0, 44100, 1)]], choke));
    }
    lines
}

impl State for ProbeDrumsState {
    fn module_type(&self) -> &'static ModuleType {
        &PROBE_DRUMS
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(DrumMachine::new(
            self.patterns.clone(),
            &self.lines,
            &self.params,
            lines(),
            setup.fs,
        ))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::ProbeDrums(
            self.patterns[usize::from(index)].clone(),
        ))
    }

    fn resources(&self) -> Option<&'static str> {
        Some("probe-drums")
    }

    /// A line of the takes plays them at gain 1 in place of its own.
    fn takes_loaded(&self, takes: &Takes) -> Box<dyn Any + Send> {
        let mut lines = lines();
        for (line, own) in LINES.iter().zip(&mut lines) {
            if let Some(recorded) = takes.get(line.id) {
                own.layers.clone_from(&recorded.layers);
            }
        }
        Box::new(Players::from(lines))
    }

    fn lines(&self) -> &'static [Line] {
        ProbeKit::LINES
    }

    fn line_states(&self) -> &[LineState] {
        &self.lines
    }

    fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        self.lines.copy_from_slice(states);
        Box::new(self.lines.to_vec())
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::ProbeDrums(hits) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = hits.clone();
        Box::new((index, hits))
    }
}
