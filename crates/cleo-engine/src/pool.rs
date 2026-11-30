//! The worker pool: a block's strips and voice groups as jobs on the callback's thread and the
//! workers, each strip after the strips sending to it.
#![expect(
    unsafe_code,
    reason = "the jobs borrow the engine's strips for one block, across threads"
)]

use crate::engine::Node;
use cleo_module::{Transport, VoiceGroup};
use std::hint::spin_loop;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release, SeqCst};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long a worker looks for jobs after its last one before it parks; it parks at once when
/// the block ends.
const SPIN: Duration = Duration::from_micros(50);
/// A slot of the ready array not yet written.
pub(crate) const EMPTY: u64 = u64::MAX;

/// A node's strip (`group` 0) or its voice group `group - 1`.
fn job(node: usize, group: usize) -> u64 {
    ((node as u64) << 32) | (group as u64)
}

/// A node's voice groups between its `begin` and its `end`.
#[derive(Default)]
pub(crate) struct Groups {
    first: AtomicPtr<Box<dyn VoiceGroup>>,
    left: AtomicUsize,
}

pub(crate) struct Pool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

struct Shared {
    /// The running block's `Work`, null between blocks.
    work: AtomicPtr<()>,
    /// Workers between loading `work` and done with it.
    active: AtomicUsize,
    quit: AtomicBool,
    /// Each worker's time in the running block, in nanoseconds: from its wake or the block's
    /// start, whichever is later, to the end of its last job.
    busy: Box<[AtomicU64]>,
    #[cfg(test)]
    allocations: AtomicUsize,
}

/// One block's jobs.
struct Work<'a> {
    nodes: *mut Node,
    /// Each node's senders, `(node, send slot)`, at its `senders` range.
    senders: &'a [(usize, usize)],
    ready: &'a [AtomicU64],
    pushed: AtomicUsize,
    taken: AtomicUsize,
    /// Strips not finished.
    left: AtomicUsize,
    start: Instant,
    frames: usize,
    transport: Transport,
    ramp: f32,
}

// SAFETY: the threads reach the nodes only through the jobs: a strip's job runs once its senders
// are done, so it alone touches its node, and its dependants only read its sends after it; a
// voice group's job touches only its group, between its node's `begin` and `end`.
unsafe impl Sync for Work<'_> {}

impl Pool {
    /// Starts `workers` threads, realtime for blocks of `max_block` frames at `fs` if asked.
    pub(crate) fn new(workers: usize, realtime: bool, fs: f64, max_block: usize) -> Self {
        let shared = Arc::new(Shared {
            work: AtomicPtr::default(),
            active: AtomicUsize::default(),
            quit: AtomicBool::default(),
            busy: (0..workers).map(|_| AtomicU64::new(0)).collect(),
            #[cfg(test)]
            allocations: AtomicUsize::default(),
        });
        let workers = (0..workers)
            .map(|index| {
                let shared = Arc::clone(&shared);
                thread::Builder::new()
                    .name("cleo-worker".into())
                    .spawn(move || worker(&shared, index, realtime.then_some((fs, max_block))))
                    .expect("the system starts a thread")
            })
            .collect();
        Self { shared, workers }
    }

