use crate::{Colour, Step};
use cleo_engine::{BARS, Control, NodeId, SeqEvent, SeqKind, Sequence};
use cleo_modules::{MemoriaEntry, Pattern};
use std::collections::BTreeMap;
use std::ops::Range;

/// What the clipboard holds: one item, inside the application only.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Pattern(Pattern),
    /// One of Beatrice's patterns.
    Chords([Step; 8]),
    Bars(Bars),
    /// One track's bars inside one MIDI sequence: the sequence over them, pasted onto the
    /// selected track.
    Sequence(Sequence),
    /// A MIDI sequence's notes, pasted into a shown sequence.
    Notes(Notes),
    /// A control lane's points, empty ones included, each value up to `max`.
    Lane {
        values: Vec<Option<u16>>,
        max: u16,
    },
    /// Memoria's sixteenths from the first selected, and the steps of each take they name.
    Steps {
        entries: Vec<Option<MemoriaEntry>>,
        takes: BTreeMap<u32, u32>,
    },
}

/// Notes from the first one's tick at `resolution` ticks a quarter.
#[derive(Clone, Debug, PartialEq)]
pub struct Notes {
    pub(crate) resolution: u16,
    pub(crate) events: Vec<SeqEvent>,
}

impl Notes {
    /// The notes from tick `at` of `sequence`, at its resolution: those starting past its end
    /// dropped, the others ending at its end at the latest.
    pub(crate) fn placed(&self, sequence: &Sequence, at: u32) -> Vec<SeqEvent> {
        let (from, to) = (u64::from(self.resolution), u64::from(sequence.resolution()));
        let scaled = |tick: u32| ((u64::from(tick) * to + from / 2) / from) as u32;
        let total = u32::from(sequence.bars()) * 4 * u32::from(sequence.resolution());
        (self.events.iter())
            .filter_map(|event| {
                let tick = at + scaled(event.tick);
                if tick >= total {
                    return None;
                }
                let mut kind = event.kind;
                if let SeqKind::Note { length, .. } = &mut kind {
                    let scaled_length = scaled(event.tick + *length) - scaled(event.tick);
                    *length = scaled_length.max(1).min(total - tick);
                }
                Some(SeqEvent { tick, kind })
            })
            .collect()
    }
}

/// The focused editor, which copy and cut take from and paste writes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A rack module; its current pattern is passed to each call.
    Module(NodeId),
    /// Beatrice's window; her selected pattern is passed to each call.
    Beatrice,
    /// The track view; its selection is passed to each call.
    Bars,
    /// The piano roll's notes.
    Notes,
    /// The piano roll's control lane; its selection is the UI's.
    Lane,
    /// Memoria's take view; its selection is passed to each call.
    Takes(NodeId),
}

/// A row of the track view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Row {
    Track(NodeId),
    Beatrice,
    Master,
}

/// The bars of some rows from `start`, as they were there: what copy takes and what an undo
/// step writes back.
#[derive(Clone, Debug, PartialEq)]
pub struct Bars {
    pub(crate) start: usize,
    pub(crate) rows: Vec<(Row, RowBars)>,
    pub(crate) tempos: Vec<Option<u16>>,
    pub(crate) lengths: Vec<u8>,
}

/// A row's part of `Bars`; each field empty where the row has none of it (Beatrice has only
/// patterns, the master only lanes).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RowBars {
    /// The entries of every sixteenth.
    pub(crate) lanes: Vec<(Control, Vec<Option<u8>>)>,
    pub(crate) patterns: Vec<Option<u8>>,
    /// Cut to the bars, at their song positions.
    pub(crate) sequences: Vec<Sequence>,
    pub(crate) colours: Vec<Option<Colour>>,
    pub(crate) mutes: Vec<bool>,
}

impl Bars {
    pub(crate) fn len(&self) -> usize {
        self.lengths.len()
    }

    pub(crate) fn range(&self) -> Range<usize> {
        self.start..self.start + self.len()
    }

    /// What cut and delete leave: every entry, sequence, colour and bar tempo gone, the mutes
    /// and the lengths kept.
    pub(crate) fn cleared(&self) -> Self {
        let rows = (self.rows.iter())
            .map(|(row, bars)| {
                let lanes = (bars.lanes.iter())
                    .map(|(control, entries)| (*control, vec![None; entries.len()]))
                    .collect();
                let cleared = RowBars {
                    lanes,
                    patterns: vec![None; bars.patterns.len()],
                    sequences: Vec::new(),
                    colours: vec![None; bars.colours.len()],
                    mutes: bars.mutes.clone(),
                };
                (*row, cleared)
            })
            .collect();
        Self {
            start: self.start,
            rows,
            tempos: vec![None; self.tempos.len()],
            lengths: self.lengths.clone(),
        }
    }

