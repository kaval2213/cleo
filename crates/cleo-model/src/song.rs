use crate::{Error, Sample};
use cleo_engine::{
    BARS, Control, Lane, MuteScore, NodeId, PatternScore, SendSettings, Sequence, StripId,
    StripSettings, Timeline,
};
use cleo_modules::{ModuleState, PATTERNS, PatternNote, Takes};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

/// The song: what the sequencer, the mixer and the rack show, and what the engine is built from.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub info: Info,
    pub transport: Transport,
    /// The one order of the mixer and the sequencer.
    pub tracks: Vec<Track>,
    pub beatrice: Beatrice,
    pub master: Master,
    /// By id, which modules name them by; unused ones stay.
    pub samples: BTreeMap<u32, Sample>,
    pub routing: Routing,
    /// The drum machines' takes by their resource table, loaded for the song's tracks; not
    /// saved.
    pub takes: BTreeMap<&'static str, Arc<Takes>>,
}

/// Its duration and tempo are the song's: `Song::duration_s`, the timeline's tempo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub name: String,
    pub comment: String,
    pub style: String,
    pub author: String,
    pub author_info: String,
    pub email: String,
    pub website: String,
    pub year: String,
    /// The file's bytes as given.
    pub picture: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transport {
    pub timeline: Timeline,
    /// 0–100 %.
    pub shuffle: u8,
    pub looping: Loop,
}

/// Bars `start` to before `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loop {
    pub on: bool,
    pub start: u16,
    pub end: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The module's strip in the engine, and what sends name it by.
    pub uid: NodeId,
    pub name: String,
    pub module: ModuleState,
    /// `muted` is the user's; `Song::silent` adds solo.
    pub strip: StripSettings,
    pub solo: bool,
    pub sends: [Option<SendSettings>; 3],
    /// An instrument's 0–15, `None` for All.
    pub channel: Option<u8>,
    /// The driver inputs mixed into each of the module's two inputs.
    pub inputs: [Vec<usize>; 2],
    pub learned: Vec<LearnedControl>,
    pub colours: Box<[Option<Colour>; BARS]>,
    pub mute_score: Box<MuteScore>,
    /// A control without entries has none.
    pub lanes: Vec<(Control, Box<Lane>)>,
    pub pattern_score: Box<PatternScore>,
    /// The pattern last selected, which a loaded song plays until its score selects another.
    pub pattern: u8,
    pub sequences: Vec<Sequence>,
    pub presets: Vec<Preset>,
    /// The preset last selected, which the preset chooser names.
    pub preset: Option<PresetId>,
    /// Per pattern the preset it recalls as it starts (Link).
    pub pattern_presets: Box<[Option<PresetId>; PATTERNS as usize]>,
    /// Whether the module takes Beatrice's chords; the engine ignores it for a type that cannot.
    pub follow: bool,
}

impl Track {
    /// The pattern playing the bar (the score's last entry at or before it, held and looped)
    /// and which of its bars plays there.
    pub fn pattern_at(&self, bar: usize) -> Option<(u8, u16)> {
        let (entry, index) = (self.pattern_score[..=bar].iter().enumerate().rev())
            .find_map(|(entry, index)| index.map(|index| (entry, index)))?;
        let steps = self.module.pattern(index)?.steps();
        let bars = usize::from(steps.div_ceil(16).max(1));
        Some((index, ((bar - entry) % bars) as u16))
    }

    /// The pattern playing the bar as its key range and the notes starting in the bar, steps
    /// from the bar's start.
    pub fn pattern_notes(&self, bar: usize) -> Option<(RangeInclusive<u8>, Vec<PatternNote>)> {
        let (index, pattern_bar) = self.pattern_at(bar)?;
        let pattern = self.module.pattern(index)?;
        let notes = pattern.notes()?;
        let first = pattern_bar * 16;
        let steps = first..first + 16;
        let in_bar = (notes.notes().into_iter())
            .filter(|note| steps.contains(&note.step))
            .map(|note| PatternNote {
                step: note.step - first,
                ..note
            })
            .collect();
        Some((notes.keys(), in_bar))
    }

    /// Whether the current pattern recalls the selected preset.
    pub fn linked(&self) -> bool {
        self.preset.is_some() && (self.pattern_presets[usize::from(self.pattern)] == self.preset)
    }

