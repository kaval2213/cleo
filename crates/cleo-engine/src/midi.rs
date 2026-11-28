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
        let full = if let Some(message) = Midi::decode(bytes) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
