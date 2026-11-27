mod common;

use cleo_theory::romantext::{self, Analysis, Event, SkipReason, Skipped, TimeSignature};
use cleo_theory::{Key, PitchClass, roman};

const FIXTURES: [&str; 3] = ["blues", "modulation", "siciliana"];

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/data/romantext/{name}.rntxt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("cannot read {path}: {error}"))
}

fn key(tonic: u8, minor: bool) -> Key {
    Key {
        tonic: PitchClass::new(tonic).expect("pitch class below 12"),
        minor,
    }
}

fn event(measure: u32, offset: u32, key: Key, figure: Option<&str>) -> Event {
    Event {
        measure,
        offset,
        key,
        figure: figure.map(str::to_owned),
    }
}

#[test]
fn every_fixture_matches_music21() {
    let rows = common::read_tsv("romantext.tsv");
    for name in FIXTURES {
        let (analysis, skipped) = romantext::parse(&fixture(name));
        assert_eq!(skipped, [], "{name}");
        let actual: Vec<Vec<String>> = analysis
            .events
            .iter()
            .map(|event| {
                let mut fields = vec![
                    name.to_owned(),
                    event.measure.to_string(),
                    event.offset.to_string(),
                ];
                match &event.figure {
                    Some(figure) => {
                        let chord = roman::parse(figure, event.key).expect(figure);
                        let mode = if event.key.minor { "minor" } else { "major" };
                        let pitch_classes: Vec<String> = (0..12)
                            .filter(|pc| (chord.pitch_classes & (1 << pc)) != 0)
                            .map(|pc: u8| pc.to_string())
                            .collect();
                        fields.extend([
                            event.key.tonic.value().to_string(),
                            mode.to_owned(),
                            figure.clone(),
                            pitch_classes.join(","),
                        ]);
                    }
                    None => fields.extend(["-", "-", "NC", "-"].map(str::to_owned)),
                }
                fields
            })
            .collect();
        let expected: Vec<Vec<String>> =
            rows.iter().filter(|row| row[0] == name).cloned().collect();
        assert_eq!(actual, expected, "{name}");
    }
}

#[test]
fn writing_and_reading_back_gives_the_same_analysis() {
    for name in FIXTURES {
        let (analysis, _) = romantext::parse(&fixture(name));
        let written = romantext::write(&analysis);
        assert_eq!(
            romantext::parse(&written),
            (analysis, vec![]),
            "{name}:\n{written}"
        );
    }
}

#[test]
fn the_writer_spells_beats_that_read_back_exactly() {
    let c_major = key(0, false);
    let analysis = Analysis {
        events: [0, 120, 160, 200, 240, 320]
            .into_iter()
            .map(|offset| event(1, offset, c_major, Some("I")))
            .collect(),
        ..Analysis::default()
    };
    let written = romantext::write(&analysis);
    assert_eq!(
        written,
        "m1 C: I b1.25 I b1.33 I b1.33.25 I b1.5 I b1.67 I\n"
    );
    assert_eq!(romantext::parse(&written), (analysis, vec![]));
}

#[test]
fn the_writer_expands_copies() {
    let (analysis, _) = romantext::parse(&fixture("siciliana"));
    let written = romantext::write(&analysis);
    assert!(!written.contains('='), "{written}");
    assert!(written.contains("\nm6 i b2 V7/III\n"), "{written}");
}

#[test]
fn chords_lie_on_one_time_line() {
    let (analysis, _) = romantext::parse(&fixture("siciliana"));
    let chords = analysis
        .chords()
        .expect("the fixture's figures are in the subset");
    let a_minor = key(9, true);
    assert_eq!(chords[4].start, 1440 + 720);
    assert_eq!(chords[4].key, a_minor);
    assert_eq!(chords[4].chord, roman::parse("V7/III", a_minor).ok());
    let no_chord = chords
        .iter()
        .find(|chord| chord.chord.is_none())
        .expect("measure 4 has NC");
    assert_eq!(no_chord.start, 3 * 1440 + 720);
}