    /// The preset's values by parameter index; an id the module lacks and its module controls are
    /// ignored.
    pub fn preset_values(&self, id: PresetId) -> Vec<(usize, f32)> {
        let params = self.module.module_type().params;
        let module_controls = self.module.module_controls();
        (self.preset_of(id).values.iter())
            .filter(|(id, _)| !module_controls.contains(&id.as_str()))
            .filter_map(|(id, &value)| Some((params.iter().position(|desc| desc.id == id)?, value)))
            .collect()
    }

    /// A factory preset as a user preset holds it.
    pub fn preset_of(&self, id: PresetId) -> Preset {
        match id {
            PresetId::Factory(index) => {
                let preset = &self.module.module_type().presets[index];
                Preset {
                    name: preset.name.to_owned(),
                    values: (preset.values.iter())
                        .map(|&(id, value)| (id.to_owned(), value))
                        .collect(),
                    group: None,
                }
            }
            PresetId::User(index) => self.presets[index].clone(),
        }
    }
}

/// A user preset: the module's values by parameter id.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub values: BTreeMap<String, f32>,
    /// The preset chooser's submenu holding it (an imported bulk's file name), `None` for none.
    pub group: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetId {
    /// An index in `ModuleType::presets`.
    Factory(usize),
    /// An index in `Track::presets`.
    User(usize),
}

/// A controller that moves one control of its track or of the master.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LearnedControl {
    /// The MIDI input's name, `None` for any.
    pub port: Option<String>,
    /// 0–15, `None` for any.
    pub channel: Option<u8>,
    pub controller: u8,
    pub control: Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
}

/// The song's chords: patterns of eight steps, a step half a bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Beatrice {
    pub patterns: [[Step; 8]; 64],
    pub score: Box<PatternScore>,
    /// The pattern her chooser selected.
    pub pattern: u8,
}

impl Beatrice {
    /// The step of `bar`'s `half` (0 or 1) of `pattern_at(bar)`.
    pub fn step_at(&self, bar: usize, half: usize) -> Step {
        // A pattern spans 4 bars, its steps by the bar's place in its group of 4, as she plays.
        self.patterns[usize::from(self.pattern_at(bar))][2 * (bar % 4) + half]
    }

    /// The pattern last selected at or before `bar`, her selection before any, as she plays.
    pub fn pattern_at(&self, bar: usize) -> u8 {
        let pattern = self.score[..=bar].iter().rev().find_map(|&pattern| pattern);
        pattern.unwrap_or(self.pattern)
    }
}

/// A step of hers is the chord the engine sends the tracks that follow her.
pub use cleo_module::Chord as Step;

#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    pub strip: StripSettings,
    pub lanes: Vec<(Control, Box<Lane>)>,
    pub learned: Vec<LearnedControl>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Routing {
    /// What each driver output plays: a strip's channel 0 or 1.
    pub outputs: BTreeMap<usize, (StripId, usize)>,
    /// A driver input's linear gain, 1 when it has none.
    pub input_gains: BTreeMap<usize, f32>,
}

impl Song {
    /// New's song.
    pub fn new(tempo: u16) -> Self {
        Self {
            info: Info::default(),
            transport: Transport {
                timeline: Timeline {
                    tempo,
                    ..Timeline::default()
                },
                shuffle: 0,
                looping: Loop {
                    on: false,
                    start: 4,
                    end: 8,
                },
            },
            tracks: Vec::new(),
            beatrice: Beatrice {
                patterns: [[Step::default(); 8]; 64],
                score: Box::new([None; BARS]),
                pattern: 0,
            },
            master: Master {
                strip: StripSettings {
                    volume: 112,
                    bands: [64; 3],
                    medium_frequency: 64,
                    ..StripSettings::default()
                },
                lanes: Vec::new(),
                learned: Vec::new(),
            },
            samples: BTreeMap::new(),
            routing: Routing {
                outputs: BTreeMap::from([(0, (StripId::Master, 0)), (1, (StripId::Master, 1))]),
                input_gains: BTreeMap::new(),
            },
            takes: BTreeMap::new(),
        }
    }

    pub fn track(&self, uid: NodeId) -> &Track {
        self.tracks
            .iter()
            .find(|track| track.uid == uid)
            .expect("the UI names tracks of the song")
    }

    pub fn track_mut(&mut self, uid: NodeId) -> &mut Track {
        self.tracks
            .iter_mut()
            .find(|track| track.uid == uid)
            .expect("the UI names tracks of the song")
    }

