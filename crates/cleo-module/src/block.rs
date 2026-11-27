/// One call's worth of a module's work: its audio, the transport at its first frame, and its
/// events in the order they act.
pub struct Block<'a> {
    /// Empty for an instrument, two channels otherwise.
    pub inputs: &'a [&'a [f32]],
    pub outputs: [&'a mut [f32]; 2],
    pub transport: Transport,
    events: &'a [Event],
    /// One slot a parameter: a value the module set itself, for the panel and the lanes.
    pub changed_params: &'a mut [Option<f32>],
    pub indicators: &'a mut [f32],
}

impl<'a> Block<'a> {
    /// Sorts `events` by frame, keeping the arrival order within a frame: a note on and its
    /// note off in one frame start the note and then release it.
    pub fn new(
        inputs: &'a [&'a [f32]],
        outputs: [&'a mut [f32]; 2],
        transport: Transport,
        events: &'a mut [Event],
        changed_params: &'a mut [Option<f32>],
        indicators: &'a mut [f32],
    ) -> Self {
        let frames = outputs[0].len();
        assert!(
            (outputs[1].len() == frames) && inputs.iter().all(|input| input.len() == frames),
            "every channel of a block has its frame count",
        );
        sort_by_frame(events);
        Self {
            inputs,
            outputs,
            transport,
            events,
            changed_params,
            indicators,
        }
    }

    pub fn frames(&self) -> usize {
        self.outputs[0].len()
    }

    pub fn events(&self) -> &[Event] {
        self.events
    }
}

// The standard library's stable sort may allocate, which the audio thread must not.
// shortcut: insertion sort is quadratic in how far events lie out of order; the engine appends a
// few sorted sources, so it stays near linear. Merge the sources if a benchmark shows the sort.
fn sort_by_frame(events: &mut [Event]) {
    for i in 1..events.len() {
        let mut j = i;
        while (j > 0) && (events[j - 1].frame > events[j].frame) {
            events.swap(j - 1, j);
            j -= 1;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub tempo_bpm: f64,
    pub playing: bool,
    pub recording: bool,
    pub bar: u16,
    pub sixteenth: u8,
    pub tick: u8,
    /// Bars from the song's start, `sixteenths / 16 + ticks / 96`.
    pub position: f64,
    /// From capturing the input to playing the output of the same block.
    pub input_latency_frames: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// From the block's first frame.
    pub frame: usize,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    /// After the track's channel filter.
    Midi(Midi),
    Param {
        index: u16,
        value: f32,
    },
    Step {
        bar: u16,
        sixteenth: u8,
        /// The bar plays a MIDI sequence, not the pattern.
        sequence: bool,
    },
    /// The pattern that plays from this bar.
    Pattern(u8),
    Chord(Chord),
    Play,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Midi {
    NoteOff {
        channel: u8,
        key: u8,
        velocity: u8,
    },
    NoteOn {
        channel: u8,
        key: u8,
        velocity: u8,
    },
    KeyPressure {
        channel: u8,
        key: u8,
        pressure: u8,
    },
    Control {
        channel: u8,
        controller: u8,
        value: u8,
    },
    Program {
        channel: u8,
        program: u8,
    },
    ChannelPressure {
        channel: u8,
        pressure: u8,
    },
    /// 0–16383, 8192 the centre.
    PitchBend {
        channel: u8,
        value: u16,
    },
}

impl Midi {
    /// 0–15.
    pub fn channel(self) -> u8 {
        match self {
            Self::NoteOff { channel, .. }
            | Self::NoteOn { channel, .. }
            | Self::KeyPressure { channel, .. }
            | Self::Control { channel, .. }
            | Self::Program { channel, .. }
            | Self::ChannelPressure { channel, .. }
            | Self::PitchBend { channel, .. } => channel,
        }
    }
}

/// The chord a module that follows the chord sequencer transposes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// 0 is C, 11 is B.
    pub key: u8,
    pub minor: bool,
    pub octave: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(frame: usize, key: u8, on: bool) -> Event {
        let (channel, velocity) = (0, 100);
        let midi = if on {
            Midi::NoteOn {
                channel,
                key,
                velocity,
            }
        } else {
            Midi::NoteOff {
                channel,
                key,
                velocity,
            }
        };
        Event {
            frame,
            kind: EventKind::Midi(midi),
        }
    }

    #[test]
    fn events_sort_by_frame_then_arrival() {
        let mut events = [
            note(7, 60, true),
            note(3, 62, true),
            note(7, 60, false),
            note(0, 64, true),
            note(3, 62, false),
            note(3, 65, true),
        ];
        let expected = [
            events[3], events[1], events[4], events[5], events[0], events[2],
        ];
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        let block = Block::new(
            &[],
            [&mut left, &mut right],
            Transport::default(),
            &mut events,
            &mut [],
            &mut [],
        );
        assert_eq!(block.events(), expected);
        assert_eq!(block.frames(), 8);
    }
}
