//! Standard MIDI files as tracks of one MIDI sequence each and a tempo map.

use crate::{Beatrice, Step};
use cleo_engine::{BARS, SeqEvent, SeqKind, Sequence, TEMPO, Timeline};
use cleo_formats::{MidiFile, MidiTrack, Timed, read_midi};
use cleo_module::Midi;
use cleo_modules::PATTERNS;
use cleo_theory::gm::{self, Language};
use cleo_theory::{Note, key};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

/// Channel 10.
pub const DRUM_CHANNEL: u8 = 9;
/// The General MIDI drum kits' bank in SF2 banks.
pub const DRUM_BANK: u16 = 128;

#[derive(Clone, Debug, PartialEq)]
pub struct MidiImport {
    pub tracks: Vec<ImportedTrack>,
    /// Bar and whole BPM, by bar, one a bar.
    pub tempos: Vec<(u16, u16)>,
    /// The file's key and its runner-up, from every note off the drum channel.
    pub key: Option<(Step, Step)>,
}

/// What a MIDI import did to Beatrice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportedKey {
    /// `key` on every step of `pattern`, selected over the imported bars: one undo step.
    Set {
        pattern: u8,
        key: Step,
        runner_up: Step,
    },
    /// No note off the drum channel; Beatrice unchanged.
    NotFound,
    /// Every pattern is in Beatrice's score and none holds the key; Beatrice unchanged.
    NoFreePattern { key: Step },
}

/// One channel of a file's track while it plays one program.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedTrack {
    /// `None` takes the instrument's default name.
    pub name: Option<String>,
    pub channel: u8,
    pub program: u8,
    pub bank: u16,
    /// From bar 0 over the file track's length, at the file's resolution.
    pub sequence: Sequence,
}

pub fn import_midi(path: &Path) -> Result<MidiImport, cleo_formats::Error> {
    Ok(import(&read_midi(path)?))
}

fn import(file: &MidiFile) -> MidiImport {
    let resolution = file.ticks_per_quarter.max(1);
    let mut tempos: Vec<&Timed<u32>> = file.tracks.iter().flat_map(|t| &t.tempos).collect();
    tempos.sort_by_key(|tempo| tempo.tick);
    let bar_ticks = 4 * u64::from(resolution);
    let mut map: Vec<(u16, u16)> = Vec::new();
    for tempo in tempos {
        let bar = (u64::from(tempo.tick) + bar_ticks / 2) / bar_ticks;
        if bar >= BARS as u64 {
            break;
        }
        let bpm = (60_000_000.0 / f64::from(tempo.value))
            .round()
            .clamp(f64::from(*TEMPO.start()), f64::from(*TEMPO.end())) as u16;
        if map.last().is_some_and(|&(last, _)| u64::from(last) == bar) {
            map.pop();
        }
        map.push((bar as u16, bpm));
    }
    let tracks: Vec<ImportedTrack> = (file.tracks.iter())
        .flat_map(|track| parts(track, resolution))
        .collect();
    MidiImport {
        key: find_key(&tracks),
        tracks,
        tempos: map,
    }
}

/// The best key and its runner-up over the notes off the drum channel; the file has one
/// resolution, so its ticks weigh the notes unconverted.
fn find_key(tracks: &[ImportedTrack]) -> Option<(Step, Step)> {
    let notes: Vec<Note> = (tracks.iter())
        .filter(|track| track.channel != DRUM_CHANNEL)
        .flat_map(|track| track.sequence.events())
        .filter_map(|event| match event.kind {
            SeqKind::Note {
                key,
                velocity,
                length,
                ..
            } => Some(Note {
                start: event.tick,
                length,
                key,
                velocity,
            }),
            SeqKind::Midi(_) => None,
        })
        .collect();
    let step = |candidate: &key::KeyCandidate| Step {
        key: candidate.key.tonic.value(),
        minor: candidate.key.minor,
        octave: false,
    };
    match &key::find(&notes)[..] {
        [best, runner_up, ..] => Some((step(best), step(runner_up))),
        _ => None,
    }
}

