//! The input stream's frames to the output callback: cpal has no duplex stream, so input arrives
//! on its own callback and waits in a ring for the output's next block.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cpal::{FromSample, Sample};
use rtrb::{Consumer, Producer, RingBuffer};

/// The ring's least capacity: hosts behind a sound server (`PipeWire`'s and `PulseAudio`'s ALSA
/// plugins) wake both streams in bursts of the server's quantum, 1024 frames by default, whatever
/// the block size.
const MIN_FRAMES: usize = 8192;

pub(crate) fn input_ring(
    channels: usize,
    block: usize,
    fs: f64,
    xruns: Arc<AtomicU64>,
) -> (InputWriter, InputReader) {
    let capacity = (4 * block).max(MIN_FRAMES);
    let (mut producer, consumer) = RingBuffer::new(capacity * channels);
    // Written once here, off the audio threads, so the first pass maps no pages.
    let len = producer.slots();
    if let Ok(chunk) = producer.write_chunk_uninit(len) {
        chunk.fill_from_iter(std::iter::repeat(0.0));
    }
    let mut consumer = consumer;
    if let Ok(chunk) = consumer.read_chunk(len) {
        chunk.commit_all();
    }
    let origin = Arc::new(AtomicU64::new(0));
    let writer = InputWriter {
        producer,
        channels,
        fs,
        pushed: 0,
        origin: Arc::clone(&origin),
        xruns: Arc::clone(&xruns),
    };
    let reader = InputReader {
        consumer,
        channels,
        block,
        fs,
        capacity,
        read: 0,
        primed: false,
        reserve: block,
        origin,
        xruns,
    };
    (writer, reader)
}

pub(crate) struct InputWriter {
    producer: Producer<f32>,
    channels: usize,
    fs: f64,
    pushed: u64,
    /// The capture time in seconds of the ring's frame 0, as `f64` bits, from the latest push.
    origin: Arc<AtomicU64>,
    xruns: Arc<AtomicU64>,
}

