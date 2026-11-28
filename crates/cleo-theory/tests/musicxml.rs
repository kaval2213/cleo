use cleo_theory::musicxml::{self, MusicXmlError, Part, Score};
use cleo_theory::{Key, Note, PitchClass, tiny};

fn score(notes: Vec<Note>) -> Score {
    Score {
        title: "test".to_owned(),
        parts: vec![Part {
            name: "piano".to_owned(),
            notes,
        }],
        bar_sixteenths: vec![16],
        tempo: 120,
        key: Key {
            tonic: PitchClass::of_midi_key(0),
            minor: false,
        },
    }
}

fn note(start: u32, length: u32, key: u8) -> Note {
    Note {
        start,
        length,
        key,
        velocity: 64,
    }
}

/// Each `<note>` as `duration type [chord] [stop] [start]`, rests as `rest duration type`.
fn summary(xml: &str) -> Vec<String> {
    xml.split("<note>")
        .skip(1)
        .map(|block| {
            let block = &block[..block.find("</note>").expect("closed note")];
            let between = |open: &str, close: &str| {
                let from = block.find(open).expect(open) + open.len();
                block[from..from + block[from..].find(close).expect(close)].to_owned()
            };
            let mut words = Vec::new();
            if block.contains("<rest/>") {
                words.push("rest".to_owned());
            }
            words.push(between("<duration>", "</duration>"));
            words.push(between("<type>", "</type>"));
            for (marker, word) in [
                ("<dot/>", "dot"),
                ("<chord/>", "chord"),
                ("<tie type=\"stop\"/>", "stop"),
                ("<tie type=\"start\"/>", "start"),
            ] {
                if block.contains(marker) {
                    words.push(word.to_owned());
                }
            }
            words.join(" ")
        })
        .collect()
}

#[test]
fn a_chord_across_a_bar_line_is_two_tied_chords() {
    let xml = musicxml::write(&score(vec![note(1440, 960, 64), note(1440, 960, 60)]))
        .expect("on the grid");
    assert_eq!(
        summary(&xml),
        [
            "rest 1440 half dot",
            "480 quarter start",
            "480 quarter chord start",
            "480 quarter stop",
            "480 quarter chord stop",
            "rest 1440 half dot",
        ],
    );
    assert_eq!(xml.matches("<measure ").count(), 2);
}

#[test]
fn five_sixteenths_are_a_quarter_tied_to_a_sixteenth() {
    let xml = musicxml::write(&score(vec![note(0, 600, 60)])).expect("on the grid");
    assert_eq!(summary(&xml)[..2], ["480 quarter start", "120 16th stop"],);
}

#[test]
fn the_output_of_a_tiny_string_equals_the_golden_file() {
    let xml =
        musicxml::write(&score(tiny::parse("4/4 c2. d#2 e4").expect("tiny"))).expect("on the grid");
    let golden = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/musicxml/golden.musicxml",
    ))
    .expect("tests/data/musicxml/golden.musicxml");
    assert_eq!(xml, golden);
}

#[test]
fn text_is_escaped_and_control_characters_dropped() {
    let mut input = score(Vec::new());
    input.title = "Rock & <Roll>".to_owned();
    input.parts[0].name = "Bass\0".to_owned();
    let xml = musicxml::write(&input).expect("empty part");
    assert!(xml.contains("<work-title>Rock &amp; &lt;Roll&gt;</work-title>"));
    assert!(xml.contains("<part-name>Bass</part-name>"));
    assert_eq!(summary(&xml), ["rest 1920 whole"]);
}

#[test]
fn the_key_signature_counts_fifths() {
    let cases = [
        (0, false, "0"),
        (7, false, "1"),
        (6, false, "-6"),
        (1, false, "-5"),
        (9, true, "0"),
        (3, true, "-6"),
        (4, true, "1"),
    ];
    for (tonic, minor, fifths) in cases {
        let mut input = score(Vec::new());
        input.key = Key {
            tonic: PitchClass::new(tonic).expect("pitch class"),
            minor,
        };
        let xml = musicxml::write(&input).expect("empty part");
        assert!(
            xml.contains(&format!("<fifths>{fifths}</fifths>")),
            "{tonic} {minor}",
        );
    }
}

#[test]
fn bar_lengths_are_written_where_they_change_and_the_last_holds() {
    let mut input = score(vec![note(1200, 1200, 60)]);
    input.bar_sixteenths = vec![12, 6];
    let xml = musicxml::write(&input).expect("on the grid");
    let times: Vec<_> = (xml.match_indices("<time>"))
        .map(|(at, _)| &xml[at..at + 48])
        .collect();
    assert_eq!(
        times,
        [
            "<time><beats>3</beats><beat-type>4</beat-type></",
            "<time><beats>3</beats><beat-type>8</beat-type></",
        ],
    );
    assert_eq!(xml.matches("<measure ").count(), 3, "3/4, 3/8, 3/8");
    assert_eq!(
        summary(&xml),
        [
            "rest 960 half",
            "rest 240 eighth",
            "240 eighth start",
            "720 quarter dot stop start",
            "240 eighth stop",
            "rest 480 quarter",
        ],
    );
}