/// Beatrice with a pattern a group of 4 bars from group `first`, each selected at its group's
/// first bar, the group's other bars continuing it: the pattern already holding the group's
/// steps, else the first one the score never selects; the patterns chosen. `Err` names the first
/// group with neither, counted from bar 0.
pub(crate) fn with_patterns(
    beatrice: &Beatrice,
    groups: &[[Step; 8]],
    first: usize,
) -> Result<(Vec<u8>, Beatrice), usize> {
    let mut set = beatrice.clone();
    let mut chosen: Vec<u8> = Vec::with_capacity(groups.len());
    for (group, steps) in (first..).zip(groups) {
        let pattern = (0..PATTERNS)
            .find(|&index| set.patterns[usize::from(index)] == *steps)
            .or_else(|| {
                (0..PATTERNS).find(|index| {
                    !beatrice.score.contains(&Some(*index)) && !chosen.contains(index)
                })
            })
            .ok_or(group)?;
        set.patterns[usize::from(pattern)] = *steps;
        let bars = &mut set.score[4 * group..][..4];
        bars.fill(None);
        bars[0] = Some(pattern);
        chosen.push(pattern);
    }
    Ok((chosen, set))
}

struct Part {
    channel: u8,
    program: u8,
    started_notes: bool,
    events: Vec<SeqEvent>,
}

/// A part a channel and program; a program change on a channel with notes starts the next.
fn parts(track: &MidiTrack, resolution: u16) -> Vec<ImportedTrack> {
    let mut parts: Vec<Part> = Vec::new();
    let mut open: [Option<usize>; 16] = [None; 16];
    let mut programs = [0u8; 16];
    // The index in `messages` of each channel's first message.
    let mut first: [Option<usize>; 16] = [None; 16];
    let mut pending: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for (index, &Timed { tick, value }) in track.messages.iter().enumerate() {
        let channel = value.bytes()[0] & 0x0f;
        let c = usize::from(channel);
        first[c].get_or_insert(index);
        let mut part = || {
            *open[c].get_or_insert_with(|| {
                parts.push(Part {
                    channel,
                    program: programs[c],
                    started_notes: false,
                    events: Vec::new(),
                });
                parts.len() - 1
            })
        };
        match value {
            Midi::Program { program, .. } => {
                programs[c] = program;
                match open[c] {
                    Some(p) if parts[p].started_notes => open[c] = None,
                    Some(p) => parts[p].program = program,
                    None => {}
                }
            }
            Midi::NoteOn { key, velocity, .. } => {
                let p = part();
                parts[p].started_notes = true;
                (pending.entry((channel, key)).or_default()).push_back((p, tick, velocity));
            }
            // Its note stays in the part it started in, across a program change.
            Midi::NoteOff { key, .. } => {
                let ended = pending
                    .get_mut(&(channel, key))
                    .and_then(VecDeque::pop_front);
                if let Some((p, on, velocity)) = ended {
                    parts[p].events.push(SeqEvent {
                        tick: on,
                        kind: SeqKind::Note {
                            channel,
                            key,
                            velocity,
                            length: (tick - on).max(1),
                        },
                    });
                }
            }
            other => {
                let p = part();
                parts[p].events.push(SeqEvent {
                    tick,
                    kind: SeqKind::Midi(other),
                });
            }
        }
    }
    let bar_ticks = 4 * u64::from(resolution);
    let bars = u64::from(track.length)
        .div_ceil(bar_ticks)
        .clamp(1, BARS as u64) as u16;
    (parts.into_iter())
        .filter(|part| (part.events.iter()).any(|event| matches!(event.kind, SeqKind::Note { .. })))
        .map(|part| {
            let c = usize::from(part.channel);
            let before = first[c].expect("a part's channel has a message");
            let instrument = (track.instruments.iter().rev()).find(|&&(at, _)| at <= before);
            ImportedTrack {
                // shortcut: English names, until the model knows the UI's language.
                name: (instrument.map(|(_, name)| name.clone()))
                    .or(track.name.clone())
                    .or_else(|| {
                        let class = gm::program_class(part.program)
                            .filter(|_| part.channel != DRUM_CHANNEL)?;
                        class.name(Language::English).map(str::to_owned)
                    }),
                channel: part.channel,
                program: part.program,
                bank: if part.channel == DRUM_CHANNEL {
                    DRUM_BANK
                } else {
                    0
                },
                sequence: Sequence::new(0, bars, resolution, part.events),
            }
        })
        .collect()
}

