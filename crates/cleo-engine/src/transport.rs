use crate::sync;
use cleo_module::Transport;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64};

pub const BARS: usize = 400;
/// Playing past the last bar goes on from here, so the last group of four repeats.
const END_JUMP: u16 = 396;
const TICKS: u8 = 6;
pub const TEMPO: std::ops::RangeInclusive<u16> = 10..=400;
/// How close to the next tick a slave's ticks run before its clock.
const EDGE: f64 = 1e-6;

/// The song's tempo and its bars' tempos and lengths, as the model holds them.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    /// Plays until the first bar tempo, and again after a jump back before it.
    pub tempo: u16,
    /// From its bar on, until the next one.
    pub bar_tempos: [Option<u16>; BARS],
    /// Sixteenths, 1–16.
    pub bar_lengths: [u8; BARS],
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            tempo: 125,
            bar_tempos: [None; BARS],
            bar_lengths: [16; BARS],
        }
    }
}

impl Timeline {
    /// The last bar tempo at or before `bar`, else the song's.
    pub fn tempo_at(&self, bar: usize) -> u16 {
        let tempo = self.bar_tempos[..=bar.min(BARS - 1)]
            .iter()
            .rev()
            .find_map(|&tempo| tempo)
            .unwrap_or(self.tempo);
        tempo.clamp(*TEMPO.start(), *TEMPO.end())
    }

    pub fn bar_length(&self, bar: usize) -> u8 {
        self.bar_lengths[bar].clamp(1, 16)
    }

    fn sixteenth_seconds(&self, bar: usize) -> f64 {
        15.0 / f64::from(self.tempo_at(bar))
    }

    /// The time from the song's start of a position in bars, each bar at its own tempo and
    /// length; within a bar past its length, the bar's end.
    pub fn seconds_at(&self, position: f64) -> f64 {
        let position = position.clamp(0.0, BARS as f64);
        let whole = position as usize;
        let mut seconds = 0.0;
        for bar in 0..whole {
            seconds += f64::from(self.bar_length(bar)) * self.sixteenth_seconds(bar);
        }
        if whole < BARS {
            let sixteenths = ((position - whole as f64) * 16.0).min(self.bar_length(whole).into());
            seconds += sixteenths * self.sixteenth_seconds(whole);
        }
        seconds
    }

    /// The inverse of `seconds_at`; past the song's end, its end.
    pub fn position_at(&self, seconds: f64) -> f64 {
        let mut left = seconds.max(0.0);
        for bar in 0..BARS {
            let length = f64::from(self.bar_length(bar));
            let sixteenth = self.sixteenth_seconds(bar);
            if (left < length * sixteenth) || (bar == BARS - 1) {
                return bar as f64 + (left / sixteenth).min(length) / 16.0;
            }
            left -= length * sixteenth;
        }
        unreachable!("the last bar returns")
    }
}

/// Where a tick starts in a block; tick 0 starts its sixteenth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    pub frame: usize,
    pub bar: u16,
    pub sixteenth: u8,
    pub tick: u8,
}

/// The transport the UI reads each frame.
#[derive(Debug, Default)]
pub struct TransportValues {
    position: AtomicU64,
    tempo: AtomicU16,
    playing: AtomicBool,
    recording: AtomicBool,
    pub(crate) incomplete: AtomicBool,
}

impl TransportValues {
    /// Whether the recording lost entries since the last call: the UI tells the user once.
    pub fn take_incomplete(&self) -> bool {
        self.incomplete.swap(false, Relaxed)
    }

    /// Bars from the song's start.
    pub fn position(&self) -> f64 {
        f64::from_bits(self.position.load(Relaxed))
    }

    pub fn tempo(&self) -> u16 {
        self.tempo.load(Relaxed)
    }

    pub fn playing(&self) -> bool {
        self.playing.load(Relaxed)
    }

    pub fn recording(&self) -> bool {
        self.recording.load(Relaxed)
    }

    pub(crate) fn publish(&self, transport: &Transport) {
        self.position.store(transport.position.to_bits(), Relaxed);
        self.tempo.store(transport.tempo_bpm as u16, Relaxed);
        self.playing.store(transport.playing, Relaxed);
        self.recording.store(transport.recording, Relaxed);
    }
}

