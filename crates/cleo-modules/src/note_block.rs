//! The note block of the polyphonic instruments: a pattern of 1 to 8 bars of notes with their
//! lengths, and the rule that plays it a sixteenth at a time.

use crate::{Lane, PatternNote, PatternNotes};
use cleo_module::Chord;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// The lengths a pattern can take, in bars.
pub(crate) const BARS: [u8; 4] = [1, 2, 4, 8];
pub(crate) const STEPS_A_BAR: u16 = 16;
const MOST_STEPS: u16 = 8 * STEPS_A_BAR;
/// The keys the note roll edits; a file's notes outside them still play.
pub(crate) const KEYS: RangeInclusive<u8> = 12..=108;
/// A new note's cutoff and balance bytes: no offset.
pub(crate) const MIDDLE: u8 = 64;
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
    /// The pattern's step played last, `None` since `end_all`.
    at: Option<u16>,
    /// Beatrice's chord, `None` when not following.
    chord: Option<Chord>,
    /// A pattern's key under her chord, `None` for one not played.
    key_map: fn(u8, Option<Chord>) -> Option<u8>,
}

/// A pattern's key moved by Beatrice's root; one moved past 127 is not played.
pub(crate) fn shifted(key: u8, chord: Option<Chord>) -> Option<u8> {
    let shift = chord.map_or(0, |chord| {
        chord.key.min(11) + if chord.octave { 12 } else { 0 }
    });
    key.checked_add(shift).filter(|&key| key <= 127)
}

impl NotePlayer {
    pub(crate) const fn new() -> Self {
        Self::with_key_map(shifted)
    }

