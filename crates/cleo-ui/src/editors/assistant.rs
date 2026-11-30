//! The progression assistant's window: Roman numeral figures in a key, their chord names and
//! their four-part realization, played through a track and placed into the song.

use crate::dialogs::note_name;
use crate::keys;
use crate::strings::Strings;
use crate::theme::palette;
use crate::tool_bar::flats;
use cleo_engine::NodeId;
use cleo_model::{Colour, Error, Model, Placement, Step};
use cleo_theory::chordname::{self, spell};
use cleo_theory::realize::{Ranges, RealizeError, realize};
use cleo_theory::roman::{self, Chord, RomanError};
use cleo_theory::{Key, PitchClass};
use egui::{Button, Checkbox, ComboBox, Context, Id, RichText, TextEdit, Ui, Window};
use std::time::{Duration, Instant};

/// What the window keeps between frames; one per song, not saved.
pub(crate) struct AssistantWindow {
    pub(crate) open: bool,
    /// The key as a step: its tonic and mode, no octave.
    pub(crate) key: Step,
    pub(crate) figures: String,
    /// 1 or 2.
    pub(crate) chords_per_bar: u8,
    progression: Option<Progression>,
    /// The track Play sounds through and the chords are placed on, the first listed when it
    /// is not.
    track: Option<NodeId>,
    playing: Option<Playing>,
    place: Choices,
    /// Bass to soprano; each the listed track of its voice's index when it is not listed.
    parts: [Option<NodeId>; 4],
}

/// Place's check boxes: the chords on the window's track, the parts on its parts' tracks,
/// Beatrice's steps.
struct Choices {
    chords: bool,
    parts: bool,
    beatrice: bool,
}

/// Where the window plays and places: the track view's first selected bar, the song's tempo
/// there and the tool bar's colour.
pub(crate) struct At {
    pub(crate) bar: usize,
    pub(crate) tempo: u16,
    pub(crate) colour: Option<Colour>,
}

/// The realization sounding through a track, a chord at a time from `start`.
struct Playing {
    uid: NodeId,
    voicings: Vec<[u8; 4]>,
    start: Instant,
    chord: Duration,
    /// The chord whose keys are down.
    held: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Note {
    Press(u8),
    Release(u8),
}

impl Playing {
    /// The keys to release and press at `now`, and when the next chord starts: `None` once the
    /// last one ended, its keys released.
    fn advance(&mut self, now: Instant) -> (Vec<Note>, Option<Instant>) {
        let elapsed = now.saturating_duration_since(self.start);
        let index = (elapsed.as_secs_f64() / self.chord.as_secs_f64()) as usize;
        let sounding = (index < self.voicings.len()).then_some(index);
        let mut notes = Vec::new();
        if sounding != self.held {
            notes = self.release();
            let pressed = sounding.into_iter().flat_map(|chord| self.voicings[chord]);
            notes.extend(pressed.map(Note::Press));
            self.held = sounding;
        }
        let next = sounding.map(|chord| self.start + self.chord * (chord as u32 + 1));
        (notes, next)
    }

