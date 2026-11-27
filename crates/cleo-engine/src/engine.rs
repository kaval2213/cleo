use crate::remote::{Command, Garbage, Message, NodeId, SendSettings, StripId};
use crate::strip::{Strip, StripControl, StripValues, approach, ramp_factor, volume_gain};
use crate::transport::{Playhead, Tick, TransportValues};
use cleo_dsp::written_buffer;
use cleo_module::{Block, Module, ModuleType, Transport};
use rtrb::{Consumer, Producer};
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub struct EngineSetup {
    pub fs: f64,
    pub max_block: usize,
    pub driver_inputs: usize,
    pub driver_outputs: usize,
}

/// The audio thread's graph: the module strips in send order, the master, the driver's channels.
pub struct Engine {
    max_block: usize,
    ramp: f32,
    commands: Consumer<Message>,
    garbage: Producer<Garbage>,
    nodes: Vec<Node>,
    /// Indices into `nodes`, every strip after the strips sending to it.
    order: Vec<usize>,
    order_stale: bool,
    master: Master,
    playhead: Playhead,
    transport: Arc<TransportValues>,
    driver_inputs: Vec<DriverInput>,
    /// One source a driver output.
    driver_outputs: Vec<Option<(StripId, usize)>>,
}

/// A module with its strip and the buffers it renders into, built on the UI thread.
pub(crate) struct Node {
    id: NodeId,
    module: Box<dyn Module>,
    inputs: usize,
    strip: Strip,
    sends: [SendState; 3],
    plugs: [Box<[usize]>; 2],
    input: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    pre: [Vec<f32>; 2],
    post: [Vec<f32>; 2],
    changed_params: Box<[Option<f32>]>,
    indicators: Box<[f32]>,
    values: Arc<StripValues>,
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
    bus: [Vec<f32>; 2],
    pre: [Vec<f32>; 2],
    post: [Vec<f32>; 2],
    values: Arc<StripValues>,
}

struct DriverInput {
    gain: f32,
    target: f32,
    buffer: Vec<f32>,
}

fn buffers(max_block: usize) -> [Vec<f32>; 2] {
    [written_buffer(max_block), written_buffer(max_block)]
}

fn first(buffers: &mut [Vec<f32>; 2], frames: usize) -> [&mut [f32]; 2] {
    let [left, right] = buffers;
    [&mut left[..frames], &mut right[..frames]]
}

fn first_ref(buffers: &[Vec<f32>; 2], frames: usize) -> [&[f32]; 2] {
    [&buffers[0][..frames], &buffers[1][..frames]]
}

impl Node {
    pub(crate) fn new(
        id: NodeId,
        module_type: &ModuleType,
        module: Box<dyn Module>,
        setup: &EngineSetup,
    ) -> Self {
        let strip = Strip::new(setup.fs);
        let values = Arc::new(StripValues::default());
        values.publish(&strip, [0; 3]);
        Self {
            id,
            module,
            inputs: module_type.inputs,
            strip,
            sends: [SendState::default(); 3],
            plugs: [Box::new([]), Box::new([])],
            input: buffers(setup.max_block),
            output: buffers(setup.max_block),
            pre: buffers(setup.max_block),
            post: buffers(setup.max_block),
            changed_params: vec![None; module_type.params.len()].into_boxed_slice(),
            indicators: vec![0.0; module_type.indicators.len()].into_boxed_slice(),
            values,
            home: Vec::new(),
            removed: false,
            waiting: 0,
            position: 0,
        }
    }

    pub(crate) fn values(&self) -> &Arc<StripValues> {
        &self.values
    }

    fn send_levels(&self) -> [u8; 3] {
        self.sends
            .map(|send| if send.target.is_some() { send.level } else { 0 })
    }

    /// The module and the strip after it.
    fn render(&mut self, frames: usize, transport: Transport) {
        let inputs = first_ref(&self.input, frames);
        let mut block = Block::new(
            &inputs[..self.inputs],
            first(&mut self.output, frames),
            transport,
            &mut [],
            &mut self.changed_params,
            &mut self.indicators,
        );
        self.module.process(&mut block);
        self.strip.process(
            first_ref(&self.output, frames),
            &mut first(&mut self.pre, frames),
            &mut first(&mut self.post, frames),
        );
    }
}

