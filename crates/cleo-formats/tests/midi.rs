use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use cleo_formats::{Error, Format, MidiFile, MidiTrack, Timed, read_midi};
use cleo_module::Midi;

/// Writes `bytes` to a file of its own in the temp folder, reads it and deletes it.
fn read(bytes: &[u8]) -> Result<MidiFile, Error> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cleo-formats-midi-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("file.mid");
    std::fs::write(&path, bytes).unwrap();
    let file = read_midi(&path);
    std::fs::remove_dir_all(&dir).unwrap();
    file
}

fn smf(declared_tracks: u16, division: [u8; 2], tracks: &[&[u8]]) -> Vec<u8> {
    let mut bytes = b"MThd\0\0\0\x06\0\x01".to_vec();
    bytes.extend_from_slice(&declared_tracks.to_be_bytes());
    bytes.extend_from_slice(&division);
    for events in tracks {
        bytes.extend_from_slice(b"MTrk");
        bytes.extend_from_slice(&u32::try_from(events.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(events);
    }
    bytes
}

const END_OF_TRACK: [u8; 4] = [0x00, 0xFF, 0x2F, 0x00];

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

fn midi(kind: u8, channel: u8, data: &[u8]) -> Midi {
    match (kind, data) {
        (0x80, &[key, velocity]) | (0x90, &[key, velocity @ 0]) => Midi::NoteOff {
            channel,
            key,
            velocity,
        },
        (0x90, &[key, velocity]) => Midi::NoteOn {
            channel,
            key,
            velocity,
        },
        (0xA0, &[key, pressure]) => Midi::KeyPressure {
            channel,
            key,
            pressure,
        },
        (0xB0, &[controller, value]) => Midi::Control {
            channel,
            controller,
            value,
        },
        (0xC0, &[program]) => Midi::Program { channel, program },
        (0xD0, &[pressure]) => Midi::ChannelPressure { channel, pressure },
        (0xE0, &[low, high]) => Midi::PitchBend {
            channel,
            value: u16::from(low) | (u16::from(high) << 7),
        },
        _ => panic!("unexpected channel message {kind:02x} {data:02x?}"),
    }
}

/// The file an event TSV describes: a `header` row with format and ticks a quarter, then a row
/// per event of track, tick, kind (status without its channel, `ff<type>`, `f0`, `f7`), channel
/// or `-`, data in hex.
fn from_tsv(path: &Path) -> MidiFile {
    let text = std::fs::read_to_string(path).unwrap();
    let mut rows = text
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>());
    let header = rows.next().unwrap();
    assert_eq!(header[0], "header", "{}", path.display());
    let mut file = MidiFile {
        ticks_per_quarter: header[2].parse().unwrap(),
        tracks: Vec::new(),
    };
    for row in rows {
        let index: usize = row[0].parse().unwrap();
        if file.tracks.len() <= index {
            file.tracks.resize_with(index + 1, MidiTrack::default);
        }
        let track = &mut file.tracks[index];
        let tick = row[1].parse().unwrap();
        track.length = tick;
        let data = unhex(row[4]);
        let text = || {
            String::from_utf8(data.clone())
                .unwrap()
                .trim_end_matches('\0')
                .to_owned()
        };
        match row[2] {
            "ff03" => {
                track.name.get_or_insert_with(text);
            }
            "ff04" => track.instruments.push((track.messages.len(), text())),
            "ff51" => track.tempos.push(Timed {
                tick,
                value: u32::from_be_bytes([0, data[0], data[1], data[2]]),
            }),
            kind if !kind.starts_with('f') => track.messages.push(Timed {
                tick,
                value: midi(
                    u8::from_str_radix(kind, 16).unwrap(),
                    row[3].parse().unwrap(),
                    &data,
                ),
            }),
            _ => {}
        }
    }
    file
}

#[test]
fn midi_fixtures_read_as_their_event_tsvs() {
    let directory =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../cleo-theory/tests/data/midi");
    let mut fixtures: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "mid"))
        .collect();
    fixtures.sort();
    assert_eq!(fixtures.len(), 12, "fixtures in {}", directory.display());
    for path in fixtures {
        assert_eq!(
            read_midi(&path).unwrap(),
            from_tsv(&path.with_extension("tsv")),
            "{}",
            path.display(),
        );
    }
}

#[test]
fn every_mtrk_chunk_is_a_track_past_the_header_count() {
    let file = read(&smf(1, [0x01, 0xE0], &[&END_OF_TRACK, &END_OF_TRACK])).unwrap();
    assert_eq!(file.tracks.len(), 2);
}

#[test]
fn smpte_time_reads_as_quarters_at_120_bpm() {
    // 25 frames a second of 40 ticks: 500 ticks are half a second, one quarter at 120 BPM.
    let events = [
        &[0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20][..],
        &[0x83, 0x74, 0x90, 60, 100][..],
        &END_OF_TRACK[..],
    ]
    .concat();
    let file = read(&smf(1, [0xE7, 40], &[&events])).unwrap();
    assert_eq!(file.ticks_per_quarter, 1000);
    assert_eq!(
        file.tracks[0],
        MidiTrack {
            messages: vec![Timed {
                tick: 1000,
                value: Midi::NoteOn {
                    channel: 0,
                    key: 60,
                    velocity: 100,
                },
            }],
            length: 1000,
            ..MidiTrack::default()
        },
    );
}

#[test]
fn refused_file_is_damaged_with_its_reason() {
    let error = read(b"MThd\0\0\0\x06\0").unwrap_err();
    let Error::Damaged {
        format: Format::Midi,
        reason,
        ..
    } = &error
    else {
        panic!("not a damaged MIDI file: {error:?}");
    };
    assert_ne!(reason, "");
    assert!(error.to_string().contains("file.mid"), "{error}");
}
