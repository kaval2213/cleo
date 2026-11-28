//! `RomanText` import and export of Beatrice's pattern score, on the song worker.

use crate::midi_import::with_patterns;
use crate::undo::{self, Edit};
use crate::{Error, Model, Rendered, Song, Step, write_file};
use cleo_engine::BARS;
use cleo_theory::romantext::{self, Analysis, Event, Skipped, TimeSignature};
use cleo_theory::{Key, PitchClass, TICKS_PER_QUARTER};
use std::io::Write;
use std::path::{Path, PathBuf};

const SIXTEENTH: u32 = TICKS_PER_QUARTER / 4;
/// A Beatrice step is half of a whole bar.
const STEP_SIXTEENTHS: u32 = 8;
const GROUP_BARS: usize = 4;

/// A file's steps and bar lengths from bar 0, read before the song's patterns are chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct RomanTextImport {
    /// Sixteenths, one a bar imported.
    pub(crate) bar_lengths: Vec<u8>,
    /// A pattern's steps a group of 4 bars over the imported bars.
    pub(crate) groups: Vec<[Step; 8]>,
    pub(crate) skipped: Vec<Skipped>,
}

/// Never refuses what it reads: what it leaves out is in `skipped`.
pub(crate) fn read(path: &Path) -> Result<RomanTextImport, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Read {
        path: path.to_owned(),
        source,
    })?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(import(text.strip_prefix('\u{feff}').unwrap_or(&text)))
}

/// A measure longer than 16 sixteenths becomes bars of 16 and the rest; bars past the song's
/// last are dropped.
fn import(text: &str) -> RomanTextImport {
    let (analysis, skipped) = romantext::parse(text);
    let chords = analysis
        .chords()
        .expect("parse keeps only figures in the subset");
    // As `Analysis::chords` counts: from measure 1, or 0 when an event is there.
    let first = analysis
        .events
        .first()
        .map_or(1, |event| event.measure.min(1));
    let last = analysis.events.last().map_or(0, |event| event.measure);
    let mut bar_lengths: Vec<u8> = Vec::new();
    let mut measure_bars: Vec<usize> = Vec::new();
    for measure in first..=last {
        if bar_lengths.len() == BARS {
            break;
        }
        measure_bars.push(bar_lengths.len());
        let mut sixteenths = (analysis.time_signature_at(measure).bar_ticks()).div_ceil(SIXTEENTH);
        while (sixteenths > 0) && (bar_lengths.len() < BARS) {
            let length = sixteenths.min(16);
            bar_lengths.push(length as u8);
            sixteenths -= length;
        }
    }
    let steps = 2 * GROUP_BARS * bar_lengths.len().div_ceil(GROUP_BARS);
    // The first and the last chord starting in each step.
    let mut first_chords: Vec<Option<Step>> = vec![None; steps];
    let mut last_chords: Vec<Option<Step>> = vec![None; steps];
    for (event, timed) in analysis.events.iter().zip(chords) {
        let sixteenth = (event.offset / SIXTEENTH) as usize;
        let Some(bar) = (measure_bars.get((event.measure - first) as usize))
            .map(|&bar| bar + sixteenth / 16)
            .filter(|&bar| bar < bar_lengths.len())
        else {
            break;
        };
        // `NC` has no Beatrice form: the chord before goes on.
        let Some(chord) = timed.chord else {
            continue;
        };
        let key = chord.beatrice_step();
        let step = Step {
            key: key.tonic.value(),
            minor: key.minor,
            octave: false,
        };
        let index = 2 * bar + (sixteenth % 16) / STEP_SIXTEENTHS as usize;
        first_chords[index].get_or_insert(step);
        last_chords[index] = Some(step);
    }
    let mut current = Step::default();
    let steps: Vec<Step> = first_chords
        .into_iter()
        .zip(last_chords)
        .map(|(first, last)| {
            let step = first.unwrap_or(current);
            current = last.unwrap_or(current);
            step
        })
        .collect();
    RomanTextImport {
        bar_lengths,
        groups: steps.as_chunks::<8>().0.to_vec(),
        skipped,
    }
}