    pub(crate) const fn with_key_map(key_map: fn(u8, Option<Chord>) -> Option<u8>) -> Self {
        Self {
            left: [0; 128],
            playing: 0,
            since: 0,
            at: None,
            chord: None,
            key_map,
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

    pub(crate) const fn chord(&mut self, chord: Option<Chord>) {
        self.chord = chord;
    }

    /// The sixteenth of the playing pattern's bar.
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
        let at = (self.since % pattern.bar_count()) * STEPS_A_BAR + u16::from(sixteenth);
        self.at = Some(at);
        for note in pattern.starting(at) {
            let Some(length) = pattern.length(note) else {
                continue;
            };
            let Some(key) = (self.key_map)(note.key, self.chord) else {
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

    /// The playing pattern edited to `pattern`: each key sounds on for what the new notes
    /// covering the last step leave of them, a key they no longer cover ends and one they newly
    /// cover starts; nothing starts while stopped.
    pub(crate) fn replace(&mut self, pattern: &NotePattern, play: &mut impl FnMut(Play)) {
        let Some(at) = self.at else {
            return;
        };
        let mut covering: [Option<(u16, &Note)>; 128] = [None; 128];
        for note in &pattern.notes {
            let (Some(length), Some(key)) =
                (pattern.length(note), (self.key_map)(note.key, self.chord))
            else {
                continue;
            };
            let end = note.step + length;
            if (note.step <= at) && (at < end) {
                covering[usize::from(key)] = Some((end - at, note));
            }
        }
        for ((key, left), covering) in (0..=127).zip(&mut self.left).zip(covering) {
            match (*left > 0, covering) {
                (true, None) => play(Play::Off { key }),
                (false, Some((_, note))) => play(Play::On {
                    key,
                    velocity: note.velocity.min(127),
                    cutoff: note.cutoff.min(127),
                    balance: note.balance.min(127),
                }),
                _ => {}
            }
            *left = covering.map_or(0, |(rest, _)| rest);
        }
    }

    pub(crate) fn end_all(&mut self, play: &mut impl FnMut(Play)) {
        self.at = None;
        for (key, left) in (0..=127).zip(&mut self.left) {
            if *left > 0 {
                *left = 0;
                play(Play::Off { key });
            }
        }
    }
}

/// A note waiting for its voice, or silence for a freed voice: the samples left of the sounding
/// note's fade, and whether its key is still held.
#[derive(Clone, Copy, Debug)]
struct Next<N> {
    note: Option<N>,
    wait: u32,
    gate: bool,
}

/// A voice's part in the voice policy: the note it plays, and the one taking it.
#[derive(Clone, Debug)]
pub(crate) struct Slot<N> {
    pub(crate) note: N,
    /// Whether the note's key is held.
    pub(crate) gate: bool,
    /// Whether the note still sounds; the voice clears it when its envelope ends.
    pub(crate) sounding: bool,
    /// When it was taken, counted in notes.
    taken: u64,
    next: Option<Next<N>>,
}

impl<N> Slot<N> {
    pub(crate) const fn new(note: N) -> Self {
        Self {
            note,
            gate: false,
            sounding: false,
            taken: 0,
            next: None,
        }
    }

    /// Whether its key is held: the waiting note's, else the sounding one's.
    pub(crate) fn held(&self) -> bool {
        self.next
            .as_ref()
            .map_or(self.gate, |next| next.note.is_some() && next.gate)
    }
}

/// What a voice does this sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Turn {
    /// Its sounding note, at this share of its level.
    Sound(f32),
    /// Its next note starts from silence: the voice resets and plays the slot's note.
    Start,
}

/// The voice policy: a note takes a free voice, else one fading to silence, else the oldest
/// released, else the oldest held, whose note fades out over 1 ms before the new one starts. The notes of one instant start
/// together: when one of them waits for a fade, they all do, so none waits for another.
pub(crate) struct VoicePolicy {
    taken: u64,
    fade: u32,
}

impl VoicePolicy {
    pub(crate) fn new(fs: f64) -> Self {
        Self {
            taken: 0,
            fade: cleo_dsp::time::samples(0.001, fs) as u32,
        }
    }

    pub(crate) fn note_on<N>(&mut self, slots: &mut [Slot<N>], note: N) {
        let open = |slot: &&Slot<N>| slot.next.is_none();
        let free = (slots.iter()).position(|slot| open(&slot) && !slot.sounding);
        let freed = (slots.iter())
            .position(|slot| slot.next.as_ref().is_some_and(|next| next.note.is_none()));
        let oldest = |held: bool| {
            (slots.iter().enumerate())
                .filter(|(_, slot)| open(slot) && slot.sounding && (slot.gate == held))
                .min_by_key(|(_, slot)| slot.taken)
                .map(|(index, _)| index)
        };
        // Every voice is already taken at this instant: more notes at once than voices.
        let Some(index) = free
            .or(freed)
            .or_else(|| oldest(false))
            .or_else(|| oldest(true))
        else {
            return;
        };
        self.take(slots, index, note, free.or(freed).is_none());
    }

    /// The cyclic assignment: the note takes the first voice from `next` on whose key is not
    /// held, at once and from where its sound stands; else the voice taken first among those a
    /// pedal holds, their notes' keys up by `key_up`, at once too; else the voice whose key was
    /// taken first, its note fading out as `note_on`'s. `next` moves past the voice taken.
    pub(crate) fn note_on_cyclic<N>(
        &mut self,
        slots: &mut [Slot<N>],
        next: &mut usize,
        key_up: impl Fn(&N) -> bool,
        note: N,
    ) {
        let count = slots.len();
        let free = (0..count)
            .map(|offset| (*next + offset) % count)
            .find(|&index| !slots[index].held());
        let oldest = |sustained: bool| {
            (slots.iter().enumerate())
                .filter(|(_, slot)| slot.next.is_none() && (!sustained || key_up(&slot.note)))
                .min_by_key(|(_, slot)| slot.taken)
                .map(|(index, _)| index)
        };
        let unstolen = free.or_else(|| oldest(true));
        // Every voice is already taken at this instant: more notes at once than voices.
        let Some(index) = unstolen.or_else(|| oldest(false)) else {
            return;
        };
        *next = (index + 1) % count;
        self.take(slots, index, note, unstolen.is_none());
    }

    /// The assignment by the keys' age: a key struck again takes the voice it had; a new key the
    /// voice whose key went on earliest among the released ones, both at once and from where
    /// their sound stands; with every key held, the held one whose key went on earliest, its note
    /// fading out as `note_on`'s.
    pub(crate) fn note_on_earliest<N: PartialEq>(&mut self, slots: &mut [Slot<N>], note: N) {
        let own = (slots.iter()).position(|slot| {
            let key = (slot.next.as_ref()).map_or(Some(&slot.note), |next| next.note.as_ref());
            (slot.taken > 0) && (key == Some(&note))
        });
        let earliest = |held: bool| {
            (slots.iter().enumerate())
                .filter(|(_, slot)| (slot.held() == held) && (!held || slot.next.is_none()))
                .min_by_key(|(_, slot)| slot.taken)
                .map(|(index, _)| index)
        };
        let released = earliest(false);
        // Every voice is already taken at this instant: more notes at once than voices.
        let Some(index) = own.or(released).or_else(|| earliest(true)) else {
            return;
        };
        self.take(slots, index, note, own.or(released).is_none());
    }

    /// Gives the voice at `index` the note: a voice fading to silence keeps its fade; a stolen
    /// voice's note fades out first, and the other notes of this instant wait with it.
    pub(crate) fn take<N>(&mut self, slots: &mut [Slot<N>], index: usize, note: N, stolen: bool) {
        self.taken += 1;
        slots[index].taken = self.taken;
        if let Some(next) = (slots[index].next.as_mut()).filter(|next| next.note.is_none()) {
            (next.note, next.gate) = (Some(note), true);
            return;
        }
        let fading_now = (slots.iter()).any(|slot| {
            slot.next
                .as_ref()
                .is_some_and(|next| next.wait == self.fade)
        });
        if stolen {
            // the notes taken at this instant by free voices wait for this one's fade
            for next in slots.iter_mut().filter_map(|slot| slot.next.as_mut()) {
                if next.wait == 0 {
                    next.wait = self.fade;
                }
            }
        }
        let left = slots[index].next.as_ref().map_or(0, |next| next.wait);
        slots[index].next = Some(Next {
            note: Some(note),
            wait: if stolen || fading_now {
                self.fade
            } else {
                left
            },
            gate: true,
        });
    }

    /// Releases every note `is_key` names, sounding or waiting.
    pub(crate) fn release<N>(slots: &mut [Slot<N>], is_key: impl Fn(&N) -> bool) {
        for slot in slots {
            if is_key(&slot.note) {
                slot.gate = false;
            }
            let waiting = |next: &&mut Next<N>| next.note.as_ref().is_some_and(&is_key);
            if let Some(next) = slot.next.as_mut().filter(waiting) {
                next.gate = false;
            }
        }
    }

    pub(crate) fn release_all<N>(slots: &mut [Slot<N>]) {
        Self::release(slots, |_| true);
    }

    /// Silences every sounding and waiting note at once, its voice free.
    pub(crate) fn silence_all<N>(slots: &mut [Slot<N>]) {
        for slot in slots {
            (slot.gate, slot.sounding, slot.next) = (false, false, None);
        }
    }

    /// Fades every sounding and waiting note out over 1 ms to silence, its voice free after it.
    pub(crate) fn free_all<N>(&self, slots: &mut [Slot<N>]) {
        for slot in slots
            .iter_mut()
            .filter(|slot| slot.sounding || slot.next.is_some())
        {
            let wait = slot.next.as_ref().map_or(self.fade, |next| next.wait);
            slot.gate = false;
            slot.next = Some(Next {
                note: None,
                wait,
                gate: false,
            });
        }
    }

    pub(crate) fn tick<N: Copy>(&self, slot: &mut Slot<N>) -> Turn {
        let Some(next) = slot.next.as_mut() else {
            return Turn::Sound(1.0);
        };
        if next.wait == 0 {
            let started = next
                .note
                .map(|note| (slot.note, slot.gate) = (note, next.gate));
            slot.sounding = started.is_some();
            slot.next = None;
            return if slot.sounding {
                Turn::Start
            } else {
                Turn::Sound(0.0)
            };
        }
        let share = next.wait as f32 / self.fade as f32;
        next.wait -= 1;
        Turn::Sound(share)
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
        player.chord(Some(Chord {
            key: 7,
            minor: false,
            octave: true,
        }));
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

    #[test]
    fn a_stolen_note_fades_out_over_its_fade() {
        let mut policy = VoicePolicy::new(48000.0);
        let mut slots = [Slot::new(0_u8)];
        policy.note_on(&mut slots, 1);
        assert_eq!(
            policy.tick(&mut slots[0]),
            Turn::Start,
            "a free voice at once"
        );
        policy.note_on(&mut slots, 2);
        let shares: Vec<_> = (0..=policy.fade)
            .map(|_| policy.tick(&mut slots[0]))
            .collect();
        let fade = policy.fade as f32;
        assert_eq!(shares[0], Turn::Sound(1.0));
        assert_eq!(shares[policy.fade as usize - 1], Turn::Sound(1.0 / fade));
        assert_eq!(shares[policy.fade as usize], Turn::Start);
        assert_eq!(slots[0].note, 2);
    }

    #[test]
    fn by_age_five_keys_take_the_voices_in_order_a_sixth_steals_the_oldest_held() {
        let mut policy = VoicePolicy::new(48000.0);
        let mut slots: [Slot<u8>; 5] = std::array::from_fn(|_| Slot::new(69));
        let start = |policy: &VoicePolicy, slots: &mut [Slot<u8>]| {
            for _ in 0..=policy.fade {
                for slot in slots.iter_mut() {
                    policy.tick(slot);
                }
            }
        };
        for key in [60, 62, 64, 65, 67] {
            policy.note_on_earliest(&mut slots, key);
        }
        start(&policy, &mut slots);
        let keys = |slots: &[Slot<u8>]| slots.iter().map(|slot| slot.note).collect::<Vec<_>>();
        assert_eq!(keys(&slots), [60, 62, 64, 65, 67], "five keys in order");
        policy.note_on_earliest(&mut slots, 69);
        assert_eq!(
            policy.tick(&mut slots[0]),
            Turn::Sound(1.0),
            "the stolen voice fades"
        );
        start(&policy, &mut slots);
        assert_eq!(slots[0].note, 69, "a sixth key steals the oldest held");
        // released later than 62 and 64 went on
        VoicePolicy::release(&mut slots, |&key| key == 67);
        VoicePolicy::release(&mut slots, |&key| key == 65);
        policy.note_on_earliest(&mut slots, 72);
        assert_eq!(
            policy.tick(&mut slots[3]),
            Turn::Start,
            "a released voice at once"
        );
        assert_eq!(slots[3].note, 72, "the earliest released before any held");
        VoicePolicy::release(&mut slots, |&key| key == 64);
        policy.note_on_earliest(&mut slots, 67);
        assert_eq!(policy.tick(&mut slots[4]), Turn::Start);
        assert_eq!(slots[4].note, 67, "a key struck again takes its own voice");
    }
}
