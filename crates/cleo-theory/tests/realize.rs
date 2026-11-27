mod common;

use cleo_theory::realize::{
    self, MAX_KEY, MAX_UPPER_SEPARATION, Ranges, RealizeError, hidden_fifths, hidden_octaves,
    parallel_fifths, parallel_octaves, voice_crossing, voice_overlap,
};
use cleo_theory::roman::{self, Chord};
use cleo_theory::{Key, PitchClass, romantext};

const F2: u8 = 41;
const G2: u8 = 43;
const B2: u8 = 47;
const C3: u8 = 48;
const D3: u8 = 50;
const E3: u8 = 52;
const F3: u8 = 53;
const G3: u8 = 55;
const A3: u8 = 57;
const B3: u8 = 59;
const C4: u8 = 60;
const D4: u8 = 62;
const E4: u8 = 64;
const F4: u8 = 65;
const G4: u8 = 67;
const A4: u8 = 69;
const B4: u8 = 71;
const C5: u8 = 72;
const E5: u8 = 76;
const F5: u8 = 77;
const G5: u8 = 79;
const A_FLAT5: u8 = 80;
const A5: u8 = 81;
const B5: u8 = 83;
const C6: u8 = 84;
const D6: u8 = 86;
const E6: u8 = 88;
const A6: u8 = 93;

// The voicings of the doctests in music21/figuredBass/possibility.py, reversed to bass first.

#[test]
fn voice_crossing_matches_the_doctests() {
    assert!(voice_crossing(&[E4, G5, C5]));
    assert!(!voice_crossing(&[C4, E4, C5]));
}

#[test]
fn upper_parts_within_limit_matches_the_doctests() {
    assert!(realize::upper_parts_within_limit(
        &[C3, E4, G4, C5],
        MAX_UPPER_SEPARATION,
    ));
    assert!(!realize::upper_parts_within_limit(
        &[C3, E3, G4, C5],
        MAX_UPPER_SEPARATION,
    ));
}

#[test]
fn pitches_within_limit_matches_the_doctests() {
    assert!(realize::pitches_within_limit(&[G2, D4, F5, B5], MAX_KEY));
    assert!(!realize::pitches_within_limit(&[C3, C4, E5, C6], MAX_KEY));
}

#[test]
fn parallel_fifths_matches_the_doctests() {
    assert!(parallel_fifths(&[C3, G3, B4], &[D3, A3, A4]));
    assert!(!parallel_fifths(&[C3, G3, B4], &[D3, F3, A4]));
}

#[test]
fn parallel_octaves_matches_the_doctests() {
    assert!(parallel_octaves(&[C3, G3, C4], &[D3, A3, D4]));
    assert!(!parallel_octaves(&[C3, G3, C4], &[D3, A3, B3]));
}

#[test]
fn hidden_fifths_matches_the_doctests() {
    assert!(hidden_fifths(&[C3, E3, E5], &[D3, F3, A5]));
    assert!(!hidden_fifths(&[C3, E3, E5], &[D3, F3, A_FLAT5]));
    assert!(!hidden_fifths(&[C3, E3, E6], &[D3, F3, A5]));
}

#[test]
fn hidden_octaves_matches_the_doctests() {
    assert!(hidden_octaves(&[C3, E3, A5], &[D3, F3, D6]));
    assert!(!hidden_octaves(&[C3, E3, A6], &[D3, F3, D6]));
}

#[test]
fn voice_overlap_matches_the_doctests() {
    assert!(voice_overlap(&[C4, E4, G4, C5], &[D4, D4, F4, F4]));
    assert!(!voice_overlap(&[C4, E4, G4, C5], &[D4, D4, F4, B4]));
    assert!(!voice_crossing(&[C4, E4, G4, C5]));
    assert!(!voice_crossing(&[D4, D4, F4, F4]));
}

#[test]
fn rules_are_stricter_than_music21_without_spelling() {
    assert!(
        parallel_octaves(&[C3, E4, E4, G4], &[D3, F4, F4, A4]),
        "parallel unisons, which music21 allows",
    );
    assert!(
        hidden_fifths(&[B2, B3, D4, F4], &[C3, C4, E4, G4]),
        "similar motion from a diminished fifth B–F into a fifth, which music21 allows",
    );
}

