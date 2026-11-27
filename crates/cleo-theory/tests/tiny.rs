mod common;

use cleo_theory::Note;
use cleo_theory::tiny::{self, TinyError, VELOCITY};

#[test]
fn every_string_matches_music21() {
    let strings =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tiny.txt"))
            .expect("tests/data/tiny.txt");
    let rows = common::read_tsv("tiny.tsv");
    for (index, string) in strings.lines().enumerate() {
        let expected: Vec<Note> = rows
            .iter()
            .filter(|row| row[0] == index.to_string())
            .map(|row| Note {
                start: row[1].parse().expect("start"),
                length: row[2].parse().expect("length"),
                key: row[3].parse().expect("key"),
                velocity: VELOCITY,
            })
            .collect();
        assert_eq!(
            tiny::parse(string),
            Ok(expected),
            "string {index}: {string}"
        );
    }
}

#[test]
fn each_error_kind_names_its_token() {
    let cases = [
        ("c4 x4", TinyError::UnknownToken("x4".to_owned())),
        ("c4 c64", TinyError::UnknownToken("c64".to_owned())),
        ("c'#' d", TinyError::UnknownToken("c'#'".to_owned())),
        ("e-' f", TinyError::UnknownToken("e-'".to_owned())),
        ("r4~ c", TinyError::UnknownToken("r4~".to_owned())),
        ("c32...", TinyError::DurationNotInTicks("c32...".to_owned())),
        ("c''''''", TinyError::KeyOutOfRange("c''''''".to_owned())),
        ("CCCCCC-", TinyError::KeyOutOfRange("CCCCCC-".to_owned())),
        ("c4~ d4", TinyError::TieToDifferentNote("d4".to_owned())),
        ("c4~ r4", TinyError::TieToDifferentNote("r4".to_owned())),
        (
            "trip{c8 d e",
            TinyError::UnbalancedTuplet("trip{c8".to_owned()),
        ),
        ("c8 d}", TinyError::UnbalancedTuplet("d}".to_owned())),
        (
            "trip{c8 trip{d e}",
            TinyError::UnbalancedTuplet("trip{d".to_owned()),
        ),
    ];
    for (string, error) in cases {
        assert_eq!(tiny::parse(string), Err(error), "{string}");
    }
}
