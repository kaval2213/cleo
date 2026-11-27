//! The DSP blocks Cleo's modules and engine are built from.

mod attack_decay;
mod glide;
mod level;
mod noise;
mod smoother;
#[cfg(any(test, feature = "test-util"))]
pub mod test_util;
pub mod time;

pub use attack_decay::{ATTACK_END, AttackDecay, AttackDecayRates, END_LEVEL};
pub use glide::Glide;
pub use level::{Level, SILENCE_DB};
pub use noise::Noise;
pub use smoother::Smoother;

/// A buffer of `len` default values whose pages are written now, off the audio thread: a zeroed
/// allocation would map them at the audio thread's first write.
pub fn written_buffer<T: Copy + Default>(len: usize) -> Vec<T> {
    let mut buffer = Vec::with_capacity(len);
    // black_box keeps the compiler from turning the writes into a zeroed allocation.
    buffer.resize(len, std::hint::black_box(T::default()));
    buffer
}