impl Engine {
    pub(crate) fn build(
        setup: EngineSetup,
        nodes: usize,
        commands: Consumer<Message>,
        garbage: Producer<Garbage>,
    ) -> Self {
        let strip = Strip::new(setup.fs);
        let values = Arc::new(StripValues::default());
        values.publish(&strip, [0; 3]);
        let mut driver_outputs = vec![None; setup.driver_outputs];
        for (channel, output) in driver_outputs.iter_mut().take(2).enumerate() {
            *output = Some((StripId::Master, channel));
        }
        Self {
            max_block: setup.max_block,
            ramp: ramp_factor(setup.fs) as f32,
            commands,
            garbage,
            nodes: Vec::with_capacity(nodes),
            order: Vec::with_capacity(nodes),
            order_stale: false,
            master: Master {
                strip,
                bus: buffers(setup.max_block),
                pre: buffers(setup.max_block),
                post: buffers(setup.max_block),
                values,
            },
            playhead: Playhead::new(setup.fs, setup.max_block),
            transport: Arc::default(),
            driver_inputs: (0..setup.driver_inputs)
                .map(|_| DriverInput {
                    gain: 1.0,
                    target: 1.0,
                    buffer: written_buffer(setup.max_block),
                })
                .collect(),
            driver_outputs,
        }
    }

    pub(crate) fn master_values(&self) -> &Arc<StripValues> {
        &self.master.values
    }

    pub(crate) fn transport_values(&self) -> &Arc<TransportValues> {
        &self.transport
    }

    /// Where ticks started in the last block, from its first frame.
    pub fn ticks(&self) -> &[Tick] {
        self.playhead.ticks()
    }

