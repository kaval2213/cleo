//! The note block of the polyphonic instruments: a pattern of 1 to 8 bars of notes with their
//! lengths, and the rule that plays it a sixteenth at a time.

use crate::{Lane, PatternNote, PatternNotes};
use cleo_module::Chord;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// The lengths a pattern can take, in bars.
const BARS: [u8; 4] = [1, 2, 4, 8];
const STEPS_A_BAR: u16 = 16;
const MOST_STEPS: u16 = 8 * STEPS_A_BAR;
/// The keys the note roll edits; a file's notes outside them still play.
const KEYS: RangeInclusive<u8> = 12..=108;
/// A new note's cutoff and balance bytes: no offset.
const MIDDLE: u8 = 64;
const LANES: [Lane; 3] = [Lane::VOLUME, Lane::CUTOFF, Lane::BALANCE];

/// A note from its step, `length` steps long; the cutoff and balance bytes offset the voice's
/// cutoff and balance, 64 none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub step: u16,
    pub key: u8,
    pub length: u16,
    pub velocity: u8,
    pub cutoff: u8,
    pub balance: u8,
}

/// The edge rule: a value out of range read from a file is clamped where it is used. A note
/// past the pattern's end is kept and hidden, and a note's length is capped at the end only
/// where it is read, so lengthening the pattern brings both back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotePattern {
    pub bars: u8,
    /// One a step and key, in any order.
    pub notes: Vec<Note>,
}

impl Default for NotePattern {
    fn default() -> Self {
        Self {
            bars: 1,
            notes: Vec::new(),
        }
    }
}

impl NotePattern {
    fn bar_count(&self) -> u16 {
        u16::from(self.bars.clamp(1, 8))
    }

    /// The note's length up to the pattern's end, `None` for a note past it.
    pub fn length(&self, note: &Note) -> Option<u16> {
        let left = (self.bar_count() * STEPS_A_BAR).checked_sub(note.step)?;
        (left > 0).then(|| note.length.clamp(1, left))
    }

    fn starting(&self, step: u16) -> impl Iterator<Item = &Note> {
        self.notes.iter().filter(move |note| note.step == step)
    }

    fn index(&self, at: (u16, u8)) -> Option<usize> {
        (self.notes.iter()).position(|note| (note.step, note.key) == at)
    }

    fn note_mut(&mut self, at: (u16, u8)) -> Option<&mut Note> {
        let index = self.index(at)?;
        Some(&mut self.notes[index])
    }

    fn fits(&self, (step, key): (u16, u8)) -> bool {
        (step < self.steps()) && KEYS.contains(&key)
    }

    /// Replaces the note at its step and key.
    fn put(&mut self, mut note: Note) {
        note.length = note.length.clamp(1, MOST_STEPS - note.step);
        match self.index((note.step, note.key)) {
            Some(index) => self.notes[index] = note,
            None => self.notes.push(note),
        }
    }
}

impl PatternNotes for NotePattern {
    fn notes(&self) -> Vec<PatternNote> {
        let mut notes: Vec<PatternNote> = (self.notes.iter())
            .filter_map(|note| {
                Some(PatternNote {
                    step: note.step,
                    key: note.key,
                    length: self.length(note)?,
                    velocity: note.velocity.min(127),
                    flags: 0,
                })
            })
            .collect();
        notes.sort_by_key(|note| (note.step, note.key));
        notes
    }

    fn steps(&self) -> u16 {
        self.bar_count() * STEPS_A_BAR
    }

    fn keys(&self) -> RangeInclusive<u8> {
        KEYS
    }

    fn lengths(&self) -> bool {
        true
    }

