//! Chord symbols for a set of pitch classes: `Gmaj7/B` for {G, B, D, F♯} over B.

use std::fmt;

use crate::PitchClass;
pub use crate::tables::chord_types::CHORD_TYPES;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChordType {
    /// music21's name of the type, such as `dominant-seventh`.
    pub kind: &'static str,
    /// Bit `n` is set when the type has a member `n` semitones above the root.
    pub intervals: u16,
    /// The suffix of the chord symbol, such as `7`; empty for a major triad.
    pub abbreviation: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChordName {
    pub root: PitchClass,
    pub kind: &'static ChordType,
    /// The bass when it is not the root, written after a slash.
    pub bass: Option<PitchClass>,
    /// Black keys are spelled as flats, else as sharps.
    pub flats: bool,
}

impl fmt::Display for ChordName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}",
            spell(self.root, self.flats),
            self.kind.abbreviation
        )?;
        if let Some(bass) = self.bass {
            write!(f, "/{}", spell(bass, self.flats))?;
        }
        Ok(())
    }
}

/// A pitch class's name, a black key as a flat or a sharp.
pub fn spell(pitch_class: PitchClass, flats: bool) -> &'static str {
    const SHARPS: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    const FLATS: [&str; 12] = [
        "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
    ];
    let names = if flats { &FLATS } else { &SHARPS };
    names[usize::from(pitch_class.value())]
}

const fn rotate_to(pitch_classes: u16, root: u8) -> u16 {
    ((pitch_classes >> root) | (pitch_classes << (12 - root))) & 0xfff
}

/// Names the set of pitch classes (bit `n` for pitch class `n`, bits above 11 ignored) over
/// `bass` (a pitch class or a MIDI key). `None` when no type of [`CHORD_TYPES`] matches.
#[must_use]
pub fn name(pitch_classes: u16, bass: Option<u8>, flats: bool) -> Option<ChordName> {
    let set = pitch_classes & 0xfff;
    let bass = bass.map(PitchClass::of_midi_key);
    let start = bass.map_or(0, PitchClass::value);
    let roots = (0..12)
        .map(|step| (start + step) % 12)
        .filter(|&root| (set & (1 << root)) != 0);
    let type_on = |root: u8| {
        CHORD_TYPES
            .iter()
            .find(|chord_type| chord_type.intervals == rotate_to(set, root))
    };
    let bass_reading = bass.and_then(|bass| Some((bass.value(), type_on(bass.value())?)));
    let (root, kind) = bass_reading
        .filter(|(_, kind)| {
            (set.count_ones() == 7)
                || (kind.kind == "suspended-second")
                || (kind.kind == "suspended-fourth")
        })
        .or_else(|| {
            CHORD_TYPES.iter().find_map(|kind| {
                roots
                    .clone()
                    .find(|&root| kind.intervals == rotate_to(set, root))
                    .map(|root| (root, kind))
            })
        })?;
    let root = PitchClass::of_midi_key(root);
    Some(ChordName {
        root,
        kind,
        bass: bass.filter(|&bass| bass != root),
        flats,
    })
}