    /// Runs every node's strip, the module's voice groups as jobs of their own, and the sends
    /// into the strips after; returns when all are done.
    pub(crate) fn run(
        &self,
        nodes: &mut [Node],
        senders: &[(usize, usize)],
        ready: &[AtomicU64],
        frames: usize,
        transport: Transport,
        ramp: f32,
    ) {
        let jobs: usize = nodes.iter().map(Node::jobs).sum();
        assert!(jobs <= ready.len(), "the UI sends room for every job");
        let mut pushed = 0;
        for (i, node) in nodes.iter_mut().enumerate() {
            *node.pending.get_mut() = node.senders.len();
            if node.senders.is_empty() {
                ready[pushed].store(job(i, 0), Relaxed);
                pushed += 1;
            }
        }
        let work = Work {
            nodes: nodes.as_mut_ptr(),
            senders,
            ready,
            pushed: AtomicUsize::new(pushed),
            taken: AtomicUsize::new(0),
            left: AtomicUsize::new(nodes.len()),
            start: Instant::now(),
            frames,
            transport,
            ramp,
        };
        {
            let _scope = Scope(&self.shared);
            self.shared
                .work
                .store(ptr::from_ref(&work).cast_mut().cast(), SeqCst);
            for worker in self.workers.iter().take(jobs.saturating_sub(1)) {
                worker.thread().unpark();
            }
            while work.left.load(Acquire) > 0 {
                match work.take() {
                    Some(job) => work.run(job),
                    None => spin_loop(),
                }
            }
        }
        for slot in &ready[..work.pushed.into_inner()] {
            slot.store(EMPTY, Relaxed);
        }
    }

    /// Each worker's time in the last block, cleared for the next.
    pub(crate) fn take_busy(&self) -> impl Iterator<Item = Duration> + '_ {
        (self.shared.busy.iter()).map(|busy| Duration::from_nanos(busy.swap(0, Relaxed)))
    }

    /// What the workers allocated and freed since they started.
    #[cfg(test)]
    pub(crate) fn allocations(&self) -> usize {
        self.shared.allocations.load(Relaxed)
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.quit.store(true, SeqCst);
        for worker in self.workers.drain(..) {
            worker.thread().unpark();
            worker.join().expect("a worker ends without a panic");
        }
    }
}

/// Ends a block's scope, unwinding too: no worker holds the block's `Work` after it.
struct Scope<'a>(&'a Shared);

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        self.0.work.store(ptr::null_mut(), SeqCst);
        while self.0.active.load(SeqCst) > 0 {
            spin_loop();
        }
    }
}

/// `realtime`: the rate and block size the realtime priority is asked for.
fn worker(shared: &Shared, index: usize, realtime: Option<(f64, usize)>) {
    // Miri runs no inline assembly.
    #[cfg(not(miri))]
    let _guard = cleo_dsp::DenormalGuard::new();
    // shortcut: a refused priority leaves the worker at normal priority unreported; report it
    // with the callback's `RealtimeDenied` if users see xruns from it.
    // shortcut: on macOS the workers do not join the device's audio workgroup (cpal does not
    // expose it; joining takes CoreAudio calls of our own); join it when workers lose time there.
    let _realtime = realtime.map(|(fs, max_block)| {
        audio_thread_priority::promote_current_thread_to_real_time(max_block as u32, fs as u32)
    });
    let work = || {
        while !shared.quit.load(SeqCst) {
            thread::park();
            let wake = Instant::now();
            let mut last = wake;
            while last.elapsed() < SPIN {
                match help(shared, index, wake) {
                    Some(true) => last = Instant::now(),
                    Some(false) => spin_loop(),
                    None => break,
                }
            }
        }
    };
    #[cfg(test)]
    crate::counting_alloc::counting_into(&shared.allocations, work);
    #[cfg(not(test))]
    work();
}