    fn lanes(&self) -> &'static [Lane] {
        &LANES
    }

    fn value(&self, at: (u16, u8), lane: usize) -> u8 {
        self.index(at).map_or(0, |index| {
            let note = &self.notes[index];
            [note.velocity, note.cutoff, note.balance][lane].min(127)
        })
    }

    fn set_value(&mut self, at: (u16, u8), lane: usize, value: u8) {
        if let Some(note) = self.note_mut(at) {
            *[&mut note.velocity, &mut note.cutoff, &mut note.balance][lane] = value.min(127);
        }
    }

    fn bars(&self) -> Option<&'static [u8]> {
        Some(&BARS)
    }

    fn set_steps(&mut self, steps: u16) {
        self.bars = (steps / STEPS_A_BAR).clamp(1, 8) as u8;
    }

    fn add(&mut self, note: PatternNote) {
        if self.fits((note.step, note.key)) {
            self.put(Note {
                step: note.step,
                key: note.key,
                length: note.length,
                velocity: note.velocity.min(127),
                cutoff: MIDDLE,
                balance: MIDDLE,
            });
        }
    }

    fn move_note(&mut self, from: (u16, u8), (step, key): (u16, u8)) {
        if !self.fits((step, key)) {
            return;
        }
        if let Some(index) = self.index(from) {
            let note = self.notes.swap_remove(index);
            self.put(Note { step, key, ..note });
        }
    }

    fn resize(&mut self, at: (u16, u8), length: u16) {
        if let Some(note) = self.note_mut(at) {
            note.length = length.clamp(1, MOST_STEPS - note.step);
        }
    }

    fn set_velocity(&mut self, at: (u16, u8), velocity: u8) {
        self.set_value(at, 0, velocity);
    }

    fn delete(&mut self, at: (u16, u8)) {
        if let Some(index) = self.index(at) {
            self.notes.swap_remove(index);
        }
    }
}

/// What the pattern asks of the voices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Play {
    On {
        key: u8,
        velocity: u8,
        cutoff: u8,
        balance: u8,
    },
    Off {
        key: u8,
    },
}

/// Plays a module's patterns: at each sixteenth the notes starting there, each ending after its
/// length; a key sounds once, so a second note of a sounding key only sets its length.
pub(crate) struct NotePlayer {
    /// Steps left of each sounding key, 0 for a silent one.
    left: [u16; 128],
    playing: u8,
    /// The playing pattern's bars since its entry.
    since: u16,
    /// Beatrice's root, in keys above C.
    shift: u8,
}

impl NotePlayer {
    pub(crate) const fn new() -> Self {
        Self {
            left: [0; 128],
            playing: 0,
            since: 0,
            shift: 0,
        }
    }

    pub(crate) const fn playing(&self) -> u8 {
        self.playing
    }

    /// Another pattern ends every note.
    pub(crate) fn pattern(&mut self, index: u8, since: u16, play: &mut impl FnMut(Play)) {
        if index != self.playing {
            self.end_all(play);
        }
        self.playing = index;
        self.since = since;
    }

    pub(crate) fn chord(&mut self, chord: Chord) {
        self.shift = chord.key.min(11) + if chord.octave { 12 } else { 0 };
    }

    /// The sixteenth of the playing pattern's bar; a key Beatrice moves past 127 is not played.
    pub(crate) fn step(
        &mut self,
        pattern: &NotePattern,
        sixteenth: u8,
        play: &mut impl FnMut(Play),
    ) {
        for (key, left) in (0..=127).zip(&mut self.left) {
            if *left > 0 {
                *left -= 1;
                if *left == 0 {
                    play(Play::Off { key });
                }
            }
        }
        let bar = self.since % pattern.bar_count();
        for note in pattern.starting(bar * STEPS_A_BAR + u16::from(sixteenth)) {
            let Some(length) = pattern.length(note) else {
                continue;
            };
            let Some(key) = (note.key.checked_add(self.shift)).filter(|&key| key <= 127) else {
                continue;
            };
            let left = &mut self.left[usize::from(key)];
            if *left == 0 {
                play(Play::On {
                    key,
                    velocity: note.velocity.min(127),
                    cutoff: note.cutoff.min(127),
                    balance: note.balance.min(127),
                });
            }
            *left = length;
        }
    }