#[derive(Clone, Copy, Debug)]
struct Loop {
    on: bool,
    start: u16,
    /// The bar after the loop's last.
    end: u16,
}

/// The most ticks that start in a block.
pub(crate) fn max_ticks(fs: f64, max_block: usize) -> usize {
    // A shuffled sixteenth's ticks run at most 1.5 times as fast, at most 400 BPM.
    let ticks_a_second = 1.5 * 400.0 / 60.0 * 24.0;
    // As slave each clock steps a tick, the first after a start or continue the latency ahead.
    let own = (max_block as f64 / fs * ticks_a_second) as usize + 2;
    own.max(sync::ROOM + sync::MAX_LEAD)
}

/// Following a clock master: its clocks step the ticks.
#[derive(Clone, Copy, Debug, Default)]
struct Follow {
    /// The master's, measured each beat.
    tempo: Option<f64>,
    /// After start or continue the playhead waits for the first clock, which steps these ticks
    /// instead of one.
    resume: Option<u32>,
}

/// The song position moving at the playing tempo.
pub(crate) struct Playhead {
    fs: f64,
    timeline: Box<Timeline>,
    tempo: u16,
    bar: u16,
    sixteenth: u8,
    tick: u8,
    /// Ticks into the sixteenth, `tick` to `tick + 1`.
    phase: f64,
    /// Delay of each odd sixteenth in ticks, 0–2.
    shuffle: f64,
    looping: Loop,
    follow: Option<Follow>,
    playing: bool,
    recording: bool,
    pub(crate) input_latency_frames: usize,
    ticks: Vec<Tick>,
    positions: Vec<f64>,
}

impl Playhead {
    pub(crate) fn new(fs: f64, max_block: usize) -> Self {
        let timeline = Box::<Timeline>::default();
        Self {
            fs,
            tempo: timeline.tempo_at(0),
            timeline,
            bar: 0,
            sixteenth: 0,
            tick: 0,
            phase: 0.0,
            shuffle: 0.0,
            looping: Loop {
                on: false,
                start: 4,
                end: 8,
            },
            follow: None,
            playing: false,
            recording: false,
            input_latency_frames: 0,
            ticks: Vec::with_capacity(max_ticks(fs, max_block)),
            positions: Vec::with_capacity(max_block),
        }
    }

    pub(crate) fn play(&mut self) {
        self.playing = true;
    }

    /// Ends recording too.
    pub(crate) fn stop(&mut self) {
        self.playing = false;
        self.recording = false;
    }

    pub(crate) fn record(&mut self, on: bool) {
        self.recording = on;
    }

    /// `percent` 0–100: each odd sixteenth starts `2 × percent / 100` ticks late.
    pub(crate) fn shuffle(&mut self, percent: u8) {
        self.shuffle = f64::from(percent.min(100)) / 50.0;
    }

    /// Bars `start` to before `end`, at least one.
    pub(crate) fn set_loop(&mut self, on: bool, start: u16, end: u16) {
        let start = start.min(BARS as u16 - 1);
        self.looping = Loop {
            on,
            start,
            end: end.clamp(start + 1, BARS as u16),
        };
    }

    /// As slave the clocks step the ticks, which run at the measured tempo between them, without
    /// shuffle or the loop.
    pub(crate) fn set_follow(&mut self, on: bool) {
        if on != self.follow.is_some() {
            self.follow = on.then(Follow::default);
        }
    }

    pub(crate) fn follow_tempo(&mut self, tempo: f64) {
        if let Some(follow) = &mut self.follow {
            follow.tempo = Some(tempo.clamp(f64::from(*TEMPO.start()), f64::from(*TEMPO.end())));
        }
    }

    /// Start or continue as slave: wait for the master's first clock, then play `lead` ticks
    /// ahead of it.
    pub(crate) fn resume(&mut self, lead: u32) {
        if let Some(follow) = &mut self.follow {
            follow.resume = Some(lead);
        }
    }

    /// Returns the timeline replaced.
    pub(crate) fn set_timeline(&mut self, timeline: Box<Timeline>) -> Box<Timeline> {
        let old = std::mem::replace(&mut self.timeline, timeline);
        self.tempo = self.timeline.tempo_at(self.bar.into());
        old
    }

