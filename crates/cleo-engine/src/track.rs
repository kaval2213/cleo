use crate::sequence::{self, Sequences};
use crate::transport::{BARS, Tick, Timeline};
use cleo_module::{Event, EventKind, Transport};

/// Per bar the pattern that starts there; `None` continues the one before.
pub type PatternScore = [Option<u8>; BARS];
/// Per bar whether the track is silent.
pub type MuteScore = [bool; BARS];

/// What happened to the transport since the last block, for every track alike.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cues {
    pub(crate) play: bool,
    pub(crate) stop: bool,
    /// Play or a locate: the first sixteenth plays from frame 0, though no tick crossed into it.
    pub(crate) start: bool,
}

/// A node's scores and sequences, and the events they make for its module each block.
pub(crate) struct Track {
    uses_patterns: bool,
    pub(crate) patterns: Box<PatternScore>,
    pub(crate) mutes: Box<MuteScore>,
    pub(crate) sequences: Sequences,
    pattern: u8,
    /// Chosen while playing, plays from the next bar start.
    selection: Option<u8>,
    /// Chosen while stopped, announced in the next block.
    announce: bool,
    /// Built with room for every event a block can have, so pushing never allocates.
    pub(crate) events: Vec<Event>,
}

impl Track {
    pub(crate) fn new(uses_patterns: bool, max_ticks: usize) -> Self {
        Self {
            uses_patterns,
            patterns: Box::new([None; BARS]),
            mutes: Box::new([false; BARS]),
            sequences: Sequences::new(),
            pattern: 0,
            selection: None,
            announce: false,
            // Per sixteenth a pattern and a step, the first sixteenth's pair, play and stop; then
            // the sequences' events.
            events: Vec::with_capacity(2 * max_ticks + 4 + sequence::ROOM),
        }
    }

    /// At once while stopped, at the next bar start while playing.
    pub(crate) fn select(&mut self, pattern: u8, playing: bool) {
        if playing {
            self.selection = Some(pattern);
        } else {
            self.pattern = pattern;
            self.selection = None;
            self.announce = true;
        }
    }

    /// A selection waiting for its bar start plays at once.
    pub(crate) fn stopped(&mut self) {
        if let Some(pattern) = self.selection.take() {
            self.select(pattern, false);
        }
    }

    pub(crate) fn muted(&self, transport: &Transport) -> bool {
        transport.playing && self.mutes[usize::from(transport.bar)]
    }

    /// The block's events: `transport` is at its first frame, `ticks` start within it, its
    /// frames play `positions`.
    pub(crate) fn fill(
        &mut self,
        cues: Cues,
        transport: &Transport,
        ticks: &[Tick],
        positions: &[f64],
        timeline: &Timeline,
    ) {
        self.events.clear();
        if cues.stop {
            self.push(0, EventKind::Stop);
        }
        if cues.play {
            self.push(0, EventKind::Play);
        }
        if transport.playing && cues.start {
            let bar = usize::from(transport.bar);
            if let Some(pattern) = self.patterns[..=bar].iter().rev().find_map(|&p| p) {
                self.pattern = pattern;
            }
            self.announce = true;
        }
        if self.announce && self.uses_patterns {
            self.push(0, EventKind::Pattern(self.pattern));
        }
        self.announce = false;
        if transport.playing && cues.start {
            self.step(0, transport.bar, transport.sixteenth);
        }
        for tick in ticks.iter().filter(|tick| tick.tick == 0) {
            if tick.sixteenth == 0 {
                self.bar_start(tick.frame, tick.bar);
            }
            self.step(tick.frame, tick.bar, tick.sixteenth);
        }
        if cues.start || cues.stop {
            self.sequences.restart(&mut self.events);
        }
        self.sequences.play(positions, timeline, &mut self.events);
    }

    fn bar_start(&mut self, frame: usize, bar: u16) {
        if let Some(pattern) = self.selection.take().or(self.patterns[usize::from(bar)]) {
            self.pattern = pattern;
        }
        if self.uses_patterns {
            self.push(frame, EventKind::Pattern(self.pattern));
        }
    }

    fn step(&mut self, frame: usize, bar: u16, sixteenth: u8) {
        self.push(
            frame,
            EventKind::Step {
                bar,
                sixteenth,
                sequence: self.sequences.covers(bar),
            },
        );
    }

    fn push(&mut self, frame: usize, kind: EventKind) {
        debug_assert!(
            self.events.len() < self.events.capacity(),
            "a block's events fit the track's buffer",
        );
        self.events.push(Event { frame, kind });
    }
}
