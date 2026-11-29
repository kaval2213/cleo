//! Each audio thread's worst block of the last second, as a share of the block's time.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

/// What the UI reads: the callback's thread first, then each worker.
#[derive(Debug)]
pub struct CpuLoad(Box<[AtomicU32]>);

impl CpuLoad {
    /// Each thread's worst block of the last second over the block's time: 1 is the whole block.
    pub fn threads(&self) -> impl Iterator<Item = f32> + '_ {
        self.0
            .iter()
            .map(|share| f32::from_bits(share.load(Relaxed)))
    }
}

/// The audio thread's side: the worst share of each thread in the running second.
pub(crate) struct LoadMeter {
    published: Arc<CpuLoad>,
    worst: Box<[f32]>,
    fs: f64,
    /// Frames of the running second so far.
    frames: usize,
}

impl LoadMeter {
    pub(crate) fn new(threads: usize, fs: f64) -> Self {
        Self {
            published: Arc::new(CpuLoad((0..threads).map(|_| AtomicU32::new(0)).collect())),
            worst: vec![0.0; threads].into_boxed_slice(),
            fs,
            frames: 0,
        }
    }

    pub(crate) fn published(&self) -> &Arc<CpuLoad> {
        &self.published
    }

    /// A block of `frames` and how long each thread worked on it, in the order of `CpuLoad`.
    pub(crate) fn record(&mut self, frames: usize, busy: impl Iterator<Item = Duration>) {
        let block = frames as f64 / self.fs;
        for (worst, busy) in self.worst.iter_mut().zip(busy) {
            *worst = worst.max((busy.as_secs_f64() / block) as f32);
        }
        self.frames += frames;
        if self.frames as f64 >= self.fs {
            for (published, worst) in self.published.0.iter().zip(&mut self.worst) {
                published.store(worst.to_bits(), Relaxed);
                *worst = 0.0;
            }
            self.frames = 0;
        }
    }
}
