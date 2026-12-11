//! The DSP blocks Cleo's modules and engine are built from.

mod arp4072;
mod attack_decay;
mod blep;
mod cem3310;
mod cem3320;
mod cem3340;
mod denormal;
pub mod dk;
mod glide;
mod ig00156;
mod interpolator;
mod ir3109;
mod korg35;
mod level;
mod lfo;
pub mod linear;
pub mod math;
pub mod nodal;
mod noise;
mod oversampler;
mod smoother;
mod stretch;
mod svf;
#[cfg(any(test, feature = "test-util"))]
pub mod test_util;
pub mod time;

pub use arp4072::{Arp4072, Arp4072Parts};
pub use attack_decay::{ATTACK_END, AttackDecay, AttackDecayRates, END_LEVEL};
pub use blep::{BAND_EDGE, Blep, BlepEdges, BlepTable, LATENCY, Wave};
pub use cem3310::{CEM3310_PEAK_V, Cem3310, Cem3310Rates};
pub use cem3320::{Cem3320, Cem3320Parts, Hiss, buffer, cell_floor};
pub use cem3340::{Cem3340, Cem3340Out};
pub use denormal::DenormalGuard;
pub use glide::Glide;
pub use ig00156::{Ig00156, Ig00156Out, ig00156_hz, ig00156_q};
pub use interpolator::{Interpolator, Kernel, fixed_point};
pub use ir3109::{CORNER_LIMIT, FirstNode, Ir3109, solve_ladder};
pub use korg35::{Korg35, Korg35Control, Korg35Parts};
pub use level::{Level, SILENCE_DB};
pub use lfo::{Lfo, LfoWave};
pub use noise::Noise;
pub use oversampler::{Adaa1, MAX_FACTOR, Oversampler};
pub use smoother::Smoother;
pub use stretch::{Search, Stretch};
pub use svf::{Response, Svf};

/// A buffer of `len` default values whose pages are written now, off the audio thread: a zeroed
/// allocation would map them at the audio thread's first write.
pub fn written_buffer<T: Copy + Default>(len: usize) -> Vec<T> {
    let mut buffer = Vec::with_capacity(len);
    // black_box keeps the compiler from turning the writes into a zeroed allocation.
    buffer.resize(len, std::hint::black_box(T::default()));
    buffer
}
