use crate::lanes::{Control, Lanes, STRIP_CONTROLS};
use crate::midi::PortId;
use crate::remote::{NodeId, StripId};
use crate::transport::TransportValues;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::Ordering::Relaxed;

/// 16 controller lanes recorded at 1 ms for 4 s while the UI does not run.
pub(crate) const RECORDED: usize = 65536;

/// What the engine tells the model: an entry recording writes into the song, which the model
/// writes, or the controller learning waited for.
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
    /// The CC that came while learning, not routed; the learn popup makes it a `Learned`.
    Controller {
        port: PortId,
        channel: u8,
        controller: u8,
    },
}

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
