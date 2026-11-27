use crate::transport::{BARS, Tick, Timeline};
use cleo_module::Transport;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// 24 clocks a beat at 400 BPM is 160 a second.
pub(crate) const QUEUE: usize = 1024;
/// Clocks a slave takes from all ports in a block; the rest wait for the next.
pub(crate) const ROOM: usize = 64;
/// The most ticks a slave plays ahead: 150 ms at 400 BPM.
pub(crate) const MAX_LEAD: usize = 24;
const LATENCY_MS: u8 = 80;
const MAX_LATENCY_MS: u8 = 150;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncMode {
    #[default]
    None,
    /// Sends the clock and the transport to the MIDI outputs.
    Master,
    Slave,
}

/// A clock or transport message to the MIDI outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncMessage {
    Clock,
    Start,
    Continue,
    Stop,
    /// MIDI sixteenths from the song's start, 0–16383.
    SongPosition(u16),
}

impl SyncMessage {
    /// The bytes on the wire and how many of them.
    pub fn bytes(self) -> ([u8; 3], usize) {
        match self {
            Self::Clock => ([0xf8, 0, 0], 1),
            Self::Start => ([0xfa, 0, 0], 1),
            Self::Continue => ([0xfb, 0, 0], 1),
            Self::Stop => ([0xfc, 0, 0], 1),
            Self::SongPosition(sixteenths) => (
                [
                    0xf2,
                    (sixteenths & 0x7f) as u8,
                    ((sixteenths >> 7) & 0x7f) as u8,
                ],
                3,
            ),
        }
    }
}

/// A message for the MIDI out sender, to send at `due`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncOut {
    pub due: Instant,
    pub message: SyncMessage,
}

/// The MIDI sixteenths before a bar's sixteenth, each bar counting its own length.
pub(crate) fn song_position(timeline: &Timeline, bar: u16, sixteenth: u8) -> u16 {
    let before: u16 = (0..usize::from(bar))
        .map(|bar| u16::from(timeline.bar_length(bar)))
        .sum();
    before + u16::from(sixteenth)
}

/// The position in bars of `song_position`'s MIDI sixteenths; past the song's end, its end.
pub(crate) fn position_at(timeline: &Timeline, sixteenths: u16) -> f64 {
    let mut left = sixteenths;
    for bar in 0..BARS {
        let length = u16::from(timeline.bar_length(bar));
        if left < length {
            return bar as f64 + f64::from(left) / 16.0;
        }
        left -= length;
    }
    BARS as f64
}

/// The engine's end of the queue to the MIDI out sender, and the sync mode.
pub(crate) struct Synchroniser {
    fs: f64,
    mode: SyncMode,
    latency: Duration,
    queue: Producer<SyncOut>,
    dropped: Arc<AtomicU64>,
    /// The block's first frame.
    start: Instant,
    /// The clock waits for the next sixteenth's start, where the slaves start or continue.
    waiting: bool,
    /// As slave: the clock that began the beat being measured, and the clocks since.
    beat: Option<(Instant, u8)>,
}

impl Synchroniser {
    /// Each slot is written once here, so the audio thread does not map fresh pages.
    pub(crate) fn new(fs: f64, dropped: Arc<AtomicU64>) -> (Self, Consumer<SyncOut>) {
        let (mut queue, mut consumer) = RingBuffer::new(QUEUE);
        let start = Instant::now();
        let any = SyncOut {
            due: start,
            message: SyncMessage::Clock,
        };
        while queue.push(any).is_ok() {}
        while consumer.pop().is_ok() {}
        let synchroniser = Self {
            fs,
            mode: SyncMode::None,
            latency: Duration::from_millis(LATENCY_MS.into()),
            queue,
            dropped,
            start,
            waiting: false,
            beat: None,
        };
        (synchroniser, consumer)
    }

    /// `latency_ms` 0–150: every message is sent that much after the frame it belongs to.
    pub(crate) fn set(&mut self, mode: SyncMode, latency_ms: u8) {
        // Becoming master while playing, the slaves continue at the next sixteenth.
        self.waiting |= (mode == SyncMode::Master) && (self.mode != SyncMode::Master);
        if mode != self.mode {
            self.beat = None;
        }
        self.mode = mode;
        self.latency = Duration::from_millis(latency_ms.min(MAX_LATENCY_MS).into());
    }

    pub(crate) fn following(&self) -> bool {
        self.mode == SyncMode::Slave
    }

