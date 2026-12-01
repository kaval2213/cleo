use crate::beatrice::{Beatrice, ChordPatterns};
use crate::lanes::{Control, Lane, Lanes, StripChange, StripLanes, sixteenths};
use crate::load::{CpuLoad, LoadMeter};
use crate::midi::{self, InputQueues, Learned, PortId};
use crate::pool::{EMPTY, Groups, Pool};
use crate::preview::{Player, Preview};
use crate::record::{Recorded, Recorder};
use crate::remote::{Command, Garbage, Message, NodeId, SendSettings, StripId};
use crate::strip::{
    Strip, StripControl, StripSettings, StripValues, approach, meter_fall, ramp_factor, volume_gain,
};
use crate::sync::{self, SyncMessage, SyncMode, Synchroniser};
use crate::tap::{self, Beat, Tap, TapId, TapPoint};
use crate::track::{Cues, PatternScore, Track};
use crate::transport::{Playhead, TransportValues, max_ticks};
use cleo_dsp::written_buffer;
use cleo_module::{Block, Midi, Module, ModuleType, Transport, VoiceGroup};
use rtrb::{Consumer, Producer};
use std::any::Any;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct EngineSetup {
    pub fs: f64,
    pub max_block: usize,
    pub driver_inputs: usize,
    pub driver_outputs: usize,
    /// The threads beside the callback's that render the strips and voice groups.
    pub workers: usize,
    /// The workers ask for realtime priority: a device plays the engine. Not offline, where
    /// blocks follow at once and a realtime worker that never sleeps for one buffer's time is
    /// stopped by `SIGXCPU` (`RTKit`'s `RLIMIT_RTTIME`).
    pub realtime: bool,
}

/// The audio thread's graph: the module strips in send order, the master, the driver's channels.
pub struct Engine {
    pub(crate) fs: f64,
    pub(crate) max_block: usize,
    ramp: f32,
    commands: Consumer<Message>,
    garbage: Producer<Garbage>,
    recorder: Recorder,
    sync: Synchroniser,
    nodes: Vec<Node>,
    /// Indices into `nodes`, every strip after the strips sending to it.
    order: Vec<usize>,
    /// Each node's senders `(node, send slot)` at its `senders` range, in send order.
    senders: Vec<(usize, usize)>,
    /// The block's jobs as the pool takes them.
    ready: Box<[AtomicU64]>,
    order_stale: bool,
    pool: Pool,
    load: LoadMeter,
    master: Master,
    pub(crate) playhead: Playhead,
    pub(crate) beatrice: Beatrice,
    cues: Cues,
    transport: Arc<TransportValues>,
    driver_inputs: Vec<DriverInput>,
    /// `f32` bits a driver input: its peak after its gain, falling as a strip's meter.
    input_peaks: Arc<[AtomicU32]>,
    meter_fall: f32,
    /// One source a driver output.
    driver_outputs: Vec<Option<(StripId, usize)>>,
    midi_inputs: Vec<(PortId, InputQueues)>,
    /// As slave, the frames of the block's clocks.
    clocks: Vec<usize>,
    learned: Box<[Learned]>,
    /// The next CC is reported to the model instead of routed.
    learn_next: bool,
    /// The last block's first frame, which its MIDI input counts from.
    last_start: Option<Instant>,
    /// The position of the last frame played, `None` while stopped.
    last_position: Option<f64>,
    taps: Vec<Tap>,
    preview: Player,
    pub(crate) previewing: Arc<AtomicBool>,
    /// The block's first frame since the engine began.
    frame: u64,
}

/// Room for the nodes and their jobs, built on the UI thread, so adding a node never allocates
/// on the audio thread.
pub(crate) struct Room {
    nodes: Vec<Node>,
    order: Vec<usize>,
    senders: Vec<(usize, usize)>,
    ready: Box<[AtomicU64]>,
}

impl Room {
    pub(crate) fn new(nodes: usize, jobs: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(nodes),
            order: Vec::with_capacity(nodes),
            senders: Vec::with_capacity(3 * nodes),
            ready: (0..jobs).map(|_| AtomicU64::new(EMPTY)).collect(),
        }
    }
}

/// A module with its strip and the buffers it renders into, built on the UI thread.
pub(crate) struct Node {
    id: NodeId,
    module: Box<dyn Module>,
    inputs: usize,
    strip: Strip,
    track: Track,
    sends: [SendState; 3],
    plugs: [Box<[usize]>; 2],
    input: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    pre: [Vec<f32>; 2],
    post: [Vec<f32>; 2],
    /// Each send's signal times its gain, which the strip it feeds adds to its input.
    pub(crate) sent: [[Vec<f32>; 2]; 3],
    changed_params: Box<[Option<f32>]>,
    indicators: Box<[f32]>,
    values: Arc<StripValues>,
    /// The module's voice groups and its strip.
    jobs: usize,
    pub(crate) senders: Range<usize>,
    /// The block's senders not yet done.
    pub(crate) pending: AtomicUsize,
    pub(crate) groups: Groups,
    /// The one-node vector the node came in, empty while it plays; it goes back in it, so
    /// neither way allocates on the audio thread.
    home: Vec<Node>,
    removed: bool,
    // The send order's bookkeeping: sends still to arrive, and the place in the order.
    waiting: usize,
    position: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct SendState {
    target: Option<NodeId>,
    index: Option<usize>,
    /// Ramping to silence, then disconnected; not an edge of the send order.
    fading: bool,
    pre: bool,
    level: u8,
    gain: f32,
}

struct Master {
    strip: Strip,
    lanes: StripLanes,
    bus: [Vec<f32>; 2],
    pre: [Vec<f32>; 2],
    post: [Vec<f32>; 2],
    values: Arc<StripValues>,
}

struct DriverInput {
    gain: f32,
    target: f32,
    peak: f32,
    buffer: Vec<f32>,
}

fn buffers(max_block: usize) -> [Vec<f32>; 2] {
    [written_buffer(max_block), written_buffer(max_block)]
}

fn part_mut(buffers: &mut [Vec<f32>; 2], range: Range<usize>) -> [&mut [f32]; 2] {
    let [left, right] = buffers;
    [&mut left[range.clone()], &mut right[range]]
}

fn part(buffers: &[Vec<f32>; 2], range: Range<usize>) -> [&[f32]; 2] {
    [&buffers[0][range.clone()], &buffers[1][range]]
}

/// The strip's block in pieces, each lane entry set at its frame.
fn process_strip(
    strip: &mut Strip,
    changes: &[StripChange],
    input: &[Vec<f32>; 2],
    pre: &mut [Vec<f32>; 2],
    post: &mut [Vec<f32>; 2],
    frames: usize,
) {
    let mut start = 0;
    for change in changes {
        if change.frame > start {
            let piece = start..change.frame;
            strip.process(
                part(input, piece.clone()),
                &mut part_mut(pre, piece.clone()),
                &mut part_mut(post, piece),
            );
            start = change.frame;
        }
        if let Some(control) = change.strip_control(strip.settings().equaliser) {
            strip.set(control);
        }
    }
    strip.process(
        part(input, start..frames),
        &mut part_mut(pre, start..frames),
        &mut part_mut(post, start..frames),
    );
}

impl Node {
    pub(crate) fn new(
        id: NodeId,
        module_type: &ModuleType,
        mut module: Box<dyn Module>,
        setup: &EngineSetup,
    ) -> Self {
        let jobs = 1 + module.groups().len();
        let strip = Strip::new(setup.fs);
        let values = Arc::new(StripValues::new(
            module_type.params,
            module_type.indicators.len(),
        ));
        values.publish(&strip, [0; 3]);
        Self {
            id,
            module,
            inputs: module_type.inputs,
            strip,
            track: Track::new(
                id,
                module_type,
                setup.fs,
                max_ticks(setup.fs, setup.max_block),
            ),
            sends: [SendState::default(); 3],
            plugs: [Box::new([]), Box::new([])],
            input: buffers(setup.max_block),
            output: buffers(setup.max_block),
            pre: buffers(setup.max_block),
            post: buffers(setup.max_block),
            sent: std::array::from_fn(|_| buffers(setup.max_block)),
            changed_params: vec![None; module_type.params.len()].into_boxed_slice(),
            indicators: vec![0.0; module_type.indicators.len()].into_boxed_slice(),
            values,
            jobs,
            senders: 0..0,
            pending: AtomicUsize::new(0),
            groups: Groups::default(),
            home: Vec::new(),
            removed: false,
            waiting: 0,
            position: 0,
        }
    }

    pub(crate) fn id(&self) -> NodeId {
        self.id
    }

    /// The block's strip, parameters and patterns, for the UI.
    fn publish(&self) {
        self.values.publish(&self.strip, self.send_levels());
        self.values.publish_params(&self.track.events);
        self.values.publish_indicators(&self.indicators);
        let (pattern, queued) = self.track.patterns.state();
        self.values.publish_pattern(pattern, queued);
    }

    pub(crate) fn values(&self) -> &Arc<StripValues> {
        &self.values
    }

    fn send_levels(&self) -> [u8; 3] {
        self.sends
            .map(|send| if send.target.is_some() { send.level } else { 0 })
    }

    pub(crate) fn jobs(&self) -> usize {
        self.jobs
    }

    /// The strips this one feeds through its sends.
    pub(crate) fn targets(&self) -> impl Iterator<Item = usize> + use<> {
        self.sends.map(|send| send.index).into_iter().flatten()
    }

    /// Adds a sender's send to the module's input.
    pub(crate) fn gather(&mut self, sent: &[Vec<f32>; 2], frames: usize) {
        for (input, sent) in self.input.iter_mut().zip(sent) {
            for (y, x) in input[..frames].iter_mut().zip(&sent[..frames]) {
                *y += x;
            }
        }
    }

    /// The module, the strip after it and the sends; for a module with voice groups only its
    /// `begin`, returning the groups to render before `end`.
    pub(crate) fn start(
        &mut self,
        frames: usize,
        transport: Transport,
        ramp: f32,
    ) -> &mut [Box<dyn VoiceGroup>] {
        if self.module.groups().is_empty() {
            self.module_block(frames, transport, |module, block| module.process(block));
            self.strip_and_sends(frames, ramp);
            return &mut [];
        }
        self.module_block(frames, transport, |module, block| module.begin(block));
        self.module.groups()
    }

    /// After the voice groups: the module's `end`, the strip and the sends.
    pub(crate) fn end(&mut self, frames: usize, transport: Transport, ramp: f32) {
        self.module_block(frames, transport, |module, block| module.end(block));
        self.strip_and_sends(frames, ramp);
    }

    fn module_block(
        &mut self,
        frames: usize,
        transport: Transport,
        call: impl FnOnce(&mut dyn Module, &mut Block<'_>),
    ) {
        let inputs = part(&self.input, 0..frames);
        let mut block = Block::new(
            &inputs[..self.inputs],
            part_mut(&mut self.output, 0..frames),
            transport,
            &mut self.track.events,
            &mut self.changed_params,
            &mut self.indicators,
        );
        call(self.module.as_mut(), &mut block);
    }

    fn strip_and_sends(&mut self, frames: usize, ramp: f32) {
        process_strip(
            &mut self.strip,
            &self.track.strip_lanes.changes,
            &self.output,
            &mut self.pre,
            &mut self.post,
            frames,
        );
        for slot in 0..self.sends.len() {
            self.feed_send(slot, frames, ramp);
        }
    }

    /// The send's signal times its gain into `sent`, each lane entry at its frame.
    fn feed_send(&mut self, slot: usize, frames: usize, ramp: f32) {
        let send = &mut self.sends[slot];
        if send.index.is_none() {
            return;
        }
        let signal = if send.pre { &self.pre } else { &self.post };
        let level = |send: &SendState| {
            if send.fading {
                0.0
            } else {
                volume_gain(send.level)
            }
        };
        let mut target = level(send);
        let mut changes = self
            .track
            .strip_lanes
            .changes
            .iter()
            .filter(|change| change.control == Control::Send(slot))
            .peekable();
        for i in 0..frames {
            while let Some(change) = changes.next_if(|change| change.frame == i) {
                send.level = change.value.min(127);
                target = level(send);
            }
            send.gain = approach(send.gain, target, ramp);
            for (sent, x) in self.sent[slot].iter_mut().zip(signal) {
                sent[i] = x[i] * send.gain;
            }
        }
    }
}

impl Engine {
    pub(crate) fn build(
        setup: EngineSetup,
        room: Room,
        commands: Consumer<Message>,
        garbage: Producer<Garbage>,
        recorder: Recorder,
        sync: Synchroniser,
    ) -> Self {
        let strip = Strip::new(setup.fs);
        let values = Arc::new(StripValues::default());
        values.publish(&strip, [0; 3]);
        let mut driver_outputs = vec![None; setup.driver_outputs];
        for (channel, output) in driver_outputs.iter_mut().take(2).enumerate() {
            *output = Some((StripId::Master, channel));
        }
        Self {
            fs: setup.fs,
            max_block: setup.max_block,
            ramp: ramp_factor(setup.fs) as f32,
            commands,
            garbage,
            recorder,
            sync,
            nodes: room.nodes,
            order: room.order,
            senders: room.senders,
            ready: room.ready,
            order_stale: false,
            pool: Pool::new(setup.workers, setup.realtime, setup.fs, setup.max_block),
            load: LoadMeter::new(1 + setup.workers, setup.fs),
            master: Master {
                strip,
                lanes: StripLanes::new(setup.fs, max_ticks(setup.fs, setup.max_block)),
                bus: buffers(setup.max_block),
                pre: buffers(setup.max_block),
                post: buffers(setup.max_block),
                values,
            },
            playhead: Playhead::new(setup.fs, setup.max_block),
            beatrice: Beatrice::new(max_ticks(setup.fs, setup.max_block)),
            cues: Cues::default(),
            transport: Arc::default(),
            driver_inputs: (0..setup.driver_inputs)
                .map(|_| DriverInput {
                    gain: 1.0,
                    target: 1.0,
                    peak: 0.0,
                    buffer: written_buffer(setup.max_block),
                })
                .collect(),
            input_peaks: (0..setup.driver_inputs)
                .map(|_| AtomicU32::default())
                .collect(),
            meter_fall: meter_fall(setup.fs),
            driver_outputs,
            midi_inputs: Vec::with_capacity(midi::PORTS),
            clocks: Vec::with_capacity(sync::ROOM),
            learned: Box::new([]),
            learn_next: false,
            last_start: None,
            last_position: None,
            taps: Vec::with_capacity(tap::TAPS),
            preview: Player::default(),
            previewing: Arc::default(),
            frame: 0,
        }
    }

    pub(crate) fn master_values(&self) -> &Arc<StripValues> {
        &self.master.values
    }

    pub(crate) fn transport_values(&self) -> &Arc<TransportValues> {
        &self.transport
    }

    pub(crate) fn input_peaks(&self) -> &Arc<[AtomicU32]> {
        &self.input_peaks
    }

    pub(crate) fn cpu_load(&self) -> &Arc<CpuLoad> {
        self.load.published()
    }

    /// The device's round trip from an input frame's capture to an output frame's playback,
    /// which the modules get in their transport; the audio callback sets it before `process`.
    pub fn set_input_latency(&mut self, frames: usize) {
        self.playhead.input_latency_frames = frames;
    }

    /// Renders `frames` frames of the driver's channels, in blocks of at most the largest;
    /// `now` is when the call began, which MIDI input is placed against.
    pub fn process(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        frames: usize,
        now: Instant,
    ) {
        let mut start = 0;
        while start < frames {
            let end = frames.min(start + self.max_block);
            let at = now + Duration::from_secs_f64(start as f64 / self.fs);
            let begun = Instant::now();
            self.process_block(inputs, outputs, start..end, at);
            let busy = std::iter::once(begun.elapsed()).chain(self.pool.take_busy());
            self.load.record(end - start, busy);
            start = end;
        }
    }

