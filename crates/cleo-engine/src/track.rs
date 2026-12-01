use crate::lanes::{Control, Lanes, PARAM_TOUCH_S, StripLanes};
use crate::midi;
use crate::record::{HeldInput, Recorded};
use crate::remote::{NodeId, StripId};
use crate::sequence::{self, Sequences};
use crate::transport::{BARS, Playhead};
use cleo_module::{Chord, Event, EventKind, Kind, Midi, ModuleType, ParamDesc, Transport};

/// The UI's channel messages a track takes in a block.
pub(crate) const UI_ROOM: usize = 64;

/// Per bar the pattern that starts there; `None` continues the one before.
pub type PatternScore = [Option<u8>; BARS];
/// Per bar whether the track is silent.
pub type MuteScore = [bool; BARS];
/// Per pattern the parameter values it recalls as it starts, by index; empty recalls none.
pub type PatternPresets = [Box<[(u16, f32)]>; 64];

/// What happened to the transport since the last block, for every track alike.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cues {
    pub(crate) play: bool,
    pub(crate) stop: bool,
    /// Play or a locate: the first sixteenth plays from frame 0, though no tick crossed into it.
    pub(crate) start: bool,
}

/// A pattern score and the selection, by the rules every pattern player shares: a module's
/// track and Beatrice.
pub(crate) struct Patterns {
    pub(crate) score: Box<PatternScore>,
    pattern: u8,
    /// The bar the playing pattern started at: its score entry or its selection's bar start.
    entry: u16,
    /// Chosen while playing, plays from the next bar start.
    selection: Option<u8>,
    /// Chosen while stopped, or a start: announced in the next block.
    announce: bool,
}

impl Patterns {
    pub(crate) fn new() -> Self {
        Self {
            score: Box::new([None; BARS]),
            pattern: 0,
            entry: 0,
            selection: None,
            announce: false,
        }
    }

    pub(crate) fn playing(&self) -> u8 {
        self.pattern
    }

    /// The playing pattern's event at `bar`.
    pub(crate) fn event(&self, bar: u16) -> EventKind {
        EventKind::Pattern {
            index: self.pattern,
            since: bar.saturating_sub(self.entry),
        }
    }

    /// The playing pattern and the selection waiting for its bar start.
    pub(crate) fn state(&self) -> (u8, Option<u8>) {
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

    /// Play or a locate at `bar`: the score's last entry at or before it plays.
    pub(crate) fn start(&mut self, bar: u16) {
        let last_entry = (self.score[..=usize::from(bar)].iter().enumerate().rev())
            .find_map(|(entry, &pattern)| Some((pattern?, entry as u16)));
        (self.pattern, self.entry) = last_entry.unwrap_or((self.pattern, bar));
        self.announce = true;
    }

    /// The selection plays from `bar`, else the bar's entry; whether it was a selection.
    pub(crate) fn bar_start(&mut self, bar: u16) -> bool {
        let selection = self.selection.take();
        if let Some(pattern) = selection.or(self.score[usize::from(bar)]) {
            self.pattern = pattern;
            self.entry = bar;
        }
        selection.is_some()
    }

    /// Whether recording writes the playing pattern at a start of `bar`: a selection at its bar
    /// start, the playing pattern into an empty entry every 4 bars.
    pub(crate) fn records(&self, bar: u16, selected: bool) -> bool {
        selected || (bar.is_multiple_of(4) && self.score[usize::from(bar)].is_none())
    }

    /// Whether the playing pattern started at `bar`.
    pub(crate) fn started(&self, bar: u16) -> bool {
        self.entry == bar
    }

    pub(crate) fn take_announce(&mut self) -> bool {
        std::mem::take(&mut self.announce)
    }
}

/// Whether Beatrice's chords reach the module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Following {
    /// Its type cannot follow.
    Cannot,
    Off,
    On,
    /// Turned off since the last block: C major goes at the next block's first frame.
    Ending,
}