    /// As slave, a clock received at `at`; each 24th after the first gives the tempo of the beat
    /// they span.
    pub(crate) fn measure(&mut self, at: Instant) -> Option<f64> {
        let Some((first, clocks)) = &mut self.beat else {
            self.beat = Some((at, 0));
            return None;
        };
        *clocks += 1;
        if *clocks < 24 {
            return None;
        }
        let beat = at.saturating_duration_since(*first).as_secs_f64();
        self.beat = Some((at, 0));
        (beat > 0.0).then(|| 60.0 / beat)
    }

    /// Start or continue: the master may have paused its clock, so the beat measured restarts.
    pub(crate) fn restart_measure(&mut self) {
        self.beat = None;
    }

    /// The ticks a slave plays ahead at `tempo`, so its sound, `latency` late, lines up with the
    /// master's.
    pub(crate) fn lead_ticks(&self, tempo: f64) -> u32 {
        (self.latency.as_secs_f64() * tempo * 24.0 / 60.0).round() as u32
    }

    pub(crate) fn begin(&mut self, start: Instant) {
        self.start = start;
    }

    /// Play from a stop: the slaves start at the first sixteenth's start.
    pub(crate) fn play(&mut self) {
        self.waiting = true;
    }

    /// A stop while playing.
    pub(crate) fn stop(&mut self) {
        self.waiting = false;
        self.send(0, SyncMessage::Stop);
    }

    /// While playing the slaves stop and continue at the next sixteenth's start; while stopped
    /// they move to the sixteenth `transport` is in.
    pub(crate) fn locate(&mut self, timeline: &Timeline, transport: &Transport) {
        if transport.playing {
            self.send(0, SyncMessage::Stop);
            self.waiting = true;
        } else {
            let sixteenths = song_position(timeline, transport.bar, transport.sixteenth);
            self.send(0, SyncMessage::SongPosition(sixteenths));
        }
    }

    /// A clock at each tick's start; `transport` is at the block's first frame, `jump` the frame
    /// of a jump back (the loop, the end jump), which stops the slaves and continues them there.
    pub(crate) fn clocks(
        &mut self,
        timeline: &Timeline,
        transport: &Transport,
        ticks: &[Tick],
        jump: Option<usize>,
    ) {
        if (self.mode != SyncMode::Master) || (!transport.playing) {
            return;
        }
        let on_a_sixteenth_start = (transport.position * 16.0).fract() == 0.0;
        if self.waiting && on_a_sixteenth_start && ticks.first().is_none_or(|tick| tick.frame > 0) {
            self.resume(timeline, 0, transport.bar, transport.sixteenth);
            self.send(0, SyncMessage::Clock);
        }
        let mut jump = jump;
        for tick in ticks {
            if let Some(frame) = jump.take_if(|&mut frame| frame <= tick.frame) {
                self.send(frame, SyncMessage::Stop);
                self.waiting = true;
            }
            if self.waiting {
                if tick.tick != 0 {
                    continue;
                }
                self.resume(timeline, tick.frame, tick.bar, tick.sixteenth);
            }
            self.send(tick.frame, SyncMessage::Clock);
        }
    }

    /// The song's start sends start, anywhere else song position and continue.
    fn resume(&mut self, timeline: &Timeline, frame: usize, bar: u16, sixteenth: u8) {
        self.waiting = false;
        if (bar, sixteenth) == (0, 0) {
            self.send(frame, SyncMessage::Start);
        } else {
            let sixteenths = song_position(timeline, bar, sixteenth);
            self.send(frame, SyncMessage::SongPosition(sixteenths));
            self.send(frame, SyncMessage::Continue);
        }
    }