    /// Adds a track at the end; a name another track has gets ` (2)`, ` (3)`, ….
    pub fn add(&mut self, module: ModuleState, name: &str) -> NodeId {
        let mut uid = NodeId(self.tracks.len() as u32);
        while self.tracks.iter().any(|track| track.uid == uid) {
            uid.0 += 1;
        }
        let taken = |name: &str| self.tracks.iter().any(|track| track.name == name);
        let name = std::iter::once(name.to_owned())
            .chain((2..=self.tracks.len() + 1).map(|n| format!("{name} ({n})")))
            .find(|candidate| !taken(candidate))
            .expect("more candidates than tracks");
        self.tracks.push(Track {
            uid,
            name,
            module,
            strip: StripSettings::default(),
            solo: false,
            sends: [None; 3],
            channel: None,
            inputs: [Vec::new(), Vec::new()],
            learned: Vec::new(),
            colours: Box::new([None; BARS]),
            mute_score: Box::new([false; BARS]),
            lanes: Vec::new(),
            pattern_score: Box::new([None; BARS]),
            pattern: 0,
            sequences: Vec::new(),
            presets: Vec::new(),
            preset: None,
            pattern_presets: Box::new([None; PATTERNS as usize]),
            follow: false,
        });
        uid
    }

    /// Removes the track, every send to it and what driver outputs it played.
    pub fn remove(&mut self, uid: NodeId) {
        self.tracks.retain(|track| track.uid != uid);
        for send in self.tracks.iter_mut().flat_map(|track| &mut track.sends) {
            if send.is_some_and(|send| send.target == uid) {
                *send = None;
            }
        }
        self.routing
            .outputs
            .retain(|_, (strip, _)| *strip != StripId::Node(uid));
    }

    /// An effect already on another slot of the track is left there and nothing changes.
    pub fn set_send(
        &mut self,
        uid: NodeId,
        slot: usize,
        send: Option<SendSettings>,
    ) -> Result<(), Error> {
        if let Some(send) = send {
            let on_another_slot = self
                .track(uid)
                .sends
                .iter()
                .enumerate()
                .any(|(other, sent)| {
                    (other != slot) && sent.is_some_and(|sent| sent.target == send.target)
                });
            if on_another_slot {
                return Ok(());
            }
            if self.reaches(send.target, uid) {
                return Err(Error::SendLoop);
            }
        }
        self.track_mut(uid).sends[slot] = send;
        Ok(())
    }

    /// Whether `to` is `from` or gets its sound through sends; the send graph has no loops.
    fn reaches(&self, from: NodeId, to: NodeId) -> bool {
        let mut todo = vec![from];
        while let Some(uid) = todo.pop() {
            if uid == to {
                return true;
            }
            todo.extend(
                self.track(uid)
                    .sends
                    .iter()
                    .flatten()
                    .map(|send| send.target),
            );
        }
        false
    }

    /// Muted, or another track is solo and this one is not.
    pub fn silent(&self, track: &Track) -> bool {
        track.strip.muted || (!track.solo && self.tracks.iter().any(|other| other.solo))
    }