/// A node's scores, lanes and sequences, and the events and strip changes they make each block.
pub(crate) struct Track {
    id: NodeId,
    uses_patterns: bool,
    following: Following,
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
    pub(crate) patterns: Patterns,
    pub(crate) presets: Box<PatternPresets>,
    pub(crate) mutes: Box<MuteScore>,
    pub(crate) sequences: Sequences,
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
            following: if module_type.follows {
                Following::Off
            } else {
                Following::Cannot
            },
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
            patterns: Patterns::new(),
            presets: Box::new(std::array::from_fn(|_| Box::default())),
            mutes: Box::new([false; BARS]),
            sequences: Sequences::new(),
            // Per sixteenth a pattern with its recalled values, a chord, a step and the
            // parameters' lane entries, the first sixteenth's, play, stop and Follow off's chord,
            // the UI's values and messages; then the sequences' events and the MIDI input.
            events: Vec::with_capacity(
                (3 + 2 * params.len()) * (max_ticks + 1)
                    + 3
                    + params.len()
                    + UI_ROOM
                    + sequence::ROOM
                    + midi::ROOM,
            ),
            held_input: HeldInput::default(),
            // Per sixteenth a pattern, its recall and the parameters.
            recorded: Vec::with_capacity((2 + params.len()) * (max_ticks + 1)),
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

    /// Ignored for a type that cannot follow.
    pub(crate) fn follow(&mut self, on: bool) {
        self.following = match (self.following, on) {
            (Following::Cannot, _) => Following::Cannot,
            (_, true) => Following::On,
            (Following::On, false) => Following::Ending,
            (off, false) => off,
        };
    }

    pub(crate) fn muted(&self, transport: &Transport) -> bool {
        transport.playing && self.mutes[usize::from(transport.bar)]
    }

    /// The block's events and strip changes: `transport` is at its first frame, the playhead's
    /// ticks start within it and its `frames` play the playhead's positions while playing;
    /// Beatrice's `chords` are at steps.
    pub(crate) fn fill(
        &mut self,
        cues: Cues,
        transport: &Transport,
        playhead: &Playhead,
        chords: &[(usize, Chord)],
        frames: usize,
    ) {
        let ticks = playhead.ticks();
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
        if self.following == Following::Ending {
            push(&mut self.events, 0, EventKind::Chord(Chord::default()));
            self.following = Following::Off;
        }
        if transport.playing && cues.start {
            self.patterns.start(transport.bar);
            if recording && (transport.sixteenth == 0) {
                self.record_pattern(transport.bar, false);
            }
        }
        if self.patterns.take_announce() && self.uses_patterns {
            self.recall(0);
            push(&mut self.events, 0, self.patterns.event(transport.bar));
        }
        let mut next_chord = 0;
        if transport.playing && cues.start {
            self.take_chords(chords, &mut next_chord, 0);
            self.step(0, transport.bar, transport.sixteenth, recording);
        }
        for tick in ticks.iter().filter(|tick| tick.tick == 0) {
            if tick.sixteenth == 0 {
                self.bar_start(tick.frame, tick.bar, recording);
            }
            self.take_chords(chords, &mut next_chord, tick.frame);
            self.step(tick.frame, tick.bar, tick.sixteenth, recording);
        }
        if cues.start || cues.stop {
            self.sequences.restart(&mut self.events);
        }
        self.sequences
            .play(playhead.positions(), playhead.timeline(), &mut self.events);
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
        let selected = self.patterns.bar_start(bar);
        if self.uses_patterns {
            if self.patterns.started(bar) {
                self.recall(frame);
            }
            push(&mut self.events, frame, self.patterns.event(bar));
        }
        if recording {
            self.record_pattern(bar, selected);
        }
    }

    /// The playing pattern's linked values at `frame`, before its pattern event.
    fn recall(&mut self, frame: usize) {
        let pattern = self.patterns.playing();
        let values = &self.presets[usize::from(pattern)];
        if values.is_empty() {
            return;
        }
        for &(index, value) in values {
            let i = usize::from(index);
            self.values[i] = self.params[i].to_midi(value);
            push(&mut self.events, frame, EventKind::Param { index, value });
        }
        self.record(Recorded::Recalled {
            node: self.id,
            pattern,
        });
    }

    fn record_pattern(&mut self, bar: u16, selected: bool) {
        if self.uses_patterns && self.patterns.records(bar, selected) {
            self.record(Recorded::Pattern {
                node: self.id,
                bar,
                pattern: self.patterns.playing(),
            });
        }
    }

    /// Beatrice's chords up to `frame`, before its step, while following.
    fn take_chords(&mut self, chords: &[(usize, Chord)], next: &mut usize, frame: usize) {
        while let Some(&(at, chord)) = chords.get(*next)
            && (at <= frame)
        {
            if self.following == Following::On {
                push(&mut self.events, at, EventKind::Chord(chord));
            }
            *next += 1;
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