    /// The block's driver inputs through their gains, metered.
    fn read_inputs(&mut self, inputs: &[&[f32]], range: Range<usize>) {
        let published = self.input_peaks.iter();
        for ((channel, input), peak) in self.driver_inputs.iter_mut().enumerate().zip(published) {
            let source = inputs.get(channel).map(|source| &source[range.clone()]);
            for (i, y) in input.buffer[..range.len()].iter_mut().enumerate() {
                input.gain = approach(input.gain, input.target, self.ramp);
                *y = source.map_or(0.0, |source| source[i]) * input.gain;
                input.peak = y.abs().max(input.peak * self.meter_fall);
            }
            peak.store(input.peak.to_bits(), Relaxed);
        }
    }

    fn process_block(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        range: Range<usize>,
        start: Instant,
    ) {
        self.sync.begin(start);
        // Each command leaves at most one piece of garbage, so the garbage queue never fills.
        while self.garbage.slots() > 0 {
            let Ok(message) = self.commands.pop() else {
                break;
            };
            self.apply(message);
        }
        self.hand_back_faded();
        if self.order_stale {
            self.sort();
        }
        let frames = range.len();
        self.follow_master(start, frames);
        let transport = self.playhead.advance(frames, &self.clocks);
        let (recorder, values) = (&mut self.recorder, &self.transport);
        self.beatrice
            .fill(self.cues, &transport, &self.playhead, |recorded| {
                recorder.push(recorded, values);
            });
        self.play_tracks(&transport, frames);
        self.tap_beats(&transport);
        let jump = jump_back(self.last_position, self.playhead.positions());
        self.sync.clocks(
            self.playhead.timeline(),
            &transport,
            self.playhead.ticks(),
            jump.map(|(frame, _)| frame),
        );
        self.take_midi(
            start,
            frames,
            transport.playing && transport.recording,
            jump,
        );
        self.last_start = Some(start);
        self.last_position = self.playhead.positions().last().copied();
        self.cues = Cues {
            start: self.cues.start && !transport.playing,
            ..Cues::default()
        };
        self.read_inputs(inputs, range.clone());
        for node in &mut self.nodes {
            for (input, plugs) in node.input.iter_mut().zip(&node.plugs) {
                input[..frames].fill(0.0);
                for driver in plugs.iter().filter_map(|&d| self.driver_inputs.get(d)) {
                    for (y, x) in input.iter_mut().zip(&driver.buffer[..frames]) {
                        *y += x;
                    }
                }
            }
        }
        for bus in &mut self.master.bus {
            bus[..frames].fill(0.0);
        }
        self.pool.run(
            &mut self.nodes,
            &self.senders,
            &self.ready,
            frames,
            transport,
            self.ramp,
        );
        for &i in &self.order {
            for (bus, post) in self.master.bus.iter_mut().zip(&self.nodes[i].post) {
                for (y, x) in bus.iter_mut().zip(&post[..frames]) {
                    *y += x;
                }
            }
        }
        for send in self.nodes.iter_mut().flat_map(|node| &mut node.sends) {
            if send.fading && (send.gain == 0.0) {
                *send = SendState::default();
                self.order_stale = true;
            }
        }
        let master = &mut self.master;
        process_strip(
            &mut master.strip,
            &master.lanes.changes,
            &master.bus,
            &mut master.pre,
            &mut master.post,
            frames,
        );
        self.preview_and_tap(frames);
        for (channel, output) in outputs.iter_mut().enumerate() {
            let output = &mut output[range.clone()];
            match self.driver_output_source(channel) {
                Some(source) => output.copy_from_slice(&source[..frames]),
                None => output.fill(0.0),
            }
        }
        for node in &self.nodes {
            node.publish();
        }
        self.master.values.publish(&self.master.strip, [0; 3]);
        self.beatrice.publish();
        self.transport.publish(&self.playhead.transport());
        self.previewing.store(self.preview.playing(), Relaxed);
    }

    /// The beats starting in the block; `transport` is at its first frame.
    fn tap_beats(&mut self, transport: &Transport) {
        let beats = sixteenths(self.cues, transport, self.playhead.ticks())
            .filter(|&(_, _, sixteenth)| sixteenth % 4 == 0);
        for (frame, bar, sixteenth) in beats {
            for tap in &mut self.taps {
                tap.beat(Beat {
                    frame: self.frame + frame as u64,
                    bar,
                    beat: sixteenth / 4,
                });
            }
        }
    }

    /// After the master strip: the preview into the master, then the open taps.
    fn preview_and_tap(&mut self, frames: usize) {
        self.preview.mix(&mut self.master.post, frames);
        if self.preview.ended() && (self.garbage.slots() > 0) {
            self.discard_preview(None);
        }
        for tap in &mut self.taps {
            let source = tap_source(&self.nodes, &self.master, tap.point, frames);
            tap.push(source, frames, self.frame);
        }
        self.frame += frames as u64;
    }

    /// Each track's events, strip changes and recording for the block; `transport` is at its
    /// first frame.
    fn play_tracks(&mut self, transport: &Transport, frames: usize) {
        let recording = transport.playing && transport.recording;
        for node in &mut self.nodes {
            // shortcut: a muted bar mutes from the first block starting in it, up to a block late;
            // split the strip's block at bar starts if the late edge is heard.
            node.strip.mute_bar(node.track.muted(transport));
            node.track.fill(
                self.cues,
                transport,
                &self.playhead,
                &self.beatrice.chords,
                frames,
            );
            for recorded in node.track.recorded.drain(..) {
                self.recorder.push(recorded, &self.transport);
            }
            if recording {
                let settings = node.strip.settings();
                self.recorder.record_strip(
                    StripId::Node(node.id),
                    &node.track.strip_lanes.lanes,
                    |control| strip_value(settings, &node.sends, control),
                    sixteenths(self.cues, transport, self.playhead.ticks()),
                    &self.transport,
                );
            }
            node.track.strip_lanes.lanes.elapse(frames);
        }
        self.master
            .lanes
            .fill(self.cues, transport, self.playhead.ticks());
        if recording {
            let settings = self.master.strip.settings();
            self.recorder.record_strip(
                StripId::Master,
                &self.master.lanes.lanes,
                |control| strip_value(settings, &[], control),
                sixteenths(self.cues, transport, self.playhead.ticks()),
                &self.transport,
            );
        }
        self.master.lanes.lanes.elapse(frames);
    }

    /// As slave, the clock and transport received before the block's `start`: start, continue,
    /// stop and song position act at the block's first frame, each clock at its offset from the
    /// last block's start, like the input to the tracks. Otherwise they are dropped.
    fn follow_master(&mut self, start: Instant, frames: usize) {
        self.clocks.clear();
        let previous = self.last_start.unwrap_or(start);
        for p in 0..self.midi_inputs.len() {
            while self.clocks.len() < sync::ROOM {
                let queue = &mut self.midi_inputs[p].1.sync;
                if !queue.peek().is_ok_and(|received| received.at < start) {
                    break;
                }
                let Ok(received) = queue.pop() else {
                    break;
                };
                if !self.sync.following() {
                    continue;
                }
                if received.message == SyncMessage::Clock {
                    if let Some(tempo) = self.sync.measure(received.at) {
                        self.playhead.follow_tempo(tempo);
                    }
                    let frame = frame_at(received.at, previous, self.fs, frames);
                    self.clocks.push(frame);
                } else {
                    // The clocks before it were the transport's before the block.
                    self.clocks.clear();
                    self.follow_transport(received.message);
                }
            }
        }
        self.clocks.sort_unstable();
    }

    fn follow_transport(&mut self, message: SyncMessage) {
        match message {
            SyncMessage::Start => {
                self.locate(0.0);
                self.resume();
            }
            SyncMessage::Continue => self.resume(),
            SyncMessage::Stop => self.stop(),
            SyncMessage::SongPosition(sixteenths) => {
                self.locate(sync::position_at(self.playhead.timeline(), sixteenths));
            }
            SyncMessage::Clock => unreachable!("clocks step the playhead"),
        }
    }

    fn resume(&mut self) {
        self.sync.restart_measure();
        let tempo = self.playhead.transport().tempo_bpm;
        self.playhead.resume(self.sync.lead_ticks(tempo));
        self.play();
    }

    /// The MIDI input received before the block's `start`, at its offset from the last block's
    /// start, so it acts a block late without jitter; while `recording`, also to the model, the
    /// notes it holds ended at `jump`, a jump back's frame and the position before it.
    fn take_midi(
        &mut self,
        start: Instant,
        frames: usize,
        recording: bool,
        jump: Option<(usize, f64)>,
    ) {
        let previous = self.last_start.unwrap_or(start);
        let jump = jump.filter(|_| recording);
        let mut jumped = false;
        let mut room = midi::ROOM;
        for p in 0..self.midi_inputs.len() {
            let port = self.midi_inputs[p].0;
            while room > 0 {
                let input = &mut self.midi_inputs[p].1.channel;
                if !input.peek().is_ok_and(|received| received.at < start) {
                    break;
                }
                let Ok(received) = input.pop() else {
                    break;
                };
                room -= 1;
                let frame = frame_at(received.at, previous, self.fs, frames);
                let midi = received.message;
                if self.take_learned(port, frame, midi) {
                    continue;
                }
                if let Some((at, before)) = jump
                    && (frame >= at)
                    && (!jumped)
                {
                    jumped = true;
                    self.end_held_input(before);
                }
                // Ports are taken one after another, so a later port's input may come from before
                // the jump already ended the notes.
                let ended = jump
                    .filter(|&(at, _)| jumped && (frame < at))
                    .map(|(_, before)| before);
                for node in &mut self.nodes {
                    if node.track.take_midi(frame, midi) && recording {
                        self.recorder.record_midi(
                            node.id,
                            &mut node.track.held_input,
                            midi,
                            self.playhead.positions()[frame],
                            ended,
                            &self.transport,
                        );
                    }
                }
            }
        }
        if let Some((_, before)) = jump
            && (!jumped)
        {
            self.end_held_input(before);
        }
    }

    /// Stop, a locate or record off while recording end the notes recorded input holds where the
    /// song is.
    fn end_recorded_input(&mut self) {
        let transport = self.playhead.transport();
        if transport.playing && transport.recording {
            self.end_held_input(transport.position);
        }
    }

    fn end_held_input(&mut self, position: f64) {
        for node in &mut self.nodes {
            let held = &mut node.track.held_input;
            self.recorder
                .end_held(node.id, held, position, &self.transport);
        }
    }

    /// Whether a CC was learning's or a learned control's, which it moves; either way it goes
    /// no further.
    fn take_learned(&mut self, port: PortId, frame: usize, midi: Midi) -> bool {
        let Midi::Control {
            channel,
            controller,
            value,
        } = midi
        else {
            return false;
        };
        if self.learn_next {
            self.learn_next = false;
            let reported = Recorded::Controller {
                port,
                channel,
                controller,
            };
            self.recorder.push(reported, &self.transport);
            return true;
        }
        let mut taken = false;
        for k in 0..self.learned.len() {
            let learned = self.learned[k];
            if learned.matches(port, channel, controller) {
                taken = true;
                self.move_by_midi(learned.strip, learned.control, frame, value);
            }
        }
        taken
    }

    fn move_by_midi(&mut self, strip: StripId, control: Control, frame: usize, value: u8) {
        let track = match strip {
            StripId::Master => None,
            StripId::Node(id) => match self.find(id) {
                Some(i) => Some(&mut self.nodes[i].track),
                None => return,
            },
        };
        let moved = match (control, track) {
            (Control::Param(index), Some(track)) => track.move_param_by_midi(frame, index, value),
            (Control::Param(_), None) => false,
            (control, Some(track)) => track.strip_lanes.move_by_midi(frame, control, value),
            (control, None) => self.master.lanes.move_by_midi(frame, control, value),
        };
        if moved {
            let moved = Recorded::Moved {
                strip,
                control,
                value,
            };
            self.recorder.push(moved, &self.transport);
        }
    }

    fn driver_output_source(&self, channel: usize) -> Option<&[f32]> {
        let (strip, channel) = (*self.driver_outputs.get(channel)?)?;
        self.strip_output(strip)?.get(channel).map(Vec::as_slice)
    }

    /// The strip's output of the last block.
    pub(crate) fn strip_output(&self, strip: StripId) -> Option<&[Vec<f32>; 2]> {
        match strip {
            StripId::Master => Some(&self.master.post),
            StripId::Node(id) => Some(&self.nodes[self.find(id)?].post),
        }
    }

    fn find(&self, id: NodeId) -> Option<usize> {
        self.nodes.iter().position(|node| node.id == id)
    }

    fn apply(&mut self, message: Message) {
        match message {
            Message::Add(mut home) => {
                let mut node = home.pop().expect("a node comes in its own vector");
                node.home = home;
                self.nodes.push(node);
                self.order_stale = true;
            }
            Message::Grow(mut room) => {
                room.nodes.append(&mut self.nodes);
                std::mem::swap(&mut self.nodes, &mut room.nodes);
                std::mem::swap(&mut self.order, &mut room.order);
                std::mem::swap(&mut self.senders, &mut room.senders);
                std::mem::swap(&mut self.ready, &mut room.ready);
                self.discard(Garbage::Room(room));
                self.order_stale = true;
            }
            Message::MidiInput(port, input) => self.midi_inputs.push((port, input)),
            Message::OpenTap(tap) => self.taps.push(tap),
            Message::Command(command) => self.command(command),
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Strip { strip, control } => {
                if let Some(strip) = self.strip_mut(strip) {
                    strip.set(control);
                }
            }
            Command::Send { node, slot, send } => {
                if let Some(i) = self.find(node)
                    && let Some(slot) = self.nodes[i].sends.get_mut(slot)
                {
                    set_send(slot, send);
                    self.order_stale = true;
                }
            }
            Command::Remove(id) => self.remove(id),
            Command::PlugInputs {
                node,
                channel,
                driver,
            } => self.plug_inputs(node, channel, driver),
            Command::PlugOutput { driver, source } => {
                if let Some(output) = self.driver_outputs.get_mut(driver) {
                    *output = source;
                }
            }
            Command::InputGain { driver, gain } => {
                if let Some(input) = self.driver_inputs.get_mut(driver) {
                    input.target = gain;
                }
            }
            Command::Play if !self.sync.following() => self.play(),
            Command::Stop if !self.sync.following() => self.stop(),
            // A slave's transport is the master's.
            Command::Play | Command::Stop => {}
            Command::Locate(position) => self.locate(position),
            Command::Record(on) => self.record(on),
            Command::Loop { on, start, end } => self.playhead.set_loop(on, start, end),
            Command::Shuffle(percent) => self.playhead.shuffle(percent),
            Command::Timeline(timeline) => {
                let replaced = self.playhead.set_timeline(timeline);
                self.discard(Garbage::Timeline(replaced));
            }
            Command::PatternScore { node, score } => {
                self.replace(node, score, Garbage::PatternScore, |track| {
                    &mut track.patterns.score
                });
            }
            Command::PatternPresets { node, presets } => {
                self.replace(node, presets, Garbage::PatternPresets, |track| {
                    &mut track.presets
                });
            }
            Command::BeatricePatterns(patterns) => self.set_beatrice_patterns(patterns),
            Command::BeatriceScore(score) => self.set_beatrice_score(score),
            Command::SelectBeatricePattern(pattern) => self.select_beatrice_pattern(pattern),
            Command::Follow { node, on } => self.follow(node, on),
            Command::MuteScore { node, score } => {
                self.replace(node, score, Garbage::MuteScore, |track| &mut track.mutes);
            }
            Command::Sequences {
                node,
                mut sequences,
            } => {
                if let Some(i) = self.find(node) {
                    sequences = self.nodes[i].track.sequences.replace(sequences);
                }
                self.discard(Garbage::Sequences(sequences));
            }
            Command::Lane {
                strip,
                control,
                lane,
            } => self.set_lane(strip, control, lane),
            Command::Touch {
                strip,
                control,
                held,
            } => {
                if let Some((lanes, index)) = self.lanes_mut(strip, control) {
                    lanes.touch(index, held);
                }
            }
            Command::Param { node, index, value } => self.set_param(node, index, value),
            Command::Midi { node, midi } => self.send_midi(node, midi),
            Command::TrackMidi {
                node,
                channel,
                armed,
            } => self.set_track_midi(node, channel, armed),
            Command::CloseMidiInput(port) => self.close_midi_input(port),
            Command::Learned(learned) => self.set_learned(learned),
            Command::LearnNext(on) => self.learn_next = on,
            Command::Sync { mode, latency_ms } => {
                self.sync.set(mode, latency_ms);
                self.playhead.set_follow(mode == SyncMode::Slave);
            }
            Command::CloseTap(id) => self.close_tap(id),
            Command::Preview(preview) => self.discard_preview(preview),
            Command::SelectPattern { node, pattern } => self.select_pattern(node, pattern),
            Command::Edit { node, edit } => self.edit(node, edit),
        }
    }

