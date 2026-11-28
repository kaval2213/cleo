use crate::{Error, Song, Track};
use cleo_engine::{
    Band, Command, Control, Engine, EngineSetup, Lane, Learned, NodeId, PortId, Remote,
    SendSettings, StripControl, StripId, StripSettings,
};
use cleo_module::Setup;
use cleo_modules::ModuleState;

/// The song and the engine that plays it: every edit changes both.
pub struct Model {
    song: Song,
    remote: Remote,
    setup: EngineSetup,
}

impl Model {
    /// The model of `song` and its engine, for the caller to hand to the audio stream whole;
    /// New's is `Song::new`'s.
    pub fn new(song: Song, setup: EngineSetup) -> (Self, Engine) {
        let (engine, remote) = Self::build(&song, setup);
        (
            Self {
                song,
                remote,
                setup,
            },
            engine,
        )
    }

    /// The engine of `song`, for live play and export alike. Learned controls wait for
    /// `send_learned`: MIDI inputs open on the returned remote.
    pub fn build(song: &Song, setup: EngineSetup) -> (Engine, Remote) {
        let (engine, mut remote) = Engine::new(setup);
        let transport = &song.transport;
        remote.send(Command::Timeline(Box::new(transport.timeline.clone())));
        remote.send(Command::Shuffle(transport.shuffle));
        remote.send(Command::Loop {
            on: transport.looping.on,
            start: transport.looping.start,
            end: transport.looping.end,
        });
        // Every node before any send names it.
        for track in &song.tracks {
            add_node(&mut remote, &setup, track);
        }
        for track in &song.tracks {
            send_track(&mut remote, song, track);
        }
        let master = &song.master;
        send_strip(
            &mut remote,
            StripId::Master,
            master.strip,
            master.strip.muted,
        );
        send_lanes(&mut remote, StripId::Master, &master.lanes);
        for driver in 0..setup.driver_outputs {
            remote.send(Command::PlugOutput {
                driver,
                source: song.routing.outputs.get(&driver).copied(),
            });
        }
        for (&driver, &gain) in &song.routing.input_gains {
            remote.send(Command::InputGain { driver, gain });
        }
        (engine, remote)
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    /// Transport, taps, MIDI inputs and the frame's flush, which change no song.
    pub fn remote(&mut self) -> &mut Remote {
        &mut self.remote
    }

    /// The learned controls of the song for the shell's open MIDI inputs, by name; one naming
    /// an input that is not open moves nothing.
    pub fn send_learned(&mut self, ports: &[(PortId, String)]) {
        let tracks = self.song.tracks.iter().flat_map(|track| {
            track
                .learned
                .iter()
                .map(|learned| (StripId::Node(track.uid), learned))
        });
        let master = self
            .song
            .master
            .learned
            .iter()
            .map(|learned| (StripId::Master, learned));
        let table = tracks
            .chain(master)
            .filter_map(|(strip, learned)| {
                let port = match &learned.port {
                    None => None,
                    Some(name) => Some(ports.iter().find(|(_, open)| open == name)?.0),
                };
                Some(Learned {
                    port,
                    channel: learned.channel,
                    controller: learned.controller,
                    strip,
                    control: learned.control,
                })
            })
            .collect();
        self.remote.send(Command::Learned(table));
    }

    pub fn add(&mut self, module: ModuleState, name: &str) -> NodeId {
        let uid = self.song.add(module, name);
        let track = self.song.track(uid);
        add_node(&mut self.remote, &self.setup, track);
        send_track(&mut self.remote, &self.song, track);
        self.send_mutes();
        uid
    }

    pub fn remove(&mut self, uid: NodeId) {
        self.song.remove(uid);
        self.remote.send(Command::Remove(uid));
        self.send_mutes();
    }

    pub fn set_send(
        &mut self,
        uid: NodeId,
        slot: usize,
        send: Option<SendSettings>,
    ) -> Result<(), Error> {
        self.song.set_send(uid, slot, send)?;
        let send = self.song.track(uid).sends[slot];
        self.remote.send(Command::Send {
            node: uid,
            slot,
            send,
        });
        Ok(())
    }

    /// A track's mute is the user's; the engine gets the effective one.
    pub fn set_strip(&mut self, strip: StripId, control: StripControl) {
        let settings = match strip {
            StripId::Master => &mut self.song.master.strip,
            StripId::Node(uid) => &mut self.song.track_mut(uid).strip,
        };
        match control {
            StripControl::Volume(volume) => settings.volume = volume,
            StripControl::Pan(pan) => settings.pan = pan,
            StripControl::Mute(muted) => settings.muted = muted,
            StripControl::Equaliser(on) => settings.equaliser = on,
            StripControl::Band(band, gain) => settings.bands[band as usize] = gain,
            StripControl::MediumFrequency(frequency) => settings.medium_frequency = frequency,
        }
        match (strip, control) {
            (StripId::Node(_), StripControl::Mute(_)) => self.send_mutes(),
            _ => self.remote.send(Command::Strip { strip, control }),
        }
    }

    pub fn set_solo(&mut self, uid: NodeId, solo: bool) {
        self.song.track_mut(uid).solo = solo;
        self.send_mutes();
    }

    fn send_mutes(&mut self) {
        for track in &self.song.tracks {
            self.remote.send(Command::Strip {
                strip: StripId::Node(track.uid),
                control: StripControl::Mute(self.song.silent(track)),
            });
        }
    }
}

fn add_node(remote: &mut Remote, setup: &EngineSetup, track: &Track) {
    let module_setup = Setup {
        fs: setup.fs,
        max_block: setup.max_block,
        // shortcut: no samples until the song holds them (this stage's sample step).
        samples: Vec::new(),
    };
    remote.add_node(
        track.uid,
        track.module.module_type(),
        track.module.build(&module_setup),
    );
}

/// Everything of the track but its node and its learned controls.
fn send_track(remote: &mut Remote, song: &Song, track: &Track) {
    let node = track.uid;
    let strip = StripId::Node(node);
    send_strip(remote, strip, track.strip, song.silent(track));
    for (slot, &send) in track.sends.iter().enumerate() {
        if send.is_some() {
            remote.send(Command::Send { node, slot, send });
        }
    }
    for (channel, driver) in track.inputs.iter().enumerate() {
        if !driver.is_empty() {
            remote.send(Command::PlugInputs {
                node,
                channel,
                driver: driver.clone().into_boxed_slice(),
            });
        }
    }
    remote.send(Command::TrackMidi {
        node,
        channel: track.channel,
        armed: false,
    });
    // Else the bar-start fill records the parameters' defaults.
    for (index, &value) in track.module.params().iter().enumerate() {
        remote.send(Command::Param {
            node,
            index: index as u16,
            value,
        });
    }
    send_lanes(remote, strip, &track.lanes);
    remote.send(Command::PatternScore {
        node,
        score: track.pattern_score.clone(),
    });
    remote.send(Command::MuteScore {
        node,
        score: track.mute_score.clone(),
    });
    remote.send(Command::Sequences {
        node,
        sequences: track.sequences.clone().into_boxed_slice(),
    });
}

fn send_strip(remote: &mut Remote, strip: StripId, settings: StripSettings, muted: bool) {
    let [bass, medium, treble] = settings.bands;
    let controls = [
        StripControl::Volume(settings.volume),
        StripControl::Pan(settings.pan),
        StripControl::Mute(muted),
        StripControl::Equaliser(settings.equaliser),
        StripControl::Band(Band::Bass, bass),
        StripControl::Band(Band::Medium, medium),
        StripControl::Band(Band::Treble, treble),
        StripControl::MediumFrequency(settings.medium_frequency),
    ];
    for control in controls {
        remote.send(Command::Strip { strip, control });
    }
}

fn send_lanes(remote: &mut Remote, strip: StripId, lanes: &[(Control, Box<Lane>)]) {
    for (control, lane) in lanes {
        remote.send(Command::Lane {
            strip,
            control: *control,
            lane: Some(lane.clone()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_engine::{RENDER_BLOCK, RenderProgress, SeqEvent, SeqKind, Sequence};
    use cleo_theory::{TICKS_PER_QUARTER, tiny};

    const FS: f64 = 8000.0;
    /// A bar at 120 BPM.
    const BAR: usize = 16000;
    /// The quarter note's frames in bar 1.
    const NOTE: std::ops::Range<usize> = BAR..BAR + BAR / 4;
    const PROBE: f32 = 0.5 * 64.0 / 127.0;

    fn setup() -> EngineSetup {
        EngineSetup {
            fs: FS,
            max_block: RENDER_BLOCK,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        }
    }

    /// A Probe playing a quarter note at bar 1.
    fn song(volume: u8) -> (Song, NodeId) {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("probe").unwrap(), "Probe");
        let events = tiny::parse("c4")
            .unwrap()
            .into_iter()
            .map(|note| SeqEvent {
                tick: note.start,
                kind: SeqKind::Note {
                    channel: 0,
                    key: note.key,
                    velocity: note.velocity,
                    length: note.length,
                },
            })
            .collect();
        let track = song.track_mut(uid);
        track.sequences = vec![Sequence::new(1, 1, TICKS_PER_QUARTER as u16, events)];
        track.strip.volume = volume;
        (song, uid)
    }

    fn effect_song() -> (Song, NodeId, NodeId) {
        let (mut song, instrument) = song(100);
        let effect = song.add(ModuleState::new("probe-effect").unwrap(), "Effect");
        (song, instrument, effect)
    }

    fn send_to(target: NodeId) -> SendSettings {
        SendSettings {
            target,
            pre: true,
            level: 100,
        }
    }

    /// The left channel of `strip` over bars 0 and 1.
    fn play(model: &mut Model, engine: &mut Engine, strip: StripId) -> Vec<f32> {
        let mut left = Vec::new();
        let progress = RenderProgress::default();
        let rendered = engine.render(model.remote(), 0..2, &[strip], &progress, |_, [l, _]| {
            left.extend_from_slice(l);
        });
        assert!(rendered, "nothing cancels the render");
        left
    }

    fn played(song: Song, strip: StripId) -> Vec<f32> {
        let (mut model, mut engine) = Model::new(song, setup());
        play(&mut model, &mut engine, strip)
    }

    /// The volume law, `43 v / 128 − 40` dB.
    fn volume_gain(volume: u8) -> f32 {
        10.0_f32.powf((43.0 * f32::from(volume) / 128.0 - 40.0) / 20.0)
    }

    #[test]
    fn the_built_engine_plays_the_track_at_its_bar_and_volume() {
        let (song, uid) = song(90);
        let left = played(song, StripId::Node(uid));
        let expected = PROBE * volume_gain(90) * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            left[..NOTE.start].iter().all(|&x| x == 0.0),
            "silent before bar 1"
        );
        assert!(
            left[NOTE].iter().all(|&x| (x - expected).abs() < 1e-6),
            "the note at the strip's volume, {expected}"
        );
        assert!(
            left[NOTE.end..].iter().all(|&x| x == 0.0),
            "silent after the note"
        );
    }

    #[test]
    fn a_volume_edit_after_the_build_plays_as_if_built_with_it() {
        let (song_100, uid) = song(100);
        let (mut model, mut engine) = Model::new(song_100, setup());
        model.set_strip(StripId::Node(uid), StripControl::Volume(60));
        let edited = play(&mut model, &mut engine, StripId::Master);
        assert_eq!(model.song().track(uid).strip.volume, 60);
        assert_eq!(edited, played(song(60).0, StripId::Master));
        assert_ne!(edited, played(song(100).0, StripId::Master));
    }

    #[test]
    fn a_send_edit_after_the_build_plays_as_if_built_with_it() {
        let (song, instrument, effect) = effect_song();
        let mut sent = song.clone();
        sent.set_send(instrument, 0, Some(send_to(effect))).unwrap();
        let (mut model, mut engine) = Model::new(song.clone(), setup());
        model
            .set_send(instrument, 0, Some(send_to(effect)))
            .unwrap();
        let edited = play(&mut model, &mut engine, StripId::Master);
        assert_eq!(edited, played(sent, StripId::Master));
        assert_ne!(edited, played(song, StripId::Master));
    }

    #[test]
    fn a_removed_track_plays_nothing() {
        let (song, instrument, effect) = effect_song();
        let (mut model, mut engine) = Model::new(song, setup());
        model
            .set_send(instrument, 0, Some(send_to(effect)))
            .unwrap();
        model.remove(instrument);
        let left = play(&mut model, &mut engine, StripId::Master);
        assert!(left.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn solo_mutes_the_other_tracks_in_the_engine() {
        let (song, instrument, effect) = effect_song();
        let (mut model, mut engine) = Model::new(song, setup());
        model
            .set_send(instrument, 0, Some(send_to(effect)))
            .unwrap();
        model.set_solo(effect, true);
        let left = play(&mut model, &mut engine, StripId::Master);
        // The pre send of a muted strip is silent too.
        assert!(left.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn learned_controls_follow_the_open_inputs_by_name() {
        let mut song = Song::new(120);
        let learned = |port: Option<&str>, controller| crate::LearnedControl {
            port: port.map(str::to_owned),
            channel: None,
            controller,
            control: Control::Volume,
        };
        song.master.learned = vec![
            learned(Some("B"), 7),
            learned(Some("Closed"), 8),
            learned(None, 9),
        ];
        let (mut model, mut engine) = Model::new(song, setup());
        let (a, mut input_a) = model.remote().add_midi_input().unwrap();
        let (b, mut input_b) = model.remote().add_midi_input().unwrap();
        model.send_learned(&[(a, "A".to_owned()), (b, "B".to_owned())]);
        let mut volume_after = |input: &mut cleo_engine::MidiInput, controller, value| {
            input.push(std::time::Instant::now(), &[0xb0, controller, value]);
            for _ in 0..2 {
                engine.process(&[], &mut [], RENDER_BLOCK, std::time::Instant::now());
                model.remote().flush();
            }
            model.remote().master().settings().volume
        };
        assert_eq!(
            volume_after(&mut input_a, 7, 10),
            112,
            "B's controller on A"
        );
        assert_eq!(volume_after(&mut input_b, 7, 10), 10, "B's controller");
        assert_eq!(volume_after(&mut input_a, 8, 20), 10, "a closed input's");
        assert_eq!(volume_after(&mut input_a, 9, 30), 30, "any input's");
    }
}
