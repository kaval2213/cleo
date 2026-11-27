//! Cleo's audio and MIDI devices: the audio trait and its cpal backend.

mod audio;
mod cpal_host;
mod ring;
#[cfg(target_os = "linux")]
mod sigxcpu;

pub use audio::{
    Audio, AudioError, Device, DeviceInfo, MAX_CHANNELS, Process, RATES, StreamEvent,
    StreamRequest, Streams, Timing,
};
pub use cpal_host::Cpal;