fn key(tonic: u8, minor: bool) -> Key {
    Key {
        tonic: PitchClass::new(tonic).expect("pitch class below 12"),
        minor,
    }
}

fn chords(figures: &str, key: Key) -> Vec<Chord> {
    figures
        .split(' ')
        .map(|figure| roman::parse(figure, key).expect(figure))
        .collect()
}

fn progressions() -> Vec<(String, Vec<Chord>)> {
    let mut progressions = Vec::new();
    for name in ["blues", "modulation", "siciliana"] {
        let path = format!(
            "{}/tests/data/romantext/{name}.rntxt",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).expect(&path);
        let timed = romantext::parse(&text).0.chords().expect(name);
        progressions.push((
            name.to_owned(),
            timed.iter().filter_map(|timed| timed.chord).collect(),
        ));
    }
    for (line, row) in common::read_tsv("progressions.tsv").iter().enumerate() {
        let minor = row[1] == "minor";
        let tonic = row[0].parse().expect("tonic pitch class");
        progressions.push((
            format!("progressions:{line}"),
            chords(&row[2], key(tonic, minor)),
        ));
    }
    progressions
}

#[test]
fn i_iv_v_i_in_c_major_is_the_logged_voicing() {
    let voicings = realize::realize(&chords("I IV V I", key(0, false)), Ranges::CHORALE);
    assert_eq!(
        voicings,
        Ok(vec![
            [C3, G3, C4, E4],
            [F2, A3, C4, F4],
            [G2, G3, B3, D4],
            [C3, G3, C4, E4],
        ]),
    );
}

#[test]
fn every_progression_keeps_every_rule() {
    for (name, chords) in progressions() {
        let voicings = realize::realize(&chords, Ranges::CHORALE).expect(&name);
        assert_eq!(voicings.len(), chords.len(), "{name}");
        for (voicing, chord) in voicings.iter().zip(&chords) {
            let sounding = voicing.iter().fold(0, |set, &key| set | (1 << (key % 12)));
            assert_eq!(voicing[0] % 12, chord.bass.value(), "{name} {voicing:?}");
            assert_eq!(sounding & !chord.pitch_classes, 0, "{name} {voicing:?}");
            assert!(!voice_crossing(voicing), "{name} {voicing:?}");
            assert!(
                realize::upper_parts_within_limit(voicing, MAX_UPPER_SEPARATION),
                "{name} {voicing:?}",
            );
            assert!(
                realize::pitches_within_limit(voicing, MAX_KEY),
                "{name} {voicing:?}"
            );
        }
        for pair in voicings.windows(2) {
            let (from, to) = (&pair[0], &pair[1]);
            let broken = parallel_fifths(from, to)
                || parallel_octaves(from, to)
                || hidden_fifths(from, to)
                || hidden_octaves(from, to)
                || voice_overlap(from, to);
            assert!(!broken, "{name} {from:?} -> {to:?}");
        }
    }
}

#[test]
fn a_chord_outside_the_ranges_is_named() {
    let ranges = Ranges {
        lowest: [40, 48, 55, 60],
        highest: [41, 67, 72, 79],
    };
    assert_eq!(
        realize::realize(&chords("IV I", key(0, false)), ranges),
        Err(RealizeError::NoVoicing { chord: 1 }),
    );
}

#[test]
fn a_pair_with_no_allowed_motion_is_named() {
    let ranges = Ranges {
        lowest: [C3, G3, C4, E4],
        highest: [D3, A3, D4, F4],
    };
    let c_major = chords("I", key(0, false))[0];
    let d_minor = chords("ii", key(0, false))[0];
    assert_eq!(
        realize::realize(&[c_major, c_major, d_minor], ranges),
        Err(RealizeError::NoTransition { from: 1 }),
    );
}

#[test]
fn no_chords_have_no_voicings() {
    assert_eq!(realize::realize(&[], Ranges::CHORALE), Ok(Vec::new()));
}
