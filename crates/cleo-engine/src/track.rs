use crate::lanes::{Control, Lanes, PARAM_TOUCH_S, StripLanes};
use crate::midi;
use crate::record::{HeldInput, Recorded};
use crate::remote::{NodeId, StripId};
use crate::sequence::{self, Sequences};
use crate::transport::{BARS, Tick, Timeline};
use cleo_module::{Event, EventKind, Kind, Midi, ModuleType, ParamDesc, Transport};

/// The UI's channel messages a track takes in a block.
pub(crate) const UI_ROOM: usize = 64;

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
    id: NodeId,
    uses_patterns: bool,
    /// Only instruments take MIDI input.
    kind: Kind,
    /// 0–15, `None` for All.
    channel: Option<u8>,
    armed: bool,
    params: &'static [ParamDesc],
    pub(crate) param_lanes: Lanes,
    /// The UI's latest value a parameter, sent at the next block's first frame.
    param_values: Box<[Option<f32>]>,
    /// The UI's channel messages, sent at the next block's first frame.
    ui_midi: Vec<Midi>,
    /// Each parameter's value as a lane entry, for recording.
    values: Box<[u8]>,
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
    /// The notes recorded MIDI input holds.
    pub(crate) held_input: HeldInput,
    /// What the block recorded; built with room for all of it, like `events`.
    pub(crate) recorded: Vec<Recorded>,
}

impl Track {
    pub(crate) fn new(id: NodeId, module_type: &ModuleType, fs: f64, max_ticks: usize) -> Self {
        let params = module_type.params;
        Self {
            id,
            uses_patterns: module_type.uses_patterns,
            kind: module_type.kind,
            channel: None,
            armed: false,
            params,
            param_lanes: Lanes::new(params.len(), PARAM_TOUCH_S, fs),
            param_values: vec![None; params.len()].into_boxed_slice(),
            ui_midi: Vec::with_capacity(UI_ROOM),
            values: params
                .iter()
                .map(|param| param.to_midi(param.default))
                .collect(),
            strip_lanes: StripLanes::new(fs, max_ticks),
            patterns: Box::new([None; BARS]),
            mutes: Box::new([false; BARS]),
            sequences: Sequences::new(),
            pattern: 0,
            selection: None,
            announce: false,
            // Per sixteenth a pattern, a step and the parameters' lane entries, the first
            // sixteenth's, play and stop, the UI's values and messages; then the sequences' events
            // and the MIDI input.
            events: Vec::with_capacity(
                (2 + params.len()) * (max_ticks + 1)
                    + 2
                    + params.len()
                    + UI_ROOM
                    + sequence::ROOM
                    + midi::ROOM,
            ),
            held_input: HeldInput::default(),
            // Per sixteenth a pattern and the parameters.
            recorded: Vec::with_capacity((1 + params.len()) * (max_ticks + 1)),
        }
    }

    /// From the UI, at the next block's first frame.
    pub(crate) fn set_param(&mut self, index: u16, value: f32) {
        let index = usize::from(index);
        if let Some(slot) = self.param_values.get_mut(index) {
            *slot = Some(value);
            self.values[index] = self.params[index].to_midi(value);
        }
    }

    /// From the UI, at the next block's first frame.
    pub(crate) fn send_midi(&mut self, midi: Midi) {
        // shortcut: past `UI_ROOM` in one block a message is dropped, a note off leaving its note
        // held; the UI sends a few a frame, so only an engine stalled for many frames gets there.
        if self.ui_midi.len() < self.ui_midi.capacity() {
            self.ui_midi.push(midi);
        }
    }

    pub(crate) fn set_midi(&mut self, channel: Option<u8>, armed: bool) {
        self.channel = channel;
        self.armed = armed;
    }

    /// MIDI input on the track's channel, or on any while All is armed; after `fill`. Whether
    /// the track took it.
    pub(crate) fn take_midi(&mut self, frame: usize, midi: Midi) -> bool {
        let taken = (self.kind == Kind::Instrument)
            && match self.channel {
                Some(channel) => channel == midi.channel(),
                None => self.armed,
            };
        if taken {
            push(&mut self.events, frame, EventKind::Midi(midi));
        }
        taken
    }