    /// Moves to a position in bars; within a bar past its length, to the next bar's start.
    pub(crate) fn locate(&mut self, position: f64) {
        let position = position.clamp(0.0, BARS as f64 - 1.0 / 96.0);
        let ticks = (position.fract() * 96.0).max(0.0);
        self.bar = position as u16;
        self.sixteenth = (ticks / 6.0) as u8;
        self.phase = ticks % 6.0;
        self.tick = self.phase as u8;
        if self.sixteenth >= self.timeline.bar_length(self.bar.into()) {
            self.sixteenth = 0;
            self.phase = 0.0;
            self.tick = 0;
            self.bar = self.next_bar(self.bar + 1);
        }
        self.tempo = self.timeline.tempo_at(self.bar.into());
    }

    /// The ticks that start in the last block.
    pub(crate) fn ticks(&self) -> &[Tick] {
        &self.ticks
    }

    /// Each frame's position in the last block, empty while stopped.
    pub(crate) fn positions(&self) -> &[f64] {
        &self.positions
    }

    pub(crate) fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Moves on by `frames`, noting where ticks start and each frame's position; the transport
    /// at the block's first frame. `clocks` are the frames of a master's clocks, in order.
    pub(crate) fn advance(&mut self, frames: usize, clocks: &[usize]) -> Transport {
        self.ticks.clear();
        self.positions.clear();
        let mut clocks = clocks.iter().peekable();
        if self.playing {
            while clocks.next_if(|&&clock| clock == 0).is_some() {
                self.clock(0);
            }
            self.cross(0);
            self.positions.push(self.position());
        }
        let transport = self.transport();
        if self.playing {
            for frame in 1..frames {
                self.run();
                while clocks.next_if(|&&clock| clock <= frame).is_some() {
                    self.clock(frame);
                }
                self.cross(frame);
                self.positions.push(self.position());
            }
            self.run();
        }
        transport
    }

    /// A frame's time; as slave only a clock crosses into the next tick.
    fn run(&mut self) {
        match self.follow {
            None => self.phase += self.speed(),
            Some(Follow {
                resume: Some(_), ..
            }) => {}
            Some(_) => {
                let before_the_next = f64::from(self.tick + 1) - EDGE;
                self.phase = (self.phase + self.speed()).min(before_the_next);
            }
        }
    }

    fn clock(&mut self, frame: usize) {
        let Some(follow) = &mut self.follow else {
            return;
        };
        for _ in 0..follow.resume.take().unwrap_or(1) {
            self.phase = f64::from(self.tick + 1);
            self.cross(frame);
        }
    }

    /// The master's measured tempo as slave, else the song's or the bar's.
    fn tempo(&self) -> f64 {
        self.follow
            .and_then(|follow| follow.tempo)
            .unwrap_or(self.tempo.into())
    }

    fn position(&self) -> f64 {
        f64::from(self.bar) + (f64::from(self.sixteenth) + self.phase / f64::from(TICKS)) / 16.0
    }

    pub(crate) fn transport(&self) -> Transport {
        Transport {
            tempo_bpm: self.tempo(),
            playing: self.playing,
            recording: self.recording,
            bar: self.bar,
            sixteenth: self.sixteenth,
            tick: self.tick,
            position: self.position(),
            input_latency_frames: self.input_latency_frames,
        }
    }

    /// Ticks a frame within the current sixteenth, whose ticks shuffle stretches or squeezes.
    fn speed(&self) -> f64 {
        let ticks_a_frame = self.tempo() * 24.0 / 60.0 / self.fs;
        if self.follow.is_some() {
            return ticks_a_frame;
        }
        let length = self.timeline.bar_length(self.bar.into());
        let paired = (self.sixteenth | 1) < length;
        let stretch = match (self.sixteenth % 2, paired) {
            (0, true) => self.shuffle,
            (1, _) => -self.shuffle,
            _ => 0.0,
        };
        ticks_a_frame * f64::from(TICKS) / (f64::from(TICKS) + stretch)
    }

    /// Notes the ticks that `phase` has reached at `frame`.
    fn cross(&mut self, frame: usize) {
        while self.phase >= f64::from(self.tick + 1) {
            self.tick += 1;
            if self.tick == TICKS {
                // Carry the time past the sixteenth's end over at the next sixteenth's speed.
                let frames_late = (self.phase - f64::from(TICKS)) / self.speed();
                self.tick = 0;
                self.next_sixteenth();
                self.phase = frames_late * self.speed();
            }
            self.ticks.push(Tick {
                frame,
                bar: self.bar,
                sixteenth: self.sixteenth,
                tick: self.tick,
            });
        }
    }

