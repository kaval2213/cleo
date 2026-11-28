//! `MusicXML` export of the song's MIDI sequences, on the song worker.

use crate::{Error, Rendered, Song, write_file};
use cleo_engine::SeqKind;
use cleo_theory::musicxml::{MusicXmlError, Part, Score};
use cleo_theory::{Key, Note, PitchClass, TICKS_PER_QUARTER};
use std::io::Write;
use std::path::PathBuf;

const SIXTEENTH: u64 = TICKS_PER_QUARTER as u64 / 4;
/// A sequence counts every bar as four quarters, whatever the bar's length.
const BAR_QUARTERS: u32 = 4;
const BAR: u64 = BAR_QUARTERS as u64 * TICKS_PER_QUARTER as u64;

#[derive(Debug)]
pub struct MusicXmlJob {
    pub(crate) path: PathBuf,
    pub(crate) score: Score,
    pub(crate) moved: usize,
}

/// The song's notes as a score on the sixteenth grid, and the number of notes that moved onto it.
pub(crate) fn job(song: &Song, path: PathBuf) -> MusicXmlJob {
    let mut moved = 0;
    let mut parts = Vec::new();
    for track in &song.tracks {
        let mut notes = Vec::new();
        for sequence in &track.sequences {
            let resolution = u64::from(sequence.resolution());
            let first = u64::from(sequence.first_bar()) * BAR;
            // Rounded to the nearest sixteenth, half up.
            let sixteenths = |tick: u64| (4 * tick + resolution / 2) / resolution;
            for event in sequence.events() {
                let SeqKind::Note {
                    key,
                    velocity,
                    length,
                    ..
                } = event.kind
                else {
                    continue;
                };
                let (start, end) = (
                    u64::from(event.tick),
                    u64::from(event.tick) + u64::from(length),
                );
                let grid_start = sixteenths(start);
                let grid_end = sixteenths(end).max(grid_start + 1);
                if ((grid_start * resolution) != (4 * start))
                    || ((grid_end * resolution) != (4 * end))
                {
                    moved += 1;
                }
                let ticks = |ticks: u64| u32::try_from(ticks).unwrap_or(u32::MAX);
                notes.push(Note {
                    start: ticks(first + (grid_start * SIXTEENTH)),
                    length: ticks((grid_end - grid_start) * SIXTEENTH),
                    key,
                    velocity,
                });
            }
        }
        if !notes.is_empty() {
            parts.push(Part {
                name: track.name.clone(),
                notes,
            });
        }
    }
    let beatrice = &song.beatrice;
    let step = beatrice.patterns[usize::from(beatrice.score[0].unwrap_or(0))][0];
    MusicXmlJob {
        path,
        score: Score {
            title: song.info.name.clone(),
            parts,
            bar_quarters: BAR_QUARTERS,
            tempo: song.transport.timeline.tempo_at(0),
            key: Key {
                tonic: PitchClass::of_midi_key(step.key),
                minor: step.minor,
            },
        },
        moved,
    }
}