#[test]
fn each_error_names_its_note() {
    let mut no_parts = score(Vec::new());
    no_parts.parts.clear();
    assert_eq!(musicxml::write(&no_parts), Err(MusicXmlError::NoParts));
    let mut empty_bar = score(Vec::new());
    empty_bar.bar_sixteenths = vec![16, 0];
    assert_eq!(musicxml::write(&empty_bar), Err(MusicXmlError::EmptyBar));
    empty_bar.bar_sixteenths.clear();
    assert_eq!(musicxml::write(&empty_bar), Err(MusicXmlError::EmptyBar));
    let cases = [
        (
            vec![note(60, 120, 60)],
            MusicXmlError::OffGrid {
                part: 0,
                note: note(60, 120, 60),
            },
        ),
        (
            vec![note(0, 180, 60)],
            MusicXmlError::OffGrid {
                part: 0,
                note: note(0, 180, 60),
            },
        ),
        (
            vec![note(0, 0, 60)],
            MusicXmlError::OffGrid {
                part: 0,
                note: note(0, 0, 60),
            },
        ),
        (
            vec![note(0, 120, 11)],
            MusicXmlError::KeyBelowOctaveZero {
                part: 0,
                note: note(0, 120, 11),
            },
        ),
        (
            vec![
                note(0, 480, 60),
                note(0, 600, 62),
                note(0, 720, 64),
                note(120, 240, 65),
                note(240, 120, 67),
            ],
            MusicXmlError::TooManyVoices {
                part: 0,
                note: note(240, 120, 67),
            },
        ),
    ];
    for (notes, error) in cases {
        assert_eq!(musicxml::write(&score(notes)), Err(error));
    }
}

#[test]
fn overlapping_notes_go_to_voices_written_after_a_backup() {
    let xml = musicxml::write(&score(vec![
        note(0, 1920, 60),
        note(0, 960, 64),
        note(0, 960, 64),
        note(960, 480, 65),
        note(2400, 480, 67),
    ]))
    .expect("three voices");
    let voices: Vec<&str> = xml
        .split("<voice>")
        .skip(1)
        .map(|rest| &rest[..1])
        .collect();
    assert_eq!(
        voices,
        ["1", "1", "1", "2", "2", "3", "1", "1", "1"],
        "bar 1: E4, F4 and a rest in voice 1, the second E4 and a rest in voice 2, C4 in \
         voice 3; bar 2 has one voice",
    );
    assert_eq!(
        xml.matches("<backup><duration>1920</duration></backup>")
            .count(),
        2,
    );
}

#[test]
fn pitches_take_the_spelling_of_the_key() {
    let cases = [
        (
            0,
            false,
            [61, 63, 66, 68, 70],
            ["D-1", "E-1", "G-1", "A-1", "B-1"],
        ),
        (
            7,
            false,
            [61, 63, 65, 68, 70],
            ["C1", "D1", "F", "G1", "A1"],
        ),
        (6, false, [59, 65, 62, 64, 69], ["C-1", "F", "D", "E", "A"]),
        (6, true, [61, 64, 65, 66, 60], ["C1", "E", "E1", "F1", "C"]),
        (
            7,
            true,
            [66, 65, 70, 63, 68],
            ["F1", "F", "B-1", "E-1", "A-1"],
        ),
        (8, true, [67, 66, 71, 61, 68], ["F2", "F1", "B", "C1", "G1"]),
        (
            6,
            false,
            [64, 65, 66, 71, 72],
            ["E", "F", "G-1", "C-1", "C"],
        ),
    ];
    for (tonic, minor, keys, spelled) in cases {
        let mut input = score(keys.iter().map(|&key| note(0, 480, key)).collect());
        input.parts[0]
            .notes
            .iter_mut()
            .enumerate()
            .for_each(|(index, n)| {
                n.start = 480 * u32::try_from(index).expect("five notes");
            });
        input.key = Key {
            tonic: PitchClass::new(tonic).expect("pitch class"),
            minor,
        };
        let xml = musicxml::write(&input).expect("on the grid");
        let written: Vec<String> = xml
            .split("<pitch>")
            .skip(1)
            .map(|block| {
                let step = &block[block.find("<step>").expect("step") + 6..][..1];
                let alter = block[..block.find("</pitch>").expect("pitch")]
                    .split_once("<alter>")
                    .map_or("", |(_, rest)| &rest[..rest.find('<').expect("alter")]);
                format!("{step}{alter}")
            })
            .collect();
        assert_eq!(written, spelled, "{tonic} {minor}");
    }
}

#[test]
fn a_flat_or_sharp_across_the_octave_line_keeps_its_letters_octave() {
    let mut input = score(vec![note(0, 480, 59), note(480, 480, 65)]);
    input.key = Key {
        tonic: PitchClass::new(6).expect("pitch class"),
        minor: false,
    };
    let xml = musicxml::write(&input).expect("on the grid");
    assert!(xml.contains("<step>C</step><alter>-1</alter><octave>4</octave>"));
    input.key.tonic = PitchClass::new(1).expect("pitch class");
    input.key.minor = true;
    input.parts[0].notes = vec![note(0, 480, 60)];
    let xml = musicxml::write(&input).expect("on the grid");
    assert!(xml.contains("<step>B</step><alter>1</alter><octave>3</octave>"));
}

#[test]
fn a_part_below_middle_c_on_average_gets_a_bass_clef() {
    let low =
        musicxml::write(&score(vec![note(0, 480, 48), note(480, 480, 71)])).expect("on the grid");
    assert!(low.contains("<clef><sign>F</sign><line>4</line></clef>"));
    let middle =
        musicxml::write(&score(vec![note(0, 480, 48), note(480, 480, 72)])).expect("on the grid");
    assert!(middle.contains("<clef><sign>G</sign><line>2</line></clef>"));
}
