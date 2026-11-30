//! The progression assistant's Place: chords written as MIDI sequences and Beatrice's steps.

use crate::clipboard::Row;
use crate::midi_import::with_patterns;
use crate::undo::{self, Edit};
use crate::{Colour, Error, Model, Step};
use cleo_engine::{BARS, NodeId, SeqEvent, SeqKind, Sequence};

const GROUP_BARS: usize = 4;
/// Sixteenths, at the sequences' 4 ticks a quarter.
const BAR_TICKS: u32 = 16;
const VELOCITY: u8 = 100;

/// What Place writes from bar `at`, a chord a bar or half bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub at: usize,
    /// 1 or 2.
    pub chords_per_bar: u8,
    /// Each voice's track and its key a chord; a track's voices share its one sequence.
    pub voices: Vec<(NodeId, Vec<u8>)>,
    /// Beatrice's step a chord, when she is written.
    pub steps: Option<Vec<Step>>,
    /// The placed bars without a colour take it.
    pub colour: Option<Colour>,
}

impl Model {
    /// One undo step replacing the voices' tracks' sequences over the placed bars and writing
    /// Beatrice's groups of 4 bars over them; nothing written when a group finds no pattern.
    pub fn place_progression(&mut self, placement: &Placement) -> Result<(), Error> {
        let chords = (placement.voices.iter())
            .map(|(_, keys)| keys.len())
            .chain(placement.steps.as_ref().map(Vec::len))
            .max()
            .unwrap_or(0);
        let per_bar = usize::from(placement.chords_per_bar);
        let at = placement.at;
        let end = (at + chords.div_ceil(per_bar)).min(BARS);
        if end == at {
            return Ok(());
        }
        let mut edits = Vec::new();
        if let Some(steps) = &placement.steps {
            edits.push(Edit::Beatrice(Box::new(self.placed_beatrice(
                at..end,
                per_bar,
                steps,
            )?)));
        }
        let mut rows: Vec<Row> = Vec::new();
        for (uid, _) in &placement.voices {
            if !rows.contains(&Row::Track(*uid)) {
                rows.push(Row::Track(*uid));
            }
        }
        if !rows.is_empty() {
            let mut bars = self.take_bars(&rows, at..end);
            let chord_ticks = BAR_TICKS / u32::from(placement.chords_per_bar);
            let bar_count = (end - at) as u16;
            for (row, written) in &mut bars.rows {
                let Row::Track(uid) = *row else { continue };
                let channel = self.song().track(uid).channel.unwrap_or(0);
                let events = (placement.voices.iter())
                    .filter(|(voice, _)| *voice == uid)
                    .flat_map(|(_, keys)| keys.iter().enumerate())
                    .map(|(chord, &key)| SeqEvent {
                        tick: chord as u32 * chord_ticks,
                        kind: SeqKind::Note {
                            channel,
                            key,
                            velocity: VELOCITY,
                            length: chord_ticks,
                        },
                    })
                    .filter(|event| event.tick < u32::from(bar_count) * BAR_TICKS)
                    .collect();
                written.sequences = vec![Sequence::new(at as u16, bar_count, 4, events)];
                for colour in written.colours.iter_mut().filter(|colour| colour.is_none()) {
                    *colour = placement.colour;
                }
            }
            edits.push(Edit::Bars(Box::new(bars)));
        }
        self.step(undo::PLACE_PROGRESSION, Edit::Several(edits));
        Ok(())
    }

