//! Cleo's audio-thread graph: the transport, track playback, the strips, sends and master, and
//! the routing to and from the driver's channels.

mod beatrice;
#[cfg(test)]
mod counting_alloc;
mod engine;
mod lanes;
mod load;
mod midi;
mod pool;
mod preview;
mod record;
mod remote;
mod render;
mod sequence;
mod strip;
mod sync;
mod tap;
mod track;
mod transport;

pub use beatrice::ChordPatterns;
pub use engine::{Engine, EngineSetup};
pub use lanes::{Control, Lane};
pub use load::CpuLoad;
pub use midi::{Learned, MidiInput, PortId};
pub use preview::Preview;
pub use record::Recorded;
pub use remote::{Command, NodeId, Remote, SendSettings, StripId};
pub use render::{RENDER_BLOCK, RENDER_RATES, RenderProgress};
pub use sequence::{SeqEvent, SeqKind, Sequence};
pub use strip::{Band, StripControl, StripSettings, StripValues};
pub use sync::{SyncMessage, SyncMode, SyncOut};
pub use tap::{Beat, CHUNK, Chunk, TapId, TapPoint, TapRings};
pub use track::{MuteScore, PatternPresets, PatternScore};
pub use transport::{BARS, TEMPO, Tick, Timeline, TransportValues};