/// Each tempo from its bar up to the next one's bar, the last for its bar; bar 0's is the
/// song's tempo.
pub(crate) fn set_tempos(timeline: &mut Timeline, tempos: &[(u16, u16)]) {
    for (i, &(bar, bpm)) in tempos.iter().enumerate() {
        let bar = usize::from(bar);
        let end = tempos
            .get(i + 1)
            .map_or(bar + 1, |&(next, _)| usize::from(next));
        timeline.bar_tempos[bar..end].fill(None);
        if bar == 0 {
            timeline.tempo = bpm;
        } else {
            timeline.bar_tempos[bar] = Some(bpm);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUARTER: u16 = 96;
    const BAR: u32 = 4 * QUARTER as u32;

    fn on(tick: u32, channel: u8, key: u8) -> Timed<Midi> {
        let value = Midi::NoteOn {
            channel,
            key,
            velocity: 100,
        };
        Timed { tick, value }
    }

    fn off(tick: u32, channel: u8, key: u8) -> Timed<Midi> {
        let value = Midi::NoteOff {
            channel,
            key,
            velocity: 0,
        };
        Timed { tick, value }
    }

    fn at(tick: u32, value: Midi) -> Timed<Midi> {
        Timed { tick, value }
    }

    fn track(messages: Vec<Timed<Midi>>) -> MidiTrack {
        MidiTrack {
            length: messages.last().map_or(0, |message| message.tick),
            messages,
            ..MidiTrack::default()
        }
    }

    fn import_tracks(tracks: Vec<MidiTrack>) -> MidiImport {
        import(&MidiFile {
            ticks_per_quarter: QUARTER,
            tracks,
        })
    }

    /// Start, key and length of each note.
    fn notes(track: &ImportedTrack) -> Vec<(u32, u8, u32)> {
        (track.sequence.events().iter())
            .filter_map(|event| match event.kind {
                SeqKind::Note { key, length, .. } => Some((event.tick, key, length)),
                SeqKind::Midi(_) => None,
            })
            .collect()
    }

    fn tempo(tick: u32, bpm: u32) -> Timed<u32> {
        Timed {
            tick,
            value: 60_000_000 / bpm,
        }
    }

    #[test]
    fn tempo_from_a_zero_length_track_is_read() {
        let tempo_track = MidiTrack {
            tempos: vec![tempo(0, 90)],
            ..MidiTrack::default()
        };
        let notes = track(vec![on(0, 0, 60), off(10, 0, 60)]);
        let import = import_tracks(vec![tempo_track, notes]);
        assert_eq!(import.tempos, [(0, 90)]);
        assert_eq!(import.tracks.len(), 1, "a track without notes makes none");
    }

    #[test]
    fn tempo_events_are_one_sorted_map() {
        let first = MidiTrack {
            tempos: vec![tempo(0, 100), tempo(4 * BAR, 140)],
            ..MidiTrack::default()
        };
        // Bar 2 rounded from just past its middle before; the second at bar 4 wins.
        let second = MidiTrack {
            tempos: vec![tempo(2 * BAR - BAR / 2, 120), tempo(4 * BAR + 1, 150)],
            ..MidiTrack::default()
        };
        let import = import_tracks(vec![first, second]);
        assert_eq!(import.tempos, [(0, 100), (2, 120), (4, 150)]);

        let mut timeline = Timeline::default();
        timeline.bar_tempos[3] = Some(90);
        timeline.bar_tempos[10] = Some(80);
        set_tempos(&mut timeline, &import.tempos);
        assert_eq!(timeline.tempo, 100, "bar 0's is the song tempo");
        assert_eq!(
            timeline.bar_tempos[..11],
            [
                None,
                None,
                Some(120),
                None,
                Some(150),
                None,
                None,
                None,
                None,
                None,
                Some(80),
            ],
        );
    }

    #[test]
    fn channel_takes_the_nearest_instrument_name_before_it() {
        let mut named = track(vec![
            on(0, 1, 40),
            on(0, 0, 60),
            off(10, 1, 40),
            off(10, 0, 60),
            on(20, 2, 70),
            off(30, 2, 70),
        ]);
        named.name = Some("Band".into());
        named.instruments = vec![(0, "Bass".into()), (1, "Piano".into())];
        let mut track_named = track(vec![on(0, 3, 60), off(10, 3, 60)]);
        track_named.name = Some("Strings".into());
        let unnamed = track(vec![on(0, 4, 60), off(10, 4, 60)]);
        let drums = track(vec![on(0, DRUM_CHANNEL, 36), off(10, DRUM_CHANNEL, 36)]);
        let import = import_tracks(vec![named, track_named, unnamed, drums]);
        let channel_names: Vec<_> = (import.tracks.iter())
            .map(|track| (track.channel, track.name.as_deref()))
            .collect();
        assert_eq!(
            channel_names,
            [
                (1, Some("Bass")),
                (0, Some("Piano")),
                (2, Some("Piano")),
                (3, Some("Strings")),
                (4, Some("piano")),
                (DRUM_CHANNEL, None),
            ],
            "program 0's class names an unnamed track, but on the drum channel",
        );
    }

    fn tiny_track(channel: u8, text: &str) -> MidiTrack {
        let mut messages: Vec<_> = (cleo_theory::tiny::parse(text).unwrap().into_iter())
            .flat_map(|note| {
                [
                    on(note.start, channel, note.key),
                    off(note.start + note.length, channel, note.key),
                ]
            })
            .collect();
        messages.sort_by_key(|message| message.tick);
        track(messages)
    }

    fn import_tiny(tracks: Vec<MidiTrack>) -> MidiImport {
        import(&MidiFile {
            ticks_per_quarter: cleo_theory::TICKS_PER_QUARTER as u16,
            tracks,
        })
    }

    const fn step(key: u8, minor: bool) -> Step {
        Step {
            key,
            minor,
            octave: false,
        }
    }

    #[test]
    fn four_notes_give_c_major_with_f_major_runner_up() {
        let import = import_tiny(vec![
            tiny_track(0, "c d e f"),
            tiny_track(DRUM_CHANNEL, "f# f# f# f#"),
        ]);
        assert_eq!(import.key, Some((step(0, false), step(5, false))));
    }

    #[test]
    fn an_all_drum_file_sets_no_key() {
        let import = import_tiny(vec![tiny_track(DRUM_CHANNEL, "c d e f")]);
        assert_eq!(import.tracks.len(), 1);
        assert_eq!(import.key, None);
    }

    #[test]
    fn the_key_takes_its_own_pattern_else_the_first_unselected_one() {
        let mut beatrice = crate::Song::new(120).beatrice;
        let a_minor = step(9, true);
        beatrice.score[1] = Some(0);
        beatrice.score[9] = Some(5);
        let (patterns, set) = with_patterns(&beatrice, &[[a_minor; 8]; 2], 0).unwrap();
        assert_eq!(patterns, [1, 1], "pattern 0 is selected");
        assert_eq!(set.patterns[1], [a_minor; 8]);
        let mut score = [None; 9];
        score[0] = Some(1);
        score[4] = Some(1);
        assert_eq!(
            set.score[..10],
            [&score[..], &[Some(5)]].concat(),
            "two groups"
        );

        beatrice.patterns[7] = [a_minor; 8];
        beatrice.score[..64].copy_from_slice(&std::array::from_fn::<_, 64, _>(|i| Some(i as u8)));
        assert_eq!(
            with_patterns(&beatrice, &[[a_minor; 8]], 0).unwrap().0,
            [7],
            "already holding it"
        );
        assert_eq!(
            with_patterns(&beatrice, &[[a_minor; 8], [step(2, false); 8]], 0).map(|(p, _)| p),
            Err(1),
            "all selected",
        );
    }

    #[test]
    fn note_across_program_change_keeps_its_sequence() {
        let program = |tick, program| {
            at(
                tick,
                Midi::Program {
                    channel: 0,
                    program,
                },
            )
        };
        let import = import_tracks(vec![track(vec![
            program(0, 5),
            on(0, 0, 60),
            program(48, 7),
            on(96, 0, 62),
            off(192, 0, 60),
            off(200, 0, 62),
        ])]);
        let programs: Vec<_> = (import.tracks.iter())
            .map(|track| (track.program, notes(track)))
            .collect();
        assert_eq!(
            programs,
            [(5, vec![(0, 60, 192)]), (7, vec![(96, 62, 104)])]
        );
    }

    #[test]
    fn channel_messages_go_into_the_sequence() {
        let control = |tick, controller| {
            at(
                tick,
                Midi::Control {
                    channel: 0,
                    controller,
                    value: 33,
                },
            )
        };
        let others = vec![
            control(0, 7),
            control(1, 8),
            control(2, 10),
            control(3, 33),
            control(4, 64),
            at(
                5,
                Midi::PitchBend {
                    channel: 0,
                    value: 9000,
                },
            ),
            at(
                6,
                Midi::KeyPressure {
                    channel: 0,
                    key: 60,
                    pressure: 20,
                },
            ),
            at(
                7,
                Midi::ChannelPressure {
                    channel: 0,
                    pressure: 30,
                },
            ),
        ];
        let mut messages = others.clone();
        messages.extend([on(8, 0, 60), off(9, 0, 60)]);
        let import = import_tracks(vec![track(messages)]);
        let midi: Vec<_> = (import.tracks[0].sequence.events().iter())
            .filter_map(|event| match event.kind {
                SeqKind::Midi(midi) => Some(Timed {
                    tick: event.tick,
                    value: midi,
                }),
                SeqKind::Note { .. } => None,
            })
            .collect();
        assert_eq!(midi, others);
    }

    #[test]
    fn notes_end_at_the_first_pending_note_on_of_their_key() {
        let import = import_tracks(vec![
            track(vec![
                on(0, 0, 60),
                on(10, 0, 60),
                on(10, 0, 61),
                off(20, 0, 60),
                off(30, 0, 60),
                off(30, 0, 62),
                on(40, 0, 63),
                off(40, 0, 63),
                on(50, 0, 64),
                at(
                    BAR + 1,
                    Midi::Control {
                        channel: 1,
                        controller: 7,
                        value: 1,
                    },
                ),
            ]),
            track(vec![on(0, DRUM_CHANNEL, 36), off(10, DRUM_CHANNEL, 36)]),
        ]);
        let [melodic, drums] = &import.tracks[..] else {
            panic!(
                "a channel without notes makes no track: {:?}",
                import.tracks
            );
        };
        assert_eq!(
            notes(melodic),
            [(0, 60, 20), (10, 60, 20), (40, 63, 1)],
            "never-ended notes dropped, at least a tick",
        );
        assert_eq!(
            (melodic.sequence.first_bar(), melodic.sequence.bars()),
            (0, 2)
        );
        assert_eq!(melodic.sequence.resolution(), QUARTER);
        assert_eq!((melodic.bank, drums.bank), (0, DRUM_BANK));
    }

    #[test]
    fn fixtures_import_every_ended_note() {
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../cleo-theory/tests/data/midi");
        let mut fixtures = 0;
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|extension| extension != "mid") {
                continue;
            }
            fixtures += 1;
            let file = read_midi(&path).unwrap();
            let mut ended = 0;
            for track in &file.tracks {
                let mut held = BTreeMap::<(u8, u8), u32>::new();
                for message in &track.messages {
                    match message.value {
                        Midi::NoteOn { channel, key, .. } => {
                            *held.entry((channel, key)).or_default() += 1;
                        }
                        Midi::NoteOff { channel, key, .. } => {
                            if let Some(count @ 1..) = held.get_mut(&(channel, key)) {
                                *count -= 1;
                                ended += 1;
                            }
                        }
                        _ => {}
                    }
                }
            }
            let import = import_midi(&path).unwrap();
            let imported: usize = import.tracks.iter().map(|track| notes(track).len()).sum();
            assert_eq!(imported, ended, "{}", path.display());
            let tempos = file.tracks.iter().any(|track| !track.tempos.is_empty());
            assert_eq!(!import.tempos.is_empty(), tempos, "{}", path.display());
        }
        assert_eq!(fixtures, 12);
    }
}