    /// Moved to `start`, cut where it would pass the last bar.
    pub(crate) fn moved(&self, start: usize) -> Self {
        let len = self.len().min(BARS - start);
        let shift = |sequence: &Sequence| {
            let first = usize::from(sequence.first_bar()) - self.start + start;
            let end = (start + len) as u16;
            cut(&placed(sequence, first as u16), first as u16..end)
        };
        let rows = (self.rows.iter())
            .map(|(row, bars)| {
                let lanes = (bars.lanes.iter())
                    .map(|(control, entries)| (*control, entries[..16 * len].to_vec()))
                    .collect();
                let moved = RowBars {
                    lanes,
                    patterns: bars.patterns[..len.min(bars.patterns.len())].to_vec(),
                    sequences: bars.sequences.iter().filter_map(shift).collect(),
                    colours: bars.colours[..len.min(bars.colours.len())].to_vec(),
                    mutes: bars.mutes[..len.min(bars.mutes.len())].to_vec(),
                };
                (*row, moved)
            })
            .collect();
        Self {
            start,
            rows,
            tempos: self.tempos[..len].to_vec(),
            lengths: self.lengths[..len].to_vec(),
        }
    }
}

/// The sequence moved to start at `first_bar`.
pub(crate) fn placed(sequence: &Sequence, first_bar: u16) -> Sequence {
    let events = sequence.events().to_vec();
    Sequence::new(first_bar, sequence.bars(), sequence.resolution(), events)
}

/// The part of the sequence over `bars`, `None` where it has none: its events there, notes
/// ending at the part's end.
pub(crate) fn cut(sequence: &Sequence, bars: Range<u16>) -> Option<Sequence> {
    let first = sequence.first_bar().max(bars.start);
    let end = (sequence.first_bar() + sequence.bars()).min(bars.end);
    if first >= end {
        return None;
    }
    let bar_ticks = 4 * u32::from(sequence.resolution());
    let from = u32::from(first - sequence.first_bar()) * bar_ticks;
    let to = u32::from(end - sequence.first_bar()) * bar_ticks;
    let events = (sequence.events().iter())
        .filter(|event| (from..to).contains(&event.tick))
        .map(|&event| {
            let mut kept = event;
            kept.tick -= from;
            if let SeqKind::Note { length, .. } = &mut kept.kind {
                *length = (*length).min(to - event.tick);
            }
            kept
        })
        .collect();
    Some(Sequence::new(
        first,
        end - first,
        sequence.resolution(),
        events,
    ))
}

/// The sequences with nothing over `bars`: those inside go, those across an end keep their
/// part outside.
pub(crate) fn without(sequences: &[Sequence], bars: Range<u16>) -> Vec<Sequence> {
    (sequences.iter())
        .flat_map(|sequence| {
            [
                cut(sequence, 0..bars.start),
                cut(sequence, bars.end..BARS as u16),
            ]
        })
        .flatten()
        .collect()
}

/// The sequences' events over `bars`, from its start at `resolution` ticks a quarter, each
/// start and end at the nearest tick, a note a tick long at least.
pub(crate) fn joined(sequences: &[Sequence], bars: Range<u16>, resolution: u16) -> Vec<SeqEvent> {
    let to = u32::from(resolution);
    (sequences.iter())
        .filter_map(|sequence| cut(sequence, bars.clone()))
        .flat_map(|piece| {
            let from = u32::from(piece.resolution());
            let offset = u32::from(piece.first_bar() - bars.start) * 4 * to;
            let at = |tick: u32| offset + (tick * to + from / 2) / from;
            (piece.events().iter())
                .map(|&event| {
                    let mut kind = event.kind;
                    if let SeqKind::Note { length, .. } = &mut kind {
                        *length = (at(event.tick + *length) - at(event.tick)).max(1);
                    }
                    SeqEvent {
                        tick: at(event.tick),
                        kind,
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(tick: u32, length: u32) -> SeqEvent {
        SeqEvent {
            tick,
            kind: SeqKind::Note {
                channel: 0,
                key: 60,
                velocity: 100,
                length,
            },
        }
    }

    #[test]
    fn a_sequence_across_the_range_keeps_both_ends_and_notes_stop_at_the_cut() {
        // Bars 2–9, one tick a quarter: a note a bar, the one of bar 3 four bars long.
        let events = (0..8)
            .map(|bar| note(4 * bar, if bar == 1 { 16 } else { 1 }))
            .collect();
        let sequence = Sequence::new(2, 8, 1, events);
        let kept = without(&[sequence], 4..6);
        let spans: Vec<(u16, u16)> = kept.iter().map(|s| (s.first_bar(), s.bars())).collect();
        assert_eq!(spans, [(2, 2), (6, 4)]);
        assert_eq!(kept[0].events(), [note(0, 1), note(4, 4)]);
        assert_eq!(kept[1].events()[0], note(0, 1));
        assert_eq!(without(&kept, 0..20), []);
    }

    #[test]
    fn pasted_notes_take_the_sequence_resolution_and_stop_at_its_end() {
        // Copied at 96 ticks a quarter, pasted into a bar at 4: a sixteenth is 24 ticks, then 1.
        let notes = Notes {
            resolution: 96,
            events: vec![note(0, 24), note(40, 96), note(96, 24)],
        };
        let sequence = Sequence::new(0, 1, 4, Vec::new());
        assert_eq!(notes.placed(&sequence, 13), [note(13, 1), note(15, 1)]);
        assert_eq!(notes.placed(&sequence, 16), []);
    }
}
