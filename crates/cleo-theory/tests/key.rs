mod common;

use cleo_theory::key::{self, KeyCandidate};
use cleo_theory::{Key, PitchClass, TICKS_PER_QUARTER, tiny};

const CANDIDATES_COMPARED: usize = 3;

fn expected_candidates(row: &[String]) -> Vec<KeyCandidate> {
    row[13..]
        .chunks(3)
        .map(|fields| KeyCandidate {
            key: Key {
                tonic: PitchClass::new(fields[0].parse().expect("tonic")).expect("pitch class"),
                minor: fields[1] == "minor",
            },
            correlation: fields[2].parse().expect("correlation"),
        })
        .collect()
}

fn assert_matches(name: &str, actual: &[KeyCandidate], expected: &[KeyCandidate]) {
    assert_eq!(actual.len(), 24, "{name}");
    for (rank, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(actual.key, expected.key, "{name}: candidate {rank}");
        assert!(
            (actual.correlation - expected.correlation).abs() < 1e-6,
            "{name}: candidate {rank}: {} against music21's {}",
            actual.correlation,
            expected.correlation,
        );
    }
}

#[test]
fn every_distribution_ranks_as_music21() {
    for row in common::read_tsv("key.tsv") {
        let distribution: [f64; 12] = std::array::from_fn(|i| row[1 + i].parse().expect("weight"));
        let expected = expected_candidates(&row);
        assert_eq!(expected.len(), CANDIDATES_COMPARED, "{}", row[0]);
        assert_matches(&row[0], &key::rank(&distribution), &expected);
    }
}

#[test]
fn tiny_strings_find_music21_keys() {
    let strings =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tiny.txt"))
            .expect("tests/data/tiny.txt");
    let rows = common::read_tsv("key.tsv");
    for (index, string) in strings.lines().enumerate() {
        let notes = tiny::parse(string).expect(string);
        let name = format!("tiny:{index}");
        let Some(row) = rows.iter().find(|row| row[0] == name) else {
            assert!(key::find(&notes).is_empty(), "{name} has no notes");
            continue;
        };
        let quarters = key::distribution(&notes).map(|ticks| ticks / f64::from(TICKS_PER_QUARTER));
        for (pitch_class, weight) in quarters.iter().enumerate() {
            let expected: f64 = row[1 + pitch_class].parse().expect("weight");
            assert!(
                (weight - expected).abs() < 1e-9,
                "{name}: pitch class {pitch_class}"
            );
        }
        assert_matches(&name, &key::find(&notes), &expected_candidates(row));
    }
}