/// Beatrice and the bar lengths as one undo step; the song unchanged when a group finds no
/// pattern.
pub(crate) fn apply(model: &mut Model, import: &RomanTextImport) -> Result<(), Error> {
    if import.groups.is_empty() {
        return Ok(());
    }
    let (_, beatrice) = with_patterns(&model.song().beatrice, &import.groups).map_err(|group| {
        Error::NoFreePattern {
            bar: (GROUP_BARS * group) as u16,
        }
    })?;
    let mut bar_lengths = Box::new(model.song().transport.timeline.bar_lengths);
    bar_lengths[..import.bar_lengths.len()].copy_from_slice(&import.bar_lengths);
    model.step(
        undo::IMPORT_ROMANTEXT,
        Edit::Harmony {
            beatrice: Box::new(beatrice),
            bar_lengths,
        },
    );
    Ok(())
}

/// Bar 0 to the end of the group holding the score's last selection, or the first group with
/// pattern 0 for an empty score; a step where it changes, in its own key, a bar a measure.
pub(crate) fn export(song: &Song) -> String {
    let beatrice = &song.beatrice;
    let bar_lengths = &song.transport.timeline.bar_lengths;
    let bars = (beatrice.score.iter())
        .rposition(Option::is_some)
        .map_or(GROUP_BARS, |bar| (bar / GROUP_BARS + 1) * GROUP_BARS);
    let mut analysis = Analysis {
        title: song.info.name.clone(),
        composer: song.info.author.clone(),
        ..Analysis::default()
    };
    let mut pattern = 0;
    let mut previous_length = 16;
    let mut previous: Option<Step> = None;
    for bar in 0..bars {
        let measure = bar as u32 + 1;
        let length = bar_lengths[bar];
        if length != previous_length {
            analysis
                .time_signatures
                .push((measure, time_signature(length)));
            previous_length = length;
        }
        pattern = beatrice.score[bar].unwrap_or(pattern);
        // A step past the bar's end does not sound.
        let halves = if u32::from(length) > STEP_SIXTEENTHS {
            2
        } else {
            1
        };
        for half in 0..halves {
            // shortcut: a pattern's steps follow the bar's place in its group of 4, as every
            // selection the imports make; check against Beatrice's engine part when it lands.
            let step = beatrice.patterns[usize::from(pattern)][2 * (bar % GROUP_BARS) + half];
            // The last bar's step is always written, so an import reads every bar.
            let last = (bar == bars - 1) && (half == 0);
            if !last
                && previous.is_some_and(|previous| {
                    (previous.key == step.key) && (previous.minor == step.minor)
                })
            {
                continue;
            }
            previous = Some(step);
            analysis.events.push(Event {
                measure,
                offset: half as u32 * STEP_SIXTEENTHS * SIXTEENTH,
                key: Key {
                    tonic: PitchClass::of_midi_key(step.key),
                    minor: step.minor,
                },
                figure: Some((if step.minor { "i" } else { "I" }).to_owned()),
            });
        }
    }
    romantext::write(&analysis)
}

/// `n/16` in lowest terms, but no denominator below 4: 16 is 4/4, 8 is 2/4, 6 is 3/8.
fn time_signature(sixteenths: u8) -> TimeSignature {
    let sixteenths = u32::from(sixteenths);
    let denominator = (16 >> sixteenths.trailing_zeros().min(4)).max(4);
    TimeSignature::new(sixteenths * denominator / 16, denominator).expect("1 to 16 sixteenths")
}

