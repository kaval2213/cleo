use crate::remote::{NodeId, StripId};
use rtrb::{Consumer, Producer, RingBuffer};

/// The frames of a chunk.
pub const CHUNK: usize = 64;
/// The chunks a tap's ring holds.
pub(crate) const RING: usize = 1024;
/// Beats for the UI to take each frame: 400 BPM in bars of one sixteenth is 27 a second.
const BEATS: usize = 256;
/// shortcut: at most 64 scopes are open at once; grow the engine's room like the nodes' if
/// more are wanted.
pub(crate) const TAPS: usize = 64;

/// Where a scope looks into the signal path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapPoint {
    /// The module's output times the mute, before the equaliser, volume and pan.
    Pre(StripId),
    /// The strip's output; the master's with the preview.
    Post(StripId),
    /// A module's input: the driver inputs plugged to it and the sends to it.
    Input(NodeId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TapId(pub(crate) u16);

#[derive(Clone, Copy, Debug)]
pub struct Chunk {
    /// The first frame's index since the engine began; a gap shows chunks dropped.
    pub frame: u64,
    pub channels: [[f32; CHUNK]; 2],
}

/// A beat starts while playing, the first after Play or a locate at its first frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beat {
    pub frame: u64,
    pub bar: u16,
    pub beat: u8,
}

/// A scope's ends of its tap; each drops what comes while it is full.
pub struct TapRings {
    pub chunks: Consumer<Chunk>,
    pub beats: Consumer<Beat>,
}

/// A scope's tap, open while the scope is.
pub(crate) struct Tap {
    pub(crate) id: TapId,
    pub(crate) point: TapPoint,
    chunks: Producer<Chunk>,
    beats: Producer<Beat>,
    /// Boxed so the tap moves through the queues small.
    chunk: Box<Chunk>,
    filled: usize,
}

impl Tap {
    pub(crate) fn new(id: TapId, point: TapPoint) -> (Self, TapRings) {
        let (chunks, chunk_ring) = RingBuffer::new(RING);
        let (beats, beat_ring) = RingBuffer::new(BEATS);
        let chunk = Box::new(Chunk {
            frame: 0,
            channels: [[0.0; CHUNK]; 2],
        });
        let tap = Self {
            id,
            point,
            chunks,
            beats,
            chunk,
            filled: 0,
        };
        let rings = TapRings {
            chunks: chunk_ring,
            beats: beat_ring,
        };
        (tap, rings)
    }

    /// The block's `frames` from frame index `first`, silence for a strip that is gone; a full
    /// chunk is dropped while the ring is full.
    pub(crate) fn push(&mut self, source: Option<[&[f32]; 2]>, frames: usize, first: u64) {
        let mut done = 0;
        while done < frames {
            if self.filled == 0 {
                self.chunk.frame = first + done as u64;
            }
            let n = (CHUNK - self.filled).min(frames - done);
            for (c, to) in self.chunk.channels.iter_mut().enumerate() {
                let to = &mut to[self.filled..self.filled + n];
                match source {
                    Some(source) => to.copy_from_slice(&source[c][done..done + n]),
                    None => to.fill(0.0),
                }
            }
            self.filled += n;
            done += n;
            if self.filled == CHUNK {
                self.filled = 0;
                // Dropped when full: the next chunk's frame shows the gap.
                self.chunks.push(*self.chunk).ok();
            }
        }
    }

    pub(crate) fn beat(&mut self, beat: Beat) {
        self.beats.push(beat).ok();
    }
}
