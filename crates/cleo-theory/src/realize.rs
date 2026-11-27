//! Four-part realization: the voice-leading rules of music21's figured bass realizer and a
//! search that voices a chord progression under them.
//!
//! A voicing is a slice of MIDI keys, one per part, bass first. Pair rules take two
//! voicings with the same number of parts.

use std::cmp::Ordering;
use std::fmt;

use crate::roman::Chord;

/// B5, the highest key music21's realizer places.
pub const MAX_KEY: u8 = 83;

/// The widest span in semitones between any two upper parts: one hand.
pub const MAX_UPPER_SEPARATION: u8 = 12;

const FIFTH: u8 = 7;
const OCTAVE: u8 = 12;

/// The lowest and highest key of each part, bass first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranges {
    pub lowest: [u8; 4],
    pub highest: [u8; 4],
}

impl Ranges {
    /// The textbook ranges of a chorale: bass E2–C4, tenor C3–G4, alto G3–C5, soprano C4–G5.
    pub const CHORALE: Self = Self {
        lowest: [40, 48, 55, 60],
        highest: [60, 67, 72, 79],
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RealizeError {
    /// No voicing of this chord, counted from 0, fits the ranges and the single-voicing rules.
    NoVoicing { chord: usize },
    /// No voicing of chord `from` that the path can reach moves to a voicing of chord
    /// `from + 1` without breaking a pair rule.
    NoTransition { from: usize },
}

impl fmt::Display for RealizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVoicing { chord } => write!(f, "chord {chord} has no voicing in the ranges"),
            Self::NoTransition { from } => write!(
                f,
                "no voicing of chord {from} moves to chord {} by the voice-leading rules",
                from + 1,
            ),
        }
    }
}

impl std::error::Error for RealizeError {}

