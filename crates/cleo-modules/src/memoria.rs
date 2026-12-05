//! Memoria: an audio track whose score places a take's steps on the song's sixteenths, each
//! take read at its own pitch and time-stretched to the song's tempo.

use crate::State;
use cleo_dsp::{Search, Smoother, Stretch, written_buffer};
use cleo_module::{
    Block, Event, EventKind, IndicatorDesc, Kind, Module, ModuleType, ParamDesc, SampleData,
    Samples, Setup, Steps, Transport,
};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Deserializer, Serialize};
use std::any::Any;
use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;
use std::ops::Range;
use std::sync::Arc;

/// The song's bars, each 16 sixteenths in the score whatever its length.
const BARS: u16 = 400;
const SIXTEENTHS: usize = 16;
/// Stereo frames a block of a take.
pub const TAKE_BLOCK: usize = 4096;
/// The longest recording latency the delay ring holds; a longer one counts as this.
const MAX_LATENCY_S: f64 = 1.0;
/// Steps and Stops within the longest latency: 400 BPM plays 27 sixteenths a second.
const DELAYED_EVENTS: usize = 64;

const THRU: ParamDesc = ParamDesc {
    id: "thru",
    name: "memoria-thru",
    min: 0.0,
    max: 1.0,
    default: 0.0,
    steps: Steps::Count(2),
    unit: None,
    smoothing_ms: None,
    shown: None,
    automated: false,
};

const REC: ParamDesc = ParamDesc {
    id: "rec",
    name: "memoria-rec",
    ..THRU
};

const MODE: ParamDesc = ParamDesc {
    id: "mode",
    name: "memoria-mode",
    steps: Steps::Labels(&["memoria-mode-mix", "memoria-mode-erase"]),
    ..THRU
};

const PUNCH: ParamDesc = ParamDesc {
    id: "punch",
    name: "memoria-punch",
    ..THRU
};

const PUNCH_FIRST: ParamDesc = ParamDesc {
    id: "punch-first",
    name: "memoria-punch-first",
    max: (BARS - 1) as f32,
    steps: Steps::Count(BARS),
    ..THRU
};

const PUNCH_LAST: ParamDesc = ParamDesc {
    id: "punch-last",
    name: "memoria-punch-last",
    ..PUNCH_FIRST
};

const PARAMS: [ParamDesc; 6] = [THRU, REC, MODE, PUNCH, PUNCH_FIRST, PUNCH_LAST];

pub(crate) static MEMORIA: ModuleType = ModuleType {
    id: "memoria",
    kind: Kind::Instrument,
    inputs: 2,
    params: &PARAMS,
    indicators: &[IndicatorDesc { id: "recording" }],
    uses_patterns: false,
    follows: false,
    sequences: false,
    presets: &[],
};

/// A score entry: the song sample of a take and the take's step that plays there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Entry {
    pub take: u32,
    pub step: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoriaState {
    #[serde(skip)]
    params: [f32; PARAMS.len()],
    /// Each take's steps by its song sample, fixed when the take is placed, so a later tempo
    /// change does not move it.
    pub takes: BTreeMap<u32, u32>,
    /// By bar, 16 entries a bar; a bar without entries is not stored.
    #[serde(deserialize_with = "score_in_the_song")]
    pub score: BTreeMap<u16, [Option<Entry>; SIXTEENTHS]>,
}

impl Default for MemoriaState {
    fn default() -> Self {
        Self {
            params: PARAMS.map(|desc| desc.default),
            takes: BTreeMap::new(),
            score: BTreeMap::new(),
        }
    }
}

/// Bars past the song's are dropped.
fn score_in_the_song<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<u16, [Option<Entry>; SIXTEENTHS]>, D::Error> {
    let mut score = BTreeMap::<u16, [Option<Entry>; SIXTEENTHS]>::deserialize(deserializer)?;
    score.retain(|&bar, _| bar < BARS);
    Ok(score)
}

impl MemoriaState {
    /// The parameter that arms a recording.
    pub const REC: usize = 1;
    /// The parameter that turns the punch on, followed by its first and last bars.
    pub const PUNCH: usize = 3;

    /// A recorded take of `steps` sixteenths placed from the song sixteenth `start`, its entries
    /// past the song's bars dropped.
    pub fn place_take(&mut self, id: u32, start: u32, steps: u32) {
        self.takes.insert(id, steps);
        for step in 0..steps {
            let index = start + step;
            let Ok(bar) = u16::try_from(index / 16) else {
                break;
            };
            if bar >= BARS {
                break;
            }
            let entries = self.score.entry(bar).or_insert([None; SIXTEENTHS]);
            entries[index as usize % SIXTEENTHS] = Some(Entry { take: id, step });
        }
    }

    /// The entries of the song sixteenths `range`, and the steps of the takes they name.
    pub fn steps(&self, range: Range<u32>) -> (Vec<Option<Entry>>, BTreeMap<u32, u32>) {
        let entries: Vec<Option<Entry>> = range.map(|index| self.entry(index)).collect();
        let takes = self.named(&entries);
        (entries, takes)
    }

    /// Writes `entries` from the song sixteenth `start`, those past the song's bars dropped,
    /// with the steps of the takes they name; a take no entry names any more is forgotten.
    /// Returns what the entries replaced, as `steps` gives it.
    pub fn write_steps(
        &mut self,
        start: u32,
        entries: &[Option<Entry>],
        takes: &BTreeMap<u32, u32>,
    ) -> (Vec<Option<Entry>>, BTreeMap<u32, u32>) {
        let end = (start + entries.len() as u32).min(u32::from(BARS) * SIXTEENTHS as u32);
        let replaced = self.steps(start..end.max(start));
        for (index, &entry) in (start..end).zip(entries) {
            let bar = (index / SIXTEENTHS as u32) as u16;
            let held = self.score.entry(bar).or_insert([None; SIXTEENTHS]);
            held[index as usize % SIXTEENTHS] = entry;
            if held.iter().all(Option::is_none) {
                self.score.remove(&bar);
            }
        }
        self.takes.extend(takes);
        let named: Vec<Option<Entry>> = self.score.values().flatten().copied().collect();
        let named = self.named(&named);
        self.takes.retain(|take, _| named.contains_key(take));
        replaced
    }

    fn entry(&self, index: u32) -> Option<Entry> {
        let bar = u16::try_from(index / SIXTEENTHS as u32).ok()?;
        self.score.get(&bar)?[index as usize % SIXTEENTHS]
    }

    /// The steps of each take the entries name.
    fn named(&self, entries: &[Option<Entry>]) -> BTreeMap<u32, u32> {
        (entries.iter().flatten())
            .filter_map(|entry| Some((entry.take, *self.takes.get(&entry.take)?)))
            .collect()
    }

    /// The module's edit for these takes and this score, `samples` the takes' data in
    /// `sample_ids`' order.
    pub fn score_edit(&self, samples: &[Arc<SampleData>]) -> Box<dyn Any + Send> {
        Box::new(self.playable(samples))
    }

    fn playable(&self, samples: &[Arc<SampleData>]) -> ScoreEdit {
        let takes: Vec<Take> = (self.takes.iter())
            .zip(samples.iter().map(Some).chain(std::iter::repeat(None)))
            .map(|((&id, &steps), data)| Take {
                id,
                steps: steps.max(1),
                data: data.cloned(),
            })
            .collect();
        let mut score = vec![None; usize::from(BARS) * SIXTEENTHS].into_boxed_slice();
        for (&bar, entries) in &self.score {
            for (sixteenth, entry) in entries.iter().enumerate() {
                score[usize::from(bar) * SIXTEENTHS + sixteenth] = entry.and_then(|entry| {
                    let take = takes.iter().position(|take| take.id == entry.take)?;
                    Some((take, entry.step))
                });
            }
        }
        ScoreEdit { takes, score }
    }
}

