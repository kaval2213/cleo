mod common;

use cleo_theory::roman::{self, Chord, RomanError};
use cleo_theory::{Key, PitchClass};

fn pitch_class(field: &str) -> PitchClass {
    PitchClass::new(field.parse().expect("pitch class number")).expect("pitch class below 12")
}

fn key(tonic: u8, minor: bool) -> Key {
    Key {
        tonic: PitchClass::new(tonic).expect("pitch class below 12"),
        minor,
    }
}

#[test]
fn every_figure_matches_music21() {
    let rows = common::read_tsv("roman.tsv");
    let failures: Vec<String> = rows
        .iter()
        .filter_map(|row| {
            let key = Key {
                tonic: pitch_class(&row[0]),
                minor: row[1] == "minor",
            };
            let expected = Chord {
                root: pitch_class(&row[3]),
                bass: pitch_class(&row[4]),
                pitch_classes: row[5]
                    .split(',')
                    .fold(0, |set, pc| set | (1 << pitch_class(pc).value())),
            };
            let actual = roman::parse(&row[2], key);
            (actual != Ok(expected)).then(|| {
                format!(
                    "{} {}: {}: {actual:?} against music21's {expected:?}",
                    row[0], row[1], row[2]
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
fn figures_outside_the_subset_are_errors() {
    for figure in [
        "",
        "It6",
        "N6",
        "Cad64",
        "V9",
        "V13",
        "V/",
        "viio6/",
        "I[#5]",
        "bVII7[maj7]",
        "I[no1][no3][no5]",
        "Vi",
        "V[no]",
        "X",
    ] {
        assert_eq!(
            roman::parse(figure, key(0, false)),
            Err(RomanError(figure.to_owned())),
            "{figure}",
        );
    }
}

#[test]
fn a_dash_after_the_slash_is_a_flat_secondary() {
    let c_major = key(0, false);
    assert_eq!(
        roman::parse("V7/-VI", c_major),
        roman::parse("V7/bVI", c_major)
    );
}

#[test]
fn beatrice_step_is_the_root_with_the_third() {
    let c_major = key(0, false);
    let step = |figure| roman::parse(figure, c_major).expect(figure).beatrice_step();
    assert_eq!(step("V7"), key(7, false));
    assert_eq!(step("ii65"), key(2, true));
    assert_eq!(step("viio7/V"), key(6, true));
    assert_eq!(step("I[no3]"), key(0, false));
}