/// One four-part voicing per chord: the path of least movement of the upper parts that keeps
/// every rule of this module.
///
/// # Errors
///
/// [`RealizeError`] naming the first chord with no voicing, or the first pair of chords the
/// path cannot cross.
pub fn realize(chords: &[Chord], ranges: Ranges) -> Result<Vec<[u8; 4]>, RealizeError> {
    let candidates = chords
        .iter()
        .enumerate()
        .map(|(chord, &tones)| {
            let found = voicings(tones, ranges);
            if found.is_empty() {
                Err(RealizeError::NoVoicing { chord })
            } else {
                Ok(found)
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some(first) = candidates.first() else {
        return Ok(Vec::new());
    };

    let mut costs: Vec<Option<u32>> = vec![Some(0); first.len()];
    let mut predecessors: Vec<Vec<usize>> = Vec::new();
    for (from, pair) in candidates.windows(2).enumerate() {
        let mut next = vec![None; pair[1].len()];
        let mut links = vec![0; pair[1].len()];
        for (j, after) in pair[1].iter().enumerate() {
            for (i, before) in pair[0].iter().enumerate() {
                let Some(cost) = costs[i] else { continue };
                if !may_follow(before, after) {
                    continue;
                }
                let total = cost + upper_movement(*before, *after);
                if next[j].is_none_or(|best| total < best) {
                    next[j] = Some(total);
                    links[j] = i;
                }
            }
        }
        if next.iter().all(Option::is_none) {
            return Err(RealizeError::NoTransition { from });
        }
        costs = next;
        predecessors.push(links);
    }

    let mut index = costs
        .iter()
        .enumerate()
        .filter_map(|(index, cost)| cost.map(|cost| (index, cost)))
        .min_by_key(|&(_, cost)| cost)
        .map_or(0, |(index, _)| index);
    let mut path = vec![candidates[candidates.len() - 1][index]];
    for (links, chord) in predecessors.iter().zip(&candidates).rev() {
        index = links[index];
        path.push(chord[index]);
    }
    path.reverse();
    Ok(path)
}

/// Every voicing with the chord's bass in the bass and every chord tone sounding (the fifth
/// may be left out of a four-tone chord) that keeps the single-voicing rules, ascending from
/// the bass.
fn voicings(chord: Chord, ranges: Ranges) -> Vec<[u8; 4]> {
    let tones = |part: usize| {
        (ranges.lowest[part]..=ranges.highest[part])
            .filter(move |&key| (chord.pitch_classes & pitch_class_bit(key)) != 0)
    };
    let fifth = [7, 6, 8]
        .into_iter()
        .map(|size| 1 << ((chord.root.value() + size) % 12))
        .find(|&bit| (chord.pitch_classes & bit) != 0)
        .unwrap_or(0);
    let complete = |sounding: u16| {
        (sounding == chord.pitch_classes)
            || ((chord.pitch_classes.count_ones() == 4)
                && (sounding == (chord.pitch_classes & !fifth)))
    };
    let mut found = Vec::new();
    for bass in tones(0).filter(|&key| (key % 12) == chord.bass.value()) {
        for tenor in tones(1) {
            for alto in tones(2) {
                for soprano in tones(3) {
                    let voicing = [bass, tenor, alto, soprano];
                    let sounding = voicing
                        .iter()
                        .fold(0, |set, &key| set | pitch_class_bit(key));
                    if complete(sounding)
                        && (!voice_crossing(&voicing))
                        && upper_parts_within_limit(&voicing, MAX_UPPER_SEPARATION)
                        && pitches_within_limit(&voicing, MAX_KEY)
                    {
                        found.push(voicing);
                    }
                }
            }
        }
    }
    found
}

fn pitch_class_bit(key: u8) -> u16 {
    1 << (key % 12)
}

fn may_follow(from: &[u8], to: &[u8]) -> bool {
    !(parallel_fifths(from, to)
        || parallel_octaves(from, to)
        || hidden_fifths(from, to)
        || hidden_octaves(from, to)
        || voice_overlap(from, to))
}

fn upper_movement(from: [u8; 4], to: [u8; 4]) -> u32 {
    from[1..]
        .iter()
        .zip(&to[1..])
        .map(|(&a, &b)| u32::from(a.abs_diff(b)))
        .sum()
}

/// A lower part sounds above a higher one.
#[must_use]
pub fn voice_crossing(voicing: &[u8]) -> bool {
    voicing
        .iter()
        .enumerate()
        .any(|(i, &lower)| voicing[i + 1..].iter().any(|&higher| lower > higher))
}

/// Every two parts above the bass lie within `max_separation` semitones.
#[must_use]
pub fn upper_parts_within_limit(voicing: &[u8], max_separation: u8) -> bool {
    let upper = voicing.get(1..).unwrap_or_default();
    match (upper.iter().min(), upper.iter().max()) {
        (Some(&lowest), Some(&highest)) => highest - lowest <= max_separation,
        _ => true,
    }
}

/// No part is above `max_key`.
#[must_use]
pub fn pitches_within_limit(voicing: &[u8], max_key: u8) -> bool {
    voicing.iter().all(|&key| key <= max_key)
}

/// Two parts a fifth apart (modulo octaves) both move to keys a fifth apart.
#[must_use]
pub fn parallel_fifths(from: &[u8], to: &[u8]) -> bool {
    any_part_pair(from, to, |lower, higher| {
        both_move(lower, higher) && same_interval_class(lower, higher, FIFTH)
    })
}

/// Two parts an octave or unison apart (modulo octaves) both move to an octave or unison.
#[must_use]
pub fn parallel_octaves(from: &[u8], to: &[u8]) -> bool {
    any_part_pair(from, to, |lower, higher| {
        both_move(lower, higher) && same_interval_class(lower, higher, 0)
    })
}

/// Bass and top part move in the same direction into a fifth (modulo octaves).
#[must_use]
pub fn hidden_fifths(from: &[u8], to: &[u8]) -> bool {
    outer_parts_similar_into(from, to, FIFTH)
}

/// Bass and top part move in the same direction into an octave or unison (modulo octaves).
#[must_use]
pub fn hidden_octaves(from: &[u8], to: &[u8]) -> bool {
    outer_parts_similar_into(from, to, 0)
}

/// A part moves above the previous key of a higher part, or below that of a lower part.
#[must_use]
pub fn voice_overlap(from: &[u8], to: &[u8]) -> bool {
    any_part_pair(from, to, |lower, higher| {
        (lower.1 > higher.0) || (higher.1 < lower.0)
    })
}

type Motion = (u8, u8);

fn any_part_pair(from: &[u8], to: &[u8], rule: impl Fn(Motion, Motion) -> bool) -> bool {
    let motions: Vec<Motion> = from.iter().copied().zip(to.iter().copied()).collect();
    motions
        .iter()
        .enumerate()
        .any(|(i, &lower)| motions[i + 1..].iter().any(|&higher| rule(lower, higher)))
}

fn both_move(lower: Motion, higher: Motion) -> bool {
    (lower.0 != lower.1) && (higher.0 != higher.1)
}

fn same_interval_class(lower: Motion, higher: Motion, class: u8) -> bool {
    (lower.0.abs_diff(higher.0) % OCTAVE == class) && (lower.1.abs_diff(higher.1) % OCTAVE == class)
}

fn outer_parts_similar_into(from: &[u8], to: &[u8], class: u8) -> bool {
    let (Some(&bass_from), Some(&top_from), Some(&bass_to), Some(&top_to)) =
        (from.first(), from.last(), to.first(), to.last())
    else {
        return false;
    };
    let direction = bass_from.cmp(&bass_to);
    (direction != Ordering::Equal)
        && (direction == top_from.cmp(&top_to))
        && (bass_to.abs_diff(top_to) % OCTAVE == class)
}
