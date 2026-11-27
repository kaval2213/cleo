use std::any::Any;
use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;

/// The callback sees at most this many channels each way; a device's others stay silent or
/// unread. shortcut: fixed views on the stack, raise it when a device needs more.
pub const MAX_CHANNELS: usize = 32;

/// The rates a device is offered at, of those it supports.
pub const RATES: [u32; 6] = [44100, 48000, 88200, 96000, 176400, 192000];

/// One device of a host, with what its default configurations allow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub host: String,
    /// The host's own id, unique and kept across runs; names repeat (ALSA's `hw` and `plughw`).
    pub id: String,
    pub name: String,
    pub inputs: u16,
    pub outputs: u16,
    /// Of `RATES`, those some configuration of the device takes.
    pub rates: Vec<u32>,
    pub default_rate: Option<u32>,
    /// `None` when the host does not say.
    pub block_frames: Option<RangeInclusive<u32>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Device {
    Default,
    /// A `DeviceInfo::id` of the request's host.
    Id(String),
}

/// What to open: the output, and the input if any, on one host, at one rate and block size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamRequest {
    /// `None` is the system's default host.
    pub host: Option<String>,
    pub output: Device,
    pub input: Option<Device>,
    pub rate: u32,
    pub block_frames: u32,
}

/// The callback's timing, in frames at the stream's rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// From the callback to the block's first frame playing.
    pub output_latency_frames: usize,
    /// From the capture of the block's first input frame to the block's first frame playing:
    /// both streams' latency and the input ring's fill. 0 without input.
    pub round_trip_frames: usize,
}

/// The duplex callback: planar input and output channels of `frames` frames, at most the block
/// size. It runs on the output's audio thread.
pub type Process = Box<dyn FnMut(&[&[f32]], &mut [&mut [f32]], usize, Timing) + Send>;

/// What a stream reports while it runs, besides xruns, which `Streams` counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    /// The thread kept its normal priority; the stream plays on.
    RealtimeDenied(String),
    /// The device is gone or the stream must be rebuilt (a rate change, say).
    Lost(String),
    Error(String),
}

/// Open streams; dropping it closes them.
pub struct Streams {
    pub rate: u32,
    pub block_frames: u32,
    pub inputs: usize,
    pub outputs: usize,
    pub(crate) xruns: Arc<AtomicU64>,
    pub(crate) events: Receiver<StreamEvent>,
    pub(crate) _handles: Box<dyn Any>,
}

impl Streams {
    /// Every xrun since the streams opened: the hosts' own reports, the output's late blocks
    /// where the host reports none, and the input ring's.
    pub fn xruns(&self) -> u64 {
        self.xruns.load(Ordering::Relaxed)
    }

    /// The events since the last call.
    pub fn events(&self) -> impl Iterator<Item = StreamEvent> + '_ {
        self.events.try_iter()
    }
}

/// An audio backend: its hosts' devices, and duplex streams on them.
pub trait Audio {
    fn devices(&self) -> Vec<DeviceInfo>;
    fn open(&self, request: &StreamRequest, process: Process) -> Result<Streams, AudioError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    NoHost(String),
    /// `None`: the host has no default device that way.
    NoDevice(Option<String>),
    /// The system's reason.
    Device(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHost(host) => write!(f, "no audio host {host}"),
            Self::NoDevice(Some(id)) => write!(f, "no audio device {id}"),
            Self::NoDevice(None) => f.write_str("no default audio device"),
            Self::Device(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for AudioError {}