    pub(crate) fn end_all(&mut self, play: &mut impl FnMut(Play)) {
        for (key, left) in (0..=127).zip(&mut self.left) {
            if *left > 0 {
                *left = 0;
                play(Play::Off { key });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(step: u16, key: u8, length: u16) -> Note {
        Note {
            step,
            key,
            length,
            velocity: 100,
            cutoff: MIDDLE,
            balance: MIDDLE,
        }
    }

    fn pattern(bars: u8, notes: &[Note]) -> NotePattern {
        NotePattern {
            bars,
            notes: notes.to_vec(),
        }
    }

    /// What the player asks over the steps, each with its step counted from the first.
    fn played(
        player: &mut NotePlayer,
        pattern: &NotePattern,
        steps: std::ops::Range<u16>,
    ) -> Vec<(u16, Play)> {
        let mut heard = Vec::new();
        for step in steps {
            if step.is_multiple_of(STEPS_A_BAR) {
                player.pattern(0, step / STEPS_A_BAR, &mut |play| heard.push((step, play)));
            }
            let sixteenth = (step % STEPS_A_BAR) as u8;
            player.step(pattern, sixteenth, &mut |play| heard.push((step, play)));
        }
        heard
    }

    fn on(key: u8) -> Play {
        Play::On {
            key,
            velocity: 100,
            cutoff: MIDDLE,
            balance: MIDDLE,
        }
    }

    fn off(key: u8) -> Play {
        Play::Off { key }
    }

    #[test]
    fn note_length_cap_counts_from_its_absolute_step() {
        // Bar 1, step 4 of a 2-bar pattern: 12 steps to the end.
        let pattern = pattern(2, &[note(20, 60, 32)]);
        assert_eq!(pattern.notes()[0].length, 12);
        let heard = played(&mut NotePlayer::new(), &pattern, 0..40);
        assert_eq!(heard, [(20, on(60)), (32, off(60))]);
    }

    #[test]
    fn shortened_pattern_keeps_its_notes_whole() {
        let mut pattern = pattern(2, &[note(0, 60, 32), note(20, 64, 4)]);
        for (bars, length, shown) in [(4, 32, 2), (8, 32, 2), (1, 16, 1), (2, 32, 2)] {
            pattern.set_steps(bars * STEPS_A_BAR);
            let notes = pattern.notes();
            assert_eq!(notes[0].length, length, "{bars} bars");
            assert_eq!(notes.len(), shown, "{bars} bars: the note in bar 1");
        }
        let heard = played(&mut NotePlayer::new(), &pattern, 0..33);
        let (first, second) = (heard[0], heard[heard.len() - 1]);
        assert_eq!((first, second), ((0, on(60)), (32, on(60))), "{heard:?}");
        assert!(heard.contains(&(32, off(60))), "32 steps: {heard:?}");
    }

    #[test]
    fn a_note_ends_after_its_length_and_its_key_sounds_once() {
        let pattern = pattern(1, &[note(0, 60, 4), note(2, 60, 6), note(3, 62, 1)]);
        let heard = played(&mut NotePlayer::new(), &pattern, 0..10);
        assert_eq!(
            heard,
            [(0, on(60)), (3, on(62)), (4, off(62)), (8, off(60))],
            "the second 60 sets the length from its step"
        );
    }

    #[test]
    fn a_pattern_of_two_bars_plays_its_bar_since_its_entry() {
        let pattern = pattern(2, &[note(16, 60, 1)]);
        let mut player = NotePlayer::new();
        let mut heard = Vec::new();
        for since in [3, 4, 5] {
            player.pattern(0, since, &mut |play| heard.push((since, play)));
            player.step(&pattern, 0, &mut |play| heard.push((since, play)));
        }
        assert_eq!(heard, [(3, on(60)), (4, off(60)), (5, on(60))]);
    }

    #[test]
    fn another_pattern_ends_every_note_and_the_same_one_ends_none() {
        let pattern = pattern(1, &[note(0, 60, 16), note(0, 64, 16)]);
        let mut player = NotePlayer::new();
        let mut heard = Vec::new();
        player.step(&pattern, 0, &mut |play| heard.push(play));
        player.pattern(0, 1, &mut |play| heard.push(play));
        assert_eq!(heard, [on(60), on(64)]);
        player.pattern(3, 0, &mut |play| heard.push(play));
        assert_eq!(heard[2..], [off(60), off(64)]);
        assert_eq!(player.playing(), 3);
    }

    #[test]
    fn beatrice_shifts_each_key_and_one_past_127_does_not_play() {
        let pattern = pattern(1, &[note(0, 100, 1), note(0, 120, 1)]);
        let mut player = NotePlayer::new();
        player.chord(Chord {
            key: 7,
            minor: false,
            octave: true,
        });
        let mut heard = Vec::new();
        player.step(&pattern, 0, &mut |play| heard.push(play));
        player.step(&pattern, 1, &mut |play| heard.push(play));
        assert_eq!(heard, [on(119), off(119)]);
    }

    #[test]
    fn a_new_note_takes_the_middle_bytes_and_a_move_keeps_them() {
        let mut pattern = NotePattern::default();
        pattern.add(PatternNote {
            step: 3,
            key: 60,
            length: 1,
            velocity: 64,
            flags: 0,
        });
        pattern.set_value((3, 60), 2, 10);
        pattern.move_note((3, 60), (5, 62));
        assert_eq!(
            pattern.notes,
            [Note {
                velocity: 64,
                balance: 10,
                ..note(5, 62, 1)
            }]
        );
        pattern.move_note((5, 62), (16, 62));
        assert_eq!(pattern.notes.len(), 1, "a move past the end is refused");
    }
}
