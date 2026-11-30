//! Events and a block loop for the instruments' tests.

use cleo_dsp::{ATTACK_END, AttackDecay, AttackDecayRates};
use cleo_module::{Block, Event, EventKind, Midi, Module, Transport};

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

/// `len` frames from blocks of `frames` at 120 BPM, each event at its frame from the start; the
/// module's output is mono on both channels.
pub fn process(
    module: &mut dyn Module,
    len: usize,
    frames: usize,
    events: &[(usize, EventKind)],
) -> Vec<f32> {
    let transport = Transport {
        tempo_bpm: 120.0,
        playing: true,
        ..Transport::default()
    };
    let mut out = Vec::with_capacity(len);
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
        assert_eq!(left, right, "mono on both channels");
        out.extend(left);
    }
    out
}