    /// Up to the start of the last coloured bar.
    pub fn duration_s(&self) -> f64 {
        self.tracks
            .iter()
            .filter_map(|track| track.colours.iter().rposition(Option::is_some))
            .max()
            .map_or(0.0, |bar| self.transport.timeline.seconds_at(bar as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(song: &mut Song, id: &str) -> NodeId {
        song.add(ModuleState::new(id).unwrap(), id)
    }

    fn send_to(target: NodeId) -> SendSettings {
        SendSettings {
            target,
            pre: true,
            level: 100,
        }
    }

    #[test]
    fn a_taken_name_gets_the_next_number() {
        let mut song = Song::new(125);
        for _ in 0..3 {
            song.add(ModuleState::new("probe").unwrap(), "Bass");
        }
        let names: Vec<&str> = song
            .tracks
            .iter()
            .map(|track| track.name.as_str())
            .collect();
        assert_eq!(names, ["Bass", "Bass (2)", "Bass (3)"]);
    }

    #[test]
    fn a_uid_is_the_track_count_raised_until_free() {
        let mut song = Song::new(125);
        let first = add(&mut song, "probe");
        let second = add(&mut song, "probe");
        add(&mut song, "probe");
        song.remove(second);
        assert_eq!(add(&mut song, "probe"), NodeId(3));
        song.remove(first);
        assert_eq!(add(&mut song, "probe"), NodeId(4));
    }

    #[test]
    fn an_effect_already_on_another_send_does_nothing() {
        let mut song = Song::new(125);
        let instrument = add(&mut song, "probe");
        let effect = add(&mut song, "probe-effect");
        song.set_send(instrument, 0, Some(send_to(effect))).unwrap();
        song.set_send(instrument, 1, Some(send_to(effect))).unwrap();
        assert_eq!(
            song.track(instrument).sends,
            [Some(send_to(effect)), None, None]
        );
    }

    #[test]
    fn a_send_closing_a_loop_is_refused() {
        let mut song = Song::new(125);
        let first = add(&mut song, "probe-effect");
        let second = add(&mut song, "probe-effect");
        song.set_send(first, 0, Some(send_to(second))).unwrap();
        assert!(matches!(
            song.set_send(second, 2, Some(send_to(first))),
            Err(Error::SendLoop),
        ));
        assert!(matches!(
            song.set_send(first, 1, Some(send_to(first))),
            Err(Error::SendLoop),
        ));
        assert_eq!(song.track(second).sends, [None; 3]);
        assert_eq!(song.track(first).sends, [Some(send_to(second)), None, None]);
    }

    #[test]
    fn mute_and_solo_follow_add_remove_and_solo() {
        let mut song = Song::new(125);
        let soloed = add(&mut song, "probe");
        let other = add(&mut song, "probe");
        let silent = |song: &Song| -> Vec<bool> {
            song.tracks.iter().map(|track| song.silent(track)).collect()
        };
        assert_eq!(silent(&song), [false, false]);
        song.track_mut(soloed).solo = true;
        assert_eq!(silent(&song), [false, true]);
        add(&mut song, "probe");
        assert_eq!(silent(&song), [false, true, true]);
        song.track_mut(other).strip.muted = true;
        song.remove(soloed);
        assert_eq!(silent(&song), [true, false]);
    }

    #[test]
    fn removing_an_effect_removes_every_send_to_it_and_its_outputs() {
        let mut song = Song::new(125);
        let instrument = add(&mut song, "probe");
        let effect = add(&mut song, "probe-effect");
        let kept = add(&mut song, "probe-effect");
        song.set_send(instrument, 0, Some(send_to(effect))).unwrap();
        song.set_send(instrument, 1, Some(send_to(kept))).unwrap();
        song.set_send(kept, 2, Some(send_to(effect))).unwrap();
        song.routing.outputs.insert(2, (StripId::Node(effect), 0));
        song.remove(effect);
        assert_eq!(
            song.track(instrument).sends,
            [None, Some(send_to(kept)), None]
        );
        assert_eq!(song.track(kept).sends, [None; 3]);
        assert_eq!(song.routing.outputs, Song::new(125).routing.outputs);
    }

    #[test]
    fn new_song_master_bands_are_64() {
        let master = Song::new(125).master.strip;
        assert_eq!((master.volume, master.pan), (112, 64));
        assert_eq!(master.bands, [64; 3]);
        assert_eq!(master.medium_frequency, 64);
    }

    #[test]
    fn duration_ends_at_the_last_coloured_bar() {
        let mut song = Song::new(120);
        assert_eq!(song.duration_s(), 0.0);
        let first = add(&mut song, "probe");
        let second = add(&mut song, "probe");
        song.track_mut(first).colours[5] = Some(Colour::Red);
        song.track_mut(second).colours[2] = Some(Colour::Blue);
        // Five bars of four beats at 120 BPM.
        assert!((song.duration_s() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn bar_shows_the_pattern_that_plays() {
        let mut song = Song::new(120);
        let uid = add(&mut song, "rodomonte");
        let track = song.track_mut(uid);
        track.pattern_score[0] = Some(3);
        track.pattern_score[8] = Some(5);
        let shown: Vec<Option<u8>> = (0..=9)
            .map(|bar| track.pattern_at(bar).map(|(index, _)| index))
            .collect();
        let mut expected = vec![Some(3); 8];
        expected.extend([Some(5), Some(5)]);
        assert_eq!(shown, expected);
        let beatrice = &mut song.beatrice;
        beatrice.score[0] = Some(3);
        beatrice.score[8] = Some(5);
        let shown: Vec<Option<u8>> = (0..=9).map(|bar| Some(beatrice.pattern_at(bar))).collect();
        assert_eq!(shown, expected, "Beatrice's row");
    }

    #[test]
    fn beatrice_plays_her_selection_before_her_first_entry() {
        let mut beatrice = Song::new(120).beatrice;
        beatrice.pattern = 9;
        beatrice.score[4] = Some(3);
        let shown: Vec<u8> = (0..=5).map(|bar| beatrice.pattern_at(bar)).collect();
        assert_eq!(shown, [9, 9, 9, 9, 3, 3]);
    }
}