    /// The node's track's field becomes `new`; the old value, or `new` for a missing node, goes
    /// back as garbage.
    fn replace<T>(
        &mut self,
        node: NodeId,
        mut new: T,
        garbage: fn(T) -> Garbage,
        field: fn(&mut Track) -> &mut T,
    ) {
        if let Some(i) = self.find(node) {
            std::mem::swap(field(&mut self.nodes[i].track), &mut new);
        }
        self.discard(garbage(new));
    }

    fn select_pattern(&mut self, node: NodeId, pattern: u8) {
        let playing = self.playhead.transport().playing;
        if let Some(i) = self.find(node) {
            self.nodes[i].track.patterns.select(pattern, playing);
        }
    }

    fn select_beatrice_pattern(&mut self, pattern: u8) {
        let playing = self.playhead.transport().playing;
        self.beatrice.player.select(pattern, playing);
    }

    fn set_beatrice_patterns(&mut self, mut patterns: Box<ChordPatterns>) {
        std::mem::swap(&mut self.beatrice.patterns, &mut patterns);
        self.discard(Garbage::BeatricePatterns(patterns));
    }

    fn set_beatrice_score(&mut self, mut score: Box<PatternScore>) {
        std::mem::swap(&mut self.beatrice.player.score, &mut score);
        self.discard(Garbage::PatternScore(score));
    }

    fn follow(&mut self, node: NodeId, on: bool) {
        if let Some(i) = self.find(node) {
            self.nodes[i].track.follow(on);
        }
    }

    fn edit(&mut self, node: NodeId, edit: Box<dyn Any + Send>) {
        let replaced = match self.find(node) {
            Some(i) => self.nodes[i].module.edit(edit),
            None => Some(edit),
        };
        if let Some(replaced) = replaced {
            self.discard(Garbage::Edit(replaced));
        }
    }

    fn plug_inputs(&mut self, node: NodeId, channel: usize, driver: Box<[usize]>) {
        let plugs = self
            .find(node)
            .and_then(|i| self.nodes[i].plugs.get_mut(channel));
        let replaced = match plugs {
            Some(plugs) => std::mem::replace(plugs, driver),
            None => driver,
        };
        self.discard(Garbage::Plugs(replaced));
    }

    fn set_track_midi(&mut self, node: NodeId, channel: Option<u8>, armed: bool) {
        if let Some(i) = self.find(node) {
            self.nodes[i].track.set_midi(channel, armed);
        }
    }

    fn close_midi_input(&mut self, port: PortId) {
        if let Some(i) = self.midi_inputs.iter().position(|(id, _)| *id == port) {
            let (_, input) = self.midi_inputs.swap_remove(i);
            self.discard(Garbage::MidiInput(input));
        }
    }

    fn set_learned(&mut self, learned: Box<[Learned]>) {
        let replaced = std::mem::replace(&mut self.learned, learned);
        self.discard(Garbage::Learned(replaced));
    }

    fn record(&mut self, on: bool) {
        if on {
            self.recorder.restart();
        } else {
            self.end_recorded_input();
        }
        self.playhead.record(on);
    }

    fn play(&mut self) {
        if !self.playhead.transport().playing {
            self.sync.play();
        }
        self.playhead.play();
        self.cues.play = true;
        self.cues.start = true;
    }

    fn locate(&mut self, position: f64) {
        self.end_recorded_input();
        self.stop_modules();
        self.playhead.locate(position);
        // No jump back: the move is the locate's.
        self.last_position = None;
        self.sync
            .locate(self.playhead.timeline(), &self.playhead.transport());
        self.cues.start = true;
    }

    fn stop(&mut self) {
        if self.playhead.transport().playing {
            self.sync.stop();
        }
        self.end_recorded_input();
        self.playhead.stop();
        self.stop_modules();
        for node in &mut self.nodes {
            node.track.patterns.stopped();
        }
        self.beatrice.player.stopped();
        self.cues.stop = true;
        self.cues.play = false;
    }

    fn stop_modules(&mut self) {
        for node in &mut self.nodes {
            node.module.stop();
        }
    }

    /// Fades the strip and the sends to it out.
    fn remove(&mut self, id: NodeId) {
        if let Some(i) = self.find(id) {
            self.nodes[i].removed = true;
            self.nodes[i].strip.set(StripControl::Mute(true));
        }
        for send in self.nodes.iter_mut().flat_map(|node| &mut node.sends) {
            if send.target == Some(id) {
                send.fading = true;
            }
        }
        self.order_stale = true;
    }

    fn set_lane(&mut self, strip: StripId, control: Control, lane: Option<Box<Lane>>) {
        let replaced = match self.lanes_mut(strip, control) {
            Some((lanes, index)) => lanes.replace(index, lane),
            None => lane,
        };
        self.discard(Garbage::Lane(replaced));
    }

    fn send_midi(&mut self, node: NodeId, midi: Midi) {
        if let Some(i) = self.find(node) {
            self.nodes[i].track.send_midi(midi);
        }
    }

    fn set_param(&mut self, node: NodeId, index: u16, value: f32) {
        if let Some(i) = self.find(node) {
            self.nodes[i].track.set_param(index, value);
        }
    }

    /// The lanes holding the control's lane, with its index there.
    fn lanes_mut(&mut self, strip: StripId, control: Control) -> Option<(&mut Lanes, usize)> {
        let track = match strip {
            StripId::Master => None,
            StripId::Node(id) => {
                let i = self.find(id)?;
                Some(&mut self.nodes[i].track)
            }
        };
        match (control, track) {
            (Control::Param(index), Some(track)) => {
                Some((&mut track.param_lanes, usize::from(index)))
            }
            (Control::Param(_), None) => None,
            (control, track) => {
                let lanes = match track {
                    Some(track) => &mut track.strip_lanes.lanes,
                    None => &mut self.master.lanes.lanes,
                };
                Some((lanes, StripLanes::index(control)?))
            }
        }
    }

    fn strip_mut(&mut self, strip: StripId) -> Option<&mut Strip> {
        match strip {
            StripId::Master => Some(&mut self.master.strip),
            StripId::Node(id) => {
                let i = self.find(id)?;
                Some(&mut self.nodes[i].strip)
            }
        }
    }

    fn close_tap(&mut self, id: TapId) {
        if let Some(i) = self.taps.iter().position(|tap| tap.id == id) {
            let tap = self.taps.swap_remove(i);
            self.discard(Garbage::Tap(tap));
        }
    }

    /// Starts `preview` or stops, handing back what played.
    fn discard_preview(&mut self, preview: Option<Preview>) {
        if let Some(played) = self.preview.start(preview, self.fs) {
            self.discard(Garbage::Preview(played));
        }
    }

    fn discard(&mut self, garbage: Garbage) {
        let pushed = self.garbage.push(garbage).is_ok();
        assert!(pushed, "room for the garbage is checked before");
    }

    /// Removed strips that have faded and that no send still feeds go back to the UI.
    fn hand_back_faded(&mut self) {
        let mut i = 0;
        while i < self.nodes.len() {
            let node = &self.nodes[i];
            let fed = self
                .nodes
                .iter()
                .flat_map(|other| &other.sends)
                .any(|send| send.target == Some(node.id));
            if node.removed && node.strip.silent() && !fed && (self.garbage.slots() > 0) {
                let mut node = self.nodes.swap_remove(i);
                let mut home = std::mem::take(&mut node.home);
                home.push(node);
                self.discard(Garbage::Node(home));
                self.order_stale = true;
            } else {
                i += 1;
            }
        }
    }

    /// Orders the strips so each runs after every strip sending to it (Kahn's algorithm).
    fn sort(&mut self) {
        for i in 0..self.nodes.len() {
            for slot in 0..self.nodes[i].sends.len() {
                let index = self.nodes[i].sends[slot]
                    .target
                    .and_then(|id| self.find(id));
                self.nodes[i].sends[slot].index = index;
            }
        }
        for node in &mut self.nodes {
            node.waiting = 0;
        }
        for i in 0..self.nodes.len() {
            for target in self.edges(i) {
                self.nodes[target].waiting += 1;
            }
        }
        self.order.clear();
        for (i, node) in self.nodes.iter().enumerate() {
            if node.waiting == 0 {
                self.order.push(i);
            }
        }
        let mut k = 0;
        while k < self.order.len() {
            let i = self.order[k];
            self.nodes[i].position = k;
            for target in self.edges(i) {
                self.nodes[target].waiting -= 1;
                if self.nodes[target].waiting == 0 {
                    self.order.push(target);
                }
            }
            k += 1;
        }
        debug_assert_eq!(
            self.order.len(),
            self.nodes.len(),
            "the model refuses send loops"
        );
        // A fading send left pointing back in the order would feed a strip already rendered, and
        // one to no strip would never fade.
        for i in 0..self.nodes.len() {
            let position = self.nodes[i].position;
            for slot in 0..self.nodes[i].sends.len() {
                let send = self.nodes[i].sends[slot];
                if send.fading
                    && send
                        .index
                        .is_none_or(|target| self.nodes[target].position < position)
                {
                    self.nodes[i].sends[slot] = SendState::default();
                }
            }
        }
        // Fading sends still feed their strips, which wait for them too.
        self.senders.clear();
        for target in 0..self.nodes.len() {
            let first = self.senders.len();
            for &source in &self.order {
                for (slot, send) in self.nodes[source].sends.iter().enumerate() {
                    if send.index == Some(target) {
                        self.senders.push((source, slot));
                    }
                }
            }
            self.nodes[target].senders = first..self.senders.len();
        }
        self.order_stale = false;
    }