#[test]
fn constructs_outside_the_subset_are_skipped_and_reported() {
    let text = "Title: Skipped constructs
Analyst: nobody
Time Signature: 3/4
Sixth Minor: flat
just text
Time Signature: 7/7
m1 C: I b2 KS-1 V b3 ( IV )
m1var1 I b2 ii
m2 ||: vi G: ii b2 V9 b3 V :||
m3 I b7 IV b2 V b1 vi b3 ?(Bb: IV ?)Bb: ||
m3 V
m4a I
m5-6 I
m5 = m9
m5 F#b: I
m6 b1. V
m7 NC
";
    let (analysis, skipped) = romantext::parse(text);
    let skip = |line, token: &str, reason| Skipped {
        line,
        token: token.to_owned(),
        reason,
    };
    assert_eq!(
        skipped,
        [
            skip(2, "Analyst: nobody", SkipReason::Tag),
            skip(4, "Sixth Minor: flat", SkipReason::Tag),
            skip(5, "just text", SkipReason::Tag),
            skip(6, "Time Signature: 7/7", SkipReason::TimeSignature),
            skip(7, "KS-1", SkipReason::KeySignature),
            skip(7, "(", SkipReason::Mark),
            skip(7, ")", SkipReason::Mark),
            skip(8, "m1var1 I b2 ii", SkipReason::Variant),
            skip(9, "||:", SkipReason::Mark),
            skip(9, "ii", SkipReason::Pivot),
            skip(9, "V9", SkipReason::Figure),
            skip(9, ":||", SkipReason::Mark),
            skip(10, "b7", SkipReason::Beat),
            skip(10, "IV", SkipReason::Beat),
            skip(10, "vi", SkipReason::Beat),
            skip(10, "?(Bb:", SkipReason::OptionalKey),
            skip(10, "?)Bb:", SkipReason::OptionalKey),
            skip(10, "||", SkipReason::Mark),
            skip(11, "m3 V", SkipReason::MeasureNumber),
            skip(12, "m4a I", SkipReason::RepeatEnding),
            skip(13, "m5-6 I", SkipReason::Copy),
            skip(14, "m5 = m9", SkipReason::Copy),
            skip(15, "F#b:", SkipReason::Key),
            skip(16, "b1.", SkipReason::Beat),
            skip(16, "V", SkipReason::Beat),
        ],
    );
    let (c_major, g_major) = (key(0, false), key(7, false));
    assert_eq!(
        analysis,
        Analysis {
            title: "Skipped constructs".to_owned(),
            composer: String::new(),
            time_signatures: vec![(1, TimeSignature::new(3, 4).expect("3/4"))],
            events: vec![
                event(1, 0, c_major, Some("I")),
                event(1, 480, c_major, Some("V")),
                event(1, 960, c_major, Some("IV")),
                event(2, 0, c_major, Some("vi")),
                event(2, 960, g_major, Some("V")),
                event(3, 0, g_major, Some("I")),
                event(3, 480, g_major, Some("V")),
                event(3, 960, g_major, Some("IV")),
                event(5, 0, g_major, Some("I")),
                event(7, 0, g_major, None),
            ],
        },
    );
    assert_eq!(
        romantext::parse(&romantext::write(&analysis)),
        (analysis, vec![])
    );
}

#[test]
fn a_copy_rekeys_like_music21() {
    let text = "m1 C: I b3 V
m2 G: I b2 C: vi G: ii b3 V
m3-4 = m1-2
";
    let (analysis, skipped) = romantext::parse(text);
    assert_eq!(skipped.len(), 1);
    let keys: Vec<u8> = analysis
        .events
        .iter()
        .map(|event| event.key.tonic.value())
        .collect();
    assert_eq!(keys, [0, 0, 7, 0, 7, 0, 0, 7, 0, 0]);
}
