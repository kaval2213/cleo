use crate::lanes::{Control, Lanes, STRIP_CONTROLS};
use crate::midi::PortId;
use crate::remote::{NodeId, StripId};
use crate::transport::TransportValues;
use cleo_module::Midi;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::Ordering::Relaxed;

/// 16 controller lanes recorded at 1 ms for 4 s while the UI does not run.
pub(crate) const RECORDED: usize = 65536;

/// What the engine tells the model: an entry recording writes into the song, which the model
/// writes, a learned CC's value, a recalled preset, or the controller learning waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// A control lane's entry; a module parameter's lane is a node's.
    Lane {
        strip: StripId,
        control: Control,
        bar: u16,
        sixteenth: u8,
        value: u8,
    },
    /// A pattern score's entry.
    Pattern { node: NodeId, bar: u16, pattern: u8 },
    /// The pattern that started recalled its linked values; the song takes its preset.
    Recalled { node: NodeId, pattern: u8 },
    /// An entry of Beatrice's pattern score.
    Beatrice { bar: u16, pattern: u8 },
    /// A channel message of MIDI input a track took, at its song position; `tick` is in the bar,
    /// 24 a beat. The model builds the notes.
    Midi {
        node: NodeId,
        bar: u16,
        tick: u8,
        midi: Midi,
    },
    /// A learned CC's value, which the song keeps as the control's; a lane's entries move the
    /// control but not the song.
    Moved {
        strip: StripId,
        control: Control,
        value: u8,
    },
    /// The CC that came while learning, not routed; the learn popup makes it a `Learned`.
    Controller {
        port: PortId,
        channel: u8,
        controller: u8,
    },
}

/// The notes of a track's recorded MIDI input still held, one bit a channel and key.
#[derive(Default)]
pub(crate) struct HeldInput([u128; 16]);

/// The engine's end of the queue to the model.
pub(crate) struct Recorder {
    queue: Producer<Recorded>,
    /// Something of this recording was dropped, and the UI was told.
    dropped: bool,
}

impl Recorder {
    /// Each slot is written once here, so the audio thread does not map fresh pages.
    pub(crate) fn new(capacity: usize) -> (Self, Consumer<Recorded>) {
        let (mut queue, mut consumer) = RingBuffer::new(capacity);
        let any = Recorded::Pattern {
            node: NodeId(0),
            bar: 0,
            pattern: 0,
        };
        while queue.push(any).is_ok() {}
        while consumer.pop().is_ok() {}
        let recorder = Self {
            queue,
            dropped: false,
        };
        (recorder, consumer)
    }

    /// Record on starts a recording that is complete so far.
    pub(crate) fn restart(&mut self) {
        self.dropped = false;
    }

    /// When full the newest is dropped and the recording marked incomplete, once.
    pub(crate) fn push(&mut self, recorded: Recorded, transport: &TransportValues) {
        if self.queue.push(recorded).is_err() && (!self.dropped) {
            self.dropped = true;
            transport.incomplete.store(true, Relaxed);
        }
    }

    /// A message `node`'s track took at `position`. A note on that comes after its block's jump
    /// back was recorded, though played before it, ends at once at the jump's `ended` position.
    pub(crate) fn record_midi(
        &mut self,
        node: NodeId,
        held: &mut HeldInput,
        midi: Midi,
        position: f64,
        ended: Option<f64>,
        transport: &TransportValues,
    ) {
        self.push(midi_at(node, midi, position), transport);
        let (channel, key, on) = match midi {
            Midi::NoteOn { channel, key, .. } => (channel, key, true),
            Midi::NoteOff { channel, key, .. } => (channel, key, false),
            _ => return,
        };
        let bit = 1u128 << key;
        match (on, ended) {
            (true, Some(ended)) => {
                self.push(midi_at(node, note_off(channel, key), ended), transport);
            }
            (true, None) => held.0[usize::from(channel)] |= bit,
            (false, _) => held.0[usize::from(channel)] &= !bit,
        }
    }

    /// The held notes end at `position`: a jump back, Stop, a locate, record off.
    pub(crate) fn end_held(
        &mut self,
        node: NodeId,
        held: &mut HeldInput,
        position: f64,
        transport: &TransportValues,
    ) {
        for (channel, keys) in (0..).zip(&mut held.0) {
            while *keys != 0 {
                let key = keys.trailing_zeros() as u8;
                *keys &= !(1u128 << key);
                self.push(midi_at(node, note_off(channel, key), position), transport);
            }
        }
    }

    /// A held or MIDI-moved strip control's value at each sixteenth; `value` is `None` for one
    /// without a lane.
    pub(crate) fn record_strip(
        &mut self,
        strip: StripId,
        lanes: &Lanes,
        value: impl Fn(Control) -> Option<u8>,
        sixteenths: impl Iterator<Item = (usize, u16, u8)>,
        transport: &TransportValues,
    ) {
        for (frame, bar, sixteenth) in sixteenths {
            for (index, &control) in STRIP_CONTROLS.iter().enumerate() {
                if lanes.records(index, frame)
                    && let Some(value) = value(control)
                {
                    let recorded = Recorded::Lane {
                        strip,
                        control,
                        bar,
                        sixteenth,
                        value,
                    };
                    self.push(recorded, transport);
                }
            }
        }
    }
}

fn note_off(channel: u8, key: u8) -> Midi {
    Midi::NoteOff {
        channel,
        key,
        velocity: 64,
    }
}

fn midi_at(node: NodeId, midi: Midi, position: f64) -> Recorded {
    Recorded::Midi {
        node,
        bar: position as u16,
        tick: ((position.fract() * 96.0) as u8).min(95),
        midi,
    }
}