    fn release(&mut self) -> Vec<Note> {
        let held = self.held.take().into_iter();
        (held.flat_map(|chord| self.voicings[chord]))
            .map(Note::Release)
            .collect()
    }
}

fn send(model: &mut Model, uid: NodeId, notes: Vec<Note>) {
    for note in notes {
        match note {
            Note::Press(key) => model.play_note(uid, key, 100),
            Note::Release(key) => model.release_note(uid, key),
        }
    }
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
            track: None,
            playing: None,
            place: Choices {
                chords: true,
                parts: false,
                beatrice: true,
            },
            parts: [None; 4],
        }
    }

    /// Sounds the chord due now; stops when the song plays, the track went or the last chord
    /// ended. When to come back.
    pub(crate) fn advance(&mut self, model: &mut Model, now: Instant) -> Option<Duration> {
        let playing = self.playing.as_mut()?;
        let song_playing = model.remote().transport().playing();
        let track_gone = !(model.song().tracks.iter()).any(|track| track.uid == playing.uid);
        if track_gone {
            self.playing = None;
            return None;
        }
        if song_playing {
            self.stop(model);
            return None;
        }
        let (notes, next) = playing.advance(now);
        send(model, playing.uid, notes);
        if next.is_none() {
            self.playing = None;
        }
        next.map(|next| next.saturating_duration_since(now))
    }

    pub(crate) fn stop(&mut self, model: &mut Model) {
        if let Some(mut playing) = self.playing.take() {
            let notes = playing.release();
            send(model, playing.uid, notes);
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

    /// What Place writes by the choices, `None` with no parsed chord or nothing chosen; the
    /// realized parts only when the realization succeeded.
    fn placement(&mut self, at: &At) -> Option<Placement> {
        let progression = self.progression();
        let voicings = progression.voicings.clone().unwrap_or_default();
        let steps: Vec<Step> = (progression.chords.iter())
            .filter_map(|(_, chord)| chord.as_ref().ok())
            .map(|chord| {
                let key = chord.beatrice_step();
                Step {
                    key: key.tonic.value(),
                    minor: key.minor,
                    octave: false,
                }
            })
            .collect();
        if steps.is_empty() {
            return None;
        }
        let voice = |index: usize| voicings.iter().map(|chord| chord[index]).collect();
        let chords = (self.place.chords.then_some(self.track).flatten()).map(|track| {
            (0..4)
                .map(|index| (track, voice(index)))
                .collect::<Vec<_>>()
        });
        let parts = (self.place.parts.then_some(self.parts.iter().enumerate()))
            .into_iter()
            .flatten()
            .filter_map(|(index, track)| Some(((*track)?, voice(index))));
        let mut voices: Vec<(NodeId, Vec<u8>)> = chords.into_iter().flatten().collect();
        voices.extend(parts);
        if voicings.is_empty() {
            voices.clear();
        }
        let placement = Placement {
            at: at.bar,
            chords_per_bar: self.chords_per_bar,
            voices,
            steps: self.place.beatrice.then_some(steps),
            colour: at.colour,
        };
        ((!placement.voices.is_empty()) || (placement.steps.is_some())).then_some(placement)
    }
}

/// The floating window; a refused Place's error.
pub(crate) fn window(
    ctx: &Context,
    strings: &Strings,
    model: &mut Model,
    assistant: &mut AssistantWindow,
    at: &At,
) -> Option<Error> {
    let mut open = assistant.open;
    let shown = Window::new(strings.get(keys::ASSISTANT))
        .open(&mut open)
        .show(ctx, |ui| view(ui, strings, model, assistant, at));
    assistant.open = open;
    if !open {
        assistant.stop(model);
    }
    shown.and_then(|shown| shown.inner).flatten()
}

pub(crate) fn view(
    ui: &mut Ui,
    strings: &Strings,
    model: &mut Model,
    assistant: &mut AssistantWindow,
    at: &At,
) -> Option<Error> {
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
    targets(ui, strings, model, assistant, at)
}

enum Asked {
    Play(Vec<[u8; 4]>),
    Stop,
    Place(Placement),
}

/// A track selector labelled by `label`: `track` becomes the listed track it is, else the one
/// at `default`, else the first.
fn selector(
    ui: &mut Ui,
    label: Id,
    listed: &[(NodeId, &str)],
    track: &mut Option<NodeId>,
    default: usize,
) {
    let target = (listed.iter())
        .find(|(uid, _)| Some(*uid) == *track)
        .or(listed.get(default))
        .or(listed.first());
    *track = target.map(|(uid, _)| *uid);
    ComboBox::from_id_salt(label)
        .selected_text(target.map_or("", |(_, name)| *name))
        .show_ui(ui, |ui| {
            for &(uid, name) in listed {
                ui.selectable_value(track, Some(uid), name);
            }
        })
        .response
        .labelled_by(label);
}

/// Place's three choices with their track selectors, Play or Stop beside the chords' track,
/// and Place; a refused Place's error.
fn targets(
    ui: &mut Ui,
    strings: &Strings,
    model: &mut Model,
    assistant: &mut AssistantWindow,
    at: &At,
) -> Option<Error> {
    let song_playing = model.remote().transport().playing();
    let listed: Vec<(NodeId, &str)> = (model.song().tracks.iter())
        .filter(|track| track.module.module_type().sequences)
        .map(|track| (track.uid, track.name.as_str()))
        .collect();
    let realized = assistant.progression().voicings.clone().ok();
    let playable = realized.filter(|voicings| !voicings.is_empty());
    let mut asked = None;
    ui.horizontal(|ui| {
        let chords = Checkbox::new(
            &mut assistant.place.chords,
            strings.get(keys::ASSISTANT_CHORDS),
        );
        let label = ui.add_enabled(playable.is_some(), chords).id;
        selector(ui, label, &listed, &mut assistant.track, 0);
        if assistant.playing.is_some() {
            if ui.button(strings.get(keys::ASSISTANT_STOP)).clicked() {
                asked = Some(Asked::Stop);
            }
            return;
        }
        let enabled = (playable.is_some()) && (assistant.track.is_some()) && (!song_playing);
        let button = Button::new(strings.get(keys::ASSISTANT_PLAY));
        if ui.add_enabled(enabled, button).clicked() {
            asked = playable.clone().map(Asked::Play);
        }
    });
    ui.horizontal(|ui| {
        let parts = Checkbox::new(
            &mut assistant.place.parts,
            strings.get(keys::ASSISTANT_PARTS),
        );
        ui.add_enabled(playable.is_some(), parts);
        let voices = [
            keys::ASSISTANT_BASS,
            keys::ASSISTANT_TENOR,
            keys::ASSISTANT_ALTO,
            keys::ASSISTANT_SOPRANO,
        ];
        for (index, voice) in voices.into_iter().enumerate() {
            let label = ui.label(strings.get(voice)).id;
            selector(ui, label, &listed, &mut assistant.parts[index], index);
        }
    });
    ui.checkbox(
        &mut assistant.place.beatrice,
        strings.get(keys::ASSISTANT_BEATRICE),
    );
    let placement = assistant.placement(at);
    let button = Button::new(strings.get(keys::ASSISTANT_PLACE));
    if ui.add_enabled(placement.is_some(), button).clicked() {
        asked = placement.map(Asked::Place);
    }
    match asked {
        Some(Asked::Play(voicings)) => {
            let bar = 240.0 / f64::from(at.tempo);
            assistant.playing = Some(Playing {
                uid: assistant.track.expect("Play is enabled with a track"),
                voicings,
                start: Instant::now(),
                chord: Duration::from_secs_f64(bar / f64::from(assistant.chords_per_bar)),
                held: None,
            });
            ui.ctx().request_repaint();
        }
        Some(Asked::Stop) => assistant.stop(model),
        Some(Asked::Place(placement)) => return model.place_progression(&placement).err(),
        None => {}
    }
    None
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
    use cleo_model::Song;
    use cleo_model::undo::PLACE_PROGRESSION;
    use cleo_modules::ModuleState;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    struct Bench {
        strings: Strings,
        model: Model,
        _engine: cleo_engine::Engine,
        assistant: AssistantWindow,
    }

    const C_MAJOR: Step = Step {
        key: 0,
        minor: false,
        octave: false,
    };

    fn harness(figures: &str) -> Harness<'static, Bench> {
        harness_with(figures, |_| {})
    }

    fn harness_with(figures: &str, song_with: impl FnOnce(&mut Song)) -> Harness<'static, Bench> {
        let mut assistant = AssistantWindow::new(C_MAJOR);
        assistant.figures = figures.to_owned();
        let (model, engine) = crate::app::tests::model(song_with);
        let bench = Bench {
            strings: Strings::english(),
            model,
            _engine: engine,
            assistant,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, bench: &mut Bench| {
                let Bench {
                    strings,
                    model,
                    assistant,
                    ..
                } = bench;
                let at = At {
                    bar: 0,
                    tempo: 120,
                    colour: None,
                };
                view(ui, strings, model, assistant, &at);
            },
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

    #[test]
    fn each_chord_sounds_from_its_start_to_the_next() {
        let start = Instant::now();
        let second = Duration::from_secs(1);
        let mut playing = Playing {
            uid: NodeId(1),
            voicings: vec![[48, 55, 64, 72], [53, 57, 60, 77]],
            start,
            chord: second,
            held: None,
        };
        let presses = |keys: [u8; 4]| keys.map(Note::Press).to_vec();
        let releases = |keys: [u8; 4]| keys.map(Note::Release).to_vec();
        let (notes, next) = playing.advance(start);
        assert_eq!(notes, presses([48, 55, 64, 72]));
        assert_eq!(next, Some(start + second));
        let (notes, _) = playing.advance(start + second / 2);
        assert_eq!(notes, [], "still the first chord");
        let (notes, next) = playing.advance(start + second);
        let expected = [releases([48, 55, 64, 72]), presses([53, 57, 60, 77])].concat();
        assert_eq!(notes, expected);
        assert_eq!(next, Some(start + 2 * second));
        let (notes, next) = playing.advance(start + 2 * second);
        assert_eq!(
            notes,
            releases([53, 57, 60, 77]),
            "nothing held after the last"
        );
        assert_eq!(next, None);
    }

    #[test]
    fn play_needs_a_chord_and_stop_ends_it() {
        let mut harness = harness("I Ger65");
        harness.get_by_label("Play").click();
        harness.run();
        assert!(harness.state().assistant.playing.is_some(), "I alone plays");
        harness.get_by_label("Stop").click();
        harness.run();
        assert!(harness.state().assistant.playing.is_none());
        harness.state_mut().assistant.figures = String::new();
        harness.run();
        let play = harness.get_by_label("Play");
        assert!(play.accesskit_node().is_disabled(), "nothing to play");
    }

    #[test]
    fn place_is_one_undo_step_undone_whole() {
        let mut harness = harness_with("ii65 V7 I", |song| {
            for name in ["Tenor", "Alto", "Soprano"] {
                song.add(ModuleState::new("probe").unwrap(), name);
            }
        });
        let before = harness.state().model.song().clone();
        harness.get_by_label("Parts").click();
        harness.run();
        harness.get_by_label("Place").click();
        harness.run();
        let model = &harness.state().model;
        assert_eq!(
            model.undo_name().map(|name| name.key),
            Some(PLACE_PROGRESSION)
        );
        let tracks = &model.song().tracks;
        let notes = |track: usize| {
            let [sequence] = &tracks[track].sequences[..] else {
                panic!("one sequence on track {track}")
            };
            assert_eq!((sequence.first_bar(), sequence.bars()), (0, 3));
            sequence.events().len()
        };
        assert_eq!(notes(0), 4 * 3 + 3, "the chords and the bass");
        assert_eq!([notes(1), notes(2), notes(3)], [3, 3, 3]);
        let beatrice = &model.song().beatrice;
        let roots: Vec<(u8, bool)> = (0..3)
            .flat_map(|bar| [beatrice.step_at(bar, 0), beatrice.step_at(bar, 1)])
            .map(|step| (step.key, step.minor))
            .collect();
        let (d_minor, g, c) = ((2, true), (7, false), (0, false));
        assert_eq!(roots, [d_minor, d_minor, g, g, c, c]);
        harness.state_mut().model.undo();
        assert_eq!(*harness.state().model.song(), before);
    }
}