impl State for MemoriaState {
    fn module_type(&self) -> &'static ModuleType {
        &MEMORIA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        let ScoreEdit { takes, score } = self.playable(&setup.samples);
        let fs = setup.fs;
        let on = |index: usize| self.params[index] >= 0.5;
        Box::new(Memoria {
            fs,
            fade_len: (0.005 * fs).round() as u32,
            takes,
            score,
            streams: [Stream::new(fs), Stream::new(fs)],
            current: 0,
            position: None,
            sixteenth: 0,
            thru: Smoother::new(self.params[0], THRU.smoothing_s(), fs),
            clock: 0,
            latency: 0,
            max_latency: max_latency(fs),
            delayed_events: [(0, Delayed::Stop); DELAYED_EVENTS],
            delayed_read: 0,
            delayed_len: 0,
            delayed: None,
            rec: if on(1) {
                Rec::Armed { bar: None }
            } else {
                Rec::Off
            },
            erase: on(2),
            erasing: false,
            punch: on(3),
            punch_first: self.params[4] as u16,
            punch_last: self.params[5] as u16,
            recorder: None,
            block: None,
        })
    }

    fn sample_ids(&self) -> Vec<u32> {
        self.takes.keys().copied().collect()
    }

    fn drop_sample(&mut self, id: u32) -> Option<Box<dyn Any + Send>> {
        self.takes.remove(&id)?;
        self.score.retain(|_, entries| {
            for entry in entries.iter_mut() {
                if entry.is_some_and(|entry| entry.take == id) {
                    *entry = None;
                }
            }
            entries.iter().any(Option::is_some)
        });
        Some(Box::new(SampleEdit { id, data: None }))
    }

    fn sample_loaded(&self, id: u32, data: Arc<SampleData>) -> Option<Box<dyn Any + Send>> {
        self.takes.contains_key(&id).then(|| {
            Box::new(SampleEdit {
                id,
                data: Some(data),
            }) as Box<dyn Any + Send>
        })
    }
}

/// A take's data in, the old data back out in the same box.
struct SampleEdit {
    id: u32,
    data: Option<Arc<SampleData>>,
}

/// The takes and the score as the module plays them, built off the audio thread; the old ones
/// go back out in the same box.
struct ScoreEdit {
    takes: Vec<Take>,
    /// A take's index in `takes` and its step, a sixteenth from the song's start.
    score: Box<[Option<(usize, u32)>]>,
}

/// A piece of a take: its first `frames` frames are recorded.
pub struct TakeBlock {
    pub frames: usize,
    /// The song sixteenth of the take's frame 0.
    pub start: u32,
    /// The sixteenths the take has recorded up to this block, the last one partly.
    pub steps: u32,
    pub left: Box<[f32]>,
    pub right: Box<[f32]>,
}

/// What the module sends the writer: a take's blocks in order, at least one, then its end.
pub enum TakeMessage {
    Block(TakeBlock),
    End {
        /// The free blocks ran out, so the take ended early.
        pool_ran_out: bool,
    },
}

/// The module's end of a recording, sent to it as an edit (`Option<Recorder>`, the old one back
/// out): the take's queue to the writer, the free blocks from it and the delay ring of mix mode.
pub struct Recorder {
    takes: Producer<TakeMessage>,
    free: Consumer<TakeBlock>,
    played: [Box<[f32]>; 2],
}

/// The writer's end: it takes the module's messages and gives the written blocks back.
pub struct TakeWriter {
    pub takes: Consumer<TakeMessage>,
    pub free: Producer<TakeBlock>,
}

/// A recorder with `blocks` free blocks for a module at `fs`, everything written once.
pub fn recorder(fs: f64, blocks: usize) -> (Recorder, TakeWriter) {
    // Every block and the end fit, so the module's sends never find the queue full.
    let (takes, take_queue) = RingBuffer::new(blocks + 1);
    let (mut free_queue, free) = RingBuffer::new(blocks);
    for _ in 0..blocks {
        let block = TakeBlock {
            frames: 0,
            start: 0,
            steps: 0,
            left: written_buffer(TAKE_BLOCK).into(),
            right: written_buffer(TAKE_BLOCK).into(),
        };
        free_queue
            .push(block)
            .unwrap_or_else(|_| unreachable!("the free queue holds every block"));
    }
    let ring = max_latency(fs) + 1;
    let recorder = Recorder {
        takes,
        free,
        played: [written_buffer(ring).into(), written_buffer(ring).into()],
    };
    let writer = TakeWriter {
        takes: take_queue,
        free: free_queue,
    };
    (recorder, writer)
}

fn max_latency(fs: f64) -> usize {
    (MAX_LATENCY_S * fs).round() as usize
}

struct Take {
    id: u32,
    steps: u32,
    data: Option<Arc<SampleData>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fade {
    Whole,
    /// Samples into the 5 ms rising half.
    In(u32),
    /// Samples into the 5 ms falling half; the read ends at its end.
    Out(u32),
}

/// A read of one take, placed so that its step 0 lies on the song's sixteenth `base`.
struct Read {
    take: usize,
    base: i64,
    /// The take's frame asked for, and its change a sample.
    target: f64,
    rate: f64,
    fade: Fade,
}

struct Stream {
    stretch: Stretch,
    read: Option<Read>,
}

impl Stream {
    fn new(fs: f64) -> Self {
        Self {
            stretch: Stretch::new(fs, Search::Full),
            read: None,
        }
    }

    /// Fades out a read not fading out yet, from the gain it has.
    fn fade_out(&mut self, fade_len: u32) {
        if let Some(read) = &mut self.read {
            read.fade = match read.fade {
                Fade::Whole => Fade::Out(0),
                Fade::In(i) => Fade::Out(fade_len - i),
                out @ Fade::Out(_) => out,
            };
        }
    }

    fn sounds(&self) -> bool {
        self.read.is_some()
    }