    /// Beatrice with `steps` from `bars`' first half bar, `per_bar` chords a bar, in patterns
    /// of the groups of 4 bars over them; each group's other steps, the bars before the groups
    /// and the bars after the last play as before.
    fn placed_beatrice(
        &self,
        bars: std::ops::Range<usize>,
        per_bar: usize,
        steps: &[Step],
    ) -> Result<crate::Beatrice, Error> {
        let beatrice = &self.song().beatrice;
        let halves_per_chord = 2 / per_bar;
        let first = bars.start / GROUP_BARS;
        let groups: Vec<[Step; 8]> = (first..bars.end.div_ceil(GROUP_BARS))
            .map(|group| {
                std::array::from_fn(|index| {
                    let half = 2 * GROUP_BARS * group + index;
                    let placed = half.checked_sub(2 * bars.start);
                    let step = placed.and_then(|placed| steps.get(placed / halves_per_chord));
                    let (bar, half_of_bar) = (half / 2, half % 2);
                    let in_bars = bars.contains(&bar);
                    match step {
                        Some(step) if in_bars => *step,
                        _ => beatrice.step_at(bar, half_of_bar),
                    }
                })
            })
            .collect();
        // Selections that change nothing, so that `with_patterns` takes neither pattern as free:
        // the pattern playing before the groups and the one playing after them.
        let mut marked = beatrice.clone();
        let unmarked_start = marked.score[0].is_none();
        marked.score[0].get_or_insert(beatrice.pattern_at(0));
        let after = GROUP_BARS * (first + groups.len());
        if after < BARS {
            marked.score[after].get_or_insert(beatrice.pattern_at(after));
        }
        let (_, mut placed) =
            with_patterns(&marked, &groups, first).map_err(|group| Error::NoFreePattern {
                bar: (GROUP_BARS * group) as u16,
            })?;
        if unmarked_start && (first > 0) {
            placed.score[0] = None;
        }
        Ok(placed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Song;
    use cleo_engine::{EngineSetup, RENDER_BLOCK};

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

    fn steps_of(model: &Model, bars: std::ops::Range<usize>) -> Vec<Step> {
        let beatrice = &model.song().beatrice;
        bars.flat_map(|bar| [beatrice.step_at(bar, 0), beatrice.step_at(bar, 1)])
            .collect()
    }

    #[test]
    fn a_place_from_bar_2_keeps_the_steps_around_it() {
        let mut song = Song::new(120);
        let (a_minor, e_minor, g) = (step(9, true), step(4, true), step(7, false));
        song.beatrice.patterns[0] = [a_minor; 8];
        song.beatrice.patterns[3] = [e_minor; 8];
        song.beatrice.score[2] = Some(3);
        let mut model = model(song);
        let before = steps_of(&model, 0..12);
        let placement = Placement {
            at: 2,
            chords_per_bar: 1,
            voices: Vec::new(),
            steps: Some(vec![g; 3]),
            colour: None,
        };
        model.place_progression(&placement).unwrap();
        let after = steps_of(&model, 0..12);
        assert_eq!(after[..4], before[..4], "bars 0-1");
        assert_eq!(after[4..10], [g; 6], "bars 2-4");
        assert_eq!(after[10..], before[10..], "after the last group");
        model.undo();
        assert_eq!(steps_of(&model, 0..12), before, "undone whole");
    }

    #[test]
    fn a_place_from_bar_4_leaves_pattern_0_to_the_bars_before() {
        let mut song = Song::new(120);
        song.beatrice.patterns[0] = [step(9, true); 8];
        let mut model = model(song);
        let before = steps_of(&model, 0..4);
        let placement = Placement {
            at: 4,
            chords_per_bar: 2,
            voices: Vec::new(),
            steps: Some(vec![step(7, false); 8]),
            colour: None,
        };
        model.place_progression(&placement).unwrap();
        assert_eq!(steps_of(&model, 0..4), before);
        assert_eq!(steps_of(&model, 4..8), [step(7, false); 8]);
        assert_eq!(model.song().beatrice.score[0], None, "no entry added");
        assert_eq!(model.song().beatrice.score[8], Some(0), "pattern 0 again");
    }

    #[test]
    fn more_groups_than_patterns_writes_nothing() {
        let mut model = model(Song::new(120));
        // Group g's steps spell g in binary, so no two groups share a pattern.
        let steps = (0..65 * 8).map(|index: usize| step(0, (index / 8) >> (index % 8) & 1 == 1));
        let placement = Placement {
            at: 0,
            chords_per_bar: 2,
            voices: Vec::new(),
            steps: Some(steps.collect()),
            colour: None,
        };
        let error = model.place_progression(&placement).unwrap_err();
        assert!(matches!(error, Error::NoFreePattern { .. }), "{error}");
        assert_eq!(model.undo_name(), None);
    }
}
