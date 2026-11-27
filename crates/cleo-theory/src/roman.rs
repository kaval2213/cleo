//! Roman numeral figures: the chord that a figure such as `V65/V` names in a key.

use std::fmt;

use crate::{Key, PitchClass};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub root: PitchClass,
    pub bass: PitchClass,
    /// Bit `n` is set when pitch class `n` sounds.
    pub pitch_classes: u16,
}

impl Chord {
    /// The chord as a Beatrice step: its root as tonic, minor when it has a minor third.
    #[must_use]
    pub const fn beatrice_step(self) -> Key {
        let minor_third = (self.root.value() + 3) % 12;
        Key {
            tonic: self.root,
            minor: (self.pitch_classes & (1 << minor_third)) != 0,
        }
    }
}

/// The figure is outside the supported subset; it carries the whole figure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RomanError(pub String);

impl fmt::Display for RomanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsupported Roman numeral figure {:?}", self.0)
    }
}

impl std::error::Error for RomanError {}

/// The chord of `figure` in `key`, as music21 builds it with the cautionary reading of the
/// sixth and seventh degrees in minor.
///
/// # Errors
///
/// [`RomanError`] when the figure is outside the subset described in `docs/modules.md`.
pub fn parse(figure: &str, key: Key) -> Result<Chord, RomanError> {
    let unsupported = || RomanError(figure.to_owned());
    let (primary, key) = match split_secondary(figure) {
        Some((primary, secondary)) => {
            let secondary = parse(secondary, key).map_err(|_| unsupported())?;
            (primary, secondary.beatrice_step())
        }
        None => (figure, key),
    };
    chord(primary, key).ok_or_else(unsupported)
}

const MAJOR_SCALE: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
const NATURAL_MINOR_SCALE: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];

const NUMERALS: [(&str, usize); 7] = [
    ("VII", 6),
    ("VI", 5),
    ("IV", 3),
    ("V", 4),
    ("III", 2),
    ("II", 1),
    ("I", 0),
];

/// Figure, chord step in the bass (0 root, 1 third, 2 fifth, 3 seventh), number of steps.
const INVERSIONS: [(&str, usize, usize); 12] = [
    ("6/4", 2, 3),
    ("64", 2, 3),
    ("6/5", 1, 4),
    ("65", 1, 4),
    ("4/3", 2, 4),
    ("43", 2, 4),
    ("4/2", 3, 4),
    ("42", 3, 4),
    ("6", 1, 3),
    ("7", 0, 4),
    ("2", 3, 4),
    ("", 0, 3),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quality {
    Major,
    Minor,
    Diminished,
    HalfDiminished,
    Augmented,
}

impl Quality {
    /// Semitones from the root to the third, the fifth and, where the quality fixes it, the
    /// seventh.
    const fn sizes(self) -> (i32, i32, Option<i32>) {
        match self {
            Self::Major => (4, 7, None),
            Self::Minor => (3, 7, None),
            Self::Diminished => (3, 6, Some(9)),
            Self::HalfDiminished => (3, 6, Some(10)),
            Self::Augmented => (4, 8, None),
        }
    }
}

fn split_secondary(figure: &str) -> Option<(&str, &str)> {
    figure
        .match_indices('/')
        .map(|(slash, _)| slash)
        .find(|&slash| figure[slash + 1..].starts_with(['#', 'b', '-', 'I', 'V', 'i', 'v']))
        .map(|slash| (&figure[..slash], &figure[slash + 1..]))
}

fn chord(figure: &str, key: Key) -> Option<Chord> {
    let (mut alteration, rest) = alteration(figure)?;
    let (degree, upper, rest) = numeral(rest)?;
    let (quality, rest) = quality(rest, upper);
    let (bass_step, step_count, rest) =
        INVERSIONS
            .iter()
            .find_map(|&(text, bass_step, step_count)| {
                rest.strip_prefix(text)
                    .map(|rest| (bass_step, step_count, rest))
            })?;
    let omitted = omissions(rest)?;

    let raised_in_minor = matches!(
        quality,
        Quality::Minor | Quality::Diminished | Quality::HalfDiminished
    );
    if key.minor && (degree >= 5) && ((alteration < 0) || ((alteration == 0) && raised_in_minor)) {
        alteration += 1;
    }

    let scale = if key.minor {
        NATURAL_MINOR_SCALE
    } else {
        MAJOR_SCALE
    };
    let tonic = i32::from(key.tonic.value());
    let diatonic = |step: usize| tonic + scale[(degree + step) % 7];
    let root = diatonic(0) + alteration;
    let (third, fifth, fixed_seventh) = quality.sizes();
    let diatonic_seventh = diatonic(6);
    let seventh = match fixed_seventh {
        Some(size) => root + size,
        None if (quality == Quality::Minor) && ((diatonic_seventh - root).rem_euclid(12) == 11) => {
            diatonic_seventh - 1
        }
        None => diatonic_seventh,
    };
    let steps = [root, root + third, root + fifth, seventh];

    let mut sounding = (0..step_count)
        .map(|offset| (bass_step + offset) % step_count)
        .filter(|&step| !omitted[step])
        .map(|step| pitch_class(steps[step]));
    let bass = sounding.next()?;
    Some(Chord {
        root: pitch_class(root),
        bass,
        pitch_classes: sounding.fold(1 << bass.value(), |set, pc| set | (1 << pc.value())),
    })
}

fn alteration(figure: &str) -> Option<(i32, &str)> {
    for (mark, step) in [('b', -1), ('-', -1), ('#', 1)] {
        let rest = figure.trim_start_matches(mark);
        if rest.len() < figure.len() {
            let count = i32::try_from(figure.len() - rest.len()).ok()?;
            return Some((step * count, rest));
        }
    }
    Some((0, figure))
}

fn numeral(text: &str) -> Option<(usize, bool, &str)> {
    NUMERALS.iter().find_map(|&(numeral, degree)| {
        let candidate = text.get(..numeral.len())?;
        let upper = candidate == numeral;
        let lower = candidate.eq_ignore_ascii_case(numeral)
            && candidate.bytes().all(|byte| byte.is_ascii_lowercase());
        (upper || lower).then(|| (degree, upper, &text[numeral.len()..]))
    })
}

fn quality(text: &str, upper: bool) -> (Quality, &str) {
    for (mark, quality) in [
        ("o", Quality::Diminished),
        ("°", Quality::Diminished),
        ("/o", Quality::HalfDiminished),
        ("ø", Quality::HalfDiminished),
        ("+", Quality::Augmented),
    ] {
        if let Some(rest) = text.strip_prefix(mark) {
            return (quality, rest);
        }
    }
    let quality = if upper {
        Quality::Major
    } else {
        Quality::Minor
    };
    (quality, text)
}

/// Which of root, third, fifth and seventh `[no…]` groups such as `[no3][no5]` or
/// `[no3no5]` omit; music21 reads a step modulo 7, so `[no8]` is the root.
fn omissions(mut text: &str) -> Option<[bool; 4]> {
    let mut omitted = [false; 4];
    while !text.is_empty() {
        let (group, rest) = text.strip_prefix("[no")?.split_once(']')?;
        for step in group.split("no") {
            let index = match step {
                "1" | "8" => 0,
                "3" => 1,
                "5" => 2,
                "7" => 3,
                "2" | "4" | "6" | "9" => continue,
                _ => return None,
            };
            omitted[index] = true;
        }
        text = rest;
    }
    Some(omitted)
}

fn pitch_class(semitones: i32) -> PitchClass {
    PitchClass(u8::try_from(semitones.rem_euclid(12)).expect("rem_euclid(12) is below 12"))
}