/// A name without an extension gets `.rntxt`.
pub(crate) fn write(mut path: PathBuf, text: &str) -> Result<Option<Rendered>, Error> {
    if path.extension().is_none() {
        path.set_extension("rntxt");
    }
    write_file(&path, |file| file.write_all(text.as_bytes()))?;
    Ok(Some(Rendered::File(path)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_engine::{EngineSetup, RENDER_BLOCK};
    use cleo_theory::romantext::SkipReason;

    const fn step(key: u8, minor: bool) -> Step {
        Step {
            key,
            minor,
            octave: false,
        }
    }

    fn model(song: Song) -> Model {
        let setup = EngineSetup {
            fs: 48_000.0,
            max_block: RENDER_BLOCK,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        };
        Model::new(song, setup).0
    }

    #[test]
    fn an_exported_score_imports_with_the_same_steps() {
        let mut song = Song::new(120);
        let (c, a_minor, g, e_minor) =
            (step(0, false), step(9, true), step(7, false), step(4, true));
        song.beatrice.patterns[2] = [c, c, a_minor, a_minor, g, e_minor, c, g];
        song.beatrice.patterns[2][0].octave = true;
        song.beatrice.patterns[5] = [e_minor, g, g, c, a_minor, a_minor, a_minor, c];
        song.beatrice.score[0] = Some(2);
        song.beatrice.score[4] = Some(5);
        song.transport.timeline.bar_lengths[2] = 12;
        song.transport.timeline.bar_lengths[3] = 12;
        let text = export(&song);
        assert!(text.contains("Time Signature: 3/4\n"), "{text}");
        assert!(text.contains("Time Signature: 4/4\n"), "{text}");
        let import = import(&text);
        let mut first = song.beatrice.patterns[2];
        first[0].octave = false;
        assert_eq!(import.groups, [first, song.beatrice.patterns[5]], "{text}");
        assert_eq!(import.bar_lengths, song.transport.timeline.bar_lengths[..8]);
        assert_eq!(import.skipped, []);
    }

    #[test]
    fn an_empty_score_exports_pattern_0_over_one_group() {
        let text = export(&Song::new(120));
        assert_eq!(text, "m1 C: I\nm4 I\n");
        assert_eq!(import(&text).groups, [[Step::default(); 8]]);
    }

    #[test]
    fn a_repeat_mark_is_skipped_and_the_rest_imported() {
        let import = import("m1 C: I\nm2 V :||\n");
        assert_eq!(import.skipped.len(), 1);
        assert_eq!(import.skipped[0].line, 2);
        assert_eq!(import.skipped[0].token, ":||");
        assert_eq!(import.skipped[0].reason, SkipReason::Mark);
        let (c, g) = (step(0, false), step(7, false));
        assert_eq!(import.groups, [[c, c, g, g, g, g, g, g]]);
        assert_eq!(import.bar_lengths, [16, 16]);
    }

    #[test]
    fn a_long_bar_splits_into_bars_of_16_and_the_rest() {
        let import = import("Time Signature: 5/4\nm1 C: I b5 V\nm2 a: i\n");
        assert_eq!(import.bar_lengths, [16, 4, 16, 4]);
        let (c, g, a_minor) = (step(0, false), step(7, false), step(9, true));
        assert_eq!(
            import.groups,
            [[c, c, g, g, a_minor, a_minor, a_minor, a_minor]]
        );
    }

    #[test]
    fn a_step_takes_the_first_chord_starting_in_it_and_continues_the_last() {
        let import = import("m1 C: I b2 IV b3 V\n");
        let (c, g) = (step(0, false), step(7, false));
        assert_eq!(import.groups[0][..3], [c, g, g]);
    }

    #[test]
    fn more_groups_than_free_patterns_names_the_first_and_changes_nothing() {
        let mut song = Song::new(120);
        for pattern in 0..63 {
            song.beatrice.score[8 + pattern] = Some(pattern as u8);
        }
        let mut model = model(song.clone());
        let import = import("m1 D: I\nm5 E: I\n");
        let error = apply(&mut model, &import).unwrap_err();
        assert!(matches!(error, Error::NoFreePattern { bar: 4 }), "{error}");
        assert_eq!(model.song(), &song);
        assert!(!model.modified());
    }

    #[test]
    fn undo_restores_beatrice_and_the_bar_lengths() {
        let song = Song::new(120);
        let mut model = model(song.clone());
        apply(&mut model, &import("Time Signature: 5/4\nm1 G: I\n")).unwrap();
        let imported = model.song().clone();
        assert_eq!(imported.transport.timeline.bar_lengths[..3], [16, 4, 16]);
        assert_eq!(
            imported.beatrice.score[0],
            Some(0),
            "the first free pattern"
        );
        assert_eq!(model.undo_name(), Some(undo::IMPORT_ROMANTEXT));
        model.undo();
        assert_eq!(model.song(), &song);
        model.redo();
        assert_eq!(model.song(), &imported);
    }
}
