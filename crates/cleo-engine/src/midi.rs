use crate::lanes::Control;
use crate::remote::StripId;
use crate::sync::SyncMessage;
use cleo_module::Midi;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

/// More than a second of a dense USB stream.
pub(crate) const QUEUE: usize = 4096;
/// Six seconds of clocks at 400 BPM.
pub(crate) const SYNC_QUEUE: usize = 1024;
/// Messages the engine takes from all ports in a block; the rest wait for the next.
pub(crate) const ROOM: usize = 256;
// shortcut: the engine's port vector is built for this many open inputs and never grows; send a
// larger one, as for nodes, if a machine has more.
pub(crate) const PORTS: usize = 64;

/// A MIDI input by the engine's index; the songs and preferences name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PortId(pub u16);

/// A control a controller moves; `None` matches any port or channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Learned {
    pub port: Option<PortId>,
    /// 0–15.
    pub channel: Option<u8>,
    pub controller: u8,
    pub strip: StripId,
    /// A module parameter's is the node's.
    pub control: Control,
}

impl Learned {
    pub(crate) fn matches(&self, port: PortId, channel: u8, controller: u8) -> bool {
        self.port.is_none_or(|learned| learned == port)
            && self.channel.is_none_or(|learned| learned == channel)
            && (self.controller == controller)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Received<T> {
    pub(crate) at: Instant,
    pub(crate) message: T,
}

/// A port's end of its queues to the engine, for the MIDI backend's callback.
pub struct MidiInput {
    channel: Producer<Received<Midi>>,
    sync: Producer<Received<SyncMessage>>,
    dropped: Arc<AtomicU64>,
}

/// The engine's end of a port's queues: the channel messages for the tracks, the clock and
/// transport for the transport.
pub(crate) struct InputQueues {
    pub(crate) channel: Consumer<Received<Midi>>,
    pub(crate) sync: Consumer<Received<SyncMessage>>,
}

impl MidiInput {
    pub(crate) fn new(dropped: Arc<AtomicU64>) -> (Self, InputQueues) {
        let (channel, channel_queue) = RingBuffer::new(QUEUE);
        let (sync, sync_queue) = RingBuffer::new(SYNC_QUEUE);
        let input = Self {
            channel,
            sync,
            dropped,
        };
        let queues = InputQueues {
            channel: channel_queue,
            sync: sync_queue,
        };
        (input, queues)
    }

    /// A short channel message, a clock, start, continue, stop or song position received at
    /// `at`; anything else is dropped. When a queue is full the newest is dropped and counted.
    pub fn push(&mut self, at: Instant, bytes: &[u8]) {
        let full = if let Some(message) = decode(bytes) {
            self.channel.push(Received { at, message }).is_err()
        } else if let Some(message) = decode_sync(bytes) {
            self.sync.push(Received { at, message }).is_err()
        } else {
            false
        };
        if full {
            self.dropped.fetch_add(1, Relaxed);
        }
    }
}

fn decode_sync(bytes: &[u8]) -> Option<SyncMessage> {
    let message = match bytes {
        [0xf8, ..] => SyncMessage::Clock,
        [0xfa, ..] => SyncMessage::Start,
        [0xfb, ..] => SyncMessage::Continue,
        [0xfc, ..] => SyncMessage::Stop,
        [0xf2, low, high, ..] => {
            SyncMessage::SongPosition(u16::from(low & 0x7f) | (u16::from(high & 0x7f) << 7))
        }
        _ => return None,
    };
    Some(message)
}

fn decode(bytes: &[u8]) -> Option<Midi> {
    let (&status, data) = bytes.split_first()?;
    let channel = status & 0x0f;
    let byte = |i: usize| data.get(i).map(|&byte| byte & 0x7f);
    let midi = match status & 0xf0 {
        0x80 => Midi::NoteOff {
            channel,
            key: byte(0)?,
            velocity: byte(1)?,
        },
        // A note on of velocity 0 is a note off of the default velocity.
        0x90 if byte(1)? == 0 => Midi::NoteOff {
            channel,
            key: byte(0)?,
            velocity: 64,
        },
        0x90 => Midi::NoteOn {
            channel,
            key: byte(0)?,
            velocity: byte(1)?,
        },
        0xa0 => Midi::KeyPressure {
            channel,
            key: byte(0)?,
            pressure: byte(1)?,
        },
        0xb0 => Midi::Control {
            channel,
            controller: byte(0)?,
            value: byte(1)?,
        },
        0xc0 => Midi::Program {
            channel,
            program: byte(0)?,
        },
        0xd0 => Midi::ChannelPressure {
            channel,
            pressure: byte(0)?,
        },
        0xe0 => Midi::PitchBend {
            channel,
            value: u16::from(byte(0)?) | (u16::from(byte(1)?) << 7),
        },
        _ => return None,
    };
    Some(midi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_channel_messages_and_drops_the_rest() {
        assert_eq!(
            decode(&[0x93, 60, 0]),
            Some(Midi::NoteOff {
                channel: 3,
                key: 60,
                velocity: 64,
            }),
        );
        assert_eq!(
            decode(&[0x90, 60, 100]),
            Some(Midi::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
            }),
        );
        assert_eq!(
            decode(&[0xef, 0x7f, 0x7f]),
            Some(Midi::PitchBend {
                channel: 15,
                value: 16383,
            }),
        );
        assert_eq!(
            decode(&[0xe0, 0x00, 0x40]),
            Some(Midi::PitchBend {
                channel: 0,
                value: 8192,
            }),
        );
        assert_eq!(
            decode(&[0xc1, 5]),
            Some(Midi::Program {
                channel: 1,
                program: 5,
            }),
        );
        for dropped in [&[0xf0, 1, 2, 0xf7][..], &[0xf8], &[0xfa], &[0x90, 60], &[]] {
            assert_eq!(decode(dropped), None, "{dropped:?}");
        }
    }

    #[test]
    fn decodes_clock_transport_and_song_position() {
        assert_eq!(decode_sync(&[0xf8]), Some(SyncMessage::Clock));
        assert_eq!(decode_sync(&[0xfa]), Some(SyncMessage::Start));
        assert_eq!(decode_sync(&[0xfb]), Some(SyncMessage::Continue));
        assert_eq!(decode_sync(&[0xfc]), Some(SyncMessage::Stop));
        assert_eq!(
            decode_sync(&[0xf2, 0x7f, 49]),
            Some(SyncMessage::SongPosition(6399)),
        );
        for dropped in [
            &[0xf2, 1][..],
            &[0xfe],
            &[0xff],
            &[0xf0, 1, 0xf7],
            &[0x90, 60, 1],
        ] {
            assert_eq!(decode_sync(dropped), None, "{dropped:?}");
        }
    }
}