    /// The playing pattern and the selection waiting for its bar start.
    pub(crate) fn patterns(&self) -> (u8, Option<u8>) {
        (self.pattern, self.selection)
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
        self.recorded.clear();
        let recording = transport.playing && transport.recording;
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
        for midi in self.ui_midi.drain(..) {
            push(&mut self.events, 0, EventKind::Midi(midi));
        }
        if transport.playing && cues.start {
            let bar = usize::from(transport.bar);
            if let Some(pattern) = self.patterns[..=bar].iter().rev().find_map(|&p| p) {
                self.pattern = pattern;
            }
            self.announce = true;
            if recording && (transport.sixteenth == 0) {
                self.record_pattern(transport.bar, false);
            }
        }
        if self.announce && self.uses_patterns {
            push(&mut self.events, 0, EventKind::Pattern(self.pattern));
        }
        self.announce = false;
        if transport.playing && cues.start {
            self.step(0, transport.bar, transport.sixteenth, recording);
        }
        for tick in ticks.iter().filter(|tick| tick.tick == 0) {
            if tick.sixteenth == 0 {
                self.bar_start(tick.frame, tick.bar, recording);
            }
            self.step(tick.frame, tick.bar, tick.sixteenth, recording);
        }
        if cues.start || cues.stop {
            self.sequences.restart(&mut self.events);
        }
        self.sequences.play(positions, timeline, &mut self.events);
        self.param_lanes.elapse(frames);
        self.strip_lanes.fill(cues, transport, ticks);
    }

    /// A learned CC's value for a parameter at `frame`, replacing its lane's later entries in
    /// the block; nothing while the mouse holds it. Whether it moved the parameter.
    pub(crate) fn move_param_by_midi(&mut self, frame: usize, index: u16, value: u8) -> bool {
        let i = usize::from(index);
        let Some(param) = self.params.get(i) else {
            return false;
        };
        if !self.param_lanes.touch_by_midi(i) {
            return false;
        }
        self.values[i] = value;
        self.events.retain(|event| {
            !matches!(event.kind, EventKind::Param { index: moved, .. } if (moved == index) && (event.frame > frame))
        });
        let value = param.from_midi(value);
        push(&mut self.events, frame, EventKind::Param { index, value });
        true
    }

    fn bar_start(&mut self, frame: usize, bar: u16, recording: bool) {
        let selection = self.selection.take();
        if let Some(pattern) = selection.or(self.patterns[usize::from(bar)]) {
            self.pattern = pattern;
        }
        if self.uses_patterns {
            push(&mut self.events, frame, EventKind::Pattern(self.pattern));
        }
        if recording {
            self.record_pattern(bar, selection.is_some());
        }
    }

    /// A selection goes into the score at its bar start, the playing pattern into an empty entry
    /// every 4 bars.
    fn record_pattern(&mut self, bar: u16, selected: bool) {
        if self.uses_patterns
            && (selected || (bar.is_multiple_of(4) && self.patterns[usize::from(bar)].is_none()))
        {
            self.record(Recorded::Pattern {
                node: self.id,
                bar,
                pattern: self.pattern,
            });
        }
    }

    /// The parameters' lane entries, then the step, so the step plays the new values; while
    /// recording, a held or MIDI-moved parameter's value, and at a bar start every value whose
    /// entry is empty.
    fn step(&mut self, frame: usize, bar: u16, sixteenth: u8, recording: bool) {
        for (index, value) in self.param_lanes.entries(frame, bar, sixteenth) {
            self.values[index] = value;
            let value = self.params[index].from_midi(value);
            let index = index as u16;
            push(&mut self.events, frame, EventKind::Param { index, value });
        }
        if recording {
            self.record_params(frame, bar, sixteenth);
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

    fn record_params(&mut self, frame: usize, bar: u16, sixteenth: u8) {
        for index in 0..self.params.len() {
            let empty_bar_start =
                (sixteenth == 0) && self.param_lanes.entry(index, bar, 0).is_none();
            if self.params[index].automated
                && (self.param_lanes.records(index, frame) || empty_bar_start)
            {
                self.record(Recorded::Lane {
                    strip: StripId::Node(self.id),
                    control: Control::Param(index as u16),
                    bar,
                    sixteenth,
                    value: self.values[index],
                });
            }
        }
    }

    fn record(&mut self, recorded: Recorded) {
        debug_assert!(
            self.recorded.len() < self.recorded.capacity(),
            "a block's recording fits the track's buffer",
        );
        self.recorded.push(recorded);
    }
}

fn push(events: &mut Vec<Event>, frame: usize, kind: EventKind) {
    debug_assert!(
        events.len() < events.capacity(),
        "a block's events fit the track's buffer",
    );
    events.push(Event { frame, kind });
}
