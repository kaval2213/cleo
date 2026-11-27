use crate::lanes::{Lanes, PARAM_TOUCH_S, StripLanes};
use crate::sequence::{self, Sequences};
use crate::transport::{BARS, Tick, Timeline};
use cleo_module::{Event, EventKind, ModuleType, ParamDesc, Transport};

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

/// A node's scores, lanes and sequences, and the events and strip changes they make each block.
pub(crate) struct Track {
    uses_patterns: bool,
    params: &'static [ParamDesc],
    pub(crate) param_lanes: Lanes,
    /// The UI's latest value a parameter, sent at the next block's first frame.
    pub(crate) param_values: Box<[Option<f32>]>,
    pub(crate) strip_lanes: StripLanes,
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
    pub(crate) fn new(module_type: &ModuleType, fs: f64, max_ticks: usize) -> Self {
        let params = module_type.params;
        Self {
            uses_patterns: module_type.uses_patterns,
            params,
            param_lanes: Lanes::new(params.len(), PARAM_TOUCH_S, fs),
            param_values: vec![None; params.len()].into_boxed_slice(),
            strip_lanes: StripLanes::new(fs, max_ticks),
            patterns: Box::new([None; BARS]),
            mutes: Box::new([false; BARS]),
            sequences: Sequences::new(),
            pattern: 0,
            selection: None,
            announce: false,
            // Per sixteenth a pattern, a step and the parameters' lane entries, the first
            // sixteenth's, play and stop, the UI's values; then the sequences' events.
            events: Vec::with_capacity(
                (2 + params.len()) * (max_ticks + 1) + 2 + params.len() + sequence::ROOM,
            ),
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

    /// The block's events and strip changes: `transport` is at its first frame, `ticks` start
    /// within it, its `frames` play `positions` while playing.
    pub(crate) fn fill(
        &mut self,
        cues: Cues,
        transport: &Transport,
        ticks: &[Tick],
        positions: &[f64],
        timeline: &Timeline,
        frames: usize,
    ) {
        self.events.clear();
        if cues.stop {
            push(&mut self.events, 0, EventKind::Stop);
        }
        if cues.play {
            push(&mut self.events, 0, EventKind::Play);
        }
        for (index, value) in self.param_values.iter_mut().enumerate() {
            if let Some(value) = value.take() {
                let index = index as u16;
                push(&mut self.events, 0, EventKind::Param { index, value });
            }
        }
        if transport.playing && cues.start {
            let bar = usize::from(transport.bar);
            if let Some(pattern) = self.patterns[..=bar].iter().rev().find_map(|&p| p) {
                self.pattern = pattern;
            }
            self.announce = true;
        }
        if self.announce && self.uses_patterns {
            push(&mut self.events, 0, EventKind::Pattern(self.pattern));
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
        self.param_lanes.elapse(frames);
        self.strip_lanes.fill(cues, transport, ticks, frames);
    }

    fn bar_start(&mut self, frame: usize, bar: u16) {
        if let Some(pattern) = self.selection.take().or(self.patterns[usize::from(bar)]) {
            self.pattern = pattern;
        }
        if self.uses_patterns {
            push(&mut self.events, frame, EventKind::Pattern(self.pattern));
        }
    }

    /// The parameters' lane entries, then the step, so the step plays the new values.
    fn step(&mut self, frame: usize, bar: u16, sixteenth: u8) {
        for (index, value) in self.param_lanes.entries(frame, bar, sixteenth) {
            let value = self.params[index].from_midi(value);
            let index = index as u16;
            push(&mut self.events, frame, EventKind::Param { index, value });
        }
        push(
            &mut self.events,
            frame,
            EventKind::Step {
                bar,
                sixteenth,
                sequence: self.sequences.covers(bar),
            },
        );
    }
}

fn push(events: &mut Vec<Event>, frame: usize, kind: EventKind) {
    debug_assert!(
        events.len() < events.capacity(),
        "a block's events fit the track's buffer",
    );
    events.push(Event { frame, kind });
}
