use crate::beatrice::ChordPatterns;
use crate::engine::{Engine, EngineSetup, Node, Room};
use crate::lanes::{Control, Lane};
use crate::load::CpuLoad;
use crate::midi::{self, InputQueues, Learned, MidiInput, PortId};
use crate::preview::Preview;
use crate::record::{RECORDED, Recorded, Recorder};
use crate::sequence::Sequence;
use crate::strip::{StripControl, StripValues};
use crate::sync::{SyncMode, SyncOut, Synchroniser};
use crate::tap::{self, Tap, TapId, TapPoint, TapRings};
use crate::track::{MuteScore, PatternPresets, PatternScore};
use crate::transport::{Timeline, TransportValues};
use cleo_module::{Midi, Module, ModuleType};
use rtrb::{Consumer, Producer, PushError, RingBuffer};
use std::any::Any;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};

pub(crate) const QUEUE: usize = 4096;
const FIRST_NODES: usize = 64;
const FIRST_JOBS: usize = 128;

/// A module's strip, chosen by the UI; stays the module's while it lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StripId {
    Master,
    Node(NodeId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendSettings {
    /// An effect after the strip in the send graph: the model refuses loops.
    pub target: NodeId,
    /// Before the equaliser, volume and pan, silent while muted; otherwise the strip's output.
    pub pre: bool,
    /// The volume law, 0 sends nothing.
    pub level: u8,
}

#[derive(Debug)]
pub enum Command {
    Strip {
        strip: StripId,
        control: StripControl,
    },
    /// `None` fades the slot's send out, then disconnects it.
    Send {
        node: NodeId,
        slot: usize,
        send: Option<SendSettings>,
    },
    /// Fades the strip and the sends to it out, then hands the module back.
    Remove(NodeId),
    /// The driver inputs mixed into one of the module's two inputs.
    PlugInputs {
        node: NodeId,
        channel: usize,
        driver: Box<[usize]>,
    },
    /// What a driver output plays, unplugging what played there; a strip's channel 0 or 1.
    PlugOutput {
        driver: usize,
        source: Option<(StripId, usize)>,
    },
    /// A driver input's linear gain, shared by every module plugged to it.
    InputGain {
        driver: usize,
        gain: f32,
    },
    /// Ignored as slave, like `Stop`: the master's start, continue and stop play.
    Play,
    /// Ends recording; every module stops its notes.
    Stop,
    /// To a position in bars; every module stops its notes.
    Locate(f64),
    Record(bool),
    /// Bars `start` to before `end`.
    Loop {
        on: bool,
        start: u16,
        end: u16,
    },
    /// 0–100 %.
    Shuffle(u8),
    Timeline(Box<Timeline>),
    PatternScore {
        node: NodeId,
        score: Box<PatternScore>,
    },
    MuteScore {
        node: NodeId,
        score: Box<MuteScore>,
    },
    /// Replaces every sequence of the track; what played already does not play again.
    Sequences {
        node: NodeId,
        sequences: Box<[Sequence]>,
    },
    /// What each pattern recalls as it starts: Play, a locate, a selection, a score entry.
    PatternPresets {
        node: NodeId,
        presets: Box<PatternPresets>,
    },
    /// Plays at once while stopped, from the next bar start while playing.
    SelectPattern {
        node: NodeId,
        pattern: u8,
    },
    BeatricePatterns(Box<ChordPatterns>),
    BeatriceScore(Box<PatternScore>),
    /// Like `SelectPattern`.
    SelectBeatricePattern(u8),
    /// Whether the track takes Beatrice's chords; off sends C major once. Ignored for a type
    /// that cannot follow.
    Follow {
        node: NodeId,
        on: bool,
    },
    /// Replaces a control's lane; `None` empties it. A module parameter's lane is a node's.
    Lane {
        strip: StripId,
        control: Control,
        lane: Option<Box<Lane>>,
    },
    /// Pressed or released: a held control skips its lane, a released one for its touch window
    /// (0.5 s a strip's, 0.25 s a module parameter's).
    Touch {
        strip: StripId,
        control: Control,
        held: bool,
    },
    /// A module parameter's value from the UI, at the next block's first frame.
    Param {
        node: NodeId,
        index: u16,
        value: f32,
    },
    /// A channel message from the UI to one node, at the next block's first frame, whatever the
    /// track's channel and arming.
    Midi {
        node: NodeId,
        midi: Midi,
    },
    /// An instrument's channel 0–15, `None` for All, which takes MIDI input only while armed.
    TrackMidi {
        node: NodeId,
        channel: Option<u8>,
        armed: bool,
    },
    /// What the port sent but the engine did not take is dropped.
    CloseMidiInput(PortId),
    /// Every learned control, replacing the table: a matching CC moves its controls and reaches
    /// no track.
    Learned(Box<[Learned]>),
    /// While on, the next CC reaches no track and comes back as `Recorded::Controller`; it turns
    /// learning off.
    LearnNext(bool),
    /// The latency 0–150 ms delays every clock and transport message a master sends; a slave
    /// plays that much ahead of the clocks it receives.
    Sync {
        mode: SyncMode,
        latency_ms: u8,
    },
    /// Its rings get nothing more and go back with the tap.
    CloseTap(TapId),
    /// Starts a preview, stopping the one playing; `None` stops it.
    Preview(Option<Preview>),
    /// The module's own data for `Module::edit`, at the next block's start.
    Edit {
        node: NodeId,
        edit: Box<dyn Any + Send>,
    },
}

pub(crate) enum Message {
    Command(Command),
    /// A vector of the one node.
    Add(Vec<Node>),
    /// More room, so adding never allocates on the audio thread.
    Grow(Room),
    MidiInput(PortId, InputQueues),
    OpenTap(Tap),
}

/// What the engine replaced or removed, dropped on the UI thread.
pub(crate) enum Garbage {
    /// A removed node in its vector of one.
    Node(Vec<Node>),
    Room(Room),
    Plugs(Box<[usize]>),
    Timeline(Box<Timeline>),
    PatternScore(Box<PatternScore>),
    PatternPresets(Box<PatternPresets>),
    BeatricePatterns(Box<ChordPatterns>),
    MuteScore(Box<MuteScore>),
    Sequences(Box<[Sequence]>),
    Lane(Option<Box<Lane>>),
    MidiInput(InputQueues),
    Learned(Box<[Learned]>),
    Tap(Tap),
    Preview(Preview),
    Edit(Box<dyn Any + Send>),
}

/// The UI's end of the engine: commands in, garbage back.
pub struct Remote {
    pub(crate) commands: Producer<Message>,
    /// What did not fit in the queue, sent in order as room frees.
    pending: VecDeque<Message>,
    garbage: Consumer<Garbage>,
    recorded: Consumer<Recorded>,
    setup: EngineSetup,
    master: Arc<StripValues>,
    /// Her playing and queued patterns.
    beatrice: Arc<StripValues>,
    /// Each node's, until the engine hands the node back.
    values: Vec<(NodeId, Arc<StripValues>)>,
    transport: Arc<TransportValues>,
    cpu_load: Arc<CpuLoad>,
    input_peaks: Arc<[AtomicU32]>,
    pub(crate) nodes: usize,
    capacity: usize,
    /// The nodes' jobs: each strip and voice group.
    jobs: usize,
    job_capacity: usize,
    midi_dropped: Arc<AtomicU64>,
    sync_out: Option<Consumer<SyncOut>>,
    sync_dropped: Arc<AtomicU64>,
    next_port: u16,
    /// Open in the engine, or on the way there or back.
    ports: usize,
    next_tap: u16,
    /// Like `ports`.
    taps: usize,
    previewing: Arc<AtomicBool>,
}

impl Engine {
    pub fn new(setup: EngineSetup) -> (Self, Remote) {
        Self::with_queues(setup, QUEUE, RECORDED)
    }

    pub(crate) fn with_queues(
        setup: EngineSetup,
        capacity: usize,
        records: usize,
    ) -> (Self, Remote) {
        let (commands, command_queue) = RingBuffer::new(capacity);
        // Never full: the engine reads a command only while there is room for its garbage.
        let (garbage_queue, garbage) = RingBuffer::new(capacity);
        let (recorder, entries) = Recorder::new(records);
        let sync_dropped = Arc::default();
        let (sync, sync_out) = Synchroniser::new(setup.fs, Arc::clone(&sync_dropped));
        let engine = Engine::build(
            setup,
            Room::new(FIRST_NODES, FIRST_JOBS),
            command_queue,
            garbage_queue,
            recorder,
            sync,
        );
        let master = Arc::clone(engine.master_values());
        let beatrice = Arc::clone(&engine.beatrice.values);
        let previewing = Arc::clone(&engine.previewing);
        let transport = Arc::clone(engine.transport_values());
        let cpu_load = Arc::clone(engine.cpu_load());
        let input_peaks = Arc::clone(engine.input_peaks());
        let remote = Remote {
            commands,
            pending: VecDeque::new(),
            garbage,
            recorded: entries,
            setup,
            master,
            beatrice,
            values: Vec::new(),
            transport,
            cpu_load,
            input_peaks,
            nodes: 0,
            capacity: FIRST_NODES,
            jobs: 0,
            job_capacity: FIRST_JOBS,
            midi_dropped: Arc::default(),
            sync_out: Some(sync_out),
            sync_dropped,
            next_port: 0,
            ports: 0,
            next_tap: 0,
            taps: 0,
            previewing,
        };
        (engine, remote)
    }
}

impl Remote {
    pub fn master(&self) -> &Arc<StripValues> {
        &self.master
    }

    /// `None` for a node not added or already handed back.
    pub fn values(&self, strip: StripId) -> Option<&Arc<StripValues>> {
        match strip {
            StripId::Master => Some(&self.master),
            StripId::Node(id) => (self.values.iter())
                .find(|(node, _)| *node == id)
                .map(|(_, values)| values),
        }
    }

    pub fn transport(&self) -> &Arc<TransportValues> {
        &self.transport
    }

    /// Beatrice's playing and queued patterns.
    pub fn beatrice(&self) -> &Arc<StripValues> {
        &self.beatrice
    }

    pub fn cpu_load(&self) -> &Arc<CpuLoad> {
        &self.cpu_load
    }

    /// A driver input's peak after its gain, linear, as the engine last published it.
    pub fn input_peak(&self, driver: usize) -> f32 {
        f32::from_bits(self.input_peaks[driver].load(Relaxed))
    }

    /// What recording wrote, the learned CCs' values and the learned controllers since the last
    /// call, in order; the model writes them into the song.
    pub fn recorded(&mut self) -> impl Iterator<Item = Recorded> + '_ {
        std::iter::from_fn(|| self.recorded.pop().ok())
    }

    /// The messages every MIDI input dropped since the engine began, its queue full.
    pub fn midi_dropped(&self) -> u64 {
        self.midi_dropped.load(Relaxed)
    }

    /// The clock and transport messages for the MIDI out sender, in due order; `None` once
    /// taken.
    pub fn take_sync_out(&mut self) -> Option<Consumer<SyncOut>> {
        self.sync_out.take()
    }

    /// The messages to the MIDI out sender dropped since the engine began, its queue full.
    pub fn sync_dropped(&self) -> u64 {
        self.sync_dropped.load(Relaxed)
    }

    /// A new port's input end for the backend; `None` while too many are open.
    pub fn add_midi_input(&mut self) -> Option<(PortId, MidiInput)> {
        if self.ports == midi::PORTS {
            return None;
        }
        self.ports += 1;
        let port = PortId(self.next_port);
        self.next_port = self.next_port.wrapping_add(1);
        let (input, queues) = MidiInput::new(Arc::clone(&self.midi_dropped));
        self.queue(Message::MidiInput(port, queues));
        Some((port, input))
    }

    /// A scope's rings of chunks and beats at `point`, filled until `Command::CloseTap`; `None`
    /// while too many are open.
    pub fn open_tap(&mut self, point: TapPoint) -> Option<(TapId, TapRings)> {
        if self.taps == tap::TAPS {
            return None;
        }
        self.taps += 1;
        let id = TapId(self.next_tap);
        self.next_tap = self.next_tap.wrapping_add(1);
        let (tap, rings) = Tap::new(id, point);
        self.queue(Message::OpenTap(tap));
        Some((id, rings))
    }

    /// The engine's rate.
    pub fn fs(&self) -> f64 {
        self.setup.fs
    }

    /// Whether a preview plays, till its end or `Command::Preview(None)`.
    pub fn previewing(&self) -> bool {
        self.previewing.load(Relaxed)
    }

    pub fn send(&mut self, command: Command) {
        self.queue(Message::Command(command));
    }

    /// Adds the module's strip after the others, into the master and with empty sends.
    pub fn add_node(
        &mut self,
        id: NodeId,
        module_type: &ModuleType,
        module: Box<dyn Module>,
    ) -> Arc<StripValues> {
        let node = Node::new(id, module_type, module, &self.setup);
        if (self.nodes == self.capacity) || (self.jobs + node.jobs() > self.job_capacity) {
            self.capacity *= 2;
            self.job_capacity = (2 * self.job_capacity).max(self.jobs + node.jobs());
            self.queue(Message::Grow(Room::new(self.capacity, self.job_capacity)));
        }
        self.nodes += 1;
        self.jobs += node.jobs();
        let values = Arc::clone(node.values());
        self.values.push((id, Arc::clone(&values)));
        self.queue(Message::Add(vec![node]));
        values
    }

    /// Drops the garbage, then sends what waits; the UI calls it each frame.
    pub fn flush(&mut self) {
        while let Ok(garbage) = self.garbage.pop() {
            match garbage {
                Garbage::Node(node) => {
                    self.nodes -= 1;
                    self.jobs -= node[0].jobs();
                    self.values.retain(|(id, _)| *id != node[0].id());
                    drop(node);
                }
                Garbage::Room(room) => drop(room),
                Garbage::Plugs(plugs) => drop(plugs),
                Garbage::Timeline(timeline) => drop(timeline),
                Garbage::PatternScore(score) => drop(score),
                Garbage::PatternPresets(presets) => drop(presets),
                Garbage::BeatricePatterns(patterns) => drop(patterns),
                Garbage::MuteScore(score) => drop(score),
                Garbage::Sequences(sequences) => drop(sequences),
                Garbage::Lane(lane) => drop(lane),
                Garbage::Learned(learned) => drop(learned),
                Garbage::MidiInput(input) => {
                    self.ports -= 1;
                    drop(input);
                }
                Garbage::Tap(tap) => {
                    self.taps -= 1;
                    drop(tap);
                }
                Garbage::Preview(preview) => drop(preview),
                Garbage::Edit(edit) => drop(edit),
            }
        }
        while let Some(message) = self.pending.pop_front() {
            if let Err(PushError::Full(message)) = self.commands.push(message) {
                self.pending.push_front(message);
                break;
            }
        }
    }

    fn queue(&mut self, message: Message) {
        self.pending.push_back(message);
        self.flush();
    }
}