    fn end(&mut self) {
        self.read = None;
        self.stretch.stop();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Rec {
    Off,
    /// Waiting for a bar start of the delayed transport other than `bar`'s.
    Armed {
        bar: Option<u16>,
    },
    /// `last` the delayed transport's sixteenth.
    Recording {
        start: u32,
        last: u32,
        erase: bool,
    },
    /// The recorder had its take; a new one arms again.
    Spent,
}

/// The module's transport events, replayed by the delayed transport.
#[derive(Clone, Copy, Debug)]
enum Delayed {
    Step(u32),
    Stop,
}

struct Memoria {
    fs: f64,
    fade_len: u32,
    takes: Vec<Take>,
    /// A take's index in `takes` and its step, a sixteenth from the song's start.
    score: Box<[Option<(usize, u32)>]>,
    streams: [Stream; 2],
    /// The stream of the newest read.
    current: usize,
    /// The song position in unshuffled sixteenths while playing.
    position: Option<f64>,
    /// The sixteenth the score was last read at.
    sixteenth: u32,
    thru: Smoother,
    /// Samples since the module was built.
    clock: u64,
    /// This block's recording latency in samples.
    latency: usize,
    max_latency: usize,
    /// A ring of the events the delayed transport has yet to meet, each at its clock.
    delayed_events: [(u64, Delayed); DELAYED_EVENTS],
    delayed_read: usize,
    delayed_len: usize,
    /// The delayed transport's sixteenth while it plays.
    delayed: Option<u32>,
    rec: Rec,
    erase: bool,
    /// An erase take silences the playback while it records.
    erasing: bool,
    punch: bool,
    punch_first: u16,
    punch_last: u16,
    recorder: Option<Recorder>,
    /// The take's block being filled.
    block: Option<TakeBlock>,
}

impl Memoria {
    fn event(&mut self, event: Event, transport: &Transport) {
        match event.kind {
            EventKind::Param { index: 0, value } => self.thru.set_target(value),
            EventKind::Param { index: 1, value } => self.set_rec(value >= 0.5),
            EventKind::Param { index: 2, value } => self.erase = value >= 0.5,
            EventKind::Param { index: 3, value } => self.punch = value >= 0.5,
            EventKind::Param { index: 4, value } => self.punch_first = value.round() as u16,
            EventKind::Param { index: 5, value } => self.punch_last = value.round() as u16,
            EventKind::Step { bar, sixteenth, .. } => {
                let index = u32::from(bar) * 16 + u32::from(sixteenth);
                self.delay(Delayed::Step(index));
                let starting = self.position.is_none();
                if starting || (index != self.sixteenth) {
                    // After Play or a locate the first step comes at frame 0 whatever its tick.
                    let into = if (starting)
                        && (event.frame == 0)
                        && (transport.bar == bar)
                        && (transport.sixteenth == sixteenth)
                    {
                        ((transport.position - f64::from(bar)) * 16.0 - f64::from(sixteenth))
                            .clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    self.position = Some(f64::from(index) + into);
                    self.read_score(index);
                } else if sixteenth % 2 == 0 {
                    // Shuffle moves odd sixteenths only: an even one's step is the unshuffled
                    // time too.
                    self.position = Some(f64::from(index));
                }
            }
            EventKind::Stop => self.stop(),
            _ => {}
        }
    }

    /// The score's entry at `index` continues the newest read, cuts to a new one or ends it.
    fn read_score(&mut self, index: u32) {
        self.sixteenth = index;
        if self.erasing {
            self.streams[self.current].fade_out(self.fade_len);
            return;
        }
        let position = self.position.expect("the score is read while playing");
        let entry = self.score.get(index as usize).copied().flatten();
        let entry = entry.filter(|&(take, _)| self.takes[take].data.is_some());
        let Some((take, step)) = entry else {
            self.streams[self.current].fade_out(self.fade_len);
            return;
        };
        let base = i64::from(index) - i64::from(step);
        let continues = self.streams[self.current]
            .read
            .as_ref()
            .is_some_and(|read| {
                (read.take == take) && (read.base == base) && !matches!(read.fade, Fade::Out(_))
            });
        if continues {
            return;
        }
        let old = self.current;
        let new = 1 - old;
        self.streams[new].end();
        self.streams[old].fade_out(self.fade_len);
        let target = (position - base as f64) * self.frames_a_step(take);
        let fade = if (target > 0.0) || self.streams[old].sounds() {
            Fade::In(0)
        } else {
            Fade::Whole
        };
        self.streams[new].read = Some(Read {
            take,
            base,
            target,
            rate: 0.0,
            fade,
        });
        self.current = new;
    }

    fn set_rec(&mut self, on: bool) {
        match (on, self.rec) {
            (true, Rec::Off) => {
                self.rec = Rec::Armed {
                    bar: self.delayed.map(|index| (index / 16) as u16),
                };
            }
            (false, Rec::Recording { .. }) => self.end_take(false),
            (false, Rec::Armed { .. }) => self.rec = Rec::Off,
            _ => {}
        }
    }

    /// `kind` reaches the delayed transport after this block's latency.
    fn delay(&mut self, kind: Delayed) {
        let at = (self.delayed_read + self.delayed_len) % DELAYED_EVENTS;
        self.delayed_events[at] = (self.clock + self.latency as u64, kind);
        self.delayed_len += 1;
    }

    fn delayed_event(&mut self, kind: Delayed) {
        match kind {
            Delayed::Step(index) => {
                self.delayed = Some(index);
                let bar = (index / 16) as u16;
                let bar_start = index % 16 == 0;
                if let Rec::Recording { last, .. } = &mut self.rec {
                    let punch_ends = (self.punch) && (bar_start) && (bar == self.punch_last + 1);
                    if (index != *last + 1) || punch_ends {
                        self.end_take(false);
                    } else {
                        *last = index;
                    }
                }
                if let Rec::Armed { bar: armed } = self.rec
                    && (bar_start)
                    && (self.recorder.is_some())
                    && (if self.punch {
                        bar == self.punch_first
                    } else {
                        Some(bar) != armed
                    })
                {
                    self.start_take(index);
                }
            }
            Delayed::Stop => {
                self.delayed = None;
                match self.rec {
                    Rec::Recording { .. } => self.end_take(false),
                    Rec::Armed { .. } => self.rec = Rec::Armed { bar: None },
                    Rec::Off | Rec::Spent => {}
                }
            }
        }
    }

    fn start_take(&mut self, index: u32) {
        let recorder = self
            .recorder
            .as_mut()
            .expect("a take starts with a recorder");
        let mut block = (recorder.free.pop())
            .unwrap_or_else(|_| unreachable!("a recorder before its take has every block free"));
        block.frames = 0;
        self.block = Some(block);
        self.rec = Rec::Recording {
            start: index,
            last: index,
            erase: self.erase,
        };
        if self.erase {
            self.erasing = true;
            for stream in &mut self.streams {
                stream.fade_out(self.fade_len);
            }
        }
    }

    /// One sample of the take; a full block goes to the writer.
    fn write_take(&mut self, (left, right): (f32, f32)) {
        let block = self.block.as_mut().expect("a take records into a block");
        block.left[block.frames] = left;
        block.right[block.frames] = right;
        block.frames += 1;
        if block.frames < TAKE_BLOCK {
            return;
        }
        let full = self.block.take().expect("the block is full");
        self.send_block(full);
        let recorder = self
            .recorder
            .as_mut()
            .expect("a take records with a recorder");
        match recorder.free.pop() {
            Ok(mut block) => {
                block.frames = 0;
                self.block = Some(block);
            }
            Err(_) => self.end_take(true),
        }
    }

    fn end_take(&mut self, pool_ran_out: bool) {
        let Rec::Recording { erase, .. } = self.rec else {
            unreachable!("only a recording take ends");
        };
        if let Some(block) = self.block.take() {
            self.send_block(block);
        }
        self.send(TakeMessage::End { pool_ran_out });
        self.rec = Rec::Spent;
        if erase {
            self.erasing = false;
            if self.position.is_some() {
                self.read_score(self.sixteenth);
            }
        }
    }

    fn send_block(&mut self, mut block: TakeBlock) {
        let Rec::Recording { start, last, .. } = self.rec else {
            unreachable!("only a recording take sends blocks");
        };
        block.start = start;
        block.steps = last - start + 1;
        self.send(TakeMessage::Block(block));
    }

    fn send(&mut self, message: TakeMessage) {
        let recorder = self
            .recorder
            .as_mut()
            .expect("a take is sent with a recorder");
        (recorder.takes.push(message))
            .unwrap_or_else(|_| unreachable!("the queue holds a take's every block and its end"));
    }

    /// The delayed transport's events due now, then this sample of a recording take: the input,
    /// in mix mode plus the playback from the latency back.
    fn record(&mut self, played: (f32, f32), input: (f32, f32)) {
        while (self.delayed_len > 0) && (self.delayed_events[self.delayed_read].0 <= self.clock) {
            let (_, kind) = self.delayed_events[self.delayed_read];
            self.delayed_read = (self.delayed_read + 1) % DELAYED_EVENTS;
            self.delayed_len -= 1;
            self.delayed_event(kind);
        }
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        let ring = recorder.played[0].len();
        let now = (self.clock % ring as u64) as usize;
        recorder.played[0][now] = played.0;
        recorder.played[1][now] = played.1;
        let back = (now + ring - self.latency) % ring;
        let delayed = (recorder.played[0][back], recorder.played[1][back]);
        if let Rec::Recording { erase, .. } = self.rec {
            let mixed = if erase { (0.0, 0.0) } else { delayed };
            self.write_take((mixed.0 + input.0, mixed.1 + input.1));
        }
    }

    fn frames_a_step(&self, take: usize) -> f64 {
        let take = &self.takes[take];
        let frames = take.data.as_ref().map_or(0, |data| data.frames());
        frames as f64 / f64::from(take.steps)
    }

    /// One sample of every read, then the position moves on by `speed` sixteenths.
    fn tick(&mut self, speed: f64) -> (f32, f32) {
        let mut out = (0.0, 0.0);
        for index in 0..self.streams.len() {
            let Some(read) = &self.streams[index].read else {
                continue;
            };
            let per_step = self.frames_a_step(read.take);
            let (left, right) = self.stream_sample(index, per_step, speed);
            out.0 += left;
            out.1 += right;
        }
        if let Some(position) = &mut self.position {
            *position += speed;
            // An odd sixteenth starts at its unshuffled time, a sample late so that rounding
            // never enters a sixteenth an odd-length bar does not play; even ones at their step.
            let next = self.sixteenth + 1;
            if (next % 2 == 1) && (*position - speed >= f64::from(next)) {
                self.read_score(next);
            }
        }
        out
    }

    fn stream_sample(&mut self, index: usize, per_step: f64, speed: f64) -> (f32, f32) {
        let fade_len = self.fade_len;
        let position = self.position;
        let stream = &mut self.streams[index];
        let read = stream.read.as_mut().expect("only a read stream renders");
        let Some(data) = self.takes[read.take].data.as_deref() else {
            stream.end();
            return (0.0, 0.0);
        };
        read.rate = speed * per_step;
        read.target = match position {
            Some(position) => (position - read.base as f64) * per_step,
            None => read.target + read.rate,
        };
        let frames = data.frames() as f64;
        if !matches!(read.fade, Fade::Out(_))
            && (read.target + f64::from(fade_len) * read.rate >= frames)
        {
            stream.fade_out(fade_len);
        }
        let read = stream.read.as_mut().expect("still reading");
        if matches!(read.fade, Fade::Out(i) if i >= fade_len) {
            // A rise cut at its start leaves nothing to fade.
            stream.end();
            return (0.0, 0.0);
        }
        let gain = match read.fade {
            Fade::Whole => 1.0,
            Fade::In(i) => (FRAC_PI_2 * f64::from(i) / f64::from(fade_len)).sin(),
            Fade::Out(i) => (FRAC_PI_2 * f64::from(i) / f64::from(fade_len)).cos(),
        } as f32;
        let ratio = data.fs() / self.fs;
        let (left, right) = match data.samples() {
            Samples::I16 { channels, scale } => {
                let (left, right) = stereo(channels);
                let (l, r) = (stream.stretch).tick(left, right, data.fs(), read.target, ratio);
                (l * scale, r * scale)
            }
            Samples::F32(channels) => {
                let (left, right) = stereo(channels);
                (stream.stretch).tick(left, right, data.fs(), read.target, ratio)
            }
        };
        read.fade = match read.fade {
            Fade::In(i) if i + 1 >= fade_len => Fade::Whole,
            Fade::In(i) => Fade::In(i + 1),
            Fade::Out(i) => Fade::Out(i + 1),
            Fade::Whole => Fade::Whole,
        };
        if matches!(read.fade, Fade::Out(i) if i >= fade_len) {
            stream.end();
        }
        (gain * left, gain * right)
    }
}

/// A mono take's channel twice; an empty one reads as silence.
pub(crate) fn stereo<S>(channels: &[Box<[S]>]) -> (&[S], &[S]) {
    let left = channels.first().map_or(&[][..], |channel| &channel[..]);
    let right = channels.get(1).map_or(left, |channel| &channel[..]);
    (left, right)
}

impl Module for Memoria {
    fn process(&mut self, block: &mut Block<'_>) {
        let transport = block.transport;
        // shortcut: a bar tempo met inside the block moves the position from the next block,
        // up to a block late until the next even step; take the tempo from a step if it is heard.
        let speed = transport.tempo_bpm * 4.0 / 60.0 / self.fs;
        self.latency = transport.input_latency_frames.min(self.max_latency);
        let mut next_event = 0;
        for frame in 0..block.frames() {
            while let Some(&event) = block.events().get(next_event)
                && (event.frame == frame)
            {
                self.event(event, &transport);
                next_event += 1;
            }
            let (left, right) = self.tick(speed);
            let thru = self.thru.tick();
            let input =
                |channel: usize| block.inputs.get(channel).map_or(0.0, |input| input[frame]);
            let (in_left, in_right) = (input(0), input(1));
            block.outputs[0][frame] = left + thru * in_left;
            block.outputs[1][frame] = right + thru * in_right;
            self.record((left, right), (in_left, in_right));
            self.clock += 1;
        }
        block.indicators[0] = match self.rec {
            Rec::Off | Rec::Spent => 0.0,
            Rec::Armed { .. } => 1.0,
            Rec::Recording { .. } => 2.0,
        };
    }

    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some(SampleEdit { id, data }) = edit.downcast_mut()
            && let Some(take) = self.takes.iter_mut().find(|take| take.id == *id)
        {
            std::mem::swap(data, &mut take.data);
        } else if let Some(ScoreEdit { takes, score }) = edit.downcast_mut() {
            // A sounding read keeps its take by id; one whose take is gone ends.
            for stream in &mut self.streams {
                let Some(read) = &mut stream.read else {
                    continue;
                };
                let id = self.takes[read.take].id;
                match takes.iter().position(|take| take.id == id) {
                    Some(index) => read.take = index,
                    None => stream.end(),
                }
            }
            std::mem::swap(takes, &mut self.takes);
            std::mem::swap(score, &mut self.score);
        } else if let Some(recorder) = edit.downcast_mut::<Option<Recorder>>() {
            std::mem::swap(recorder, &mut self.recorder);
            if self.rec == Rec::Spent {
                self.rec = Rec::Off;
            }
        }
        Some(edit)
    }

    /// Every read fades out over 5 ms; the delayed transport stops after the latency.
    fn stop(&mut self) {
        if self.position.is_some() {
            self.delay(Delayed::Stop);
        }
        for stream in &mut self.streams {
            stream.fade_out(self.fade_len);
        }
        self.position = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleState;
    use cleo_dsp::test_util::{
        LEFT_SEED, RATES, RIGHT_SEED, alias_db, log_sweep, noise, period_frequency, rms_db,
        silent_from, sine,
    };
    use cleo_dsp::{Interpolator, fixed_point};
    use cleo_module::Depth;

    const TEMPO: f64 = 120.0;
    const BLOCK: usize = 256;

    fn take(fs: f64, left: Vec<f32>, right: Vec<f32>) -> Arc<SampleData> {
        Arc::new(SampleData::new(
            fs,
            Depth::Float,
            Samples::F32(vec![left.into(), right.into()].into()),
        ))
    }

    /// Song frames a sixteenth.
    fn sixteenth(fs: f64) -> f64 {
        fs * 15.0 / TEMPO
    }

    /// A take of `steps` steps of `alpha` song sixteenths' frames each at its rate `fs`.
    fn frames_for(alpha: f64, steps: u32, fs: f64) -> usize {
        (alpha * sixteenth(fs) * f64::from(steps)).round() as usize
    }

    /// A state holding each take's steps, the takes placed in turn: `(take, first step, count)`
    /// from song sixteenth `at`.
    fn state(takes: &[(u32, u32)], placed: &[(usize, u32, u32, u32)]) -> MemoriaState {
        let mut state = MemoriaState {
            takes: takes.iter().copied().collect(),
            ..MemoriaState::default()
        };
        for &(at, take, first, count) in placed {
            for i in 0..count {
                let index = at + i as usize;
                let bar = (index / SIXTEENTHS) as u16;
                state.score.entry(bar).or_insert([None; SIXTEENTHS])[index % SIXTEENTHS] =
                    Some(Entry {
                        take,
                        step: first + i,
                    });
            }
        }
        state
    }

    fn build(state: &MemoriaState, fs: f64, samples: Vec<Arc<SampleData>>) -> Box<dyn Module> {
        ModuleState::Memoria(state.clone()).build(&Setup {
            fs,
            max_block: BLOCK,
            samples,
            settings: Vec::new(),
        })
    }

    /// What a test plays: the song from sixteenth `from` (fractional inside one), with a step at
    /// each sixteenth until `stop`, the events added, the input on both channels.
    struct Play<'a> {
        fs: f64,
        len: usize,
        from: f64,
        stop: Option<usize>,
        events: Vec<(usize, EventKind)>,
        input: &'a [f32],
        latency: usize,
    }

    impl Play<'_> {
        fn new(fs: f64, len: usize) -> Self {
            Self {
                fs,
                len,
                from: 0.0,
                stop: None,
                events: Vec::new(),
                input: &[],
                latency: 0,
            }
        }

        fn steps(&self) -> Vec<(usize, EventKind)> {
            let mut steps = Vec::new();
            let mut index = self.from.floor() as usize;
            loop {
                let at = ((index as f64 - self.from).max(0.0) * sixteenth(self.fs)).round();
                let frame = at as usize;
                if (frame >= self.len) || self.stop.is_some_and(|stop| frame >= stop) {
                    break;
                }
                steps.push((frame, step_at(index)));
                index += 1;
            }
            steps
        }

        fn render(&self, module: &mut dyn Module) -> [Vec<f32>; 2] {
            self.render_indicated(module).0
        }

        /// The output and each block's recording indicator.
        fn render_indicated(&self, module: &mut dyn Module) -> ([Vec<f32>; 2], Vec<f32>) {
            let mut events = self.steps();
            events.extend(self.events.iter().copied());
            if let Some(stop) = self.stop {
                events.push((stop, EventKind::Stop));
            }
            events.sort_by_key(|&(frame, _)| frame);
            let mut out = [Vec::with_capacity(self.len), Vec::with_capacity(self.len)];
            let mut indicated = Vec::new();
            for start in (0..self.len).step_by(BLOCK) {
                let end = (start + BLOCK).min(self.len);
                let mut block_events: Vec<Event> = (events.iter())
                    .filter(|(frame, _)| (start..end).contains(frame))
                    .map(|&(frame, kind)| Event {
                        frame: frame - start,
                        kind,
                    })
                    .collect();
                let position = self.from + start as f64 / sixteenth(self.fs);
                let index = position.floor() as usize;
                let transport = Transport {
                    tempo_bpm: TEMPO,
                    playing: self.stop.is_none_or(|stop| start < stop),
                    bar: (index / SIXTEENTHS) as u16,
                    sixteenth: (index % SIXTEENTHS) as u8,
                    position: position / 16.0,
                    input_latency_frames: self.latency,
                    ..Transport::default()
                };
                let input: Vec<f32> = (start..end)
                    .map(|i| self.input.get(i).copied().unwrap_or(0.0))
                    .collect();
                let inputs = [&input[..], &input[..]];
                let (mut left, mut right) = (vec![0.0; end - start], vec![0.0; end - start]);
                let mut indicators = [0.0];
                module.process(&mut Block::new(
                    &inputs,
                    [&mut left, &mut right],
                    transport,
                    &mut block_events,
                    &mut [None; PARAMS.len()],
                    &mut indicators,
                ));
                out[0].extend(left);
                out[1].extend(right);
                indicated.push(indicators[0]);
            }
            (out, indicated)
        }
    }

    fn step_at(index: usize) -> EventKind {
        EventKind::Step {
            bar: (index / SIXTEENTHS) as u16,
            sixteenth: (index % SIXTEENTHS) as u8,
            sequence: false,
        }
    }

    fn param(index: u16, value: f32) -> EventKind {
        EventKind::Param { index, value }
    }

    /// A module given a recorder of `blocks` free blocks.
    fn recording(
        state: &MemoriaState,
        fs: f64,
        samples: Vec<Arc<SampleData>>,
        blocks: usize,
    ) -> (Box<dyn Module>, TakeWriter) {
        let mut module = build(state, fs, samples);
        let (recorder, writer) = recorder(fs, blocks);
        let old = module
            .edit(Box::new(Some(recorder)))
            .expect("the edit comes back");
        assert!(old.downcast_ref::<Option<Recorder>>().unwrap().is_none());
        (module, writer)
    }

    /// The take the writer was sent, its blocks' lengths and `(start, steps, ran out)` of its
    /// last block and its end.
    struct Written {
        take: [Vec<f32>; 2],
        blocks: Vec<usize>,
        end: (u32, u32, bool),
    }

    fn written(writer: &mut TakeWriter) -> Written {
        let mut take = [Vec::new(), Vec::new()];
        let mut blocks = Vec::new();
        let mut last = None;
        loop {
            match writer.takes.pop().expect("the take has ended") {
                TakeMessage::Block(block) => {
                    take[0].extend_from_slice(&block.left[..block.frames]);
                    take[1].extend_from_slice(&block.right[..block.frames]);
                    blocks.push(block.frames);
                    last = Some((block.start, block.steps));
                }
                TakeMessage::End { pool_ran_out } => {
                    assert!(writer.takes.is_empty(), "one take a recorder");
                    let (start, steps) = last.expect("a take sends a block");
                    return Written {
                        take,
                        blocks,
                        end: (start, steps, pool_ran_out),
                    };
                }
            }
        }
    }

    fn step_frame(index: usize, fs: f64) -> usize {
        (index as f64 * sixteenth(fs)).round() as usize
    }

    fn peak(signal: &[f32]) -> f32 {
        signal.iter().fold(0.0, |peak, &x| peak.max(x.abs()))
    }

    #[test]
    fn take_read_straight_is_the_interpolators_read() {
        for fs in RATES {
            let steps = 16;
            let len = frames_for(1.0, steps, fs);
            let (left, right) = (noise(LEFT_SEED, len, 0.5), noise(RIGHT_SEED, len, 0.5));
            let data = take(fs, left.clone(), right.clone());
            let state = state(&[(7, steps)], &[(0, 7, 0, steps)]);
            let mut module = build(&state, fs, vec![data]);
            // Short of the take's end, which fades out.
            let out = Play::new(fs, len - 1000).render(module.as_mut());
            let kernel = Interpolator::shared().kernel(1.0);
            for (channel, source) in [(0, &left), (1, &right)] {
                let (mut error, mut energy) = (0.0, 0.0);
                for (n, &y) in out[channel].iter().enumerate() {
                    let x = kernel.read(source, fixed_point(n as f64));
                    error += f64::from(y - x).powi(2);
                    energy += f64::from(x).powi(2);
                }
                let db = 10.0 * (error / energy).log10();
                assert!(db < -120.0, "{fs} Hz channel {channel}: {db:.1} dB");
            }
        }
    }

    #[test]
    fn take_at_48k_plays_at_its_pitch_at_44k1() {
        let (fs, take_fs, steps) = (44100.0, 48000.0, 16);
        let len = frames_for(1.0, steps, take_fs);
        let tone = sine(1000.0, take_fs, len, 0.5);
        let data = take(take_fs, tone.clone(), tone);
        let state = state(&[(1, steps)], &[(0, 1, 0, steps)]);
        let mut module = build(&state, fs, vec![data]);
        let out = Play::new(fs, (1.5 * fs) as usize).render(module.as_mut());
        let middle = &out[0][4410..(1.4 * fs) as usize];
        let frequency = period_frequency(middle, fs).unwrap();
        let cents = 1200.0 * (frequency / 1000.0).log2();
        assert!(cents.abs() < 1.0, "{cents:.3} cents");
        let images = alias_db(middle, 1000.0, fs);
        assert!(images < -80.0, "{images:.1} dB");
    }

    #[test]
    fn off_tempo_take_follows_the_score() {
        let steps = 16;
        for fs in RATES {
            for alpha in [0.5, 0.8, 1.25, 2.0] {
                let len = frames_for(alpha, steps, fs);
                let tone = sine(440.0, fs, len, 0.5);
                let data = take(fs, tone.clone(), tone);
                let state = state(&[(1, steps)], &[(0, 1, 0, steps)]);
                let mut module = build(&state, fs, vec![data]);
                let song = (sixteenth(fs) * f64::from(steps)) as usize;
                let out = Play::new(fs, song).render(module.as_mut());
                let middle = &out[0][(0.040 * fs) as usize..song - (0.05 * fs) as usize];
                let frequency = period_frequency(middle, fs).unwrap();
                let cents = 1200.0 * (frequency / 440.0).log2();
                assert!(cents.abs() < 1.0, "{fs} Hz α {alpha}: {cents:.3} cents");
                let level = rms_db(middle) - rms_db(&sine(440.0, fs, middle.len(), 0.5));
                assert!(level.abs() < 0.1, "{fs} Hz α {alpha}: {level:.3} dB");
            }
            for alpha in [0.8, 1.25] {
                let len = frames_for(alpha, steps, fs);
                let per_step = len as f64 / f64::from(steps);
                let mut clicks = vec![0.0; len];
                for step in 0..steps {
                    clicks[(f64::from(step) * per_step) as usize + 100] = 1.0;
                }
                let data = take(fs, clicks.clone(), clicks);
                let state = state(&[(1, steps)], &[(0, 1, 0, steps)]);
                let mut module = build(&state, fs, vec![data]);
                let song = (sixteenth(fs) * f64::from(steps)) as usize;
                let out = Play::new(fs, song).render(module.as_mut());
                let reach = (0.010 * fs) as usize;
                let mut heard = vec![false; song];
                for step in 0..steps {
                    let take_frame = (f64::from(step) * per_step) as usize + 100;
                    let place = (take_frame as f64 / per_step * sixteenth(fs)) as usize;
                    let window = place.saturating_sub(reach)..(place + reach).min(song);
                    let found = peak(&out[0][window.clone()]);
                    assert!(found > 0.5, "{fs} Hz α {alpha} click {step}: {found}");
                    heard[window].fill(true);
                }
                let copies = (out[0].iter().zip(&heard))
                    .filter(|&(_, &heard)| !heard)
                    .fold(0.0_f32, |peak, (&x, _)| peak.max(x.abs()));
                assert!(copies < 0.1 * 0.94, "{fs} Hz α {alpha}: a copy at {copies}");
            }
        }
    }

    #[test]
    fn score_jump_crosses_over_five_ms() {
        for fs in RATES {
            let steps = 16;
            let len = frames_for(1.0, steps, fs);
            let (ones, zeros) = (vec![1.0; len], vec![0.0; len]);
            let a = take(fs, ones.clone(), zeros.clone());
            let b = take(fs, zeros, ones);
            // A from step 0, then B from its step 4 at song sixteenth 8.
            let state = state(&[(1, steps), (2, steps)], &[(0, 1, 0, 8), (8, 2, 4, 8)]);
            let mut module = build(&state, fs, vec![a, b]);
            let out = Play::new(fs, (sixteenth(fs) * 12.0) as usize).render(module.as_mut());
            let jump = (8.0 * sixteenth(fs)).round() as usize;
            let n = (0.005 * fs).round() as usize;
            let (before, after) = (out[0][jump - 1000], out[1][jump + n + 1000]);
            for i in jump..jump + n {
                let sum = (out[0][i] / before).powi(2) + (out[1][i] / after).powi(2);
                assert!((sum - 1.0).abs() < 1e-6, "{fs} Hz: {sum} at {}", i - jump);
            }
            assert_eq!(
                out[0][jump + n],
                0.0,
                "{fs} Hz: the old read ends with the crossfade"
            );
            let largest = FRAC_PI_2 as f32 / n as f32 * before.max(after) * 1.000_01;
            for channel in &out {
                for pair in channel[jump - 100..jump + n + 100].windows(2) {
                    let change = (pair[1] - pair[0]).abs();
                    assert!(change <= largest, "{fs} Hz: a step of {change}");
                }
            }
        }
    }

    #[test]
    fn start_inside_a_take_fades_in_and_an_empty_step_fades_out() {
        for fs in RATES {
            let steps = 16;
            let len = frames_for(1.0, steps, fs);
            let data = take(fs, vec![1.0; len], vec![1.0; len]);
            let state = state(&[(1, steps)], &[(0, 1, 0, 8)]);
            let mut module = build(&state, fs, vec![data]);
            let mut play = Play::new(fs, (sixteenth(fs) * 6.0) as usize);
            play.from = 2.5;
            let out = play.render(module.as_mut());
            let n = (0.005 * fs).round() as usize;
            let level = out[0][n + 100];
            for (i, &x) in out[0][..n].iter().enumerate() {
                let rising = level * (FRAC_PI_2 * i as f64 / n as f64).sin() as f32;
                assert!((x - rising).abs() < 1e-6, "{fs} Hz: {x} at {i}");
            }
            let empty = ((8.0 - 2.5) * sixteenth(fs)).round() as usize;
            assert_eq!(silent_from(&out[0]), Some(empty + n), "{fs} Hz");
        }
    }

    #[test]
    fn take_starts_whole_at_its_first_step() {
        let fs = 48000.0;
        let len = frames_for(1.0, 4, fs);
        let data = take(fs, vec![1.0; len], vec![1.0; len]);
        let state = state(&[(1, 4)], &[(0, 1, 0, 4)]);
        let mut module = build(&state, fs, vec![data]);
        let out = Play::new(fs, 2000).render(module.as_mut());
        let kernel = Interpolator::shared().kernel(1.0);
        assert_eq!(out[0][0], kernel.read(&vec![1.0_f32; len], 0));
    }

    #[test]
    fn stop_fades_out_over_five_ms() {
        for fs in RATES {
            let len = frames_for(1.0, 16, fs);
            let data = take(fs, vec![0.5; len], vec![0.5; len]);
            let state = state(&[(1, 16)], &[(0, 1, 0, 16)]);
            let mut module = build(&state, fs, vec![data]);
            let mut play = Play::new(fs, (sixteenth(fs) * 4.0) as usize);
            let stop = (sixteenth(fs) * 2.5) as usize;
            play.stop = Some(stop);
            let out = play.render(module.as_mut());
            let n = (0.005 * fs).round() as usize;
            assert_eq!(silent_from(&out[0]), Some(stop + n), "{fs} Hz");
        }
    }

    #[test]
    fn take_and_thru_play_at_unity() {
        for fs in RATES {
            let len = frames_for(1.0, 16, fs);
            let data = take(fs, vec![0.25; len], vec![0.25; len]);
            let state = state(&[(1, 16)], &[(0, 1, 0, 16)]);
            let mut module = build(&state, fs, vec![data]);
            let input = vec![0.5; len];
            let mut play = Play::new(fs, len - 1000);
            let on = 3000;
            play.events.push((
                on,
                EventKind::Param {
                    index: 0,
                    value: 1.0,
                },
            ));
            play.input = &input;
            let out = play.render(module.as_mut());
            let take_alone = out[0][on - 1];
            let kernel = Interpolator::shared().kernel(1.0);
            assert_eq!(
                take_alone,
                kernel.read(&vec![0.25_f32; len], fixed_point(2999.0))
            );
            let ramp = (0.020 * fs).round() as usize;
            for i in 0..=ramp {
                let expected = take_alone + 0.5 * (i + 1).min(ramp) as f32 / ramp as f32;
                let x = out[0][on + i];
                assert!((x - expected).abs() < 1e-5, "{fs} Hz: {x} at {i}");
            }
            assert_eq!(
                out[1][on + ramp + 1000],
                take_alone + 0.5,
                "{fs} Hz: unity on"
            );
        }
    }

    #[test]
    fn erase_take_is_the_input_from_the_bar_plus_the_latency() {
        for fs in RATES {
            let latency = (0.0123 * fs).round() as usize;
            let stop = step_frame(27, fs) - step_frame(15, fs) - 100;
            let len = stop + latency + BLOCK;
            let input = noise(LEFT_SEED, len, 0.5);
            let (mut module, mut writer) = recording(&MemoriaState::default(), fs, vec![], 64);
            let mut play = Play::new(fs, len);
            play.from = 15.0;
            play.stop = Some(stop);
            play.latency = latency;
            play.input = &input;
            play.events = vec![(0, param(2, 1.0)), (0, param(1, 1.0))];
            play.render(module.as_mut());
            let Written { take, blocks, end } = written(&mut writer);
            let start = sixteenth(fs).round() as usize + latency;
            assert_eq!(end, (16, 11, false), "{fs} Hz");
            assert!(
                blocks[..blocks.len() - 1]
                    .iter()
                    .all(|&frames| frames == TAKE_BLOCK)
            );
            assert_eq!(take[0], input[start..stop + latency], "{fs} Hz");
            assert_eq!(take[1], take[0], "{fs} Hz");
        }
    }

    #[test]
    fn mix_take_is_the_delayed_playback_plus_the_input() {
        for fs in RATES {
            let latency = (0.0071 * fs).round() as usize;
            let steps = 32;
            let len = frames_for(1.0, steps, fs);
            let data = take(fs, sine(fs, 440.0, len, 0.5), sine(fs, 660.0, len, 0.5));
            let state = state(&[(1, steps)], &[(0, 1, 0, steps)]);
            let (mut module, mut writer) = recording(&state, fs, vec![data], 128);
            // +6 dBFS on its own, louder with the playback.
            let input = noise(RIGHT_SEED, len, 2.0);
            let stop = len - latency - BLOCK;
            let mut play = Play::new(fs, len);
            play.stop = Some(stop);
            play.latency = latency;
            play.input = &input;
            // Armed while stopped, the take starts with Play at bar 0.
            play.events = vec![(0, param(1, 1.0))];
            let out = play.render(module.as_mut());
            let Written { take, end, .. } = written(&mut writer);
            let start = end.0;
            assert_eq!(start, 0, "{fs} Hz");
            assert_eq!(take[0].len(), stop, "{fs} Hz: to the delayed Stop");
            for channel in 0..2 {
                for (i, &x) in take[channel].iter().enumerate() {
                    let expected = out[channel][i] + input[latency + i];
                    assert!((x - expected).abs() <= 1e-7, "{fs} Hz: {x} at {i}");
                }
            }
            assert!(peak(&take[0]) > 2.0, "{fs} Hz: unclipped");
        }
    }

    #[test]
    fn take_starts_and_ends_by_the_delayed_transport() {
        let fs = 44100.0;
        let latency = 1000;
        let sixteenths = |n: f64| (n * sixteenth(fs)).round() as usize;
        let len = sixteenths(80.0);
        // Armed inside bar 0 of the delayed transport: from bar 1 to Stop.
        let stopped = vec![(sixteenths(0.5), param(1, 1.0))];
        // Under punch over bar 2: from bar 2 to bar 3's start.
        let punched = vec![
            (0, param(3, 1.0)),
            (0, param(4, 2.0)),
            (0, param(5, 2.0)),
            (0, param(1, 1.0)),
        ];
        // A jump back inside sixteenth 19 ends the take there.
        let jumped = vec![
            (sixteenths(0.5), param(1, 1.0)),
            (sixteenths(19.5), step_at(4)),
        ];
        // Rec off inside sixteenth 21.
        let off = vec![
            (sixteenths(0.5), param(1, 1.0)),
            (sixteenths(21.5), param(1, 0.0)),
        ];
        for (events, stop, end, frames) in [
            (
                stopped,
                Some(sixteenths(40.5)),
                (16, 25, false),
                sixteenths(24.5),
            ),
            (punched, None, (32, 16, false), sixteenths(16.0)),
            (jumped, None, (16, 4, false), sixteenths(3.5)),
            (off, None, (16, 6, false), sixteenths(5.5) - latency),
        ] {
            let (mut module, mut writer) = recording(&MemoriaState::default(), fs, vec![], 64);
            let input = vec![0.5; len];
            let mut play = Play::new(fs, len);
            play.stop = stop;
            play.latency = latency;
            play.input = &input;
            play.events = events;
            play.render(module.as_mut());
            let Written {
                take,
                end: written_end,
                ..
            } = written(&mut writer);
            assert_eq!(written_end, end);
            assert!(
                take[0].len().abs_diff(frames) <= 1,
                "{end:?}: {}",
                take[0].len()
            );
        }
    }

    #[test]
    fn rec_led_blinks_armed_and_lights_recording() {
        let fs = 44100.0;
        let sixteenths = |n: f64| (n * sixteenth(fs)).round() as usize;
        let (mut module, _writer) = recording(&MemoriaState::default(), fs, vec![], 64);
        let mut play = Play::new(fs, sixteenths(24.0));
        play.events = vec![
            (sixteenths(0.5), param(1, 1.0)),
            (sixteenths(20.5), param(1, 0.0)),
        ];
        let (_, indicated) = play.render_indicated(module.as_mut());
        let at = |n: f64| indicated[sixteenths(n) / BLOCK];
        assert_eq!(at(0.1), 0.0, "off");
        assert_eq!(at(8.0), 1.0, "armed until bar 1");
        assert_eq!(at(18.0), 2.0, "recording from bar 1");
        assert_eq!(at(23.0), 0.0, "Rec off ends the take");
    }

    #[test]
    fn erase_take_silences_the_playback_until_it_ends() {
        let fs = 48000.0;
        let steps = 64;
        let len = frames_for(1.0, steps, fs);
        let data = take(fs, vec![0.25; len], vec![0.25; len]);
        let state = state(&[(1, steps)], &[(0, 1, 0, steps)]);
        let (mut module, _writer) = recording(&state, fs, vec![data], 64);
        let latency = 480;
        let mut play = Play::new(fs, len);
        play.latency = latency;
        let off = step_frame(40, fs) + 100;
        play.events = vec![
            (0, param(2, 1.0)),
            (1000, param(1, 1.0)),
            (off, param(1, 0.0)),
        ];
        let out = play.render(module.as_mut());
        let start = step_frame(16, fs) + latency;
        let fade = (0.005 * fs).round() as usize;
        assert!(out[0][start - 1] > 0.24, "playing before the take");
        assert!(out[0][start + fade + 1..off].iter().all(|&x| x == 0.0));
        assert!(out[0][off + fade + 10] > 0.24, "faded in again");
    }

    #[test]
    fn full_take_queue_stops_recording_and_keeps_the_take() {
        for fs in RATES {
            let blocks = 3;
            let len = (blocks + 2) * TAKE_BLOCK;
            let input = noise(LEFT_SEED ^ 7, len, 0.5);
            // The writer takes nothing until the render is done.
            let (mut module, mut writer) = recording(&MemoriaState::default(), fs, vec![], blocks);
            let mut play = Play::new(fs, len);
            play.input = &input;
            play.events = vec![(0, param(1, 1.0))];
            play.render(module.as_mut());
            let Written {
                take,
                blocks: sent,
                end: (start, _, pool_ran_out),
            } = written(&mut writer);
            assert_eq!((start, pool_ran_out), (0, true), "{fs} Hz");
            assert_eq!(
                sent,
                vec![TAKE_BLOCK; blocks],
                "{fs} Hz: every block sent full"
            );
            assert_eq!(take[0], input[..blocks * TAKE_BLOCK], "{fs} Hz");
        }
    }

    #[test]
    fn silence_and_an_empty_score_give_exact_zeros() {
        for fs in RATES {
            let mut module = build(&MemoriaState::default(), fs, Vec::new());
            let out = Play::new(fs, fs as usize).render(module.as_mut());
            assert!(out.iter().flatten().all(|&x| x == 0.0), "{fs} Hz");
        }
    }

    #[test]
    fn every_stretch_and_cut_stays_finite_and_bounded() {
        let fs: f64 = 44100.0;
        for take_fs in [44100.0, 48000.0] {
            for alpha in [0.25, 0.5, 1.0, 2.0, 4.0] {
                let steps = 8;
                let len = frames_for(alpha, steps, take_fs);
                let sweep = log_sweep(take_fs, len as f64 / take_fs, 0.5);
                let take_peak = peak(&sweep);
                let input = noise(LEFT_SEED ^ 1, 6 * BLOCK * 16, 0.25);
                let data = take(take_fs, sweep.clone(), sweep);
                let state = state(&[(1, steps)], &[(0, 1, 0, steps), (8, 1, 2, 6)]);
                let n = (0.005 * fs).round() as usize;
                let jump = (8.0 * sixteenth(fs)).round() as usize;
                for cut in (0..n).step_by(16) {
                    let mut module = build(&state, fs, vec![Arc::clone(&data)]);
                    let mut play = Play::new(fs, (sixteenth(fs) * 12.0) as usize);
                    play.events.push((jump + cut, step_at(4)));
                    play.events.push((
                        0,
                        EventKind::Param {
                            index: 0,
                            value: 1.0,
                        },
                    ));
                    play.input = &input;
                    let out = play.render(module.as_mut());
                    // An equal-power crossfade of alike material swells by up to √2.
                    let bound = std::f32::consts::SQRT_2 * take_peak + peak(&input);
                    for &x in out.iter().flatten() {
                        assert!(
                            x.is_finite() && (x.abs() <= bound),
                            "α {alpha} take {take_fs} cut {cut}: {x}",
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn state_reads_back_and_drops_bars_past_the_song() {
        let placed = state(&[(3, 8)], &[(14, 3, 0, 8)]);
        let text = ron::to_string(&placed).unwrap();
        let read: MemoriaState = ron::from_str(&text).unwrap();
        assert_eq!((&read.takes, &read.score), (&placed.takes, &placed.score));
        let last = state(&[(3, 1)], &[(399 * SIXTEENTHS, 3, 0, 1)]);
        let text = ron::to_string(&last).unwrap().replace("399", "400");
        let past: MemoriaState = ron::from_str(&text).unwrap();
        assert!(past.score.is_empty(), "{text}");
    }

    #[test]
    fn dropping_a_take_clears_its_entries() {
        let mut state = state(&[(3, 4), (5, 4)], &[(0, 3, 0, 4), (4, 5, 0, 4)]);
        assert_eq!(State::sample_ids(&state), [3, 5]);
        assert!(State::drop_sample(&mut state, 3).is_some());
        assert_eq!(State::sample_ids(&state), [5]);
        let entries: Vec<_> = state.score.values().flatten().flatten().collect();
        assert!(entries.iter().all(|entry| entry.take == 5) && (entries.len() == 4));
        assert!(State::drop_sample(&mut state, 3).is_none());
    }

    #[test]
    fn placed_take_fills_its_steps_up_to_the_song_end() {
        let mut state = MemoriaState::default();
        state.place_take(7, 14, 4);
        assert_eq!(state, self::state(&[(7, 4)], &[(14, 7, 0, 4)]));
        state.place_take(8, 399 * 16 + 14, 5);
        assert_eq!(state.takes[&8], 5);
        let last = state.score[&399];
        assert_eq!(
            last[14..],
            [
                Some(Entry { take: 8, step: 0 }),
                Some(Entry { take: 8, step: 1 })
            ]
        );
        assert_eq!(state.score.len(), 3, "bars 0, 1 and 399");
    }

    #[test]
    fn score_edit_keeps_the_sounding_read_and_plays_as_if_built_with_it() {
        let fs = 48000.0;
        let len = frames_for(1.0, 16, fs);
        let first = take(fs, noise(LEFT_SEED, len, 0.5), noise(RIGHT_SEED, len, 0.5));
        let short = frames_for(1.0, 4, fs);
        let added = take(fs, sine(440.0, fs, short, 0.5), sine(660.0, fs, short, 0.5));
        let before = state(&[(5, 16)], &[(0, 5, 0, 16)]);
        let mut after = before.clone();
        // A smaller id moves the sounding take to the second place.
        after.place_take(2, 16, 4);
        let both = vec![added, first.clone()];
        let whole = Play::new(fs, step_frame(20, fs)).render(&mut *build(&after, fs, both.clone()));
        let mut module = build(&before, fs, vec![first]);
        let half = step_frame(8, fs);
        let [mut left, mut right] = Play::new(fs, half).render(&mut *module);
        let old = module
            .edit(after.score_edit(&both))
            .expect("the edit comes back");
        assert!(
            old.downcast_ref::<ScoreEdit>()
                .is_some_and(|old| old.takes.len() == 1)
        );
        let rest = Play {
            from: 8.0,
            ..Play::new(fs, whole[0].len() - half)
        }
        .render(&mut *module);
        left.extend(&rest[0]);
        right.extend(&rest[1]);
        assert!((left == whole[0]) && (right == whole[1]));
        assert!(
            peak(&whole[0][step_frame(16, fs)..]) > 0.4,
            "the placed take plays"
        );
    }
}