    /// When the queue is full the newest is dropped and counted.
    fn send(&mut self, frame: usize, message: SyncMessage) {
        if self.mode != SyncMode::Master {
            return;
        }
        let due = self.start + Duration::from_secs_f64(frame as f64 / self.fs) + self.latency;
        if self.queue.push(SyncOut { due, message }).is_err() {
            self.dropped.fetch_add(1, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counting_alloc::allocations_in;
    use crate::{Command, Engine, EngineSetup, MidiInput, Remote};
    use SyncMessage::{Clock, Continue, SongPosition, Start, Stop};

    const FS: f64 = 48000.0;
    const BLOCK: usize = 256;
    /// At 120 BPM and 48000 Hz.
    const TICK: usize = 1000;
    const BAR: usize = 96 * TICK;

    fn engine() -> (Engine, Remote) {
        Engine::new(EngineSetup {
            fs: FS,
            max_block: BLOCK,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        })
    }

    fn master(latency_ms: u8) -> (Engine, Remote, Consumer<SyncOut>) {
        let (engine, mut remote) = engine();
        let out = remote.take_sync_out().expect("taken once");
        remote.send(Command::Sync {
            mode: SyncMode::Master,
            latency_ms,
        });
        remote.send(Command::Timeline(Box::new(Timeline {
            tempo: 120,
            ..Timeline::default()
        })));
        (engine, remote, out)
    }

    /// Plays `frames` from `start` in blocks; what was sent, each with its frame from `start`
    /// less the latency.
    fn run(
        engine: &mut Engine,
        out: &mut Consumer<SyncOut>,
        start: Instant,
        frames: usize,
        latency_ms: u8,
    ) -> Vec<(usize, SyncMessage)> {
        let mut sent = Vec::new();
        process(engine, start, frames);
        let latency = Duration::from_millis(latency_ms.into());
        while let Ok(SyncOut { due, message }) = out.pop() {
            let frames = due.duration_since(start + latency).as_secs_f64() * FS;
            sent.push((frames.round() as usize, message));
        }
        sent
    }

    fn after(start: Instant, frames: usize) -> Instant {
        start + Duration::from_secs_f64(frames as f64 / FS)
    }

    /// Plays `frames` from `start` in blocks; the frame of each tick's start from `start`.
    fn process(engine: &mut Engine, start: Instant, frames: usize) -> Vec<usize> {
        let mut outputs = vec![vec![0.0; BLOCK]; 2];
        let mut ticks = Vec::new();
        for block in 0..frames / BLOCK {
            let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
            engine.process(&[], &mut slices, BLOCK, after(start, block * BLOCK));
            let played = engine.playhead.ticks().iter();
            ticks.extend(played.map(|tick| block * BLOCK + tick.frame));
        }
        ticks
    }

    fn slave(latency_ms: u8, timeline: Timeline) -> (Engine, Remote, MidiInput) {
        let (engine, mut remote) = engine();
        let (_, input) = remote.add_midi_input().expect("a port is free");
        remote.send(Command::Sync {
            mode: SyncMode::Slave,
            latency_ms,
        });
        remote.send(Command::Timeline(Box::new(timeline)));
        (engine, remote, input)
    }

    /// Bytes received each at its frame from `start`.
    fn receive(input: &mut MidiInput, start: Instant, messages: &[(usize, &[u8])]) {
        for &(frame, bytes) in messages {
            input.push(after(start, frame), bytes);
        }
    }

    /// `count` clocks a tick apart at 120 BPM from `first`.
    fn clocks(first: usize, count: usize) -> Vec<(usize, &'static [u8])> {
        (0..count)
            .map(|i| (first + i * TICK, &[0xf8][..]))
            .collect()
    }

    #[test]
    fn song_position_counts_midi_sixteenths() {
        let mut timeline = Timeline::default();
        timeline.bar_lengths[0] = 12;
        timeline.bar_lengths[2] = 12;
        assert_eq!(song_position(&timeline, 0, 5), 5);
        assert_eq!(song_position(&timeline, 1, 0), 12);
        assert_eq!(song_position(&timeline, 3, 2), 12 + 16 + 12 + 2);
        assert_eq!(song_position(&Timeline::default(), 399, 15), 6399);
        assert_eq!(
            SongPosition(6399).bytes(),
            ([0xf2, 0x7f, 49], 3),
            "6399 is 49 × 128 + 127, the low seven bits first",
        );
        let (mut engine, mut remote, mut out) = master(0);
        remote.send(Command::Timeline(Box::new(timeline)));
        remote.send(Command::Locate(3.125));
        let sent = run(&mut engine, &mut out, Instant::now(), BLOCK, 0);
        assert_eq!(sent, [(0, SongPosition(42))], "a locate while stopped");
    }

    #[test]
    fn play_from_start_sends_start() {
        let (mut engine, mut remote, mut out) = master(0);
        remote.send(Command::Play);
        let sent = run(&mut engine, &mut out, Instant::now(), BLOCK, 0);
        assert_eq!(sent, [(0, Start), (0, Clock)]);
        remote.send(Command::Stop);
        remote.send(Command::Locate(2.0));
        remote.send(Command::Play);
        let sent = run(&mut engine, &mut out, Instant::now(), BLOCK, 0);
        assert_eq!(
            sent,
            [
                (0, Stop),
                (0, SongPosition(32)),
                (0, SongPosition(32)),
                (0, Continue),
                (0, Clock),
            ]
        );
    }

    #[test]
    fn play_inside_a_sixteenth_continues_at_the_next() {
        let (mut engine, mut remote, mut out) = master(0);
        remote.send(Command::Locate(1.0 + 2.5 / 96.0));
        remote.send(Command::Play);
        let sent = run(&mut engine, &mut out, Instant::now(), 16 * BLOCK, 0);
        let messages: Vec<SyncMessage> = sent[..4].iter().map(|&(_, message)| message).collect();
        assert_eq!(
            messages,
            [SongPosition(16), SongPosition(17), Continue, Clock]
        );
        // 3.5 ticks to the next sixteenth's start.
        let at = 3 * TICK + TICK / 2;
        assert!(
            sent[1..4].iter().all(|&(frame, _)| frame.abs_diff(at) <= 1),
            "{sent:?}"
        );
    }

    #[test]
    fn clock_at_each_tick_with_the_latency() {
        let (mut engine, mut remote, mut out) = master(30);
        remote.send(Command::Play);
        let sent = run(&mut engine, &mut out, Instant::now(), 48000, 30);
        let clocks: Vec<usize> = sent
            .iter()
            .filter(|(_, message)| *message == Clock)
            .map(|&(frame, _)| frame)
            .collect();
        assert_eq!(clocks.len(), 48, "24 a beat at 120 BPM for a second");
        for (i, &frame) in clocks.iter().enumerate() {
            assert!(
                frame.abs_diff(i * TICK) <= 1,
                "clock {i} at {frame}, not {}",
                i * TICK
            );
        }
        remote.send(Command::Stop);
        let sent = run(&mut engine, &mut out, Instant::now(), BLOCK, 30);
        assert_eq!(sent, [(0, Stop)]);
    }

    #[test]
    fn loop_jump_sends_stop_song_position_and_continue() {
        let (mut engine, mut remote, mut out) = master(0);
        remote.send(Command::Loop {
            on: true,
            start: 1,
            end: 2,
        });
        remote.send(Command::Locate(1.0));
        remote.send(Command::Play);
        let sent = run(&mut engine, &mut out, Instant::now(), BAR + 4 * BLOCK, 0);
        let jump = sent
            .iter()
            .position(|&(_, message)| message == Stop)
            .expect("the loop jumps");
        assert!(
            sent[jump].0.abs_diff(BAR) <= 1,
            "at the loop's end, not {}",
            sent[jump].0
        );
        let at = sent[jump].0;
        assert_eq!(
            sent[jump..jump + 4],
            [
                (at, Stop),
                (at, SongPosition(16)),
                (at, Continue),
                (at, Clock)
            ]
        );
        let clocks = sent.iter().filter(|(_, message)| *message == Clock).count();
        assert_eq!(
            clocks,
            96 + 2,
            "the bar's 96 ticks, then the loop's start and the tick after"
        );
    }

    #[test]
    fn full_sync_queue_drops_the_newest_and_counts() {
        let (mut engine, mut remote, mut out) = master(0);
        remote.send(Command::Play);
        // Start and 1030 clocks, ticks 0 to 1029.
        let frames = (QUEUE + 6) * TICK - TICK / 2;
        let sent = run(
            &mut engine,
            &mut out,
            Instant::now(),
            frames.next_multiple_of(BLOCK),
            0,
        );
        assert_eq!(sent.len(), QUEUE);
        assert_eq!(remote.sync_dropped(), 1 + 1030 - QUEUE as u64);
    }
    #[test]
    fn slave_maps_song_position_through_bar_lengths() {
        let mut timeline = Timeline {
            tempo: 120,
            ..Timeline::default()
        };
        timeline.bar_lengths[0] = 12;
        timeline.bar_lengths[2] = 12;
        for (bar, sixteenth) in [(0, 0), (0, 11), (1, 0), (1, 15), (2, 3), (3, 0), (399, 15)] {
            let sixteenths = song_position(&timeline, bar, sixteenth);
            let position = f64::from(bar) + f64::from(sixteenth) / 16.0;
            assert_eq!(position_at(&timeline, sixteenths), position, "{sixteenths}");
        }
        assert_eq!(position_at(&Timeline::default(), 16383), BARS as f64);

        let (mut engine, mut remote, mut input) = slave(0, timeline);
        remote.send(Command::Loop {
            on: true,
            start: 1,
            end: 2,
        });
        let start = Instant::now();
        // Song position 12 + 15 is bar 1's last sixteenth.
        receive(&mut input, start, &[(10, &[0xf2, 27, 0]), (20, &[0xfb])]);
        receive(&mut input, start, &clocks(30, 7));
        process(&mut engine, start, 14 * TICK);
        let position = remote.transport().position();
        assert!(
            (2.0..2.0 + 1.0 / 96.0).contains(&position),
            "past the slave's own loop to bar 2, not {position}"
        );

        let start = after(start, 14 * TICK);
        receive(
            &mut input,
            start,
            &[(0, &[0xfc]), (1, &[0xf2, 12, 0]), (2, &[0xfb])],
        );
        receive(&mut input, start, &clocks(3, 1));
        process(&mut engine, start, 2 * BLOCK);
        let position = remote.transport().position();
        assert!(
            (1.0..1.0 + 1.0 / 96.0).contains(&position),
            "the master's jump to bar 1 arrives as song position, not {position}"
        );
    }

    #[test]
    fn slave_measures_the_tempo() {
        let (mut engine, remote, mut input) = slave(0, Timeline::default());
        let start = Instant::now();
        receive(&mut input, start, &clocks(0, 24));
        process(&mut engine, start, 24 * TICK);
        assert_eq!(
            remote.transport().tempo(),
            125,
            "the song's until a beat is measured"
        );
        receive(&mut input, start, &clocks(24 * TICK, 26));
        process(&mut engine, after(start, 24 * TICK), 26 * TICK);
        assert_eq!(remote.transport().tempo(), 120);
    }

    #[test]
    fn start_continue_and_stop_drive_play() {
        let (mut engine, mut remote, mut input) = slave(
            0,
            Timeline {
                tempo: 120,
                ..Timeline::default()
            },
        );
        remote.send(Command::Play);
        let start = Instant::now();
        process(&mut engine, start, BLOCK);
        assert!(!remote.transport().playing(), "Play is the master's");

        let start = after(start, BLOCK);
        receive(&mut input, start, &[(400, &[0xfa])]);
        receive(&mut input, start, &clocks(500, 13));
        let ticks = process(&mut engine, start, 14 * TICK);
        assert!(remote.transport().playing());
        let expected: Vec<usize> = (1..13).map(|i| 500 + i * TICK + BLOCK).collect();
        assert_eq!(
            ticks, expected,
            "the first clock is the song's start, each later one a tick at its frame, a block late"
        );
        let position = remote.transport().position();
        assert!(
            (12.0 / 96.0..13.0 / 96.0).contains(&position),
            "the ticks run on to the next clock, not past it: {position}"
        );

        let start = after(start, 14 * TICK);
        receive(&mut input, start, &[(0, &[0xfc])]);
        receive(&mut input, start, &clocks(TICK, 3));
        process(&mut engine, start, 4 * TICK);
        assert!(!remote.transport().playing(), "stopped");
        assert_eq!(
            remote.transport().position(),
            position,
            "clocks move no stopped song"
        );

        remote.send(Command::Stop);
        let start = after(start, 4 * TICK);
        receive(&mut input, start, &[(0, &[0xfb])]);
        receive(&mut input, start, &clocks(TICK, 2));
        process(&mut engine, start, 3 * TICK);
        assert!(remote.transport().playing(), "Stop is the master's too");
        let continued = remote.transport().position();
        assert!(
            (13.0 / 96.0..14.0 / 96.0).contains(&continued),
            "continued from where it stopped: {continued}"
        );
    }

    #[test]
    fn slave_plays_the_latency_ahead() {
        let (mut engine, remote, mut input) = slave(
            80,
            Timeline {
                tempo: 120,
                ..Timeline::default()
            },
        );
        let start = Instant::now();
        receive(&mut input, start, &[(0, &[0xfa])]);
        receive(&mut input, start, &clocks(TICK, 1));
        let ticks = process(&mut engine, start, 2 * TICK);
        // 80 ms at 120 BPM is 3.84 ticks.
        assert_eq!(ticks, [TICK + BLOCK; 4], "four ticks at the first clock");
        let position = remote.transport().position();
        assert!((4.0 / 96.0..5.0 / 96.0).contains(&position), "{position}");
    }

    #[test]
    fn slave_allocates_nothing() {
        let (mut engine, mut remote, mut input) = slave(
            MAX_LATENCY_MS,
            Timeline {
                tempo: 400,
                ..Timeline::default()
            },
        );
        remote.send(Command::Locate(3.0));
        let start = Instant::now();
        let mut messages: Vec<(usize, &[u8])> = vec![(0, &[0xf2, 0, 1]), (0, &[0xfb])];
        messages.extend((0..ROOM + 10).map(|i| (1 + i, &[0xf8][..])));
        receive(&mut input, start, &messages);
        process(&mut engine, start, BLOCK);
        let mut outputs = vec![vec![0.0; BLOCK]; 2];
        let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
        let allocations =
            allocations_in(|| engine.process(&[], &mut slices, BLOCK, after(start, BLOCK)));
        assert_eq!(allocations, 0);
        assert_eq!(
            engine.playhead.ticks().len(),
            MAX_LEAD + ROOM - 1,
            "the latency ahead and the room's clocks in one block"
        );
    }
}
