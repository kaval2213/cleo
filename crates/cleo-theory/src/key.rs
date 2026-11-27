//! Krumhansl–Schmuckler key finding: the correlation of a duration-weighted pitch class
//! distribution with the major and minor profile rotated to each tonic.

use crate::{Key, Note, PitchClass};

pub const MAJOR_PROFILE: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
pub const MINOR_PROFILE: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyCandidate {
    pub key: Key,
    pub correlation: f64,
}

/// The 24 keys, best first; empty when there are no notes.
#[must_use]
pub fn find(notes: &[Note]) -> Vec<KeyCandidate> {
    if notes.is_empty() {
        return Vec::new();
    }
    rank(&distribution(notes))
}

/// The summed length in ticks of the notes of each pitch class.
#[must_use]
pub fn distribution(notes: &[Note]) -> [f64; 12] {
    let mut weights = [0.0; 12];
    for note in notes {
        weights[usize::from(note.key % 12)] += f64::from(note.length);
    }
    weights
}

/// The 24 keys for a pitch class distribution, by correlation descending; ties go to the
/// higher tonic pitch class, then minor before major, as music21 orders them.
#[must_use]
pub fn rank(distribution: &[f64; 12]) -> Vec<KeyCandidate> {
    let mut candidates: Vec<KeyCandidate> = [(false, &MAJOR_PROFILE), (true, &MINOR_PROFILE)]
        .into_iter()
        .flat_map(|(minor, profile)| {
            (0..12u8).map(move |tonic| KeyCandidate {
                key: Key {
                    tonic: PitchClass(tonic),
                    minor,
                },
                correlation: correlation(profile, distribution, usize::from(tonic)),
            })
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.correlation
            .total_cmp(&a.correlation)
            .then(b.key.tonic.cmp(&a.key.tonic))
            .then(b.key.minor.cmp(&a.key.minor))
    });
    candidates
}

fn correlation(profile: &[f64; 12], distribution: &[f64; 12], tonic: usize) -> f64 {
    let profile_mean = profile.iter().sum::<f64>() / 12.0;
    let distribution_mean = distribution.iter().sum::<f64>() / 12.0;
    let mut covariance = 0.0;
    let mut profile_variance = 0.0;
    let mut distribution_variance = 0.0;
    for (pitch_class, weight) in distribution.iter().enumerate() {
        let profile_deviation = profile[(pitch_class + 12 - tonic) % 12] - profile_mean;
        let distribution_deviation = weight - distribution_mean;
        covariance += profile_deviation * distribution_deviation;
        profile_variance += profile_deviation * profile_deviation;
        distribution_variance += distribution_deviation * distribution_deviation;
    }
    if distribution_variance == 0.0 {
        return 0.0;
    }
    covariance / (profile_variance * distribution_variance).sqrt()
}