impl InputWriter {
    /// Pushes interleaved frames whose first was captured at `capture_s`; what does not fit is
    /// dropped, an xrun (the output has stopped reading).
    pub(crate) fn push<T>(&mut self, data: &[T], capture_s: f64)
    where
        T: Sample,
        f32: FromSample<T>,
    {
        let frames = data.len() / self.channels;
        let fit = frames.min(self.producer.slots() / self.channels);
        if let Ok(chunk) = self.producer.write_chunk_uninit(fit * self.channels) {
            chunk.fill_from_iter(data.iter().map(|&sample| sample.to_sample::<f32>()));
        }
        let origin = capture_s - self.pushed as f64 / self.fs;
        self.origin.store(origin.to_bits(), Ordering::Release);
        self.pushed += fit as u64;
        if fit < frames {
            self.xruns.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub(crate) struct InputReader {
    consumer: Consumer<f32>,
    channels: usize,
    block: usize,
    fs: f64,
    capacity: usize,
    /// The ring's frame index of the next frame read, dropped frames counted.
    read: u64,
    primed: bool,
    /// The frames kept beyond a block: reading starts at a block and the reserve, a fill past
    /// twice that drops the oldest back to it, and a short read doubles it.
    reserve: usize,
    origin: Arc<AtomicU64>,
    xruns: Arc<AtomicU64>,
}

impl InputReader {
    /// Fills `frames` frames of each planar channel (`planar` holds them `block` apart) and
    /// returns the round trip in frames: the first frame's capture to `playback_s`, when the first
    /// frame plays. Zeros while the ring fills to a block and the reserve, and when it runs short
    /// (an xrun, after which it fills to a block and a doubled reserve).
    pub(crate) fn read(&mut self, planar: &mut [f32], frames: usize, playback_s: f64) -> usize {
        let mut available = self.consumer.slots() / self.channels;
        let start = self.block + self.reserve;
        if !self.primed {
            if available < start {
                planar.fill(0.0);
                return 0;
            }
            self.primed = true;
        }
        if available > 2 * start {
            let drop = available - start;
            if let Ok(chunk) = self.consumer.read_chunk(drop * self.channels) {
                chunk.commit_all();
            }
            self.read += drop as u64;
            available = start;
            self.xruns.fetch_add(1, Ordering::Relaxed);
        }
        let taken = available.min(frames);
        if let Ok(chunk) = self.consumer.read_chunk(taken * self.channels) {
            let (first, second) = chunk.as_slices();
            let samples = first.iter().chain(second);
            for (index, &sample) in samples.enumerate() {
                let channel = index % self.channels;
                if let Some(slot) = planar.get_mut(channel * self.block + index / self.channels) {
                    *slot = sample;
                }
            }
            chunk.commit_all();
        }
        for channel in planar.chunks_mut(self.block) {
            channel[taken..frames].fill(0.0);
        }
        if taken < frames {
            self.primed = false;
            self.reserve = (2 * self.reserve).min(self.capacity / 2);
            self.xruns.fetch_add(1, Ordering::Relaxed);
        }
        let origin = f64::from_bits(self.origin.load(Ordering::Acquire));
        let capture_s = origin + self.read as f64 / self.fs;
        self.read += taken as u64;
        ((playback_s - capture_s) * self.fs).round().max(0.0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48000.0;
    const BLOCK: usize = 256;

    fn ring() -> (InputWriter, InputReader, Arc<AtomicU64>) {
        let xruns = Arc::default();
        let (writer, reader) = input_ring(2, BLOCK, FS, Arc::clone(&xruns));
        (writer, reader, xruns)
    }

    /// `frames` stereo frames whose left channel is their index from `first`, the right its
    /// negative.
    fn frames(first: usize, frames: usize) -> Vec<f32> {
        (first..first + frames)
            .flat_map(|index| [index as f32, -(index as f32)])
            .collect()
    }

    fn read(reader: &mut InputReader, playback_s: f64) -> (Vec<f32>, usize) {
        let mut planar = vec![f32::NAN; 2 * BLOCK];
        let round_trip = reader.read(&mut planar, BLOCK, playback_s);
        (planar, round_trip)
    }

    fn seconds(frames: usize) -> f64 {
        frames as f64 / FS
    }

    #[test]
    fn latency_is_capture_to_playback_plus_ring() {
        let (mut writer, mut reader, _) = ring();
        let t0 = 10.0;
        for block in 0..3 {
            writer.push(&frames(block * BLOCK, BLOCK), t0 + seconds(block * BLOCK));
        }
        let ahead = 0.004;
        let newest_end = t0 + seconds(3 * BLOCK);
        let (_, round_trip) = read(&mut reader, newest_end + ahead);
        let expected = ((ahead * FS).round() as usize) + 3 * BLOCK;
        assert_eq!(
            round_trip, expected,
            "the playback after the newest capture, plus the three blocks in the ring",
        );
        writer.push(&frames(3 * BLOCK, BLOCK), t0 + seconds(3 * BLOCK));
        let (_, round_trip) = read(&mut reader, newest_end + ahead + seconds(BLOCK));
        assert_eq!(round_trip, expected, "steady while both sides keep pace");
    }

    #[test]
    fn reading_waits_for_a_block_in_reserve() {
        let (mut writer, mut reader, xruns) = ring();
        writer.push(&frames(0, BLOCK), 0.0);
        let (planar, _) = read(&mut reader, 1.0);
        assert!(
            planar.iter().all(|&sample| sample == 0.0),
            "zeros while filling"
        );
        writer.push(&frames(BLOCK, BLOCK), seconds(BLOCK));
        let (planar, _) = read(&mut reader, 1.0);
        assert_eq!(planar[0], 0.0, "the first frame");
        assert_eq!(planar[BLOCK - 1], (BLOCK - 1) as f32);
        assert_eq!(planar[BLOCK + 1], -1.0, "the right channel is the second");
        assert_eq!(xruns.load(Ordering::Relaxed), 0, "filling is no xrun");
    }

    #[test]
    fn a_short_ring_gives_zeros_an_xrun_and_a_doubled_reserve() {
        let (mut writer, mut reader, xruns) = ring();
        writer.push(&frames(0, 2 * BLOCK), 0.0);
        read(&mut reader, 1.0);
        read(&mut reader, 1.0);
        writer.push(&frames(2 * BLOCK, 10), 0.0);
        let (planar, _) = read(&mut reader, 1.0);
        assert_eq!(planar[9], (2 * BLOCK + 9) as f32, "what the ring holds");
        assert_eq!(planar[10], 0.0, "then zeros");
        assert_eq!(xruns.load(Ordering::Relaxed), 1);
        writer.push(&frames(0, 2 * BLOCK), 0.0);
        let (planar, _) = read(&mut reader, 1.0);
        assert!(
            planar.iter().all(|&sample| sample == 0.0),
            "after a short read the ring fills to a block and twice the reserve",
        );
        writer.push(&frames(2 * BLOCK, BLOCK), 0.0);
        let (planar, _) = read(&mut reader, 1.0);
        assert_eq!(planar[1], 1.0, "then reads from the oldest");
        assert_eq!(xruns.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn an_overfull_ring_drops_the_oldest() {
        let (mut writer, mut reader, xruns) = ring();
        writer.push(&frames(0, 4 * BLOCK + 1), 0.0);
        let (planar, _) = read(&mut reader, 1.0);
        assert_eq!(
            planar[0],
            (2 * BLOCK + 1) as f32,
            "down to a block and the reserve, the newest kept",
        );
        assert_eq!(xruns.load(Ordering::Relaxed), 1);
        writer.push(&frames(0, MIN_FRAMES), 0.0);
        assert_eq!(
            xruns.load(Ordering::Relaxed),
            2,
            "what a stalled output leaves no room for is dropped",
        );
    }

    #[test]
    fn bursts_settle_once_the_reserve_holds_them() {
        let (mut writer, mut reader, xruns) = ring();
        let burst = 4 * BLOCK;
        let mut settled_at = None;
        for round in 0..10 {
            writer.push(&frames(0, burst), 0.0);
            let before = xruns.load(Ordering::Relaxed);
            for _ in 0..burst / BLOCK {
                read(&mut reader, 1.0);
            }
            if xruns.load(Ordering::Relaxed) == before {
                settled_at.get_or_insert(round);
            } else {
                settled_at = None;
            }
        }
        assert!(
            settled_at.is_some_and(|round| round < 6),
            "the reserve grows to the burst: {settled_at:?}",
        );
    }
}
