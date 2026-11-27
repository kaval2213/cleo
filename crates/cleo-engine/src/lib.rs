//! Cleo's audio-thread graph: the transport, track playback, the strips, sends and master, and
//! the routing to and from the driver's channels.

#[cfg(test)]
mod counting_alloc;
mod strip;

pub use strip::{Band, Strip};
