use crate::transport::{BARS, Timeline};
use cleo_module::{Event, EventKind, Midi};

/// Events a block plays from a track's sequences; the rest wait for the next block.
pub(crate) const ROOM: usize = 1024;
/// One held note a channel and key.
const MAX_HELD: usize = 16 * 128;

/// A MIDI sequence over whole bars. Its ticks count every bar as four quarters, whatever the
/// bar's length: a bar of `n` sixteenths plays only its first `n` sixteenths' ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    first_bar: u16,
    bars: u16,
    resolution: u16,
    events: Box<[SeqEvent]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeqEvent {
    /// From the sequence's first bar, `resolution` ticks a quarter.
    pub tick: u32,
    pub kind: SeqKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeqKind {
    /// Ends `length` ticks after it starts.
    Note {
        channel: u8,
        key: u8,
        velocity: u8,
        length: u32,
    },
    Midi(Midi),
}

impl Sequence {
    /// `resolution` in ticks a quarter; the events in any order.
    pub fn new(first_bar: u16, bars: u16, resolution: u16, mut events: Vec<SeqEvent>) -> Self {
        events.sort_by_key(|event| event.tick);
        Self {
            first_bar,
            bars,
            resolution: resolution.max(1),
            events: events.into_boxed_slice(),
        }
    }

    pub fn first_bar(&self) -> u16 {
        self.first_bar
    }

    pub fn bars(&self) -> u16 {
        self.bars
    }

    /// In ticks a quarter.
    pub fn resolution(&self) -> u16 {
        self.resolution
    }

    /// By tick.
    pub fn events(&self) -> &[SeqEvent] {
        &self.events
    }

    /// Keeps the events sorted; after those of its tick.
    pub fn insert(&mut self, event: SeqEvent) {
        let at = self.events.partition_point(|held| held.tick <= event.tick);
        let mut events = std::mem::take(&mut self.events).into_vec();
        events.insert(at, event);
        self.events = events.into_boxed_slice();
    }

    /// In bars from the song's start.
    fn position(&self, tick: u32) -> f64 {
        f64::from(self.first_bar) + f64::from(tick) / (4.0 * f64::from(self.resolution))
    }

    fn holds(&self, tick: u32) -> bool {
        tick < u32::from(self.bars) * 4 * u32::from(self.resolution)
    }
}

#[derive(Clone, Copy, Debug)]
struct Held {
    channel: u8,
    key: u8,
    /// In bars from the song's start.
    off: f64,
}

/// A track's sequences and the notes they hold.
pub(crate) struct Sequences {
    pub(crate) list: Box<[Sequence]>,
    /// Per bar the sequence that covers it.
    slots: Box<[Option<usize>; BARS]>,
    current: Option<usize>,
    /// The current sequence's events before it are played.
    next: usize,
    /// The position of the frame played last; `None` after a start or a jump.
    last: Option<f64>,
    held: Vec<Held>,
}

impl Sequences {
    pub(crate) fn new() -> Self {
        Self {
            list: Box::new([]),
            slots: Box::new([None; BARS]),
            current: None,
            next: 0,
            last: None,
            held: Vec::with_capacity(MAX_HELD),
        }
    }

    /// Returns the sequences replaced; what was played stays played.
    pub(crate) fn replace(&mut self, list: Box<[Sequence]>) -> Box<[Sequence]> {
        let old = std::mem::replace(&mut self.list, list);
        self.slots.fill(None);
        for (i, sequence) in self.list.iter().enumerate() {
            let first = usize::from(sequence.first_bar).min(BARS);
            let end = (first + usize::from(sequence.bars)).min(BARS);
            self.slots[first..end].fill(Some(i));
        }
        self.current = None;
        old
    }

    pub(crate) fn covers(&self, bar: u16) -> bool {
        self.slots[usize::from(bar)].is_some()
    }

    /// Play, stop or a locate: the held notes end at frame 0.
    pub(crate) fn restart(&mut self, events: &mut Vec<Event>) {
        self.end_held(0, events);
        self.last = None;
        self.current = None;
    }

    /// The events of a block whose frames play `positions`.
    pub(crate) fn play(&mut self, positions: &[f64], timeline: &Timeline, events: &mut Vec<Event>) {
        if self.list.is_empty() && self.held.is_empty() {
            self.last = positions.last().copied().or(self.last);
            return;
        }
        for (frame, &position) in positions.iter().enumerate() {
            if self.last.is_some_and(|last| position < last) {
                self.end_held(frame, events);
                self.last = None;
                self.current = None;
            }
            self.release_due(frame, position, events);
            let slot = self.slots[(position as usize).min(BARS - 1)];
            if slot != self.current {
                self.current = slot;
                self.next = slot.map_or(0, |i| {
                    let sequence = &self.list[i];
                    sequence.events.partition_point(|event| {
                        let at = sequence.position(event.tick);
                        self.last.map_or(at < position, |last| at <= last)
                    })
                });
            }
            self.play_due(frame, position, timeline, events);
            self.last = Some(position);
        }
    }

    fn play_due(
        &mut self,
        frame: usize,
        position: f64,
        timeline: &Timeline,
        events: &mut Vec<Event>,
    ) {
        let Some(sequence) = self.current.map(|i| &self.list[i]) else {
            return;
        };
        while let Some(event) = sequence.events.get(self.next) {
            let at = sequence.position(event.tick);
            if at > position {
                return;
            }
            let bar = at as usize;
            let sixteenth = ((at - bar as f64) * 16.0) as u8;
            let playable = sequence.holds(event.tick)
                && (bar < BARS)
                && (sixteenth < timeline.bar_length(bar));
            match event.kind {
                _ if !playable => {}
                SeqKind::Midi(midi) => {
                    if !room(events, 1) {
                        return;
                    }
                    push(events, frame, midi);
                }
                SeqKind::Note {
                    channel,
                    key,
                    velocity,
                    length,
                } => {
                    if !room(events, 2) {
                        return;
                    }
                    if let Some(i) = self
                        .held
                        .iter()
                        .position(|held| (held.channel == channel) && (held.key == key))
                    {
                        self.held.swap_remove(i);
                        push(events, frame, note_off(channel, key));
                    }
                    push(
                        events,
                        frame,
                        Midi::NoteOn {
                            channel,
                            key,
                            velocity,
                        },
                    );
                    self.held.push(Held {
                        channel,
                        key,
                        off: sequence.position(event.tick.saturating_add(length)),
                    });
                }
            }
            self.next += 1;
        }
    }

    fn release_due(&mut self, frame: usize, position: f64, events: &mut Vec<Event>) {
        let mut i = 0;
        while (i < self.held.len()) && room(events, 1) {
            let held = self.held[i];
            if held.off <= position {
                self.held.swap_remove(i);
                push(events, frame, note_off(held.channel, held.key));
            } else {
                i += 1;
            }
        }
    }

    /// What does not fit ends as soon as there is room.
    fn end_held(&mut self, frame: usize, events: &mut Vec<Event>) {
        while room(events, 1) {
            let Some(held) = self.held.pop() else {
                return;
            };
            push(events, frame, note_off(held.channel, held.key));
        }
        for held in &mut self.held {
            held.off = f64::NEG_INFINITY;
        }
    }
}

fn note_off(channel: u8, key: u8) -> Midi {
    Midi::NoteOff {
        channel,
        key,
        velocity: 0,
    }
}

fn room(events: &Vec<Event>, needed: usize) -> bool {
    events.capacity() - events.len() >= needed
}

fn push(events: &mut Vec<Event>, frame: usize, midi: Midi) {
    events.push(Event {
        frame,
        kind: EventKind::Midi(midi),
    });
}