/// A name without an extension gets `.musicxml`; nothing is written when the score fails.
pub(crate) fn write(job: MusicXmlJob) -> Result<Option<Rendered>, Error> {
    let MusicXmlJob {
        mut path,
        score,
        moved,
    } = job;
    let text = cleo_theory::musicxml::write(&score).map_err(|error| {
        let at = |part: usize, note: Note| {
            (
                score.parts[part].name.clone(),
                u16::try_from(u64::from(note.start) / BAR).unwrap_or(u16::MAX),
                note.key,
            )
        };
        match error {
            MusicXmlError::NoParts => Error::NoNotes,
            MusicXmlError::TooManyVoices { part, note } => {
                let (track, bar, key) = at(part, note);
                Error::FifthVoice { track, bar, key }
            }
            MusicXmlError::KeyBelowOctaveZero { part, note } => {
                let (track, bar, key) = at(part, note);
                Error::BelowC0 { track, bar, key }
            }
            MusicXmlError::EmptyBar | MusicXmlError::OffGrid { .. } => {
                unreachable!("four quarters a bar, every note on the grid and at least a sixteenth")
            }
        }
    })?;
    if path.extension().is_none() {
        path.set_extension("musicxml");
    }
    write_file(&path, |file| file.write_all(text.as_bytes()))?;
    Ok(Some(Rendered::MusicXml { path, moved }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::TempDir;
    use cleo_engine::{SeqEvent, Sequence};
    use cleo_modules::ModuleState;
    use std::fs;
    use std::path::Path;

    const RESOLUTION: u16 = 96;

    fn sequence(first_bar: u16, notes: &[(u32, u32, u8)]) -> Sequence {
        let events = (notes.iter())
            .map(|&(tick, length, key)| SeqEvent {
                tick,
                kind: SeqKind::Note {
                    channel: 0,
                    key,
                    velocity: 100,
                    length,
                },
            })
            .collect();
        Sequence::new(first_bar, 4, RESOLUTION, events)
    }

    fn song(sequences: Vec<Sequence>) -> Song {
        let mut song = Song::new(96);
        song.info.name = "Voices".into();
        song.add(ModuleState::new("probe").unwrap(), "Empty");
        let uid = song.add(ModuleState::new("probe").unwrap(), "Piano");
        song.track_mut(uid).sequences = sequences;
        song.beatrice.patterns[3][0].key = 5;
        song.beatrice.score[0] = Some(3);
        song
    }

    fn export(song: &Song, path: &Path) -> Result<Option<Rendered>, Error> {
        write(job(song, path.to_owned()))
    }

    /// `voices.txt`'s four voices, at the sequence's resolution.
    fn voices() -> Vec<(u32, u32, u8)> {
        let text = include_str!("../../cleo-theory/tests/data/musicxml/voices.txt");
        let scale = TICKS_PER_QUARTER / u32::from(RESOLUTION);
        (text.lines())
            .flat_map(|line| cleo_theory::tiny::parse(line).unwrap())
            .map(|note| (note.start / scale, note.length / scale, note.key))
            .collect()
    }

    #[test]
    fn four_voices_export_to_the_fixture() {
        let dir = TempDir::new();
        let song = song(vec![sequence(1, &voices())]);
        let Ok(Some(Rendered::MusicXml { path, moved })) = export(&song, &dir.0.join("voices"))
        else {
            panic!("the score is written");
        };
        assert_eq!(moved, 0);
        assert_eq!(path, dir.0.join("voices.musicxml"));
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            include_str!("../tests/data/voices.musicxml"),
        );
    }

    #[test]
    fn off_grid_notes_move_to_the_nearest_sixteenth_and_are_counted() {
        let sixteenth = u32::from(RESOLUTION) / 4;
        let on_grid = (0, 4 * sixteenth, 60);
        let late_start = (sixteenth + 1, sixteenth, 62);
        let too_short = (8 * sixteenth, 2, 64);
        let job = job(
            &song(vec![sequence(0, &[on_grid, late_start, too_short])]),
            PathBuf::new(),
        );
        assert_eq!(job.moved, 2);
        let notes: Vec<_> = (job.score.parts[0].notes.iter())
            .map(|note| (note.start, note.length))
            .collect();
        assert_eq!(notes, [(0, 480), (120, 120), (960, 120)]);
        assert_eq!(job.score.tempo, 96);
        assert_eq!(
            job.score.key.tonic,
            PitchClass::of_midi_key(5),
            "bar 0's pattern"
        );
    }

    #[test]
    fn a_fifth_voice_names_its_note_and_writes_nothing() {
        let dir = TempDir::new();
        let quarter = u32::from(RESOLUTION);
        let chord: Vec<_> = (0..5)
            .map(|voice| (voice * quarter / 4, 4 * quarter, 60 + voice as u8))
            .collect();
        let error = export(&song(vec![sequence(2, &chord)]), &dir.0.join("song")).unwrap_err();
        assert!(
            matches!(&error, Error::FifthVoice { track, bar: 2, key: 64 } if track == "Piano"),
            "{error:?}"
        );
        assert_eq!(
            dir.entries(),
            [] as [std::ffi::OsString; 0],
            "nothing written"
        );
        assert!(matches!(
            export(&Song::new(120), &dir.0.join("song")),
            Err(Error::NoNotes)
        ));
    }
}