    fn next_sixteenth(&mut self) {
        self.sixteenth += 1;
        if self.sixteenth >= self.timeline.bar_length(self.bar.into()) {
            self.sixteenth = 0;
            self.bar = self.next_bar(self.bar + 1);
            if let Some(tempo) = self.timeline.bar_tempos[usize::from(self.bar)] {
                self.tempo = tempo.clamp(*TEMPO.start(), *TEMPO.end());
            }
        }
    }

    fn next_bar(&self, bar: u16) -> u16 {
        if self.looping.on && self.follow.is_none() && (bar == self.looping.end) {
            self.looping.start
        } else if bar >= BARS as u16 {
            END_JUMP
        } else {
            bar
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 44100.0;
    const BLOCK: usize = 512;

    fn playhead(timeline: Timeline) -> Playhead {
        let mut playhead = Playhead::new(FS, BLOCK);
        playhead.set_timeline(Box::new(timeline));
        playhead.play();
        playhead
    }

    /// Plays `blocks` blocks; every tick with its frame counted from the first block.
    fn play(playhead: &mut Playhead, blocks: usize) -> Vec<Tick> {
        let mut ticks = Vec::new();
        for block in 0..blocks {
            playhead.advance(BLOCK, &[]);
            ticks.extend(playhead.ticks().iter().map(|tick| Tick {
                frame: tick.frame + block * BLOCK,
                ..*tick
            }));
        }
        ticks
    }

    fn starts(ticks: &[Tick], bar: u16, sixteenth: u8) -> usize {
        ticks
            .iter()
            .find(|tick| (tick.bar, tick.sixteenth, tick.tick) == (bar, sixteenth, 0))
            .expect("the sixteenth plays")
            .frame
    }

    /// Frames of a sixteenth at `tempo`.
    fn sixteenth_frames(tempo: f64) -> f64 {
        FS * 15.0 / tempo
    }

    #[test]
    fn bar_tempo_does_not_replace_song_tempo() {
        let mut timeline = Timeline {
            tempo: 120,
            ..Timeline::default()
        };
        timeline.bar_tempos[2] = Some(90);
        let mut playhead = playhead(timeline);
        play(&mut playhead, 700);
        let played = playhead.advance(BLOCK, &[]);
        assert!(played.bar >= 3, "played past the bar tempo");
        assert_eq!(played.tempo_bpm, 90.0);
        playhead.locate(0.0);
        assert_eq!(playhead.advance(BLOCK, &[]).tempo_bpm, 120.0, "rewound");
        playhead.locate(5.5);
        assert_eq!(
            playhead.advance(BLOCK, &[]).tempo_bpm,
            90.0,
            "past the bar tempo"
        );
        let mut faster = (*playhead.timeline).clone();
        faster.tempo = 140;
        playhead.set_timeline(Box::new(faster));
        playhead.locate(1.0);
        assert_eq!(
            playhead.advance(BLOCK, &[]).tempo_bpm,
            140.0,
            "a new song tempo"
        );
    }

    #[test]
    fn seconds_count_each_bar_at_its_own_tempo_and_length() {
        let mut timeline = Timeline {
            tempo: 100,
            ..Timeline::default()
        };
        timeline.bar_tempos[1] = Some(150);
        timeline.bar_tempos[3] = Some(60);
        timeline.bar_lengths[1] = 12;
        timeline.bar_lengths[2] = 5;
        // Bar 0: 16 sixteenths at 100; bar 1: 12 at 150; bar 2: 5 at 150; half of bar 3's 16 at 60.
        let expected = 16.0 * 0.15 + 12.0 * 0.1 + 5.0 * 0.1 + 8.0 * 0.25;
        assert!((timeline.seconds_at(3.5) - expected).abs() < 1e-12);
        assert!((timeline.seconds_at(1.5) - (2.4 + 8.0 * 0.1)).abs() < 1e-12);
        for position in [0.0, 0.25, 1.0, 1.5, 2.0, 2.3125, 3.5, 17.75, 399.5] {
            let back = timeline.position_at(timeline.seconds_at(position));
            assert!(
                (back - position).abs() < 1e-9,
                "{position} came back as {back}"
            );
        }
        let end = timeline.seconds_at(400.0);
        assert_eq!(
            timeline.position_at(end + 60.0),
            400.0,
            "past the end, the end"
        );
    }

    #[test]
    fn played_frames_match_the_timeline_seconds() {
        let mut timeline = Timeline {
            tempo: 130,
            ..Timeline::default()
        };
        timeline.bar_tempos[1] = Some(97);
        timeline.bar_lengths[1] = 7;
        let mut playhead = playhead(timeline.clone());
        let ticks = play(&mut playhead, 600);
        for bar in 1..4 {
            let expected = timeline.seconds_at(bar.into()) * FS;
            assert!(
                (starts(&ticks, bar, 0) as f64 - expected).abs() <= 1.0,
                "bar {bar}"
            );
        }
    }

    #[test]
    fn shuffle_delays_odd_sixteenths_and_keeps_bars() {
        let mut timeline = Timeline {
            tempo: 120,
            ..Timeline::default()
        };
        timeline.bar_lengths[1] = 3;
        let straight = play(&mut playhead(timeline.clone()), 300);
        let mut shuffled = playhead(timeline);
        shuffled.shuffle(50);
        let shuffled = play(&mut shuffled, 300);
        let tick = sixteenth_frames(120.0) / 6.0;
        for (bar, sixteenth) in [(0, 2), (1, 0), (1, 2), (2, 0), (2, 4)] {
            let (a, b) = (
                starts(&straight, bar, sixteenth),
                starts(&shuffled, bar, sixteenth),
            );
            assert!(
                a.abs_diff(b) <= 1,
                "bar {bar} sixteenth {sixteenth}: {a} against {b}"
            );
        }
        for (bar, sixteenth) in [(0, 1), (0, 15), (1, 1), (2, 3)] {
            let late =
                starts(&shuffled, bar, sixteenth) as f64 - starts(&straight, bar, sixteenth) as f64;
            assert!(
                (late - tick).abs() <= 1.0,
                "a factor of 2 is one tick late, not {late}"
            );
        }
        assert!(
            shuffled
                .windows(2)
                .all(|pair| pair[0].frame <= pair[1].frame),
            "ticks in order",
        );
    }

    #[test]
    fn loop_jump_lands_on_the_frame_the_loop_end_would_start() {
        let timeline = Timeline {
            tempo: 133,
            ..Timeline::default()
        };
        let mut straight = playhead(timeline.clone());
        straight.locate(1.0);
        let straight = play(&mut straight, 200);
        let mut looping = playhead(timeline);
        looping.set_loop(true, 0, 2);
        looping.locate(1.0);
        let looping = play(&mut looping, 200);
        let at = starts(&straight, 2, 0);
        let jump = looping
            .iter()
            .find(|tick| tick.frame >= at)
            .expect("the loop goes on");
        assert_eq!(
            (jump.frame, jump.bar, jump.sixteenth, jump.tick),
            (at, 0, 0, 0)
        );
    }

    #[test]
    fn playing_past_the_last_bar_goes_on_from_bar_396() {
        let mut playhead = playhead(Timeline {
            tempo: 400,
            ..Timeline::default()
        });
        playhead.locate(399.9);
        let ticks = play(&mut playhead, 40);
        let after = ticks
            .iter()
            .find(|tick| tick.bar != 399)
            .expect("the song goes on");
        assert_eq!((after.bar, after.sixteenth, after.tick), (396, 0, 0));
    }

    #[test]
    fn locate_past_a_short_bar_goes_to_the_next_bar() {
        let mut timeline = Timeline::default();
        timeline.bar_lengths[3] = 8;
        let mut playhead = playhead(timeline);
        playhead.locate(3.75);
        let transport = playhead.advance(BLOCK, &[]);
        assert_eq!(
            (transport.bar, transport.sixteenth, transport.tick),
            (4, 0, 0)
        );
        playhead.locate(3.3125);
        let transport = playhead.advance(BLOCK, &[]);
        assert_eq!(
            (transport.bar, transport.sixteenth, transport.tick),
            (3, 5, 0)
        );
        assert_eq!(transport.position, 3.3125);
    }
}
