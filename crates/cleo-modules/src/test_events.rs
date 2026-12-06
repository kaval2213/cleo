//! Events and a block loop for the instruments' tests.

use crate::{ModuleState, Recorded, Takes};
use cleo_dsp::{ATTACK_END, AttackDecay, AttackDecayRates};
use cleo_module::{
    Block, Depth, Event, EventKind, Midi, Module, SampleData, Samples, Setup, Transport,
};
use std::f64::consts::PI;
use std::sync::Arc;

/// The time an envelope takes from 0 to the attack's end, between samples linearly.
pub fn attack_ms(rates: &AttackDecayRates, fs: f64) -> f64 {
    let mut envelope = AttackDecay::default();
    envelope.trigger();
    let mut before = 0.0;
    for n in 1.. {
        let level = envelope.tick(rates, true);
        if level >= ATTACK_END {
            let fraction = (ATTACK_END - before) / (level - before);
            return 1000.0 * (f64::from(n - 1) + f64::from(fraction)) / fs;
        }
        before = level;
    }
    unreachable!()
}

/// The time constant of a multiplier a sample.
pub fn tau_ms(multiplier: f64, fs: f64) -> f64 {
    -1000.0 / (fs * multiplier.ln())
}

pub const BLOCK: usize = 256;

pub fn note(key: u8, velocity: u8) -> EventKind {
    EventKind::Midi(Midi::NoteOn {
        channel: 0,
        key,
        velocity,
    })
}

pub fn note_off(key: u8) -> EventKind {
    EventKind::Midi(Midi::NoteOff {
        channel: 0,
        key,
        velocity: 64,
    })
}

pub fn step(sixteenth: u8) -> EventKind {
    EventKind::Step {
        bar: 0,
        sixteenth,
        sequence: false,
    }
}

/// `len` frames of both outputs from blocks of `frames` at 120 BPM, each event at its frame from
/// the start.
pub fn process_stereo(
    module: &mut dyn Module,
    len: usize,
    frames: usize,
    events: &[(usize, EventKind)],
) -> [Vec<f32>; 2] {
    let transport = Transport {
        tempo_bpm: 120.0,
        playing: true,
        ..Transport::default()
    };
    let mut out = [Vec::with_capacity(len), Vec::with_capacity(len)];
    for start in (0..len).step_by(frames) {
        let end = (start + frames).min(len);
        let mut block_events: Vec<Event> = (events.iter())
            .filter(|(frame, _)| (start..end).contains(frame))
            .map(|&(frame, kind)| Event {
                frame: frame - start,
                kind,
            })
            .collect();
        let (mut left, mut right) = (vec![0.0; end - start], vec![0.0; end - start]);
        module.process(&mut Block::new(
            &[],
            [&mut left, &mut right],
            transport,
            &mut block_events,
            &mut [None; 9],
            &mut [],
        ));
        out[0].extend(left);
        out[1].extend(right);
    }
    out
}

/// As `process_stereo`, the module's output mono on both channels.
pub fn process(
    module: &mut dyn Module,
    len: usize,
    frames: usize,
    events: &[(usize, EventKind)],
) -> Vec<f32> {
    let [left, right] = process_stereo(module, len, frames, events);
    assert_eq!(left, right, "mono on both channels");
    left
}

/// The module built, given full-scale takes when it plays a resource table: each line one layer
/// of one 16-bit take of 0.1 s at 44100 Hz, rising to 32767 by a 1 ms raised cosine (a step
/// would overshoot through the interpolator, as no recorded take does).
fn onset(frame: usize) -> i16 {
    let rise = (0.5 - 0.5 * (PI * (frame as f64 / 44.1).min(1.0)).cos()) * f64::from(i16::MAX);
    rise.round() as i16
}

pub fn build_with_takes(state: &ModuleState, setup: &Setup) -> Box<dyn Module> {
    let mut module = state.build(setup);
    if state.resources().is_some() {
        let pattern = state.pattern(0).expect("a drum machine has patterns");
        let lines = pattern
            .hits()
            .expect("a machine with takes has hits")
            .lines();
        let take = Arc::new(SampleData::new(
            44100.0,
            Depth::Int(16),
            Samples::I16 {
                channels: vec![(0..4410).map(onset).collect()].into(),
                scale: 1.0 / f32::from(i16::MAX),
            },
        ));
        let takes: Takes = (lines.iter())
            .map(|line| {
                let recorded = Recorded {
                    layers: vec![vec![Arc::clone(&take)]],
                    loudness: vec![1.0],
                };
                (line.id.to_owned(), recorded)
            })
            .collect();
        module.edit(state.takes_loaded(&takes));
    }
    module
}

/// The model's vectors for Atlante: `tests/data/atlante/<name>.txt`.
pub fn atlante_vectors(name: &str) -> String {
    let path = format!(
        "{}/tests/data/atlante/{name}.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}
