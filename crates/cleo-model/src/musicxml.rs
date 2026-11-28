//! `MusicXML` export of the song's MIDI sequences, on the song worker.

use crate::{Error, Rendered, Song, write_file};
use cleo_engine::{BARS, SeqKind};
use cleo_theory::musicxml::{MusicXmlError, Part, Score};
use cleo_theory::{Key, Note, PitchClass, TICKS_PER_QUARTER};
use std::io::Write;
use std::path::PathBuf;

const SIXTEENTH: u64 = TICKS_PER_QUARTER as u64 / 4;

#[derive(Debug)]
pub struct MusicXmlJob {
    pub(crate) path: PathBuf,
    pub(crate) score: Score,
    pub(crate) moved: usize,
}

/// Every bar line from 0 to the end of bar 400, in ticks.
fn bar_lines(bar_sixteenths: &[u32]) -> Vec<u64> {
    let mut lines = vec![0];
    for &sixteenths in bar_sixteenths {
        lines.push(lines[lines.len() - 1] + u64::from(sixteenths) * SIXTEENTH);
    }
    lines
}

/// The song's notes as a score on the sixteenth grid in the timeline's bars, and the number of
/// notes that moved onto it. A sequence counts every bar as 16 sixteenths: a note starting in a
/// bar's unplayed rest is left out, and one ending there ends at the bar's end, as they play.
pub(crate) fn job(song: &Song, path: PathBuf) -> MusicXmlJob {
    let timeline = &song.transport.timeline;
    let bar_sixteenths: Vec<u32> = (0..BARS)
        .map(|bar| u32::from(timeline.bar_length(bar)))
        .collect();
    let lines = bar_lines(&bar_sixteenths);
    // From 4/4 sixteenths of the song to ticks in its bars.
    let place = |sixteenth: u64| {
        let bar = usize::try_from(sixteenth / 16).unwrap_or(BARS).min(BARS);
        let rest = (sixteenth % 16).min(u64::from(bar_sixteenths.get(bar).copied().unwrap_or(0)));
        lines[bar] + rest * SIXTEENTH
    };
    let mut moved = 0;
    let mut parts = Vec::new();
    for track in &song.tracks {
        let mut notes = Vec::new();
        for sequence in &track.sequences {
            let resolution = u64::from(sequence.resolution());
            let first = 16 * u64::from(sequence.first_bar());
            let held = u64::from(sequence.bars()) * 4 * resolution;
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
                let played = first + 4 * start / resolution;
                if (start >= held)
                    || (played >= 16 * BARS as u64)
                    || ((played % 16) >= u64::from(timeline.bar_length((played / 16) as usize)))
                {
                    continue;
                }
                let grid_start = sixteenths(start);
                let grid_end = sixteenths(end).max(grid_start + 1);
                if ((grid_start * resolution) != (4 * start))
                    || ((grid_end * resolution) != (4 * end))
                {
                    moved += 1;
                }
                let ticks = |ticks: u64| u32::try_from(ticks).unwrap_or(u32::MAX);
                let note_start = place(first + grid_start);
                let note_end = place(first + grid_end).max(note_start + SIXTEENTH);
                notes.push(Note {
                    start: ticks(note_start),
                    length: ticks(note_end - note_start),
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
            bar_sixteenths,
            tempo: timeline.tempo_at(0),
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
        let lines = bar_lines(&score.bar_sixteenths);
        let at = |part: usize, note: Note| {
            let bar = lines.partition_point(|&line| line <= u64::from(note.start)) - 1;
            (
                score.parts[part].name.clone(),
                u16::try_from(bar).unwrap_or(u16::MAX),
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
                unreachable!(
                    "bars of the timeline, every note on the grid and at least a sixteenth"
                )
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
    fn notes_take_the_timeline_bars_and_leave_their_unplayed_rest() {
        let sixteenth = u32::from(RESOLUTION) / 4;
        let into_the_rest = (0, 16 * sixteenth, 60);
        let in_the_rest = (13 * sixteenth, sixteenth, 62);
        let next_bar = (16 * sixteenth, 4 * sixteenth, 64);
        let mut song = song(vec![sequence(0, &[into_the_rest, in_the_rest, next_bar])]);
        song.transport.timeline.bar_lengths[0] = 12;
        let job = job(&song, PathBuf::new());
        let notes: Vec<_> = (job.score.parts[0].notes.iter())
            .map(|note| (note.start, note.length, note.key))
            .collect();
        assert_eq!(notes, [(0, 1440, 60), (1440, 480, 64)]);
        assert_eq!(job.moved, 0);
        assert_eq!(job.score.bar_sixteenths[..2], [12, 16]);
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