    /// The strips node `i` sends to through its connected sends.
    fn edges(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        self.nodes[i]
            .sends
            .map(|send| send.index.filter(|_| !send.fading))
            .into_iter()
            .flatten()
    }
}

/// A tap's signal; `None` for a strip that is gone.
fn tap_source<'a>(
    nodes: &'a [Node],
    master: &'a Master,
    point: TapPoint,
    frames: usize,
) -> Option<[&'a [f32]; 2]> {
    let node = |id| nodes.iter().find(|node: &&Node| node.id == id);
    let buffers = match point {
        TapPoint::Pre(StripId::Master) => &master.pre,
        TapPoint::Post(StripId::Master) => &master.post,
        TapPoint::Pre(StripId::Node(id)) => &node(id)?.pre,
        TapPoint::Post(StripId::Node(id)) => &node(id)?.post,
        TapPoint::Input(id) => &node(id)?.input,
    };
    Some(part(buffers, 0..frames))
}

/// The frame of a message received `at`, placed at its offset from the last block's start
/// `previous`, within the block.
fn frame_at(at: Instant, previous: Instant, fs: f64, frames: usize) -> usize {
    let offset = at.saturating_duration_since(previous).as_secs_f64();
    ((offset * fs).round() as usize).min(frames - 1)
}

/// The first frame played at a position below the one before it (a loop or the end jump), with
/// that position; `last` is the last block's last.
fn jump_back(last: Option<f64>, positions: &[f64]) -> Option<(usize, f64)> {
    let mut before = last;
    for (frame, &position) in positions.iter().enumerate() {
        if let Some(before) = before
            && (position < before)
        {
            return Some((frame, before));
        }
        before = Some(position);
    }
    None
}

/// A strip control's value as a lane entry; `None` while it has no lane: a send without an
/// effect, the equaliser's controls while it is off.
fn strip_value(settings: StripSettings, sends: &[SendState], control: Control) -> Option<u8> {
    match control {
        Control::Volume => Some(settings.volume),
        Control::Pan => Some(settings.pan),
        Control::Send(slot) => sends
            .get(slot)
            .filter(|send| send.target.is_some() && (!send.fading))
            .map(|send| send.level),
        Control::Band(band) => settings.equaliser.then_some(settings.bands[band as usize]),
        Control::MediumFrequency => settings.equaliser.then_some(settings.medium_frequency),
        Control::Param(_) => None,
    }
}

fn set_send(send: &mut SendState, settings: Option<SendSettings>) {
    let Some(settings) = settings else {
        send.fading = send.target.is_some();
        return;
    };
    if send.target != Some(settings.target) {
        // shortcut: a send still sounding when its slot gets another effect is cut, not faded;
        // fade it in a second slot of its own if the click is heard.
        *send = SendState {
            target: Some(settings.target),
            ..SendState::default()
        };
    }
    send.fading = false;
    send.pre = settings.pre;
    send.level = settings.level.min(127);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::counting_alloc::allocations_in;
    use crate::remote::Remote;
    use crate::tap::{Chunk, TapRings};
    use crate::{Band, MidiInput, Recorded, SeqEvent, SeqKind, Sequence};
    use cleo_module::{Chord, Depth, EventKind, IndicatorDesc, Kind, Midi, SampleData, Samples};
    use std::f32::consts::FRAC_1_SQRT_2;

    const FS: f64 = 48000.0;
    const BLOCK: usize = 256;
    // Long enough for every ramp to settle within 1e-6.
    const SETTLE: usize = 4800;

    pub(crate) static INSTRUMENT: ModuleType = ModuleType {
        id: "dc",
        kind: Kind::Instrument,
        inputs: 0,
        params: &[],
        indicators: &[],
        uses_patterns: false,
        follows: false,
        sequences: true,
        presets: &[],
    };

    static EFFECT: ModuleType = ModuleType {
        id: "through",
        kind: Kind::Effect,
        inputs: 2,
        params: &[],
        indicators: &[],
        uses_patterns: false,
        follows: false,
        sequences: false,
        presets: &[],
    };

    /// Plays a constant on both outputs; an `f32` edit replaces it.
    struct Dc(f32);

    impl Module for Dc {
        fn process(&mut self, block: &mut Block<'_>) {
            for output in &mut block.outputs {
                output.fill(self.0);
            }
        }

        fn edit(&mut self, edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            match edit.downcast::<f32>() {
                Ok(mut value) => {
                    std::mem::swap(&mut self.0, &mut *value);
                    Some(value)
                }
                Err(other) => Some(other),
            }
        }

        fn stop(&mut self) {}
    }

    /// Plays its input.
    struct Through;

    impl Module for Through {
        fn process(&mut self, block: &mut Block<'_>) {
            for (output, input) in block.outputs.iter_mut().zip(block.inputs) {
                output.copy_from_slice(input);
            }
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
        }

        fn stop(&mut self) {}
    }

    /// Keeps the transport of its last block and counts its stops.
    struct Probe(Arc<std::sync::Mutex<(Transport, usize)>>);

    impl Module for Probe {
        fn process(&mut self, block: &mut Block<'_>) {
            self.0.lock().expect("the test holds no lock").0 = block.transport;
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
        }

        fn stop(&mut self) {
            self.0.lock().expect("the test holds no lock").1 += 1;
        }
    }

    static PATTERNS: ModuleType = ModuleType {
        id: "patterns",
        kind: Kind::Instrument,
        inputs: 0,
        params: &[],
        indicators: &[],
        uses_patterns: true,
        follows: true,
        sequences: true,
        presets: &[],
    };

    type Heard = Arc<std::sync::Mutex<Vec<(usize, EventKind)>>>;

    /// Keeps every event with its frame from the first block.
    struct Recorder {
        heard: Heard,
        frame: usize,
    }

    impl Module for Recorder {
        fn process(&mut self, block: &mut Block<'_>) {
            for output in &mut block.outputs {
                output.fill(0.0);
            }
            let mut heard = self.heard.lock().expect("the test holds no lock");
            for event in block.events() {
                heard.push((self.frame + event.frame, event.kind));
            }
            self.frame += block.frames();
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
        }

        fn stop(&mut self) {}
    }

    fn recorder(remote: &mut Remote, id: u32, module_type: &ModuleType) -> Heard {
        let heard = Heard::default();
        remote.add_node(
            NodeId(id),
            module_type,
            Box::new(Recorder {
                heard: Arc::clone(&heard),
                frame: 0,
            }),
        );
        heard
    }

    fn patterns_heard(heard: &Heard) -> Vec<(usize, u8, u16)> {
        let heard = heard.lock().expect("the engine holds no lock");
        heard
            .iter()
            .filter_map(|&(frame, kind)| match kind {
                EventKind::Pattern { index, since } => Some((frame, index, since)),
                _ => None,
            })
            .collect()
    }

    fn steps_heard(heard: &Heard) -> Vec<(usize, u16, u8)> {
        let heard = heard.lock().expect("the engine holds no lock");
        heard
            .iter()
            .filter_map(|&(frame, kind)| match kind {
                EventKind::Step { bar, sixteenth, .. } => Some((frame, bar, sixteenth)),
                _ => None,
            })
            .collect()
    }

    fn midi_heard(heard: &Heard) -> Vec<(usize, Midi)> {
        let heard = heard.lock().expect("the engine holds no lock");
        heard
            .iter()
            .filter_map(|&(frame, kind)| match kind {
                EventKind::Midi(midi) => Some((frame, midi)),
                _ => None,
            })
            .collect()
    }

    fn note(tick: u32, key: u8, length: u32) -> SeqEvent {
        SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel: 0,
                key,
                velocity: 100,
                length,
            },
        }
    }

    fn on(key: u8) -> Midi {
        Midi::NoteOn {
            channel: 0,
            key,
            velocity: 100,
        }
    }

    fn off(key: u8) -> Midi {
        Midi::NoteOff {
            channel: 0,
            key,
            velocity: 0,
        }
    }

    fn sequences(remote: &mut Remote, node: u32, sequences: Vec<Sequence>) {
        remote.send(Command::Sequences {
            node: NodeId(node),
            sequences: sequences.into_boxed_slice(),
        });
    }

    fn tempo(remote: &mut Remote, tempo: u16) {
        remote.send(Command::Timeline(Box::new(crate::Timeline {
            tempo,
            ..crate::Timeline::default()
        })));
    }

    /// At 120 BPM and 48000 Hz.
    const SIXTEENTH: usize = 6000;
    const BAR: usize = 16 * SIXTEENTH;

    fn setup(driver_inputs: usize, driver_outputs: usize) -> EngineSetup {
        EngineSetup {
            fs: FS,
            max_block: BLOCK,
            driver_inputs,
            driver_outputs,
            workers: 0,
            realtime: false,
        }
    }

    fn engine(driver_inputs: usize, driver_outputs: usize) -> (Engine, Remote) {
        Engine::new(setup(driver_inputs, driver_outputs))
    }

    pub(crate) fn dc(remote: &mut Remote, id: u32, value: f32) -> NodeId {
        remote.add_node(NodeId(id), &INSTRUMENT, Box::new(Dc(value)));
        NodeId(id)
    }

    pub(crate) fn through(remote: &mut Remote, id: u32) -> NodeId {
        remote.add_node(NodeId(id), &EFFECT, Box::new(Through));
        NodeId(id)
    }

    pub(crate) fn send(remote: &mut Remote, from: NodeId, to: NodeId, pre: bool, level: u8) {
        remote.send(Command::Send {
            node: from,
            slot: 0,
            send: Some(SendSettings {
                target: to,
                pre,
                level,
            }),
        });
    }

    fn strip(remote: &mut Remote, id: NodeId, control: StripControl) {
        remote.send(Command::Strip {
            strip: StripId::Node(id),
            control,
        });
    }

    /// Renders `frames` with every driver input at `input`; the driver outputs.
    fn run(engine: &mut Engine, input: f32, frames: usize) -> Vec<Vec<f32>> {
        let input = vec![input; frames];
        let inputs: Vec<&[f32]> = engine.driver_inputs.iter().map(|_| &input[..]).collect();
        let mut outputs = vec![vec![0.0; frames]; engine.driver_outputs.len()];
        let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
        engine.process(&inputs, &mut slices, frames, Instant::now());
        outputs
    }

    /// A call of `frames` frames begun at `now`, the driver inputs silent.
    fn run_at(engine: &mut Engine, frames: usize, now: Instant) {
        let mut outputs = vec![vec![0.0; frames]; engine.driver_outputs.len()];
        let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
        engine.process(&[], &mut slices, frames, now);
    }

    fn after(start: Instant, frames: usize) -> Instant {
        start + Duration::from_secs_f64(frames as f64 / FS)
    }

    fn node(engine: &Engine, id: NodeId) -> &Node {
        &engine.nodes[engine.find(id).expect("the node plays")]
    }

    fn last(buffer: &[f32]) -> f32 {
        buffer[BLOCK - 1]
    }

    pub(crate) fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn an_edit_reaches_the_module_and_comes_back_as_garbage() {
        let (mut engine, mut remote) = engine(0, 2);
        let source = dc(&mut remote, 1, 0.25);
        remote.send(Command::Edit {
            node: source,
            edit: Box::new(0.75_f32),
        });
        let returned = Arc::new(());
        for node in [source, NodeId(9)] {
            remote.send(Command::Edit {
                node,
                edit: Box::new(Arc::clone(&returned)),
            });
        }
        remote.flush();
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(last(&node(&engine, source).output[0]), 0.75);
        assert_eq!(
            Arc::strong_count(&returned),
            3,
            "held until the UI drops it"
        );
        remote.flush();
        assert_eq!(
            Arc::strong_count(&returned),
            1,
            "the module's and the missing node's both came back",
        );
    }

    #[test]
    fn sends_read_pre_or_post_at_the_volume_law() {
        let (mut engine, mut remote) = engine(0, 2);
        let source = dc(&mut remote, 1, 1.0);
        let effect = through(&mut remote, 2);
        strip(&mut remote, source, StripControl::Volume(127));
        send(&mut remote, source, effect, false, 100);
        run(&mut engine, 0.0, SETTLE);
        let post = volume_gain(127) * FRAC_1_SQRT_2 * volume_gain(100);
        for input in &node(&engine, effect).input {
            assert!(close(last(input), post), "post: {}", last(input));
        }
        strip(&mut remote, source, StripControl::Volume(0));
        send(&mut remote, source, effect, true, 127);
        run(&mut engine, 0.0, SETTLE);
        for input in &node(&engine, effect).input {
            assert!(close(last(input), volume_gain(127)), "pre: {}", last(input));
        }
        strip(&mut remote, source, StripControl::Mute(true));
        run(&mut engine, 0.0, SETTLE);
        for input in &node(&engine, effect).input {
            assert_eq!(last(input), 0.0, "pre is silent while muted");
        }
    }

    #[test]
    fn strips_render_after_the_strips_sending_to_them() {
        let (mut engine, mut remote) = engine(0, 2);
        // Added in the reverse of the send order.
        let last_effect = through(&mut remote, 1);
        let first_effect = through(&mut remote, 2);
        let source = dc(&mut remote, 3, 1.0);
        send(&mut remote, source, first_effect, true, 127);
        send(&mut remote, first_effect, last_effect, true, 127);
        run(&mut engine, 0.0, SETTLE);
        let expected = volume_gain(127) * volume_gain(127);
        let output = &node(&engine, last_effect).output[0];
        assert!(close(last(output), expected), "{}", last(output));
    }

    #[test]
    fn a_driver_output_plays_one_source() {
        let (mut engine, mut remote) = engine(0, 3);
        let source = dc(&mut remote, 1, 1.0);
        remote.send(Command::PlugOutput {
            driver: 1,
            source: Some((StripId::Node(source), 0)),
        });
        remote.send(Command::PlugOutput {
            driver: 2,
            source: Some((StripId::Master, 1)),
        });
        let outputs = run(&mut engine, 0.0, SETTLE);
        let strip_gain = volume_gain(100) * FRAC_1_SQRT_2;
        let master_gain = strip_gain * volume_gain(100) * FRAC_1_SQRT_2;
        let tail = |channel: usize| outputs[channel][SETTLE - 1];
        assert!(close(tail(0), master_gain), "the master's left by default");
        assert!(
            close(tail(1), strip_gain),
            "the strip replaced the master's right"
        );
        assert!(close(tail(2), master_gain), "the master's right moved");
        remote.send(Command::PlugOutput {
            driver: 0,
            source: None,
        });
        let outputs = run(&mut engine, 0.0, BLOCK);
        assert!(outputs[0].iter().all(|&y| y == 0.0), "unplugged");
    }

    #[test]
    fn driver_inputs_feed_their_gain_to_the_plugged_modules() {
        let (mut engine, mut remote) = engine(2, 2);
        let effects = [through(&mut remote, 1), through(&mut remote, 2)];
        for effect in effects {
            remote.send(Command::PlugInputs {
                node: effect,
                channel: 1,
                driver: Box::new([0, 1]),
            });
        }
        remote.send(Command::InputGain {
            driver: 1,
            gain: 0.5,
        });
        run(&mut engine, 0.25, SETTLE);
        for effect in effects {
            let [left, right] = &node(&engine, effect).input;
            assert_eq!(last(left), 0.0, "nothing plugged");
            assert!(close(last(right), 0.25 * 1.5), "{}", last(right));
        }
        assert!(close(remote.input_peak(0), 0.25), "metered after the gain");
        assert!(close(remote.input_peak(1), 0.125), "metered after the gain");
    }

    #[test]
    fn removed_strip_fades_out_and_goes_back() {
        let (mut engine, mut remote) = engine(0, 2);
        let source = dc(&mut remote, 1, 1.0);
        let effect = through(&mut remote, 2);
        send(&mut remote, source, effect, false, 100);
        run(&mut engine, 0.0, SETTLE);
        remote.send(Command::Remove(effect));
        let mut previous = last(&node(&engine, effect).post[0]);
        let mut blocks = 0;
        while engine.find(effect).is_some() {
            run(&mut engine, 0.0, BLOCK);
            if let Some(i) = engine.find(effect) {
                for &y in &engine.nodes[i].post[0] {
                    assert!(y <= previous, "fades without a step up");
                    previous = y;
                }
            }
            blocks += 1;
            assert!(blocks < 100, "faded within 0.5 s");
        }
        assert_eq!(previous, 0.0, "silent before it goes");
        assert_eq!(
            node(&engine, source).sends[0].target,
            None,
            "the send to it faded"
        );
        remote.flush();
        assert_eq!(remote.nodes, 1);
    }

    #[test]
    fn removed_send_fades_out_then_disconnects() {
        let (mut engine, mut remote) = engine(0, 2);
        let source = dc(&mut remote, 1, 1.0);
        let effect = through(&mut remote, 2);
        send(&mut remote, source, effect, true, 100);
        run(&mut engine, 0.0, SETTLE);
        let level = volume_gain(100);
        remote.send(Command::Send {
            node: source,
            slot: 0,
            send: None,
        });
        let mut previous = level;
        let mut blocks = 0;
        while node(&engine, source).sends[0].target.is_some() {
            run(&mut engine, 0.0, BLOCK);
            for &y in &node(&engine, effect).input[0] {
                assert!(y <= previous, "fades without a step up");
                assert!(previous - y <= level * 0.03, "no step down past the ramp");
                previous = y;
            }
            blocks += 1;
            assert!(blocks < 100, "faded within 0.5 s");
        }
        assert_eq!(previous, 0.0);
    }

    #[test]
    fn full_command_queue_keeps_the_rest_in_order() {
        let (mut engine, mut remote) = engine(0, 2);
        let source = NodeId(1);
        let values = remote.add_node(source, &INSTRUMENT, Box::new(Dc(1.0)));
        let commands = crate::remote::QUEUE + 100;
        for i in 0..commands {
            strip(&mut remote, source, StripControl::Volume((i % 128) as u8));
        }
        run(&mut engine, 0.0, BLOCK);
        // The add took the queue's first place.
        let applied = crate::remote::QUEUE - 1;
        assert_eq!(values.settings().volume, ((applied - 1) % 128) as u8);
        remote.flush();
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.settings().volume, ((commands - 1) % 128) as u8);
    }

    #[test]
    fn full_garbage_holds_commands_and_faded_strips() {
        let (mut engine, mut remote) = Engine::with_queues(
            EngineSetup {
                fs: FS,
                max_block: BLOCK,
                driver_inputs: 1,
                driver_outputs: 2,
                workers: 0,
                realtime: false,
            },
            4,
            crate::record::RECORDED,
        );
        let effect = through(&mut remote, 1);
        let other = through(&mut remote, 2);
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Remove(other));
        let plugs = |driver: usize| Command::PlugInputs {
            node: effect,
            channel: 0,
            driver: Box::new([driver]),
        };
        for _ in 0..3 {
            remote.send(plugs(0));
        }
        // The UI does not run: three plugs' garbage and the faded strip fill the queue of 4.
        for _ in 0..20 {
            run(&mut engine, 0.0, BLOCK);
        }
        assert!(engine.find(other).is_none(), "the faded strip went");
        assert!(remote.commands.push(Message::Command(plugs(1))).is_ok());
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(&*node(&engine, effect).plugs[0], [0], "the command waits");
        remote.flush();
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(
            &*node(&engine, effect).plugs[0],
            [1],
            "and runs once there is room"
        );
        remote.flush();
        assert_eq!(remote.nodes, 1);
    }

    #[test]
    fn modules_get_the_transport_and_stop_with_it() {
        let (mut engine, mut remote) = engine(0, 2);
        let probe = Arc::default();
        remote.add_node(NodeId(0), &INSTRUMENT, Box::new(Probe(Arc::clone(&probe))));
        let seen = || *probe.lock().expect("the engine holds no lock");
        let mut timeline = Box::<crate::Timeline>::default();
        timeline.tempo = 90;
        remote.send(Command::Timeline(timeline));
        remote.send(Command::Locate(2.25));
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        engine.set_input_latency(960);
        run(&mut engine, 0.0, BLOCK);
        let (transport, stops) = seen();
        assert_eq!(
            (transport.bar, transport.sixteenth, transport.position),
            (2, 4, 2.25),
        );
        assert_eq!(transport.input_latency_frames, 960);
        assert_eq!(
            (transport.playing, transport.recording, transport.tempo_bpm),
            (true, true, 90.0),
        );
        assert_eq!(stops, 1, "the locate stopped the notes");
        run(&mut engine, 0.0, 10 * BLOCK);
        let values = Arc::clone(remote.transport());
        assert_eq!(
            (values.playing(), values.recording(), values.tempo()),
            (true, true, 90)
        );
        let expected = 2.25 + 11.0 * BLOCK as f64 / FS * 90.0 / 240.0;
        assert!((values.position() - expected).abs() < 1e-9);
        remote.send(Command::Stop);
        run(&mut engine, 0.0, BLOCK);
        let (transport, stops) = seen();
        assert_eq!((transport.playing, transport.recording), (false, false));
        assert_eq!(stops, 2);
        assert_eq!(
            transport.position,
            values.position(),
            "stopped where it was"
        );
    }

    #[test]
    fn selection_plays_from_the_next_bar_start_while_playing() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &PATTERNS);
        let values = Arc::clone(remote.values(StripId::Node(NodeId(0))).unwrap());
        tempo(&mut remote, 120);
        remote.send(Command::Play);
        run(&mut engine, 0.0, BAR / 2);
        remote.send(Command::SelectPattern {
            node: NodeId(0),
            pattern: 5,
        });
        run(&mut engine, 0.0, BLOCK);
        assert_eq!((values.pattern(), values.queued()), (0, Some(5)), "queued");
        run(&mut engine, 0.0, BAR - BLOCK);
        assert_eq!(patterns_heard(&heard), [(0, 0, 0), (BAR, 5, 0)]);
        assert_eq!((values.pattern(), values.queued()), (5, None), "playing");
        let at_bar: Vec<_> = heard
            .lock()
            .expect("the engine holds no lock")
            .iter()
            .filter(|&&(frame, _)| frame == BAR)
            .map(|&(_, kind)| kind)
            .collect();
        let step = EventKind::Step {
            bar: 1,
            sixteenth: 0,
            sequence: false,
        };
        assert_eq!(
            at_bar,
            [EventKind::Pattern { index: 5, since: 0 }, step],
            "the pattern, then the step"
        );
        remote.send(Command::Stop);
        remote.send(Command::SelectPattern {
            node: NodeId(0),
            pattern: 7,
        });
        run(&mut engine, 0.0, BLOCK);
        let stopped_at = BAR / 2 + BAR;
        assert_eq!(
            patterns_heard(&heard).last(),
            Some(&(stopped_at, 7, 0)),
            "at once while stopped"
        );
    }

    static LINKED: ModuleType = ModuleType {
        id: "linked",
        uses_patterns: true,
        ..AUTOMATED
    };

    #[test]
    fn a_starting_pattern_recalls_its_values_before_its_event() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &LINKED);
        tempo(&mut remote, 120);
        let mut presets: Box<crate::PatternPresets> =
            Box::new(std::array::from_fn(|_| Box::default()));
        presets[3] = Box::new([(0, 10.0)]);
        remote.send(Command::PatternPresets {
            node: NodeId(0),
            presets,
        });
        let mut score = Box::new([None; crate::BARS]);
        score[0] = Some(3);
        score[1] = Some(5);
        score[2] = Some(3);
        remote.send(Command::PatternScore {
            node: NodeId(0),
            score,
        });
        remote.send(Command::Play);
        run(&mut engine, 0.0, 4 * BAR - BLOCK);
        assert_eq!(
            params_heard(&heard),
            [(0, 10.0), (2 * BAR, 10.0)],
            "at Play and at its entry; not at the unlinked 5 nor where 3 plays on",
        );
        let at_entry: Vec<_> = (heard.lock().expect("the engine holds no lock").iter())
            .filter(|&&(frame, _)| frame == 2 * BAR)
            .map(|&(_, kind)| kind)
            .take(2)
            .collect();
        assert_eq!(
            at_entry,
            [
                EventKind::Param {
                    index: 0,
                    value: 10.0
                },
                EventKind::Pattern { index: 3, since: 0 },
            ],
        );
        let recalled: Vec<_> = (remote.recorded())
            .filter(|recorded| matches!(recorded, Recorded::Recalled { .. }))
            .collect();
        assert_eq!(
            recalled,
            [Recorded::Recalled {
                node: NodeId(0),
                pattern: 3,
            }; 2],
        );
    }

    #[test]
    fn empty_entry_keeps_the_pattern_and_locate_counts_from_the_last_entry() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &PATTERNS);
        let effect = recorder(&mut remote, 1, &EFFECT);
        tempo(&mut remote, 120);
        let mut score = Box::new([None; crate::BARS]);
        score[0] = Some(2);
        score[2] = Some(3);
        remote.send(Command::PatternScore {
            node: NodeId(0),
            score,
        });
        remote.send(Command::Play);
        run(&mut engine, 0.0, 3 * BAR - BLOCK);
        assert_eq!(
            patterns_heard(&heard),
            [(0, 2, 0), (BAR, 2, 1), (2 * BAR, 3, 0)],
        );
        remote.send(Command::Locate(1.5));
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Locate(3.0));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(
            patterns_heard(&heard)[3..],
            [(3 * BAR - BLOCK, 2, 1), (3 * BAR, 3, 1)],
        );
        assert!(patterns_heard(&effect).is_empty(), "only pattern modules");
        assert_eq!(steps_heard(&effect)[..2], [(0, 0, 0), (SIXTEENTH, 0, 1)]);
    }

    #[test]
    fn steps_start_at_each_sixteenth_with_shuffle_and_loop() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &EFFECT);
        tempo(&mut remote, 120);
        remote.send(Command::Shuffle(50));
        remote.send(Command::Loop {
            on: true,
            start: 0,
            end: 1,
        });
        remote.send(Command::Play);
        let mut expected = vec![(0, 0, 0)];
        let mut start = 0;
        for _ in 0..(3 * BAR / BLOCK) {
            run(&mut engine, 0.0, BLOCK);
            expected.extend(
                engine
                    .playhead
                    .ticks()
                    .iter()
                    .filter(|tick| tick.tick == 0)
                    .map(|tick| (start + tick.frame, tick.bar, tick.sixteenth)),
            );
            start += BLOCK;
        }
        let steps = steps_heard(&heard);
        assert_eq!(steps, expected);
        assert_eq!(steps.len(), 3 * 16, "three times round the loop");
        assert!(steps.iter().all(|&(_, bar, _)| bar == 0), "the loop's bar");
        // A factor of 2 delays the odd sixteenth by one of its six ticks.
        assert_eq!(steps[1].0, SIXTEENTH + SIXTEENTH / 6);
    }

    #[test]
    fn muted_bar_silences_the_strip_and_the_next_restores_it() {
        let (mut engine, mut remote) = engine(0, 2);
        let source = dc(&mut remote, 0, 1.0);
        tempo(&mut remote, 120);
        let mut score = Box::new([false; crate::BARS]);
        score[1] = true;
        remote.send(Command::MuteScore {
            node: source,
            score,
        });
        remote.send(Command::Play);
        let gain = volume_gain(100) * FRAC_1_SQRT_2;
        run(&mut engine, 0.0, BAR - BLOCK);
        assert!(close(last(&node(&engine, source).post[0]), gain));
        run(&mut engine, 0.0, BLOCK + SETTLE);
        assert_eq!(last(&node(&engine, source).post[0]), 0.0, "bar 1 is muted");
        run(&mut engine, 0.0, BAR);
        assert!(
            close(last(&node(&engine, source).post[0]), gain),
            "bar 2 is not"
        );
        remote.send(Command::Stop);
        remote.send(Command::Locate(1.0));
        run(&mut engine, 0.0, SETTLE);
        assert!(
            close(last(&node(&engine, source).post[0]), gain),
            "only while playing"
        );
    }

    #[test]
    fn play_and_stop_reach_the_modules_as_events() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        remote.send(Command::Play);
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Stop);
        remote.send(Command::Play);
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Play);
        remote.send(Command::Stop);
        run(&mut engine, 0.0, BLOCK);
        let heard = heard.lock().expect("the engine holds no lock");
        let transport: Vec<_> = heard
            .iter()
            .filter(|(_, kind)| matches!(kind, EventKind::Play | EventKind::Stop))
            .copied()
            .collect();
        assert_eq!(
            transport,
            [
                (0, EventKind::Play),
                (BLOCK, EventKind::Stop),
                (BLOCK, EventKind::Play),
                (2 * BLOCK, EventKind::Stop),
            ],
        );
    }

    #[test]
    fn note_off_is_due_at_date_plus_length() {
        let timeline = crate::Timeline {
            tempo: 123,
            ..crate::Timeline::default()
        };
        // 480 ticks a quarter: a bar is 1920 ticks; the second note ends in bar 1.
        let notes = [(7, 60, 1001), (1800, 62, 300)];
        let frame =
            |tick: u32| (timeline.seconds_at(f64::from(tick) / 1920.0) * FS).ceil() as usize;
        let mut expected = Vec::new();
        for (tick, key, length) in notes {
            expected.push((frame(tick), on(key)));
            expected.push((frame(tick + length), off(key)));
        }
        expected.sort_by_key(|&(frame, _)| frame);
        for block in [64, 256, 1000] {
            let (mut engine, mut remote) = Engine::new(EngineSetup {
                fs: FS,
                max_block: block,
                driver_inputs: 0,
                driver_outputs: 2,
                workers: 0,
                realtime: false,
            });
            let heard = recorder(&mut remote, 0, &INSTRUMENT);
            remote.send(Command::Timeline(Box::new(timeline.clone())));
            let events = notes.map(|(tick, key, length)| note(tick, key, length));
            sequences(
                &mut remote,
                0,
                vec![Sequence::new(0, 2, 480, events.to_vec())],
            );
            remote.send(Command::Play);
            run(&mut engine, 0.0, 2 * frame(1920));
            assert_eq!(midi_heard(&heard), expected, "blocks of {block}");
        }
    }

    #[test]
    fn no_sequence_event_is_dropped() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        tempo(&mut remote, 120);
        let control = |i: usize| Midi::Control {
            channel: 0,
            controller: (i / 128) as u8,
            value: (i % 128) as u8,
        };
        // All on the second sixteenth, 4 ticks a quarter.
        let events = (0..4096)
            .map(|i| SeqEvent {
                tick: 1,
                kind: SeqKind::Midi(control(i)),
            })
            .collect();
        sequences(&mut remote, 0, vec![Sequence::new(0, 1, 4, events)]);
        remote.send(Command::Play);
        run(&mut engine, 0.0, BAR);
        let heard = midi_heard(&heard);
        let expected: Vec<_> = (0..4096).map(control).collect();
        assert_eq!(
            heard.iter().map(|&(_, midi)| midi).collect::<Vec<_>>(),
            expected
        );
        let on_time = heard
            .iter()
            .filter(|&&(frame, _)| frame == SIXTEENTH)
            .count();
        assert!(on_time < 4096, "more than a block's room");
        assert!(
            heard[on_time..]
                .iter()
                .all(|&(frame, _)| (frame > SIXTEENTH) && (frame % BLOCK == 0)),
            "the rest at the next blocks' starts",
        );
    }

    #[test]
    fn loop_jump_ends_the_held_notes_at_the_jump() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        tempo(&mut remote, 120);
        remote.send(Command::Loop {
            on: true,
            start: 0,
            end: 1,
        });
        // From the thirteenth sixteenth for eight: past the loop's end.
        sequences(
            &mut remote,
            0,
            vec![Sequence::new(0, 1, 4, vec![note(12, 60, 8)])],
        );
        remote.send(Command::Play);
        run(&mut engine, 0.0, 2 * BAR + 13 * SIXTEENTH);
        let start = 12 * SIXTEENTH;
        assert_eq!(
            midi_heard(&heard),
            [
                (start, on(60)),
                (BAR, off(60)),
                (BAR + start, on(60)),
                (2 * BAR, off(60)),
                (2 * BAR + start, on(60)),
            ],
        );
    }

    #[test]
    fn short_bar_plays_its_first_sixteenths_of_the_sequence() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        let mut timeline = Box::new(crate::Timeline {
            tempo: 120,
            ..crate::Timeline::default()
        });
        timeline.bar_lengths[0] = 8;
        remote.send(Command::Timeline(timeline));
        // Ends in bar 0's cut part; starts in it; starts bar 1.
        let notes = vec![note(4, 60, 6), note(12, 62, 1), note(16, 64, 1)];
        sequences(&mut remote, 0, vec![Sequence::new(0, 2, 4, notes)]);
        remote.send(Command::Play);
        run(&mut engine, 0.0, 9 * SIXTEENTH);
        let bar_1 = 8 * SIXTEENTH;
        assert_eq!(
            midi_heard(&heard),
            [(4 * SIXTEENTH, on(60)), (bar_1, off(60)), (bar_1, on(64))],
        );
    }

    #[test]
    fn bar_under_a_sequence_steps_as_a_sequence() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        // A tempo whose bar starts fall between frames.
        tempo(&mut remote, 123);
        sequences(
            &mut remote,
            0,
            vec![Sequence::new(1, 2, 4, vec![note(0, 60, 1)])],
        );
        remote.send(Command::Play);
        // Three and a half bars.
        run(&mut engine, 0.0, 7 * BAR * 60 / 123);
        let bars: Vec<_> = heard
            .lock()
            .expect("the engine holds no lock")
            .iter()
            .filter_map(|&(frame, kind)| match kind {
                EventKind::Step {
                    bar,
                    sixteenth: 0,
                    sequence,
                } => Some((frame, bar, sequence)),
                _ => None,
            })
            .collect();
        let flags: Vec<_> = bars
            .iter()
            .map(|&(_, bar, sequence)| (bar, sequence))
            .collect();
        assert_eq!(flags, [(0, false), (1, true), (2, true), (3, false)]);
        assert_eq!(
            midi_heard(&heard)[0],
            (bars[1].0, on(60)),
            "the sequence's first note at its bar start",
        );
    }

    #[test]
    fn replaced_sequences_do_not_replay_what_played() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        tempo(&mut remote, 120);
        sequences(
            &mut remote,
            0,
            vec![Sequence::new(0, 1, 4, vec![note(2, 60, 1)])],
        );
        remote.send(Command::Play);
        run(&mut engine, 0.0, 4 * SIXTEENTH);
        let notes = vec![note(2, 60, 1), note(6, 62, 1)];
        sequences(&mut remote, 0, vec![Sequence::new(0, 1, 4, notes)]);
        run(&mut engine, 0.0, 8 * SIXTEENTH);
        assert_eq!(
            midi_heard(&heard),
            [
                (2 * SIXTEENTH, on(60)),
                (3 * SIXTEENTH, off(60)),
                (6 * SIXTEENTH, on(62)),
                (7 * SIXTEENTH, off(62)),
            ],
        );
    }

    static AUTOMATED: ModuleType = ModuleType {
        id: "automated",
        kind: Kind::Instrument,
        inputs: 0,
        params: &[cleo_module::ParamDesc {
            id: "level",
            name: "level",
            min: 0.0,
            max: 127.0,
            default: 64.0,
            steps: cleo_module::Steps::Count(128),
            unit: None,
            smoothing_ms: None,
            shown: None,
            automated: true,
        }],
        indicators: &[],
        uses_patterns: false,
        follows: false,
        sequences: true,
        presets: &[],
    };

    /// Each sixteenth of bar 0 holds `value(sixteenth)`.
    fn lane(value: impl Fn(u8) -> Option<u8>) -> Box<crate::Lane> {
        let mut lane = Box::new([None; crate::BARS * 16]);
        for sixteenth in 0..16 {
            lane[usize::from(sixteenth)] = value(sixteenth);
        }
        lane
    }

    fn set_lane(remote: &mut Remote, strip: StripId, control: Control, lane: Box<crate::Lane>) {
        remote.send(Command::Lane {
            strip,
            control,
            lane: Some(lane),
        });
    }

    fn touch(remote: &mut Remote, strip: StripId, control: Control, held: bool) {
        remote.send(Command::Touch {
            strip,
            control,
            held,
        });
    }

    fn params_heard(heard: &Heard) -> Vec<(usize, f32)> {
        let heard = heard.lock().expect("the engine holds no lock");
        heard
            .iter()
            .filter_map(|&(frame, kind)| match kind {
                EventKind::Param { index: 0, value } => Some((frame, value)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn touch_windows_are_times() {
        let timeline = crate::Timeline {
            tempo: 400,
            ..crate::Timeline::default()
        };
        for fs in [44100.0, 96000.0] {
            let (mut engine, mut remote) = Engine::new(EngineSetup {
                fs,
                max_block: BLOCK,
                driver_inputs: 0,
                driver_outputs: 2,
                workers: 0,
                realtime: false,
            });
            let frame =
                |sixteenth: f64| (timeline.seconds_at(sixteenth / 16.0) * fs).ceil() as usize;
            let source = NodeId(0);
            let values = remote.add_node(source, &INSTRUMENT, Box::new(Dc(1.0)));
            let heard = recorder(&mut remote, 1, &AUTOMATED);
            remote.send(Command::Timeline(Box::new(timeline.clone())));
            set_lane(
                &mut remote,
                StripId::Node(source),
                Control::Volume,
                lane(|s| Some(10 + s)),
            );
            set_lane(
                &mut remote,
                StripId::Node(NodeId(1)),
                Control::Param(0),
                lane(Some),
            );
            for held in [true, false] {
                for (strip, control) in [(source, Control::Volume), (NodeId(1), Control::Param(0))]
                {
                    touch(&mut remote, StripId::Node(strip), control, held);
                }
            }
            remote.send(Command::Play);
            // At 400 BPM a sixteenth is 37.5 ms: 0.5 s ends in sixteenth 13, 0.25 s in 6.
            run(&mut engine, 0.0, frame(13.5));
            assert_eq!(values.settings().volume, 100, "at {fs} Hz, 13 skipped");
            run(&mut engine, 0.0, frame(14.5) - frame(13.5));
            assert_eq!(values.settings().volume, 24, "at {fs} Hz, 14 played");
            let params = params_heard(&heard);
            assert_eq!(params.first(), Some(&(frame(7.0), 7.0)), "at {fs} Hz");
        }
    }

    #[test]
    fn lane_entries_set_strip_controls_at_their_sixteenths() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let source = dc(&mut remote, 0, 1.0);
        let effect = through(&mut remote, 1);
        send(&mut remote, source, effect, true, 100);
        let lanes = StripId::Node(source);
        set_lane(
            &mut remote,
            lanes,
            Control::Volume,
            lane(|s| (s == 1).then_some(0)),
        );
        for control in [
            Control::Send(0),
            Control::Send(1),
            Control::Band(Band::Bass),
        ] {
            set_lane(
                &mut remote,
                lanes,
                control,
                lane(|s| (s == 2).then_some(50)),
            );
        }
        remote.send(Command::Strip {
            strip: StripId::Master,
            control: StripControl::Equaliser(true),
        });
        set_lane(
            &mut remote,
            StripId::Master,
            Control::Band(Band::Treble),
            lane(|s| (s == 2).then_some(90)),
        );
        remote.send(Command::Play);
        let output = run(&mut engine, 0.0, SIXTEENTH + BLOCK);
        let gain = output[0][SIXTEENTH - 1];
        assert!(
            close(gain, output[0][SIXTEENTH - 2]),
            "settled before the entry"
        );
        assert!(output[0][SIXTEENTH] < gain, "the entry plays at its frame");
        strip(&mut remote, source, StripControl::Volume(90));
        run(&mut engine, 0.0, 2 * SIXTEENTH);
        let node = node(&engine, source);
        assert_eq!(
            node.strip.settings().volume,
            90,
            "an empty entry keeps the value"
        );
        assert_eq!(
            node.sends[0].level, 50,
            "a send with an effect plays its lane"
        );
        assert_eq!(node.sends[1].level, 0, "an empty slot's lane is skipped");
        assert_eq!(node.strip.settings().bands, [64; 3], "the equaliser is off");
        assert_eq!(
            engine.master.strip.settings().bands,
            [64, 64, 90],
            "the master's is on"
        );
    }

    #[test]
    fn param_lanes_and_values_reach_the_module_at_their_frames() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let heard = recorder(&mut remote, 0, &AUTOMATED);
        let id = StripId::Node(NodeId(0));
        set_lane(
            &mut remote,
            id,
            Control::Param(0),
            lane(|s| (s == 3).then_some(5)),
        );
        remote.send(Command::Param {
            node: NodeId(0),
            index: 0,
            value: 0.5,
        });
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Play);
        run(&mut engine, 0.0, 4 * SIXTEENTH);
        // Play came a block after the song's first frame.
        let at = BLOCK + 3 * SIXTEENTH;
        assert_eq!(params_heard(&heard), [(0, 0.5), (at, 5.0)]);
        let heard = heard.lock().expect("the engine holds no lock");
        let at = heard
            .iter()
            .position(|&(frame, _)| frame == at)
            .expect("the sixteenth was heard");
        assert!(
            matches!(heard[at + 1].1, EventKind::Step { sixteenth: 3, .. }),
            "the step after its values",
        );
    }

    fn every() -> Box<crate::Lane> {
        lane(|s| Some(s * 8))
    }

    /// Lanes on the instrument's strip, the master's and a module's parameter, the parameter
    /// held and set by the UI, the instrument's volume held; the module's node.
    fn automate(remote: &mut Remote, instrument: NodeId) -> NodeId {
        let automated = NodeId(201);
        remote.add_node(automated, &AUTOMATED, Box::new(Dc(0.1)));
        for control in [Control::Volume, Control::Send(0), Control::Band(Band::Bass)] {
            set_lane(remote, StripId::Node(instrument), control, every());
        }
        set_lane(remote, StripId::Master, Control::Pan, every());
        set_lane(remote, StripId::Node(automated), Control::Param(0), every());
        remote.send(Command::Param {
            node: automated,
            index: 0,
            value: 1.0,
        });
        touch(remote, StripId::Node(automated), Control::Param(0), true);
        touch(remote, StripId::Node(instrument), Control::Volume, true);
        automated
    }

    /// Notes held past the loop's end, and more events than a block's room.
    fn crowded_sequence() -> Sequence {
        let mut events = vec![note(12, 60, 8), note(14, 61, 8)];
        events.extend((0..2000).map(|_| SeqEvent {
            tick: 3,
            kind: SeqKind::Midi(Midi::ChannelPressure {
                channel: 0,
                pressure: 1,
            }),
        }));
        Sequence::new(0, 1, 4, events)
    }

    /// A pattern module playing its score and following Beatrice playing hers, and the
    /// instrument's first bar muted; the module.
    fn scores(remote: &mut Remote, instrument: NodeId) -> NodeId {
        let patterns = NodeId(200);
        remote.add_node(patterns, &PATTERNS, Box::new(Dc(0.1)));
        remote.send(Command::Follow {
            node: patterns,
            on: true,
        });
        remote.send(Command::BeatricePatterns(Box::new(
            [[Chord::default(); 8]; 64],
        )));
        remote.send(Command::BeatriceScore(Box::new([Some(1); crate::BARS])));
        let mut score = Box::new([None; crate::BARS]);
        score[0] = Some(1);
        remote.send(Command::PatternScore {
            node: patterns,
            score,
        });
        let mut mutes = Box::new([false; crate::BARS]);
        mutes[0] = true;
        remote.send(Command::MuteScore {
            node: instrument,
            score: mutes,
        });
        patterns
    }

    /// An input with more waiting than a block takes, into the instrument, which is armed; and
    /// more of the UI's notes than a block takes.
    fn crowded_midi_input(remote: &mut Remote, instrument: NodeId) -> PortId {
        let (port, mut input) = remote.add_midi_input().expect("a port is free");
        remote.send(Command::TrackMidi {
            node: instrument,
            channel: None,
            armed: true,
        });
        // The first CC is learning's, the second moves the learned volume.
        for value in [1, 2] {
            input.push(Instant::now(), &control_change(0, 7, value));
        }
        for key in 0..(midi::ROOM + 44) {
            input.push(Instant::now(), &[0x90, (key % 128) as u8, 100]);
        }
        for key in 0..=crate::track::UI_ROOM {
            let midi = Midi::decode(&[0x90, key as u8, 100]).expect("a note on");
            remote.send(Command::Midi {
                node: instrument,
                midi,
            });
        }
        port
    }

    /// Sleeps in its first block.
    struct Sleeper(Option<Duration>);

    impl Module for Sleeper {
        fn process(&mut self, _: &mut Block<'_>) {
            if let Some(time) = self.0.take() {
                std::thread::sleep(time);
            }
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
        }

        fn stop(&mut self) {}
    }

    #[test]
    fn cpu_load_is_the_worst_block_of_the_last_second() {
        let (mut engine, mut remote) = engine(0, 2);
        let block = Duration::from_secs_f64(BLOCK as f64 / FS);
        remote.add_node(NodeId(0), &INSTRUMENT, Box::new(Sleeper(Some(3 * block))));
        let load = Arc::clone(remote.cpu_load());
        let second = (FS as usize).div_ceil(BLOCK);
        let now = Instant::now();
        for _ in 1..second {
            run_at(&mut engine, BLOCK, now);
        }
        assert_eq!(
            load.threads().collect::<Vec<_>>(),
            [0.0],
            "the second not over"
        );
        run_at(&mut engine, BLOCK, now);
        let worst = load.threads().next().unwrap();
        assert!(worst >= 3.0, "the sleeping block: {worst}");
        for _ in 0..second {
            run_at(&mut engine, BLOCK, now);
        }
        let worst = load.threads().next().unwrap();
        assert!(worst < 1.0, "the next second: {worst}");

        let mut setup = setup(0, 2);
        setup.workers = 2;
        let (_, remote) = Engine::new(setup);
        assert_eq!(remote.cpu_load().threads().count(), 3, "a slot a thread");
    }

    #[test]
    fn process_allocates_nothing() {
        let mut setup = setup(2, 4);
        setup.workers = 2;
        let (mut engine, mut remote) = Engine::new(setup);
        let instrument = dc(&mut remote, 0, 0.5);
        let effect = through(&mut remote, 1);
        let fading = through(&mut remote, 2);
        // More than the first vectors hold, so the engine moves to larger ones.
        for id in 3..100 {
            dc(&mut remote, id, 0.1);
        }
        send(&mut remote, instrument, effect, true, 100);
        remote.send(Command::Send {
            node: instrument,
            slot: 1,
            send: Some(SendSettings {
                target: fading,
                pre: false,
                level: 90,
            }),
        });
        remote.send(Command::PlugInputs {
            node: effect,
            channel: 0,
            driver: Box::new([0, 1]),
        });
        remote.send(Command::PlugOutput {
            driver: 2,
            source: Some((StripId::Node(effect), 0)),
        });
        strip(&mut remote, effect, StripControl::Equaliser(true));
        remote.send(Command::Timeline(Box::default()));
        remote.send(Command::Loop {
            on: true,
            start: 0,
            end: 1,
        });
        remote.send(Command::Shuffle(70));
        let patterns = scores(&mut remote, instrument);
        sequences(&mut remote, 0, vec![crowded_sequence()]);
        let automated = automate(&mut remote, instrument);
        let port = crowded_midi_input(&mut remote, instrument);
        let learned = learned(None, None, 7, StripId::Node(instrument), Control::Volume);
        remote.send(Command::Learned(Box::new([learned])));
        remote.send(Command::LearnNext(true));
        remote.send(Command::Sync {
            mode: crate::SyncMode::Master,
            latency_ms: 80,
        });
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        let input = vec![0.25; BLOCK];
        let mut outputs = vec![vec![0.0; BLOCK]; 4];
        let mut process = |engine: &mut Engine| {
            let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
            let inputs: [&[f32]; 2] = [&input, &input];
            allocations_in(|| engine.process(&inputs, &mut slices, BLOCK, Instant::now()))
                + engine.pool.allocations()
        };
        assert_eq!(
            process(&mut engine),
            0,
            "adding, growing, sending, plugging"
        );
        remote.send(Command::Remove(fading));
        remote.send(Command::CloseMidiInput(port));
        remote.send(Command::Learned(Box::new([learned, learned])));
        remote.send(Command::Send {
            node: instrument,
            slot: 0,
            send: None,
        });
        remote.send(Command::SelectPattern {
            node: patterns,
            pattern: 3,
        });
        remote.send(Command::Locate(0.5));
        touch(
            &mut remote,
            StripId::Node(automated),
            Control::Param(0),
            false,
        );
        set_lane(
            &mut remote,
            StripId::Node(instrument),
            Control::Pan,
            every(),
        );
        sequences(
            &mut remote,
            0,
            vec![Sequence::new(0, 1, 4, vec![note(10, 62, 9)])],
        );
        for _ in 0..400 {
            assert_eq!(
                process(&mut engine),
                0,
                "fading, handing back, playing the loop"
            );
        }
        assert!(engine.find(fading).is_none());
    }

    #[test]
    fn midi_input_acts_one_block_late_at_its_offset() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        remote.send(Command::TrackMidi {
            node: NodeId(0),
            channel: Some(0),
            armed: false,
        });
        let (_, mut input) = remote.add_midi_input().expect("a port is free");
        let start = Instant::now();
        input.push(after(start, 100), &[0x90, 60, 100]);
        run_at(&mut engine, BLOCK, start);
        input.push(after(start, BLOCK + 10), &[0x80, 60, 0]);
        run_at(&mut engine, BLOCK, after(start, BLOCK));
        run_at(&mut engine, BLOCK, after(start, 2 * BLOCK));
        assert_eq!(
            midi_heard(&heard),
            [(BLOCK + 100, on(60)), (2 * BLOCK + 10, off(60))],
        );
    }

    #[test]
    fn channel_messages_reach_matching_or_armed_all_instruments() {
        let (mut engine, mut remote) = engine(0, 2);
        let tracks = [
            (Some(1), false),
            (None, true),
            (None, false),
            (Some(2), true),
        ];
        let mut heard: Vec<Heard> = Vec::new();
        for (id, (channel, armed)) in (0..).zip(tracks) {
            heard.push(recorder(&mut remote, id, &INSTRUMENT));
            let node = NodeId(id);
            remote.send(Command::TrackMidi {
                node,
                channel,
                armed,
            });
        }
        heard.push(recorder(&mut remote, 9, &EFFECT));
        remote.send(Command::TrackMidi {
            node: NodeId(9),
            channel: None,
            armed: true,
        });
        let (_, mut input) = remote.add_midi_input().expect("a port is free");
        let start = Instant::now();
        input.push(start, &[0xb1, 7, 90]);
        input.push(start, &[0xc3, 4]);
        run_at(&mut engine, BLOCK, after(start, 1));
        let volume = Midi::Control {
            channel: 1,
            controller: 7,
            value: 90,
        };
        let program = Midi::Program {
            channel: 3,
            program: 4,
        };
        let messages: Vec<Vec<Midi>> = heard
            .iter()
            .map(|heard| {
                midi_heard(heard)
                    .into_iter()
                    .map(|(_, midi)| midi)
                    .collect()
            })
            .collect();
        assert_eq!(
            messages,
            [vec![volume], vec![volume, program], vec![], vec![], vec![]],
            "channel 1, All armed, All, channel 2, an effect",
        );
    }

    #[test]
    fn full_midi_input_drops_the_newest_and_counts() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        remote.send(Command::TrackMidi {
            node: NodeId(0),
            channel: None,
            armed: true,
        });
        let (_, mut input) = remote.add_midi_input().expect("a port is free");
        let start = Instant::now();
        for i in 0..(midi::QUEUE + 10) {
            input.push(start, &[0xb0, 1, (i % 128) as u8]);
        }
        assert_eq!(remote.midi_dropped(), 10);
        for k in 1..=(midi::QUEUE / midi::ROOM + 1) {
            run_at(&mut engine, BLOCK, after(start, k * BLOCK));
        }
        let heard = midi_heard(&heard);
        let values: Vec<u8> = heard
            .iter()
            .map(|&(_, midi)| match midi {
                Midi::Control { value, .. } => value,
                _ => unreachable!("only controllers were sent"),
            })
            .collect();
        let kept: Vec<u8> = (0..midi::QUEUE).map(|i| (i % 128) as u8).collect();
        assert_eq!(values, kept);
        let first_block = heard.iter().filter(|&&(frame, _)| frame < BLOCK).count();
        assert_eq!(first_block, midi::ROOM, "the rest waits for the next block");
    }

    #[test]
    fn closed_midi_inputs_free_their_ports() {
        let (mut engine, mut remote) = engine(0, 2);
        let ports: Vec<PortId> = (0..midi::PORTS)
            .map(|_| remote.add_midi_input().expect("a port is free").0)
            .collect();
        assert!(remote.add_midi_input().is_none());
        remote.send(Command::CloseMidiInput(ports[0]));
        run(&mut engine, 0.0, BLOCK);
        remote.flush();
        assert!(remote.add_midi_input().is_some());
    }

    /// Each recorded lane entry as strip, control, bar, sixteenth and value.
    fn lanes_recorded(remote: &mut Remote) -> Vec<(StripId, Control, u16, u8, u8)> {
        remote
            .recorded()
            .filter_map(|recorded| match recorded {
                Recorded::Lane {
                    strip,
                    control,
                    bar,
                    sixteenth,
                    value,
                } => Some((strip, control, bar, sixteenth, value)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn full_record_queue_drops_the_newest_and_tells_once() {
        let setup = EngineSetup {
            fs: FS,
            max_block: BLOCK,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        };
        let (mut engine, mut remote) = Engine::with_queues(setup, crate::remote::QUEUE, 4);
        let values = Arc::clone(remote.transport());
        tempo(&mut remote, 120);
        let source = dc(&mut remote, 0, 1.0);
        touch(&mut remote, StripId::Node(source), Control::Volume, true);
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        run(&mut engine, 0.0, 8 * SIXTEENTH);
        let sixteenths: Vec<u8> = lanes_recorded(&mut remote)
            .into_iter()
            .map(|(.., sixteenth, _)| sixteenth)
            .collect();
        assert_eq!(
            sixteenths,
            [0, 1, 2],
            "after Beatrice's bar 0 entry, the newest dropped"
        );
        assert!(values.take_incomplete(), "marked incomplete");
        run(&mut engine, 0.0, 8 * SIXTEENTH);
        assert!(!values.take_incomplete(), "told once a recording");
        assert_eq!(remote.recorded().count(), 4);
        remote.send(Command::Record(true));
        run(&mut engine, 0.0, 8 * SIXTEENTH);
        assert!(values.take_incomplete(), "a new recording is told again");
    }

    #[test]
    fn held_strip_control_records_each_sixteenth_and_leaves_bar_starts_empty() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let source = dc(&mut remote, 0, 1.0);
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        run(&mut engine, 0.0, BAR + SIXTEENTH);
        assert_eq!(
            lanes_recorded(&mut remote),
            [],
            "nothing held, no bar start"
        );
        for control in [Control::Volume, Control::Send(0)] {
            touch(&mut remote, StripId::Node(source), control, true);
        }
        strip(&mut remote, source, StripControl::Volume(90));
        run(&mut engine, 0.0, BAR);
        let expected: Vec<_> = (1..16)
            .map(|sixteenth| (1, sixteenth))
            .chain([(2, 0)])
            .map(|(bar, sixteenth)| (StripId::Node(source), Control::Volume, bar, sixteenth, 90))
            .collect();
        assert_eq!(
            lanes_recorded(&mut remote),
            expected,
            "an empty slot's send is not recorded",
        );
    }

    #[test]
    fn module_control_fills_empty_bar_starts_and_records_while_held() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let node = NodeId(0);
        remote.add_node(node, &AUTOMATED, Box::new(Dc(0.0)));
        let mut lane = Box::new([None; crate::BARS * 16]);
        lane[16] = Some(5);
        set_lane(&mut remote, StripId::Node(node), Control::Param(0), lane);
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        run(&mut engine, 0.0, 3 * BAR + SIXTEENTH);
        let entry = |bar, sixteenth, value| {
            (
                StripId::Node(node),
                Control::Param(0),
                bar,
                sixteenth,
                value,
            )
        };
        assert_eq!(
            lanes_recorded(&mut remote),
            [entry(0, 0, 64), entry(2, 0, 5), entry(3, 0, 5)],
            "the default, then the value bar 1's entry played",
        );
        touch(&mut remote, StripId::Node(node), Control::Param(0), true);
        remote.send(Command::Param {
            node,
            index: 0,
            value: 10.0,
        });
        run(&mut engine, 0.0, 2 * SIXTEENTH);
        assert_eq!(
            lanes_recorded(&mut remote),
            [entry(3, 1, 10), entry(3, 2, 10)]
        );
    }

    #[test]
    fn recording_writes_selections_and_fills_every_fourth_bar() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let node = NodeId(0);
        remote.add_node(node, &PATTERNS, Box::new(Dc(0.0)));
        let mut score = Box::new([None; crate::BARS]);
        score[2] = Some(2);
        remote.send(Command::PatternScore { node, score });
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        run(&mut engine, 0.0, 5 * BAR + SIXTEENTH);
        remote.send(Command::SelectPattern { node, pattern: 3 });
        run(&mut engine, 0.0, 4 * BAR);
        let patterns: Vec<(u16, u8)> = remote
            .recorded()
            .filter_map(|recorded| match recorded {
                Recorded::Pattern { bar, pattern, .. } => Some((bar, pattern)),
                _ => None,
            })
            .collect();
        assert_eq!(
            patterns,
            [(0, 0), (4, 2), (6, 3), (8, 3)],
            "bar 2's entry is kept, the selection lands at bar 6",
        );
    }

    fn chord(key: u8) -> Chord {
        Chord {
            key,
            ..Chord::default()
        }
    }

    fn chords_heard(heard: &Heard) -> Vec<(usize, Option<Chord>)> {
        let heard = heard.lock().expect("the engine holds no lock");
        (heard.iter())
            .filter_map(|&(frame, kind)| match kind {
                EventKind::Chord(chord) => Some((frame, chord)),
                _ => None,
            })
            .collect()
    }

    /// A track of `PATTERNS` following Beatrice.
    fn follower(remote: &mut Remote, id: u32) -> Heard {
        let heard = recorder(remote, id, &PATTERNS);
        remote.send(Command::Follow {
            node: NodeId(id),
            on: true,
        });
        heard
    }

    #[test]
    fn beatrices_selection_plays_from_the_next_bar_start_or_at_once_while_stopped() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let heard = follower(&mut remote, 0);
        let mut patterns = Box::new([[Chord::default(); 8]; 64]);
        patterns[5] = [chord(7); 8];
        remote.send(Command::BeatricePatterns(patterns));
        let values = Arc::clone(remote.beatrice());
        remote.send(Command::Play);
        run(&mut engine, 0.0, BAR / 2 + BLOCK);
        remote.send(Command::SelectBeatricePattern(5));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!((values.pattern(), values.queued()), (0, Some(5)), "queued");
        run(&mut engine, 0.0, BAR / 2);
        assert_eq!(
            chords_heard(&heard),
            [(0, chord(0)), (BAR / 2, chord(0)), (BAR, chord(7))]
                .map(|(at, chord)| (at, Some(chord))),
        );
        assert_eq!((values.pattern(), values.queued()), (5, None), "playing");
        remote.send(Command::Stop);
        remote.send(Command::SelectBeatricePattern(2));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!((values.pattern(), values.queued()), (2, None), "at once");
    }

    #[test]
    fn chords_start_at_sixteenths_0_and_8_of_each_bar() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = follower(&mut remote, 0);
        let mut timeline = Box::new(crate::Timeline {
            tempo: 120,
            ..crate::Timeline::default()
        });
        timeline.bar_lengths[1] = 12;
        remote.send(Command::Timeline(timeline));
        let mut patterns = Box::new([[Chord::default(); 8]; 64]);
        patterns[0] = std::array::from_fn(|step| chord(step as u8));
        remote.send(Command::BeatricePatterns(patterns));
        remote.send(Command::Play);
        run(&mut engine, 0.0, 37 * SIXTEENTH);
        let at = |sixteenth: usize, key: u8| (sixteenth * SIXTEENTH, Some(chord(key)));
        assert_eq!(
            chords_heard(&heard),
            [
                at(0, 0),
                at(8, 1),
                at(16, 2),
                at(24, 3),
                at(28, 4),
                at(36, 5)
            ],
            "bar 1 is 12 sixteenths long",
        );
    }

    #[test]
    fn recording_writes_beatrices_selections_and_fills_every_fourth_bar() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let mut score = Box::new([None; crate::BARS]);
        score[2] = Some(2);
        remote.send(Command::BeatriceScore(score));
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        run(&mut engine, 0.0, 5 * BAR + SIXTEENTH);
        remote.send(Command::SelectBeatricePattern(3));
        run(&mut engine, 0.0, 4 * BAR);
        let patterns: Vec<(u16, u8)> = remote
            .recorded()
            .filter_map(|recorded| match recorded {
                Recorded::Beatrice { bar, pattern } => Some((bar, pattern)),
                _ => None,
            })
            .collect();
        assert_eq!(
            patterns,
            [(0, 0), (4, 2), (6, 3), (8, 3)],
            "bar 2's entry is kept, the selection lands at bar 6",
        );
    }

    #[test]
    fn chords_reach_only_followers_before_their_step() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let following = follower(&mut remote, 0);
        let not_following = recorder(&mut remote, 1, &PATTERNS);
        let cannot_follow = recorder(&mut remote, 2, &INSTRUMENT);
        remote.send(Command::Follow {
            node: NodeId(2),
            on: true,
        });
        let mut patterns = Box::new([[Chord::default(); 8]; 64]);
        patterns[0][1] = chord(2);
        remote.send(Command::BeatricePatterns(patterns));
        remote.send(Command::Play);
        run(&mut engine, 0.0, BAR / 2 + BLOCK);
        let at_half: Vec<EventKind> = (following.lock().expect("the engine holds no lock"))
            .iter()
            .filter(|&&(frame, _)| frame == BAR / 2)
            .map(|&(_, kind)| kind)
            .collect();
        let step = EventKind::Step {
            bar: 0,
            sixteenth: 8,
            sequence: false,
        };
        assert_eq!(at_half, [EventKind::Chord(Some(chord(2))), step]);
        assert_eq!(chords_heard(&not_following), []);
        assert_eq!(chords_heard(&cannot_follow), []);
        remote.send(Command::Follow {
            node: NodeId(0),
            on: false,
        });
        run(&mut engine, 0.0, BAR);
        let off = BAR / 2 + BLOCK;
        assert_eq!(
            chords_heard(&following)[2..],
            [(off, None)],
            "no chord once, then nothing",
        );
    }

    /// Each recorded MIDI message as bar, tick and message.
    fn midi_recorded(remote: &mut Remote) -> Vec<(u16, u8, Midi)> {
        remote
            .recorded()
            .filter_map(|recorded| match recorded {
                Recorded::Midi {
                    bar, tick, midi, ..
                } => Some((bar, tick, midi)),
                _ => None,
            })
            .collect()
    }

    /// An instrument taking every channel, recording and playing at 120 BPM.
    fn recording_input(remote: &mut Remote) -> (Heard, MidiInput) {
        tempo(remote, 120);
        let heard = recorder(remote, 0, &INSTRUMENT);
        remote.send(Command::TrackMidi {
            node: NodeId(0),
            channel: None,
            armed: true,
        });
        let (_, input) = remote.add_midi_input().expect("a port is free");
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        (heard, input)
    }

    fn released(key: u8) -> Midi {
        Midi::NoteOff {
            channel: 0,
            key,
            velocity: 64,
        }
    }

    #[test]
    fn recording_holds_only_midi_input() {
        let (mut engine, mut remote) = engine(0, 2);
        let (heard, mut input) = recording_input(&mut remote);
        sequences(
            &mut remote,
            0,
            vec![Sequence::new(0, 1, 4, vec![note(0, 62, 2), note(4, 64, 2)])],
        );
        let start = Instant::now();
        input.push(start, &[0x90, 60, 100]);
        run_at(&mut engine, SIXTEENTH, after(start, 1));
        input.push(after(start, SIXTEENTH), &[0x80, 60, 0]);
        run_at(&mut engine, BAR, after(start, SIXTEENTH + 1));
        let played: Vec<Midi> = midi_heard(&heard).into_iter().map(|(_, m)| m).collect();
        assert!(
            played.contains(&on(62)) && played.contains(&on(64)),
            "{played:?}"
        );
        let recorded: Vec<Midi> = midi_recorded(&mut remote)
            .into_iter()
            .map(|(.., midi)| midi)
            .collect();
        assert_eq!(
            recorded,
            [on(60), off(60)],
            "the sequence's notes are not recorded"
        );
    }

    #[test]
    fn note_held_over_the_loop_jump_ends_at_the_loop_end() {
        let (mut engine, mut remote) = engine(0, 2);
        remote.send(Command::Loop {
            on: true,
            start: 2,
            end: 3,
        });
        remote.send(Command::Locate(2.0));
        let (_, mut input) = recording_input(&mut remote);
        let start = Instant::now();
        run_at(&mut engine, BLOCK, start);
        input.push(after(start, 10), &[0x90, 60, 100]);
        run_at(&mut engine, BAR, after(start, BLOCK));
        assert_eq!(
            midi_recorded(&mut remote),
            [(2, 0, on(60)), (2, 95, released(60))],
            "the off at the jump, before bar 2 plays again",
        );
    }

    #[test]
    fn stop_ends_recorded_notes_and_only_playing_records() {
        let (mut engine, mut remote) = engine(0, 2);
        let (_, mut input) = recording_input(&mut remote);
        input.push(Instant::now(), &[0x90, 60, 100]);
        run(&mut engine, 0.0, 4 * SIXTEENTH);
        remote.send(Command::Stop);
        run(&mut engine, 0.0, BLOCK);
        let recorded = midi_recorded(&mut remote);
        assert_eq!(recorded.len(), 2);
        assert_eq!((recorded[0].2, recorded[1].2), (on(60), released(60)));
        assert_eq!(
            (recorded[1].0, recorded[1].1),
            (0, 24),
            "at the stop's position, 4 sixteenths in"
        );
        input.push(Instant::now(), &[0x90, 61, 100]);
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Play);
        input.push(Instant::now(), &[0x90, 62, 100]);
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Record(true));
        remote.send(Command::Record(false));
        input.push(Instant::now(), &[0x90, 63, 100]);
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(
            midi_recorded(&mut remote),
            [],
            "stopped, then playing without recording"
        );
    }

    fn control_change(channel: u8, controller: u8, value: u8) -> [u8; 3] {
        [0xb0 | channel, controller, value]
    }

    fn learned(
        port: Option<PortId>,
        channel: Option<u8>,
        controller: u8,
        strip: StripId,
        control: Control,
    ) -> Learned {
        Learned {
            port,
            channel,
            controller,
            strip,
            control,
        }
    }

    #[test]
    fn learn_matches_port_channel_and_controller() {
        let (mut engine, mut remote) = engine(0, 2);
        let node = NodeId(0);
        let heard = Heard::default();
        let values = remote.add_node(
            node,
            &AUTOMATED,
            Box::new(Recorder {
                heard: Arc::clone(&heard),
                frame: 0,
            }),
        );
        remote.send(Command::TrackMidi {
            node,
            channel: None,
            armed: true,
        });
        let (one, mut first) = remote.add_midi_input().expect("a port is free");
        let (_, mut second) = remote.add_midi_input().expect("a port is free");
        let strip = StripId::Node(node);
        remote.send(Command::Learned(Box::new([
            learned(Some(one), Some(1), 7, strip, Control::Volume),
            learned(None, None, 10, strip, Control::Pan),
            learned(None, Some(0), 1, strip, Control::Param(0)),
        ])));
        let now = Instant::now();
        first.push(now, &control_change(2, 7, 21));
        second.push(now, &control_change(1, 7, 20));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.settings().volume, 100, "another port or channel");
        first.push(Instant::now(), &control_change(1, 7, 30));
        second.push(Instant::now(), &control_change(5, 10, 3));
        first.push(Instant::now(), &control_change(0, 1, 50));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.settings().volume, 30);
        assert_eq!(values.settings().pan, 3, "any port and any channel");
        let params: Vec<f32> = params_heard(&heard)
            .into_iter()
            .map(|(_, value)| value)
            .collect();
        assert_eq!(params, [50.0]);
        let routed: Vec<Midi> = midi_heard(&heard)
            .into_iter()
            .map(|(_, midi)| midi)
            .collect();
        assert_eq!(
            routed,
            [
                Midi::Control {
                    channel: 2,
                    controller: 7,
                    value: 21,
                },
                Midi::Control {
                    channel: 1,
                    controller: 7,
                    value: 20,
                },
            ],
            "only the unmatched CCs reach the track",
        );
    }

    static INDICATING: ModuleType = ModuleType {
        id: "frames",
        kind: Kind::Instrument,
        inputs: 0,
        params: &[],
        indicators: &[IndicatorDesc { id: "frames" }],
        uses_patterns: false,
        follows: false,
        sequences: false,
        presets: &[],
    };

    /// Shows the frames it has rendered as its indicator.
    struct Frames(f32);

    impl Module for Frames {
        fn process(&mut self, block: &mut Block<'_>) {
            self.0 += block.frames() as f32;
            block.indicators[0] = self.0;
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
        }

        fn stop(&mut self) {}
    }

    #[test]
    fn an_indicator_written_in_a_block_is_read_through_the_remote() {
        let (mut engine, mut remote) = engine(0, 2);
        let node = NodeId(0);
        remote.add_node(node, &INDICATING, Box::new(Frames(0.0)));
        let indicator = |remote: &Remote| {
            let values = remote.values(StripId::Node(node)).expect("an added node");
            values.indicator(0)
        };
        assert_eq!(indicator(&remote), 0.0, "0 before the first block");
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(indicator(&remote), BLOCK as f32);
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(indicator(&remote), (2 * BLOCK) as f32, "the last block's");
    }

    #[test]
    fn published_param_follows_ui_lane_and_cc() {
        let (mut engine, mut remote) = engine(0, 2);
        let node = NodeId(0);
        let strip = StripId::Node(node);
        let values = remote.add_node(node, &AUTOMATED, Box::new(Dc(0.0)));
        assert_eq!(values.param(0), 64.0, "the default before the first block");
        remote.send(Command::Param {
            node,
            index: 0,
            value: 10.0,
        });
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.param(0), 10.0, "the UI's");
        set_lane(&mut remote, strip, Control::Param(0), lane(|_| Some(100)));
        remote.send(Command::Play);
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.param(0), 100.0, "the lane's");
        let (_, mut input) = remote.add_midi_input().expect("a port is free");
        remote.send(Command::Learned(Box::new([learned(
            None,
            None,
            7,
            strip,
            Control::Param(0),
        )])));
        input.push(Instant::now(), &control_change(0, 7, 20));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.param(0), 20.0, "the learned CC's");
        assert_eq!(
            remote.recorded().collect::<Vec<_>>(),
            [Recorded::Moved {
                strip,
                control: Control::Param(0),
                value: 20,
            }],
            "only the CC's value is the song's",
        );
        assert!(
            Arc::ptr_eq(remote.values(strip).expect("added"), &values),
            "the remote keeps the node's values",
        );
        remote.send(Command::Remove(node));
        for _ in 0..100 {
            run(&mut engine, 0.0, BLOCK);
            remote.flush();
        }
        assert!(remote.values(strip).is_none(), "handed back");
    }

    #[test]
    fn learn_next_reports_the_next_controller() {
        let (mut engine, mut remote) = engine(0, 2);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        remote.send(Command::TrackMidi {
            node: NodeId(0),
            channel: None,
            armed: true,
        });
        let (port, mut input) = remote.add_midi_input().expect("a port is free");
        remote.send(Command::LearnNext(true));
        input.push(Instant::now(), &[0x90, 60, 100]);
        input.push(Instant::now(), &control_change(3, 74, 1));
        input.push(Instant::now(), &control_change(3, 75, 2));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(
            remote.recorded().collect::<Vec<_>>(),
            [Recorded::Controller {
                port,
                channel: 3,
                controller: 74,
            }],
        );
        let routed: Vec<Midi> = midi_heard(&heard)
            .into_iter()
            .map(|(_, midi)| midi)
            .collect();
        assert_eq!(
            routed,
            [
                on(60),
                Midi::Control {
                    channel: 3,
                    controller: 75,
                    value: 2,
                },
            ],
            "the learned CC is not routed, and learning ends with it",
        );
    }

    #[test]
    fn held_control_ignores_its_cc() {
        let (mut engine, mut remote) = engine(0, 2);
        let node = NodeId(0);
        let heard = recorder(&mut remote, 0, &INSTRUMENT);
        let values = remote.add_node(NodeId(1), &INSTRUMENT, Box::new(Dc(0.0)));
        remote.send(Command::TrackMidi {
            node,
            channel: None,
            armed: true,
        });
        let strip = StripId::Node(NodeId(1));
        remote.send(Command::Learned(Box::new([learned(
            None,
            None,
            7,
            strip,
            Control::Volume,
        )])));
        touch(&mut remote, strip, Control::Volume, true);
        let (_, mut input) = remote.add_midi_input().expect("a port is free");
        input.push(Instant::now(), &control_change(0, 7, 30));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.settings().volume, 100, "the mouse wins");
        assert_eq!(
            midi_heard(&heard),
            [],
            "a learned CC is consumed while held"
        );
        touch(&mut remote, strip, Control::Volume, false);
        input.push(Instant::now(), &control_change(0, 7, 40));
        run(&mut engine, 0.0, BLOCK);
        assert_eq!(values.settings().volume, 40, "released");
    }

    #[test]
    fn midi_moved_control_records_each_sixteenth_of_its_window() {
        let (mut engine, mut remote) = engine(0, 2);
        tempo(&mut remote, 120);
        let source = dc(&mut remote, 0, 1.0);
        let strip = StripId::Node(source);
        remote.send(Command::Learned(Box::new([learned(
            None,
            None,
            7,
            strip,
            Control::Volume,
        )])));
        let (_, mut input) = remote.add_midi_input().expect("a port is free");
        remote.send(Command::Record(true));
        remote.send(Command::Play);
        run(&mut engine, 0.0, BAR);
        input.push(Instant::now(), &control_change(0, 7, 90));
        run(&mut engine, 0.0, BAR);
        // The 0.5 s window from the block after the CC's: sixteenths 1–4 of bar 1.
        let expected: Vec<_> = (1..=4)
            .map(|sixteenth| (strip, Control::Volume, 1, sixteenth, 90))
            .collect();
        assert_eq!(lanes_recorded(&mut remote), expected);
        touch(&mut remote, strip, Control::Volume, true);
        touch(&mut remote, strip, Control::Volume, false);
        run(&mut engine, 0.0, BAR);
        assert_eq!(
            lanes_recorded(&mut remote),
            [],
            "a mouse-released control does not record"
        );
    }

    fn bank() -> Arc<cleo_dsp::Interpolator> {
        static BANK: std::sync::OnceLock<Arc<cleo_dsp::Interpolator>> = std::sync::OnceLock::new();
        Arc::clone(BANK.get_or_init(Arc::default))
    }

    /// Each channel constant at its value, so a read away from the ends gives it back.
    fn constant_sample(fs: f64, values: &[f32], frames: usize, i16_data: bool) -> Arc<SampleData> {
        let (depth, samples) = if i16_data {
            let scale = 1.0 / 32768.0;
            let channels = values
                .iter()
                .map(|&v| vec![(v / scale) as i16; frames].into_boxed_slice())
                .collect();
            (Depth::Int(16), Samples::I16 { channels, scale })
        } else {
            let channels = values
                .iter()
                .map(|&v| vec![v; frames].into_boxed_slice())
                .collect();
            (Depth::Float, Samples::F32(channels))
        };
        Arc::new(SampleData::new(fs, depth, samples))
    }

    fn listen(remote: &mut Remote, sample: Arc<SampleData>, rate: f64, gain: f32) {
        remote.send(Command::Preview(Some(Preview {
            sample,
            interpolator: bank(),
            rate,
            gain,
        })));
    }

    #[test]
    fn preview_plays_every_channel_count() {
        let k = FRAC_1_SQRT_2;
        let cases: [(&[f32], [f32; 2]); 4] = [
            (&[0.5], [0.5, 0.5]),
            (&[0.5, -0.25], [0.5, -0.25]),
            (&[0.5, -0.25, 0.2], [0.5 + 0.2 * k, -0.25 + 0.2 * k]),
            (
                &[0.5, -0.25, 0.2, 0.1, -0.3, 0.05],
                [0.5 + 0.05 * k, -0.25 + 0.05 * k],
            ),
        ];
        for i16_data in [false, true] {
            for (values, expected) in cases {
                let (mut engine, mut remote) = engine(0, 2);
                listen(
                    &mut remote,
                    constant_sample(FS, values, 4096, i16_data),
                    1.0,
                    2.0,
                );
                let outputs = run(&mut engine, 0.0, 1024);
                for (output, expected) in outputs.iter().zip(expected) {
                    // Away from the sample's start, where the kernel reaches before it.
                    for &x in &output[100..] {
                        assert!(
                            (x - 2.0 * expected).abs() < 2e-3,
                            "{values:?} i16 {i16_data}: {x} against {expected}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn preview_plays_at_its_own_rate_after_the_master_strip_and_ends_by_itself() {
        let (mut engine, mut remote) = engine(0, 2);
        dc(&mut remote, 0, 0.5);
        remote.send(Command::Strip {
            strip: StripId::Master,
            control: StripControl::Mute(true),
        });
        run(&mut engine, 0.0, SETTLE);
        // 1000 frames at half the rate times 1.25 play 1600 frames.
        let sample = constant_sample(FS / 2.0, &[0.5], 1000, false);
        listen(&mut remote, Arc::clone(&sample), 1.25, 1.0);
        let first = run(&mut engine, 0.0, 1024);
        assert!(remote.previewing());
        let second = run(&mut engine, 0.0, 1024);
        let left = [first[0].as_slice(), second[0].as_slice()].concat();
        assert!(left[100..1500].iter().all(|&x| (x - 0.5).abs() < 2e-3));
        assert!(left[1600..].iter().all(|&x| x == 0.0));
        remote.flush();
        assert!(!remote.previewing(), "ended and handed back");
        assert_eq!(Arc::strong_count(&sample), 1, "the preview came back");
    }

    fn chunks(rings: &mut TapRings) -> Vec<Chunk> {
        std::iter::from_fn(|| rings.chunks.pop().ok()).collect()
    }

    #[test]
    fn tap_chunks_carry_their_absolute_frame() {
        let (mut engine, mut remote) = engine(2, 2);
        let effect = through(&mut remote, 0);
        remote.send(Command::PlugInputs {
            node: effect,
            channel: 1,
            driver: Box::new([0]),
        });
        run(&mut engine, 0.0, 100);
        let (id, mut ring) = remote
            .open_tap(TapPoint::Input(effect))
            .expect("a tap is free");
        // Calls that cut the chunks: 100 frames before the tap opened.
        for _ in 0..5 {
            run(&mut engine, 0.25, 100);
        }
        let chunks = chunks(&mut ring);
        let frames: Vec<u64> = chunks.iter().map(|chunk| chunk.frame).collect();
        assert_eq!(frames, [100, 164, 228, 292, 356, 420, 484]);
        for chunk in &chunks {
            assert!(chunk.channels[0].iter().all(|&x| x == 0.0));
            assert!(chunk.channels[1].iter().all(|&x| close(x, 0.25)));
        }
        remote.send(Command::CloseTap(id));
        run(&mut engine, 0.25, 100);
        remote.flush();
        assert!(ring.chunks.is_abandoned(), "the tap came back");
        assert!(engine.taps.is_empty());
    }

    #[test]
    fn a_full_tap_drops_chunks_and_the_next_chunk_shows_the_gap() {
        let (mut engine, mut remote) = engine(0, 2);
        let (_, mut ring) = remote
            .open_tap(TapPoint::Post(StripId::Master))
            .expect("a tap is free");
        let ring_frames = tap::RING * tap::CHUNK;
        run(&mut engine, 0.0, ring_frames + 4 * tap::CHUNK);
        let full = chunks(&mut ring);
        assert_eq!(full.len(), tap::RING);
        assert_eq!(
            full.last().map(|chunk| chunk.frame),
            Some(ring_frames as u64 - 64)
        );
        run(&mut engine, 0.0, tap::CHUNK);
        let next = chunks(&mut ring);
        assert_eq!(next.len(), 1);
        assert_eq!(
            next[0].frame,
            (ring_frames + 4 * tap::CHUNK) as u64,
            "four dropped"
        );
    }

    #[test]
    fn taps_get_the_beat_starts() {
        let (mut engine, mut remote) = engine(0, 2);
        let (_, mut ring) = remote
            .open_tap(TapPoint::Pre(StripId::Master))
            .expect("a tap is free");
        run(&mut engine, 0.0, BLOCK);
        remote.send(Command::Play);
        let start = BLOCK as u64;
        let mut beats = Vec::new();
        for _ in 0..400 {
            run(&mut engine, 0.0, BLOCK);
            beats.extend(
                std::iter::from_fn(|| ring.beats.pop().ok())
                    .map(|beat| (beat.frame - start, beat.bar, beat.beat)),
            );
        }
        let timeline = crate::Timeline::default();
        assert_eq!(beats.len(), 5);
        for (beat, &(frame, bar, beat_in_bar)) in (0..5).zip(&beats) {
            assert_eq!((bar, beat_in_bar), (u16::from(beat / 4), beat % 4));
            let expected = timeline.seconds_at(f64::from(beat) / 4.0) * FS;
            assert!((frame as f64 - expected).abs() <= 1.0, "{frame} {expected}");
        }
    }

    #[test]
    fn taps_and_the_preview_allocate_nothing() {
        let (mut engine, mut remote) = engine(2, 2);
        let effect = through(&mut remote, 0);
        let (tap, _rings) = remote
            .open_tap(TapPoint::Input(effect))
            .expect("a tap is free");
        let _master_rings = remote.open_tap(TapPoint::Post(StripId::Master));
        let sample = constant_sample(FS, &[0.5, 0.1, 0.2], 3 * BLOCK, true);
        listen(&mut remote, Arc::clone(&sample), 1.1, 1.0);
        remote.send(Command::Play);
        let process = |engine: &mut Engine| {
            let mut outputs = [vec![0.0; BLOCK], vec![0.0; BLOCK]];
            let [left, right] = &mut outputs;
            let mut slices: [&mut [f32]; 2] = [left, right];
            allocations_in(|| engine.process(&[], &mut slices, BLOCK, Instant::now()))
        };
        assert_eq!(process(&mut engine), 0, "opening, starting");
        remote.send(Command::CloseTap(tap));
        listen(&mut remote, sample, 0.7, 1.0);
        for _ in 0..400 {
            assert_eq!(process(&mut engine), 0, "closing, restarting, ending");
        }
        assert!(!engine.preview.playing());
    }
}