/// Runs one ready job of the running block if there is one, and counts the worker busy until
/// its end; `None` between blocks.
fn help(shared: &Shared, index: usize, wake: Instant) -> Option<bool> {
    // Counted before the load, so the block's thread, which nulls `work` before it waits for
    // `active` to be 0, cannot miss a worker that saw the block.
    shared.active.fetch_add(1, SeqCst);
    let work = shared.work.load(SeqCst);
    let ran = (!work.is_null()).then(|| {
        // SAFETY: the block's thread keeps its `Work` alive until it has nulled `work` and seen
        // `active` at 0 (`Scope`).
        let work = unsafe { &*work.cast::<Work<'_>>() };
        let job = work.take();
        if let Some(job) = job {
            work.run(job);
            let busy = wake.max(work.start).elapsed();
            shared.busy[index].store(busy.as_nanos() as u64, Relaxed);
        }
        job.is_some()
    });
    shared.active.fetch_sub(1, SeqCst);
    ran
}

impl Work<'_> {
    fn take(&self) -> Option<u64> {
        let mut taken = self.taken.load(Relaxed);
        loop {
            if taken >= self.pushed.load(Acquire) {
                return None;
            }
            match self
                .taken
                .compare_exchange_weak(taken, taken + 1, Relaxed, Relaxed)
            {
                Ok(_) => break,
                Err(now) => taken = now,
            }
        }
        // The slot is counted before it is written.
        loop {
            let job = self.ready[taken].load(Acquire);
            if job != EMPTY {
                return Some(job);
            }
            spin_loop();
        }
    }

    fn push(&self, job: u64) {
        let slot = self.pushed.fetch_add(1, Relaxed);
        self.ready[slot].store(job, Release);
    }

    fn run(&self, job: u64) {
        let node = (job >> 32) as usize;
        match (job & u64::from(u32::MAX)) as usize {
            0 => self.start(node),
            group => self.render_group(node, group - 1),
        }
    }

    fn start(&self, i: usize) {
        // SAFETY: node `i` is ready: its senders are done, and nothing else of it runs.
        let node = unsafe { &mut *self.nodes.add(i) };
        for &(source, slot) in &self.senders[node.senders.clone()] {
            // SAFETY: the source finished before its last dependant was pushed (the `pending`
            // count's release and acquire); its dependants only read it.
            let sent = unsafe { &(*self.nodes.add(source)).sent[slot] };
            node.gather(sent, self.frames);
        }
        let groups: *mut [Box<dyn VoiceGroup>] = node.start(self.frames, self.transport, self.ramp);
        if groups.is_empty() {
            self.finish(node);
            return;
        }
        node.groups.first.store(groups.cast(), Relaxed);
        node.groups.left.store(groups.len(), Relaxed);
        // Nothing of the node is touched after its groups are pushed: the last of them ends it.
        for group in 0..groups.len() {
            self.push(job(i, group + 1));
        }
    }

    fn render_group(&self, i: usize, group: usize) {
        // SAFETY: the node's `begin` is done, and its `end` waits for this group; only the
        // groups' atomics are read until then.
        let groups = unsafe { &(*self.nodes.add(i)).groups };
        // SAFETY: each group is one job, so this is the only reference to it; `begin` stored
        // the pointer before the job was pushed.
        let voices = unsafe { &mut *groups.first.load(Relaxed).add(group) };
        voices.render(self.frames);
        if groups.left.fetch_sub(1, AcqRel) == 1 {
            // SAFETY: every group of the node is done, so this thread alone has the node.
            let node = unsafe { &mut *self.nodes.add(i) };
            node.end(self.frames, self.transport, self.ramp);
            self.finish(node);
        }
    }

    /// The strips the node sends to are one sender closer to ready.
    fn finish(&self, node: &Node) {
        for target in node.targets() {
            // SAFETY: a strip waiting for senders is not running; its count is only touched
            // atomically.
            let pending = unsafe { &(*self.nodes.add(target)).pending };
            if pending.fetch_sub(1, AcqRel) == 1 {
                self.push(job(target, 0));
            }
        }
        self.left.fetch_sub(1, AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use crate::{Command, Engine, EngineSetup, NodeId, SendSettings, StripControl, StripId};
    use cleo_module::{Block, Kind, Module, ModuleType, VoiceGroup};
    use std::any::Any;
    use std::time::Instant;

    const BLOCK: usize = 32;

    static VOICES: ModuleType = ModuleType {
        id: "voices",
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

    /// A ramp of its own step into its bus.
    struct Group {
        step: f32,
        phase: f32,
        bus: [Vec<f32>; 2],
    }

    impl VoiceGroup for Group {
        fn render(&mut self, frames: usize) {
            for i in 0..frames {
                self.phase = (self.phase + self.step).fract();
                self.bus[0][i] = self.phase;
                self.bus[1][i] = -0.5 * self.phase;
            }
        }
    }

    /// Its groups' buses summed.
    struct Voices(Vec<Box<dyn VoiceGroup>>);

    impl Voices {
        fn new(steps: &[f32]) -> Self {
            let group = |&step| {
                Box::new(Group {
                    step,
                    phase: 0.0,
                    bus: [vec![0.0; BLOCK], vec![0.0; BLOCK]],
                }) as Box<dyn VoiceGroup>
            };
            Self(steps.iter().map(group).collect())
        }
    }

    impl Module for Voices {
        fn process(&mut self, _: &mut Block<'_>) {
            unreachable!("the engine calls begin, the groups and end");
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
        }

        fn stop(&mut self) {}

        fn groups(&mut self) -> &mut [Box<dyn VoiceGroup>] {
            &mut self.0
        }

        fn end(&mut self, block: &mut Block<'_>) {
            for output in &mut block.outputs {
                output.fill(0.0);
            }
            for group in &self.0 {
                let group = (group.as_ref() as &dyn Any)
                    .downcast_ref::<Group>()
                    .expect("the module's own groups");
                for (output, bus) in block.outputs.iter_mut().zip(&group.bus) {
                    for (y, x) in output.iter_mut().zip(bus) {
                        *y += x;
                    }
                }
            }
        }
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

    /// Two modules with voice groups sending to two effects, one effect into the other; the
    /// master and the first effect's output, `blocks` blocks.
    fn render(workers: usize, blocks: usize) -> Vec<Vec<f32>> {
        let (mut engine, mut remote) = Engine::new(EngineSetup {
            fs: 48000.0,
            max_block: BLOCK,
            driver_inputs: 0,
            driver_outputs: 3,
            workers,
            realtime: false,
        });
        remote.add_node(
            NodeId(0),
            &VOICES,
            Box::new(Voices::new(&[0.01, 0.023, 0.037])),
        );
        remote.add_node(NodeId(1), &VOICES, Box::new(Voices::new(&[0.017, 0.029])));
        remote.add_node(NodeId(2), &EFFECT, Box::new(Through));
        remote.add_node(NodeId(3), &EFFECT, Box::new(Through));
        let mut send = |node, slot, target, pre, level| {
            remote.send(Command::Send {
                node: NodeId(node),
                slot,
                send: Some(SendSettings {
                    target: NodeId(target),
                    pre,
                    level,
                }),
            });
        };
        send(0, 0, 2, true, 100);
        send(1, 0, 2, false, 90);
        send(0, 1, 3, false, 80);
        send(2, 0, 3, false, 110);
        remote.send(Command::Strip {
            strip: StripId::Node(NodeId(1)),
            control: StripControl::Pan(20),
        });
        remote.send(Command::PlugOutput {
            driver: 2,
            source: Some((StripId::Node(NodeId(2)), 0)),
        });
        let mut outputs = vec![Vec::new(); 3];
        for _ in 0..blocks {
            let mut block = vec![vec![0.0; BLOCK]; 3];
            let mut slices: Vec<&mut [f32]> = block.iter_mut().map(Vec::as_mut_slice).collect();
            engine.process(&[], &mut slices, BLOCK, Instant::now());
            for (output, block) in outputs.iter_mut().zip(block) {
                output.extend(block);
            }
        }
        outputs
    }

    #[test]
    fn pool_renders_alike_on_any_worker_count() {
        let alone = render(0, 6);
        assert!(alone.iter().all(|output| output.iter().any(|&x| x != 0.0)));
        for workers in [1, 3] {
            let pooled = render(workers, 6);
            for (alone, pooled) in alone.iter().zip(&pooled) {
                assert!(
                    alone
                        .iter()
                        .zip(pooled)
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                    "{workers} workers: the same bits as the callback's thread alone"
                );
            }
        }
    }
}