    /// Renders `frames` frames of the driver's channels, in blocks of at most the largest.
    pub fn process(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]], frames: usize) {
        let mut start = 0;
        while start < frames {
            let end = frames.min(start + self.max_block);
            self.process_block(inputs, outputs, start..end);
            start = end;
        }
    }

    fn process_block(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        range: Range<usize>,
    ) {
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
        let transport = self.playhead.advance(frames);
        for (channel, input) in self.driver_inputs.iter_mut().enumerate() {
            let source = inputs.get(channel).map(|source| &source[range.clone()]);
            for (i, y) in input.buffer[..frames].iter_mut().enumerate() {
                input.gain = approach(input.gain, input.target, self.ramp);
                *y = source.map_or(0.0, |source| source[i]) * input.gain;
            }
        }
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
        for k in 0..self.order.len() {
            let i = self.order[k];
            self.nodes[i].render(frames, transport);
            for slot in 0..self.nodes[i].sends.len() {
                self.feed_send(i, slot, frames);
            }
            let node = &self.nodes[i];
            for (bus, post) in self.master.bus.iter_mut().zip(&node.post) {
                for (y, x) in bus.iter_mut().zip(&post[..frames]) {
                    *y += x;
                }
            }
        }
        let master = &mut self.master;
        master.strip.process(
            first_ref(&master.bus, frames),
            &mut first(&mut master.pre, frames),
            &mut first(&mut master.post, frames),
        );
        for (channel, output) in outputs.iter_mut().enumerate() {
            let output = &mut output[range.clone()];
            match self.driver_output_source(channel) {
                Some(source) => output.copy_from_slice(&source[..frames]),
                None => output.fill(0.0),
            }
        }
        for node in &self.nodes {
            node.values.publish(&node.strip, node.send_levels());
        }
        self.master.values.publish(&self.master.strip, [0; 3]);
        self.transport.publish(&self.playhead.transport());
    }

    fn driver_output_source(&self, channel: usize) -> Option<&[f32]> {
        let (strip, channel) = (*self.driver_outputs.get(channel)?)?;
        let post = match strip {
            StripId::Master => &self.master.post,
            StripId::Node(id) => &self.nodes[self.find(id)?].post,
        };
        post.get(channel).map(Vec::as_slice)
    }

    fn feed_send(&mut self, source: usize, slot: usize, frames: usize) {
        let Some(target) = self.nodes[source].sends[slot].index else {
            return;
        };
        let (from, to) = pair_mut(&mut self.nodes, source, target);
        let send = &mut from.sends[slot];
        let signal = if send.pre { &from.pre } else { &from.post };
        let level = if send.fading {
            0.0
        } else {
            volume_gain(send.level)
        };
        for i in 0..frames {
            send.gain = approach(send.gain, level, self.ramp);
            for (input, x) in to.input.iter_mut().zip(signal) {
                input[i] += x[i] * send.gain;
            }
        }
        if send.fading && (send.gain == 0.0) {
            *send = SendState::default();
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
            Message::Grow(mut nodes, order) => {
                nodes.append(&mut self.nodes);
                let nodes = std::mem::replace(&mut self.nodes, nodes);
                let order = std::mem::replace(&mut self.order, order);
                self.discard(Garbage::Nodes(nodes, order));
                self.order_stale = true;
            }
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
            Command::Remove(id) => {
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
            Command::PlugInputs {
                node,
                channel,
                driver,
            } => {
                let plugs = self
                    .find(node)
                    .and_then(|i| self.nodes[i].plugs.get_mut(channel));
                let replaced = match plugs {
                    Some(plugs) => std::mem::replace(plugs, driver),
                    None => driver,
                };
                self.discard(Garbage::Plugs(replaced));
            }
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
            Command::Play => self.playhead.play(),
            Command::Stop => {
                self.playhead.stop();
                self.stop_modules();
            }
            Command::Locate(position) => {
                self.stop_modules();
                self.playhead.locate(position);
            }
            Command::Record(on) => self.playhead.record(on),
            Command::Loop { on, start, end } => self.playhead.set_loop(on, start, end),
            Command::Shuffle(percent) => self.playhead.shuffle(percent),
            Command::Timeline(timeline) => {
                let replaced = self.playhead.set_timeline(timeline);
                self.discard(Garbage::Timeline(replaced));
            }
        }
    }

    fn stop_modules(&mut self) {
        for node in &mut self.nodes {
            node.module.stop();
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

fn pair_mut<T>(items: &mut [T], a: usize, b: usize) -> (&mut T, &mut T) {
    assert_ne!(a, b, "a strip does not send to itself");
    if a < b {
        let (left, right) = items.split_at_mut(b);
        (&mut left[a], &mut right[0])
    } else {
        let (left, right) = items.split_at_mut(a);
        (&mut right[0], &mut left[b])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counting_alloc::allocations_in;
    use crate::remote::Remote;
    use cleo_module::Kind;
    use std::any::Any;
    use std::f32::consts::FRAC_1_SQRT_2;

    const FS: f64 = 48000.0;
    const BLOCK: usize = 256;
    // Long enough for every ramp to settle within 1e-6.
    const SETTLE: usize = 4800;

    static INSTRUMENT: ModuleType = ModuleType {
        id: "dc",
        kind: Kind::Instrument,
        inputs: 0,
        params: &[],
        indicators: &[],
        uses_patterns: false,
    };

    static EFFECT: ModuleType = ModuleType {
        id: "through",
        kind: Kind::Effect,
        inputs: 2,
        params: &[],
        indicators: &[],
        uses_patterns: false,
    };

    /// Plays a constant on both outputs.
    struct Dc(f32);

    impl Module for Dc {
        fn process(&mut self, block: &mut Block<'_>) {
            for output in &mut block.outputs {
                output.fill(self.0);
            }
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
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

    fn engine(driver_inputs: usize, driver_outputs: usize) -> (Engine, Remote) {
        Engine::new(EngineSetup {
            fs: FS,
            max_block: BLOCK,
            driver_inputs,
            driver_outputs,
        })
    }

    fn dc(remote: &mut Remote, id: u32, value: f32) -> NodeId {
        remote.add_node(NodeId(id), &INSTRUMENT, Box::new(Dc(value)));
        NodeId(id)
    }

    fn through(remote: &mut Remote, id: u32) -> NodeId {
        remote.add_node(NodeId(id), &EFFECT, Box::new(Through));
        NodeId(id)
    }

    fn send(remote: &mut Remote, from: NodeId, to: NodeId, pre: bool, level: u8) {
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
        engine.process(&inputs, &mut slices, frames);
        outputs
    }

    fn node(engine: &Engine, id: NodeId) -> &Node {
        &engine.nodes[engine.find(id).expect("the node plays")]
    }

    fn last(buffer: &[f32]) -> f32 {
        buffer[BLOCK - 1]
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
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
            },
            4,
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
        run(&mut engine, 0.0, BLOCK);
        let (transport, stops) = seen();
        assert_eq!(
            (transport.bar, transport.sixteenth, transport.position),
            (2, 4, 2.25),
        );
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
    fn process_allocates_nothing() {
        let (mut engine, mut remote) = engine(2, 4);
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
        remote.send(Command::Play);
        let input = vec![0.25; BLOCK];
        let mut outputs = vec![vec![0.0; BLOCK]; 4];
        let mut process = |engine: &mut Engine| {
            let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
            let inputs: [&[f32]; 2] = [&input, &input];
            allocations_in(|| engine.process(&inputs, &mut slices, BLOCK))
        };
        assert_eq!(
            process(&mut engine),
            0,
            "adding, growing, sending, plugging"
        );
        remote.send(Command::Remove(fading));
        remote.send(Command::Send {
            node: instrument,
            slot: 0,
            send: None,
        });
        for _ in 0..400 {
            assert_eq!(
                process(&mut engine),
                0,
                "fading, handing back, playing the loop"
            );
        }
        assert!(engine.find(fading).is_none());
    }
}
