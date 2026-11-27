use cleo_theory::gm::{Language, percussion_name, program_class};

#[test]
fn percussion_keys_have_general_midi_names() {
    assert_eq!(percussion_name(38), Some("Acoustic Snare"));
    assert_eq!(percussion_name(39), Some("Hand Clap"));
    assert_eq!(percussion_name(54), Some("Tambourine"));
    assert_eq!(percussion_name(26), None);
    assert_eq!(percussion_name(88), None);
}

#[test]
fn programs_map_to_instrument_classes() {
    assert_eq!(program_class(0).map(|class| class.class), Some("Piano"));
    assert_eq!(program_class(127).map(|class| class.class), Some("Sampler"));
    assert_eq!(program_class(128), None);
}

#[test]
fn a_class_is_named_in_six_languages() {
    let harpsichord = program_class(6).expect("program 6 has a class");
    let names = [
        Language::English,
        Language::French,
        Language::German,
        Language::Italian,
        Language::Russian,
        Language::Spanish,
    ]
    .map(|language| harpsichord.name(language));
    assert_eq!(
        names,
        [
            Some("harpsichord"),
            Some("clavecin"),
            Some("arpicordo"),
            Some("arpicordo"),
            Some("chembalo"),
            Some("clave"),
        ],
    );
    let glockenspiel = program_class(9).expect("program 9 has a class");
    assert_eq!(glockenspiel.name(Language::English), Some("glockenspiel"));
    assert_eq!(
        program_class(4).and_then(|class| class.name(Language::Spanish)),
        None
    );
}
