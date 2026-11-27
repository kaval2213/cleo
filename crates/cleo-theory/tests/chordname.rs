mod common;

use cleo_theory::PitchClass;
use cleo_theory::chordname::{self, ChordName};

const ROOT_FROM_SPELLING: [&str; 5] = [
    "augmented",
    "diminished-seventh",
    "seventh-flat-five",
    "French",
    "Tristan",
];

fn number(field: &str) -> u8 {
    field.parse().expect("a number")
}

fn sounding(name: &ChordName) -> u16 {
    let root = name.root.value();
    ((name.kind.intervals << root) | (name.kind.intervals >> (12 - root))) & 0xfff
}

#[test]
fn every_table_entry_in_every_inversion_matches_music21() {
    let rows = common::read_tsv("chordname.tsv");
    let failures: Vec<String> = rows
        .iter()
        .filter_map(|row| {
            let set = row[4]
                .split(',')
                .fold(0u16, |set, pc| set | (1 << number(pc)));
            let actual = chordname::name(set, Some(number(&row[3])), false);
            let names_the_set = actual.is_some_and(|name| sounding(&name) == set);
            let matches = if (row[5] == "-") || ROOT_FROM_SPELLING.contains(&row[0].as_str()) {
                names_the_set
            } else {
                names_the_set
                    && actual.is_some_and(|name| {
                        (name.root.value() == number(&row[5])) && (name.kind.kind == row[6])
                    })
            };
            (!matches).then(|| {
                format!(
                    "{} on {} inversion {}: {:?} against music21's root {} {}",
                    row[0],
                    row[1],
                    row[2],
                    actual.map(|name| name.to_string()),
                    row[5],
                    row[6],
                )
            })
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} rows differ:\n{}",
        failures.len(),
        rows.len(),
        failures[..failures.len().min(20)].join("\n"),
    );
}

#[test]
fn names_are_spelled_with_the_bass_after_a_slash() {
    let g_major_seventh_over_b = (1 << 7) | (1 << 11) | (1 << 2) | (1 << 6);
    let b_flat_seventh = (1 << 10) | (1 << 2) | (1 << 5) | (1 << 8);
    let name = |set, bass, flats| chordname::name(set, bass, flats).map(|name| name.to_string());
    assert_eq!(
        name(g_major_seventh_over_b, Some(59), false).as_deref(),
        Some("Gmaj7/B"),
    );
    assert_eq!(name(b_flat_seventh, Some(10), true).as_deref(), Some("Bb7"));
    assert_eq!(
        name(b_flat_seventh, Some(10), false).as_deref(),
        Some("A#7")
    );
    assert_eq!(name(0b0000_1001_0001, None, false).as_deref(), Some("C"));
    assert_eq!(
        name(0b0000_1001_0001, Some(2), false).as_deref(),
        Some("C/D")
    );
}

#[test]
fn sets_outside_the_table_have_no_name() {
    assert_eq!(chordname::name(0, None, false), None);
    assert_eq!(chordname::name(0b0000_0000_0011, Some(0), false), None);
    assert_eq!(chordname::name(0xfff, Some(0), false), None);
}

#[test]
fn bits_above_eleven_are_ignored() {
    assert_eq!(
        chordname::name(0xf000 | 0b0000_1001_0001, Some(0), false).map(|name| name.root),
        PitchClass::new(0),
    );
}
