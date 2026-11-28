use std::path::Path;

use cleo_module::Midi;
use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

use crate::{Error, Format};

/// A Standard MIDI File's tracks in file order, every `MTrk` chunk one track, whatever the
/// header's format and count.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiFile {
    /// The resolution of every tick in the file.
    pub ticks_per_quarter: u16,
    pub tracks: Vec<MidiTrack>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiTrack {
    /// The first track name event's text.
    pub name: Option<String>,
    /// Each instrument name event's text and the index in `messages` of the message after it.
    pub instruments: Vec<(usize, String)>,
    /// Microseconds a quarter.
    pub tempos: Vec<Timed<u32>>,
    /// A note on of velocity 0 is a note off of velocity 0.
    pub messages: Vec<Timed<Midi>>,
    /// The last event's tick, the end of track included.
    pub length: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timed<T> {
    /// From the track's start.
    pub tick: u32,
    pub value: T,
}

/// Reads a MIDI file. A file timed in SMPTE frames reads as quarters at 120 BPM with no tempo
/// events.
pub fn read_midi(path: &Path) -> Result<MidiFile, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let smf = Smf::parse(&bytes).map_err(|error| Error::Damaged {
        path: path.to_owned(),
        format: Format::Midi,
        reason: error.to_string(),
    })?;
    let (ticks_per_quarter, tick_scale) = match smf.header.timing {
        Timing::Metrical(ticks) => (ticks.as_int(), 1),
        Timing::Timecode(fps, ticks_per_frame) => {
            // shortcut: 29.97 drop-frame counts as 30 frames a second, 0.1% fast; upgrade to a
            // fractional resolution if drop-frame files ever need exact timing.
            let fps = u16::from(fps.as_f32().round() as u8);
            // A quarter at 120 BPM is half a second, so doubling every tick keeps it whole.
            (fps * u16::from(ticks_per_frame), 2)
        }
    };
    let metrical = tick_scale == 1;
    let tracks = smf
        .tracks
        .iter()
        .map(|events| {
            let mut track = MidiTrack::default();
            let mut tick = 0u32;
            for event in events {
                tick = tick.saturating_add(event.delta.as_int() * tick_scale);
                match event.kind {
                    TrackEventKind::Midi { channel, message } => track.messages.push(Timed {
                        tick,
                        value: midi(channel.as_int(), message),
                    }),
                    TrackEventKind::Meta(MetaMessage::TrackName(text)) => {
                        track.name.get_or_insert_with(|| text_of(text));
                    }
                    TrackEventKind::Meta(MetaMessage::InstrumentName(text)) => {
                        track
                            .instruments
                            .push((track.messages.len(), text_of(text)));
                    }
                    TrackEventKind::Meta(MetaMessage::Tempo(micros)) if metrical => {
                        track.tempos.push(Timed {
                            tick,
                            value: micros.as_int(),
                        });
                    }
                    _ => {}
                }
            }
            track.length = tick;
            track
        })
        .collect();
    Ok(MidiFile {
        ticks_per_quarter,
        tracks,
    })
}

/// UTF-8 when it is valid, else Latin-1; trailing NULs dropped.
fn text_of(bytes: &[u8]) -> String {
    let text = std::str::from_utf8(bytes).map_or_else(
        |_| bytes.iter().copied().map(char::from).collect(),
        str::to_owned,
    );
    text.trim_end_matches('\0').to_owned()
}

fn midi(channel: u8, message: MidiMessage) -> Midi {
    match message {
        MidiMessage::NoteOn { key, vel } if vel == 0 => Midi::NoteOff {
            channel,
            key: key.as_int(),
            velocity: 0,
        },
        MidiMessage::NoteOn { key, vel } => Midi::NoteOn {
            channel,
            key: key.as_int(),
            velocity: vel.as_int(),
        },
        MidiMessage::NoteOff { key, vel } => Midi::NoteOff {
            channel,
            key: key.as_int(),
            velocity: vel.as_int(),
        },
        MidiMessage::Aftertouch { key, vel } => Midi::KeyPressure {
            channel,
            key: key.as_int(),
            pressure: vel.as_int(),
        },
        MidiMessage::Controller { controller, value } => Midi::Control {
            channel,
            controller: controller.as_int(),
            value: value.as_int(),
        },
        MidiMessage::ProgramChange { program } => Midi::Program {
            channel,
            program: program.as_int(),
        },
        MidiMessage::ChannelAftertouch { vel } => Midi::ChannelPressure {
            channel,
            pressure: vel.as_int(),
        },
        MidiMessage::PitchBend { bend } => Midi::PitchBend {
            channel,
            value: bend.0.as_int(),
        },
    }
}
