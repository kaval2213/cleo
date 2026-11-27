//! Cleo's audio and MIDI devices: the audio trait and its cpal backend, MIDI ports through midir.

mod audio;
#[cfg(feature = "test-util")]
pub mod clock;
mod cpal_host;
mod midi;
mod ring;
#[cfg(target_os = "linux")]
mod sigxcpu;

pub use audio::{
    Audio, AudioError, Device, DeviceInfo, MAX_CHANNELS, Process, RATES, StreamEvent,
    StreamRequest, Streams, Timing,
};
pub use cpal_host::Cpal;
pub use midi::{
    MidiError, MidiIn, MidiOut, MidiSender, input_ports, open_input, open_output, output_ports,
};
