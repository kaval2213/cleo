use std::fmt::Write;
use std::path::Path;

use midly::{Format, MidiMessage, SmfBytemap, Timing, TrackEventKind};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").expect("writing to a String");
        text
    })
}

fn after_varlen(bytes: &[u8]) -> &[u8] {
    let length_bytes = bytes.iter().take_while(|byte| **byte >= 0x80).count() + 1;
    &bytes[length_bytes..]
}

fn midi_fields(channel: u8, message: MidiMessage) -> [String; 3] {
    let (status, data): (u8, Vec<u8>) = match message {
        MidiMessage::NoteOff { key, vel } => (0x80, vec![key.as_int(), vel.as_int()]),
        MidiMessage::NoteOn { key, vel } => (0x90, vec![key.as_int(), vel.as_int()]),
        MidiMessage::Aftertouch { key, vel } => (0xa0, vec![key.as_int(), vel.as_int()]),
        MidiMessage::Controller { controller, value } => {
            (0xb0, vec![controller.as_int(), value.as_int()])
        }
        MidiMessage::ProgramChange { program } => (0xc0, vec![program.as_int()]),
        MidiMessage::ChannelAftertouch { vel } => (0xd0, vec![vel.as_int()]),
        MidiMessage::PitchBend { bend } => {
            let value = bend.0.as_int();
            let low = u8::try_from(value & 0x7f).expect("seven bits");
            let high = u8::try_from(value >> 7).expect("seven bits");
            (0xe0, vec![low, high])
        }
    };
    [format!("{status:02x}"), channel.to_string(), hex(&data)]
}

fn midly_rows(bytes: &[u8]) -> Vec<String> {
    let smf = SmfBytemap::parse(bytes).expect("midly parses the file");
    let format = match smf.header.format {
        Format::SingleTrack => 0,
        Format::Parallel => 1,
        Format::Sequential => 2,
    };
    let Timing::Metrical(ticks_per_quarter) = smf.header.timing else {
        panic!("the fixtures use metrical timing");
    };
    let mut rows = vec![format!("header\t{format}\t{ticks_per_quarter}")];
    for (index, track) in smf.tracks.iter().enumerate() {
        let mut tick = 0;
        for (raw, event) in track {
            tick += event.delta.as_int();
            let [kind, channel, data] = match event.kind {
                TrackEventKind::Midi { channel, message } => midi_fields(channel.as_int(), message),
                TrackEventKind::Meta(_) => {
                    [hex(&raw[..2]), "-".to_owned(), hex(after_varlen(&raw[2..]))]
                }
                TrackEventKind::SysEx(_) | TrackEventKind::Escape(_) => {
                    [hex(&raw[..1]), "-".to_owned(), hex(after_varlen(&raw[1..]))]
                }
            };
            rows.push(format!("{index}\t{tick}\t{kind}\t{channel}\t{data}"));
        }
    }
    rows
}

#[test]
fn midly_reads_every_fixture_as_music21() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/midi");
    let mut fixtures: Vec<_> = std::fs::read_dir(&directory)
        .expect("tests/data/midi")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "mid"))
        .collect();
    fixtures.sort();
    assert!(
        !fixtures.is_empty(),
        "no MIDI fixtures in {}",
        directory.display()
    );
    for path in fixtures {
        let bytes = std::fs::read(&path).expect("fixture bytes");
        let expected = std::fs::read_to_string(path.with_extension("tsv")).expect("fixture TSV");
        let expected: Vec<&str> = expected.lines().collect();
        assert_eq!(midly_rows(&bytes), expected, "{}", path.display());
    }
}
