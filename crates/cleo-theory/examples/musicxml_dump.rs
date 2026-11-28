//! Writes `MusicXML` files for `tools/oracle.py musicxml-check <directory>`: every string of
//! `tests/data/tiny.txt` that lies on the sixteenth grid as `<line>.musicxml`, the lines of
//! `tests/data/musicxml/voices.txt` merged into one part as `voices.musicxml`, and, when
//! `tools/corpus_midi.py export` has written it, `bach/bwv227.7` with soprano and alto in one
//! part and tenor and bass in the other as `chorale.musicxml`. The key is `key::find`'s best.

use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use cleo_theory::musicxml::{self, MusicXmlError, Part, Score};
use cleo_theory::{Key, Note, PitchClass, TICKS_PER_QUARTER, key, tiny};
use midly::{MidiMessage, Smf, Timing, TrackEventKind};

fn main() -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: musicxml_dump <directory>")?,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data = root.join("tests/data");
    let strings = std::fs::read_to_string(data.join("tiny.txt"))?;
    for (index, string) in strings.lines().enumerate() {
        match musicxml::write(&score(vec![tiny::parse(string)?])) {
            Ok(xml) => std::fs::write(directory.join(format!("{index}.musicxml")), xml)?,
            Err(MusicXmlError::OffGrid { .. }) => {}
            Err(error) => return Err(format!("tiny.txt line {index}: {error}").into()),
        }
    }
    let voices = std::fs::read_to_string(data.join("musicxml/voices.txt"))?
        .lines()
        .map(tiny::parse)
        .collect::<Result<Vec<_>, _>>()?
        .concat();
    let xml = musicxml::write(&score(vec![voices]))?;
    std::fs::write(directory.join("voices.musicxml"), xml)?;
    if let Ok(bytes) = std::fs::read(root.join("content/out/bach_bwv227.7.mid")) {
        let mut upper = midi_parts(&bytes)?;
        let lower = upper.split_off(2);
        let xml = musicxml::write(&score(vec![upper.concat(), lower.concat()]))?;
        std::fs::write(directory.join("chorale.musicxml"), xml)?;
    }
    Ok(())
}

fn score(parts: Vec<Vec<Note>>) -> Score {
    let key = key::find(&parts.concat()).first().map_or(
        Key {
            tonic: PitchClass::of_midi_key(0),
            minor: false,
        },
        |best| best.key,
    );
    Score {
        title: "musicxml_dump".to_owned(),
        parts: parts
            .into_iter()
            .map(|notes| Part {
                name: "part".to_owned(),
                notes,
            })
            .collect(),
        bar_sixteenths: vec![16],
        tempo: 120,
        key,
    }
}

/// The notes of every track that has any, in ticks of 480 per quarter note.
fn midi_parts(bytes: &[u8]) -> Result<Vec<Vec<Note>>, Box<dyn Error>> {
    let smf = Smf::parse(bytes)?;
    let Timing::Metrical(per_quarter) = smf.header.timing else {
        return Err("timecode timing".into());
    };
    let per_quarter = u64::from(per_quarter.as_int());
    let ticks = |time: u64| -> Result<u32, Box<dyn Error>> {
        if !(time * u64::from(TICKS_PER_QUARTER)).is_multiple_of(per_quarter) {
            return Err(format!("tick {time} is not a whole number of ticks at 480").into());
        }
        Ok(u32::try_from(
            time * u64::from(TICKS_PER_QUARTER) / per_quarter,
        )?)
    };
    let mut parts = Vec::new();
    for track in &smf.tracks {
        let mut time = 0;
        let mut sounding = HashMap::new();
        let mut notes = Vec::new();
        for event in track {
            time += u64::from(event.delta.as_int());
            let TrackEventKind::Midi { channel, message } = event.kind else {
                continue;
            };
            let (key, velocity) = match message {
                MidiMessage::NoteOn { key, vel } => (key.as_int(), vel.as_int()),
                MidiMessage::NoteOff { key, .. } => (key.as_int(), 0),
                _ => continue,
            };
            if velocity > 0 {
                sounding.insert((channel, key), (time, velocity));
            } else if let Some((start, velocity)) = sounding.remove(&(channel, key)) {
                notes.push(Note {
                    start: ticks(start)?,
                    length: ticks(time - start)?,
                    key,
                    velocity,
                });
            }
        }
        if !notes.is_empty() {
            parts.push(notes);
        }
    }
    Ok(parts)
}
