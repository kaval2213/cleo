//! The progression assistant's window: Roman numeral figures in a key, their chord names and
//! their four-part realization.

use crate::dialogs::note_name;
use crate::keys;
use crate::strings::Strings;
use crate::theme::palette;
use crate::tool_bar::flats;
use cleo_model::Step;
use cleo_theory::chordname::{self, spell};
use cleo_theory::realize::{Ranges, RealizeError, realize};
use cleo_theory::roman::{self, Chord, RomanError};
use cleo_theory::{Key, PitchClass};
use egui::{ComboBox, Context, RichText, TextEdit, Ui, Window};

/// What the window keeps between frames; one per song, not saved.
pub(crate) struct AssistantWindow {
    pub(crate) open: bool,
    /// The key as a step: its tonic and mode, no octave.
    pub(crate) key: Step,
    pub(crate) figures: String,
    /// 1 or 2.
    pub(crate) chords_per_bar: u8,
    progression: Option<Progression>,
}

/// The figures and key a progression was made of, and what they gave.
struct Progression {
    figures: String,
    key: Step,
    chords: Vec<(String, Result<Chord, RomanError>)>,
    /// One voicing a parsed chord, bass first.
    voicings: Result<Vec<[u8; 4]>, RealizeError>,
}

impl Progression {
    fn new(figures: &str, key: Step) -> Self {
        let theory_key = Key {
            tonic: PitchClass::of_midi_key(key.key),
            minor: key.minor,
        };
        let chords: Vec<_> = (figures.split_whitespace())
            .map(|figure| (figure.to_owned(), roman::parse(figure, theory_key)))
            .collect();
        let parsed: Vec<Chord> = (chords.iter())
            .filter_map(|(_, chord)| chord.as_ref().ok().copied())
            .collect();
        Self {
            figures: figures.to_owned(),
            key,
            voicings: realize(&parsed, Ranges::CHORALE),
            chords,
        }
    }

    /// The parsed chords' figures, in the order `realize` counts them.
    fn parsed_figures(&self) -> Vec<&str> {
        (self.chords.iter())
            .filter(|(_, chord)| chord.is_ok())
            .map(|(figure, _)| figure.as_str())
            .collect()
    }
}

impl AssistantWindow {
    pub(crate) fn new(key: Step) -> Self {
        Self {
            open: true,
            key: Step {
                octave: false,
                ..key
            },
            figures: String::new(),
            chords_per_bar: 1,
            progression: None,
        }
    }

    /// The progression of the current figures and key, made again only when they changed.
    fn progression(&mut self) -> &Progression {
        let stale = (self.progression.as_ref())
            .is_none_or(|made| (made.figures != self.figures) || (made.key != self.key));
        if stale {
            self.progression = Some(Progression::new(&self.figures, self.key));
        }
        self.progression.as_ref().expect("made above")
    }
}

/// The floating window; Play and Place are not here yet.
pub(crate) fn window(ctx: &Context, strings: &Strings, assistant: &mut AssistantWindow) {
    let mut open = assistant.open;
    Window::new(strings.get(keys::ASSISTANT))
        .open(&mut open)
        .show(ctx, |ui| view(ui, strings, assistant));
    assistant.open = open;
}

pub(crate) fn view(ui: &mut Ui, strings: &Strings, assistant: &mut AssistantWindow) {
    ui.horizontal(|ui| {
        let label = ui.label(strings.get(keys::ASSISTANT_KEY));
        let key = &mut assistant.key;
        ComboBox::from_id_salt(label.id)
            .selected_text(spell(PitchClass::of_midi_key(key.key), flats(*key)))
            .show_ui(ui, |ui| {
                for tonic in 0..12 {
                    let name = spell(
                        PitchClass::of_midi_key(tonic),
                        flats(Step { key: tonic, ..*key }),
                    );
                    ui.selectable_value(&mut key.key, tonic, name);
                }
            })
            .response
            .labelled_by(label.id);
        ui.selectable_value(&mut key.minor, false, strings.get(keys::ASSISTANT_MAJOR));
        ui.selectable_value(&mut key.minor, true, strings.get(keys::ASSISTANT_MINOR));
    });
    ui.horizontal(|ui| {
        let label = ui.label(strings.get(keys::ASSISTANT_FIGURES));
        let field = TextEdit::singleline(&mut assistant.figures).hint_text("ii65 V7 I");
        ui.add(field).labelled_by(label.id);
    });
    ui.horizontal(|ui| {
        ui.label(strings.get(keys::ASSISTANT_CHORDS_PER_BAR));
        for count in [1, 2] {
            ui.selectable_value(&mut assistant.chords_per_bar, count, count.to_string());
        }
    });
    let error = palette(ui).error;
    let progression = assistant.progression();
    let flats = flats(progression.key);
    let voicings = progression.voicings.as_ref().ok();
    let mut parsed = 0;
    ui.horizontal_wrapped(|ui| {
        for (figure, chord) in &progression.chords {
            ui.vertical(|ui| match chord {
                Ok(chord) => {
                    let bass = Some(chord.bass.value());
                    let name = chordname::name(chord.pitch_classes, bass, flats)
                        .map_or_else(|| figure.clone(), |name| name.to_string());
                    ui.label(RichText::new(name).strong()).on_hover_text(figure);
                    if let Some(voicing) = voicings.map(|voicings| voicings[parsed]) {
                        for &key in voicing.iter().rev() {
                            ui.label(note_name(key));
                        }
                    }
                    parsed += 1;
                }
                Err(RomanError(figure)) => {
                    let tooltip = strings.format(
                        keys::ASSISTANT_UNSUPPORTED,
                        &[("figure", figure.clone().into())],
                    );
                    ui.label(RichText::new(figure).color(error))
                        .on_hover_text(tooltip);
                }
            });
        }
    });
    if let Err(failure) = progression.voicings {
        ui.colored_label(
            error,
            failure_text(strings, &progression.parsed_figures(), failure),
        );
    }
}

/// "No voice leading from V7 to vi", "No voicing for V7": `figures` are the parsed chords'.
fn failure_text(strings: &Strings, figures: &[&str], failure: RealizeError) -> String {
    match failure {
        RealizeError::NoTransition { from } => strings.format(
            keys::ASSISTANT_NO_TRANSITION,
            &[
                ("from", figures[from].into()),
                ("to", figures[from + 1].into()),
            ],
        ),
        RealizeError::NoVoicing { chord } => strings.format(
            keys::ASSISTANT_NO_VOICING,
            &[("figure", figures[chord].into())],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct Bench {
        strings: Strings,
        assistant: AssistantWindow,
    }

    const C_MAJOR: Step = Step {
        key: 0,
        minor: false,
        octave: false,
    };

    fn harness(figures: &str) -> Harness<'static, Bench> {
        let mut assistant = AssistantWindow::new(C_MAJOR);
        assistant.figures = figures.to_owned();
        let bench = Bench {
            strings: Strings::english(),
            assistant,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, bench: &mut Bench| view(ui, &bench.strings, &mut bench.assistant),
            bench,
        );
        harness.run();
        harness
    }

    /// The note names under the chips, a column a chord, soprano first.
    fn columns(harness: &Harness<'_, Bench>) -> Vec<Vec<String>> {
        let progression = harness.state().assistant.progression.as_ref().unwrap();
        let voicings = progression.voicings.as_ref().unwrap();
        (voicings.iter())
            .map(|voicing| voicing.iter().rev().map(|&key| note_name(key)).collect())
            .collect()
    }

    #[test]
    fn ii65_v7_i_shows_its_chord_names() {
        let harness = harness("ii65 V7 I");
        for name in ["Dm7/F", "G7", "C"] {
            assert!(harness.query_by_label(name).is_some(), "{name}");
        }
    }

    #[test]
    fn figure_outside_the_subset_is_marked_and_the_rest_realize() {
        let harness = harness("I Ger65 V I");
        assert!(harness.query_by_label("Ger65").is_some());
        let progression = harness.state().assistant.progression.as_ref().unwrap();
        assert_eq!(progression.parsed_figures(), ["I", "V", "I"]);
        assert_eq!(progression.voicings.as_ref().map(Vec::len), Ok(3));
    }

    #[test]
    fn i_iv_v_i_realizes_as_the_example() {
        let harness = harness("I IV V I");
        let expected = [
            ["E4", "C4", "G3", "C3"],
            ["F4", "C4", "A3", "F2"],
            ["D4", "B3", "G3", "G2"],
            ["E4", "C4", "G3", "C3"],
        ];
        assert_eq!(columns(&harness), expected);
        assert_eq!(harness.query_all_by_label("E4").count(), 2, "drawn");
        assert!(harness.query_by_label("F2").is_some());
    }

    #[test]
    fn a_key_change_makes_the_progression_again() {
        let mut harness = harness("V7");
        harness.state_mut().assistant.key = Step {
            key: 9,
            minor: true,
            octave: false,
        };
        harness.run();
        assert!(harness.query_by_label("E7").is_some(), "V7 of A minor");
    }

    #[test]
    fn failure_line_names_the_pair_or_the_chord() {
        let strings = Strings::english();
        let figures = ["I", "V7", "vi"];
        let pair = RealizeError::NoTransition { from: 1 };
        assert_eq!(
            failure_text(&strings, &figures, pair),
            "No voice leading from V7 to vi",
        );
        let chord = RealizeError::NoVoicing { chord: 1 };
        assert_eq!(failure_text(&strings, &figures, chord), "No voicing for V7");
    }
}
