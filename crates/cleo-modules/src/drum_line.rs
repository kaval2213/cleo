//! A drum machine's front for any list of sampled lines: each hit a take of its line's layer
//! for its level read at its own rate, decaying, the line's older sound fading out by a raised
//! cosine, a choke group's higher ranks faded, the lines summed unclipped.

use crate::{Line, LineState, PatternHits, PatternNote, PatternNotes, Takes};
use cleo_dsp::{END_LEVEL, Interpolator, Kernel, fixed_point, time};
use cleo_module::{Block, EventKind, Midi, Module, ParamDesc, SampleData, Samples, Steps, Unit};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::any::Any;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::sync::Arc;

/// A drum pattern's steps: one bar of sixteenths.
pub const STEPS: u16 = 16;
/// A retrigger's and a choke's fade.
pub(crate) const FADE_S: f64 = 0.001;
/// The decay curve's steepness: a quarter of the knob reaches 30 ms.
const DECAY_CURVE: f64 = 2.148e9;

/// A transposition in semitones, its 0–127 lane entries `24 t − 12`.
pub(crate) const PITCH: ParamDesc = ParamDesc {
    id: "pitch",
    name: "drum-pitch",
    min: -12.0,
    max: 12.0,
    default: 0.0,
    steps: Steps::Continuous,
    unit: Some(Unit::Semitones),
    smoothing_ms: None,
    shown: None,
    automated: true,
};

/// A position 0–127 on the decay curve, shown as its time constant.
pub(crate) const DECAY: ParamDesc = ParamDesc {
    id: "decay",
    name: "drum-decay",
    min: 0.0,
    max: 127.0,
    default: 64.0,
    steps: Steps::Count(128),
    unit: Some(Unit::Ms),
    smoothing_ms: None,
    shown: Some(decay_ms),
    automated: true,
};

static VALUES: [ParamDesc; 2] = [PITCH, DECAY];

/// A line's Pitch and Decay parameter ids.
macro_rules! line_param_ids {
    ($id:literal) => {
        [concat!($id, "-pitch"), concat!($id, "-decay")]
    };
}
pub(crate) use line_param_ids;

/// The lines' own Pitch and Decay, two a line in their order, `ids` each line's
/// `line_param_ids!`.
pub(crate) const fn line_params<const N: usize>(ids: &[[&'static str; 2]]) -> [ParamDesc; N] {
    assert!(N == 2 * ids.len(), "two parameters a line");
    let mut params = [PITCH; N];
    let mut index = 0;
    while index < ids.len() {
        params[2 * index] = ParamDesc {
            id: ids[index][0],
            ..PITCH
        };
        params[2 * index + 1] = ParamDesc {
            id: ids[index][1],
            ..DECAY
        };
        index += 1;
    }
    params
}

/// The decay's time constant at a position 0–127: the factor
/// `0.99 + 0.00999 ln(1 + c t) / ln(1 + c)` a sample at 44100 Hz.
pub(crate) fn decay_tau_s(position: f32) -> f64 {
    let t = f64::from(position.clamp(0.0, 127.0)) / 127.0;
    let factor = 0.99 + 0.00999 * (DECAY_CURVE * t).ln_1p() / DECAY_CURVE.ln_1p();
    -1.0 / (44100.0 * factor.ln())
}

fn decay_ms(position: f32) -> f32 {
    (1000.0 * decay_tau_s(position)) as f32
}

/// A machine's lines, as its patterns know them.
pub trait Kit: Clone + std::fmt::Debug + Default + PartialEq + Send + 'static {
    const LINES: &'static [Line];
    /// The lines' names in their order, for `PatternNotes::names`.
    const NAMES: &'static [&'static str];
    /// A step's recorded values, as many as the line with the most `values`.
    type Values: Copy
        + std::fmt::Debug
        + Default
        + Eq
        + Send
        + Serialize
        + DeserializeOwned
        + AsRef<[Option<u8>]>
        + AsMut<[Option<u8>]>;

    /// The line's per-step controls: a sample line's Pitch and Decay.
    fn values(_line: usize) -> &'static [ParamDesc] {
        &VALUES
    }
}

/// The names of `lines`, in their order.
pub(crate) const fn line_names<const N: usize>(lines: &[Line; N]) -> [&'static str; N] {
    let mut names = [""; N];
    let mut index = 0;
    while index < N {
        names[index] = lines[index].name;
        index += 1;
    }
    names
}

/// A machine's saved line states, one a line of `K`: a missing one `Normal`, one past the
/// lines ignored.
pub(crate) fn line_states<'de, K: Kit, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<LineState>, D::Error> {
    let mut states = Vec::<LineState>::deserialize(deserializer)?;
    states.resize(K::LINES.len(), LineState::Normal);
    Ok(states)
}

/// A step of a line: its level and its recorded values, `None` taking the descriptor's default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Cell<V> {
    level: u8,
    values: V,
}

/// A drum machine's pattern: a level 0–4 and the line's values a line and step. A line is a
/// row, so its index is its key in `PatternNotes`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(bound = "")]
pub struct Hits<K: Kit> {
    /// By step and line; only the cells holding something.
    cells: BTreeMap<(u16, u16), Cell<K::Values>>,
    #[serde(skip)]
    kit: PhantomData<K>,
}

impl<K: Kit> Hits<K> {
    fn cell(&self, step: u16, line: usize) -> Cell<K::Values> {
        let key = (step, line as u16);
        self.cells.get(&key).copied().unwrap_or_default()
    }

    fn set_cell(&mut self, step: u16, line: usize, cell: Cell<K::Values>) {
        if (step >= STEPS) || (line >= K::LINES.len()) {
            return;
        }
        let key = (step, line as u16);
        if cell == Cell::default() {
            self.cells.remove(&key);
        } else {
            self.cells.insert(key, cell);
        }
    }

    /// The cells of `step` holding a hit or a recorded value: line, level, values.
    pub(crate) fn step_cells(&self, step: u16) -> impl Iterator<Item = (usize, u8, &K::Values)> {
        (self.cells.range((step, 0)..(step + 1, 0)))
            .map(|(&(_, line), cell)| (usize::from(line), cell.level.min(4), &cell.values))
    }
}

/// A MIDI velocity's level, `⌈v / 32⌉`.
fn velocity_level(velocity: u8) -> u8 {
    velocity.div_ceil(32).clamp(1, 4)
}

/// A level's note velocity, the loudest of its velocities.
fn level_velocity(level: u8) -> u8 {
    [32, 64, 96, 127][usize::from(level.clamp(1, 4) - 1)]
}

impl<K: Kit> PatternHits for Hits<K> {
    fn lines(&self) -> &'static [Line] {
        K::LINES
    }

    fn steps(&self) -> u16 {
        STEPS
    }

    fn level(&self, step: u16, line: usize) -> u8 {
        self.cell(step, line).level.min(4)
    }

    fn set_level(&mut self, step: u16, line: usize, level: u8) {
        let cell = self.cell(step, line);
        self.set_cell(
            step,
            line,
            Cell {
                level: level.min(4),
                ..cell
            },
        );
    }

    fn values(&self, line: usize) -> &'static [ParamDesc] {
        K::values(line)
    }

    /// An unrecorded step reads as the descriptor's default.
    fn value(&self, step: u16, line: usize, index: usize) -> u8 {
        let desc = &K::values(line)[index];
        (self.cell(step, line).values.as_ref()[index])
            .unwrap_or_else(|| desc.to_midi(desc.default))
            .min(127)
    }

    fn set_value(&mut self, step: u16, line: usize, index: usize, value: u8) {
        let mut cell = self.cell(step, line);
        cell.values.as_mut()[index] = Some(value.min(127));
        self.set_cell(step, line, cell);
    }
}

/// Each hit a one-step note on its line's row, its velocity its level's.
impl<K: Kit> PatternNotes for Hits<K> {
    fn notes(&self) -> Vec<PatternNote> {
        (self.cells.iter())
            .filter(|(_, cell)| cell.level > 0)
            .map(|(&(step, line), cell)| PatternNote {
                step,
                key: line as u8,
                length: 1,
                velocity: level_velocity(cell.level),
                flags: 0,
            })
            .collect()
    }

    fn steps(&self) -> u16 {
        STEPS
    }

    fn keys(&self) -> RangeInclusive<u8> {
        0..=(K::LINES.len() - 1) as u8
    }

    fn names(&self) -> Option<&'static [&'static str]> {
        Some(K::NAMES)
    }

    fn add(&mut self, note: PatternNote) {
        self.set_level(
            note.step,
            usize::from(note.key),
            velocity_level(note.velocity),
        );
    }

    /// The hit keeps its level; the steps' values stay where they are.
    fn move_note(&mut self, from: (u16, u8), (step, key): (u16, u8)) {
        let level = self.level(from.0, usize::from(from.1));
        if level > 0 {
            self.delete(from);
            self.set_level(step, usize::from(key), level);
        }
    }

    fn resize(&mut self, _at: (u16, u8), _length: u16) {}

    fn set_velocity(&mut self, (step, key): (u16, u8), velocity: u8) {
        if self.level(step, usize::from(key)) > 0 {
            self.set_level(step, usize::from(key), velocity_level(velocity));
        }
    }

    fn delete(&mut self, (step, key): (u16, u8)) {
        self.set_level(step, usize::from(key), 0);
    }
}

/// Where a line stands in its module's choke group: a hit fades the group's higher ranks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Choke {
    pub group: u8,
    pub rank: u8,
}

/// A line's sound: its layers soft to loud, each its takes, and its gain at each level.
pub(crate) struct DrumLine {
    pub layers: Vec<Vec<Arc<SampleData>>>,
    pub gains: [f32; 4],
    pub choke: Option<Choke>,
}

/// The default gains of a line of gain `g`: 6 dB between levels.
pub(crate) fn level_gains(g: f32) -> [f32; 4] {
    [g / 8.0, g / 4.0, g / 2.0, g]
}

/// The gains of a recorded line of gain `g` whose layers have the loudness `loudness`, soft to
/// loud: each level 6 dB under the next whatever its layer's own loudness.
pub(crate) fn recorded_gains(g: f32, loudness: &[f32]) -> [f32; 4] {
    let loudest = loudness[loudness.len() - 1];
    let gains = level_gains(g);
    std::array::from_fn(|index| {
        let layer = layer_at(index as u8 + 1, loudness.len());
        gains[index] * loudest / loudness[layer]
    })
}

/// A sample machine's lines playing `takes`, `table` each line with its level 4 gain `G` in dB
/// on its takes' scale; a line missing from `takes` is silent.
pub(crate) fn sample_lines<P>(
    table: &[(Line, f32, P)],
    choke: fn(&str) -> Option<Choke>,
    takes: &Takes,
) -> Vec<DrumLine> {
    (table.iter())
        .map(|&(line, gain_db, _)| {
            let g = 10.0_f32.powf(gain_db / 20.0);
            let choke = choke(line.id);
            match takes.get(line.id) {
                Some(recorded) => DrumLine {
                    layers: recorded.layers.clone(),
                    gains: recorded_gains(g, &recorded.loudness),
                    choke,
                },
                None => DrumLine {
                    layers: Vec::new(),
                    gains: level_gains(g),
                    choke,
                },
            }
        })
        .collect()
}

/// The layer of `layers` that level 1–4 plays, `round((ℓ − 1)(n − 1) / 3)`.
fn layer_at(level: u8, layers: usize) -> usize {
    // the thirds never fall on a half
    (usize::from(level.clamp(1, 4) - 1) * (layers - 1) + 1) / 3
}

/// A hit's sound: a take read from its first frame, decaying, fading out once replaced.
#[derive(Clone, Copy)]
struct Sound {
    layer: usize,
    take: usize,
    /// 32.32 frames.
    position: u64,
    increment: u64,
    kernel: &'static Kernel,
    gain: f32,
    envelope: f32,
    decay: f32,
    /// Samples of its fade gone, `None` while it sounds whole.
    faded: Option<u32>,
}

struct Player {
    line: DrumLine,
    /// The next take of each layer.
    turns: Vec<usize>,
    /// The hit sounding and the one fading out.
    sounds: [Option<Sound>; 2],
}

/// A machine's lines ready to play, silent: what `DrumMachine::edit` swaps in when its takes
/// arrive, built off the audio thread.
pub(crate) struct Players(Vec<Player>);

impl From<Vec<DrumLine>> for Players {
    fn from(lines: Vec<DrumLine>) -> Self {
        Self(
            (lines.into_iter())
                .map(|line| Player {
                    turns: vec![0; line.layers.len()],
                    line,
                    sounds: [None; 2],
                })
                .collect(),
        )
    }
}

/// The lines' sounds.
pub(crate) struct Drums {
    fs: f64,
    fade_len: u32,
    interpolator: &'static Interpolator,
    players: Vec<Player>,
}

impl Drums {
    /// Takes the shared kernel bank, so call it off the audio thread.
    pub(crate) fn new(lines: Vec<DrumLine>, fs: f64) -> Self {
        Self {
            fs,
            fade_len: time::samples(FADE_S, fs) as u32,
            interpolator: Interpolator::shared(),
            players: Players::from(lines).0,
        }
    }

    /// Every layer starts again from its first take.
    pub(crate) fn restart_turns(&mut self) {
        for player in &mut self.players {
            player.turns.fill(0);
        }
    }

    pub(crate) fn silence(&mut self) {
        for player in &mut self.players {
            player.sounds = [None; 2];
        }
    }

    /// Hits `line` at `level` 1–4 at the gain `gain`, transposed `pitch` semitones, its decay at
    /// the position `decay` 0–127. A line without a take is silent.
    pub(crate) fn hit(&mut self, line: usize, level: u8, gain: f32, pitch: f32, decay: f32) {
        let Some(player) = self.players.get_mut(line) else {
            return;
        };
        let layers = player.line.layers.len();
        if layers == 0 {
            return;
        }
        let layer = layer_at(level, layers);
        let takes = &player.line.layers[layer];
        if takes.is_empty() {
            return;
        }
        let take = player.turns[layer] % takes.len();
        player.turns[layer] = (take + 1) % takes.len();
        let ratio = (f64::from(pitch) / 12.0).exp2() * takes[take].fs() / self.fs;
        let sound = Sound {
            layer,
            take,
            position: 0,
            increment: fixed_point(ratio),
            kernel: self.interpolator.kernel(ratio),
            gain,
            envelope: 1.0,
            decay: time::decay_multiplier(decay_tau_s(decay), self.fs) as f32,
            faded: None,
        };
        if let Some(choke) = player.line.choke {
            for other in &mut self.players {
                if (other.line.choke)
                    .is_some_and(|own| (own.group == choke.group) && (own.rank > choke.rank))
                {
                    fade(&mut other.sounds);
                }
            }
        }
        let sounds = &mut self.players[line].sounds;
        fade(sounds);
        let slot = match sounds {
            [None, _] => 0,
            [_, None] => 1,
            [Some(first), Some(second)] => usize::from(first.faded < second.faded),
        };
        sounds[slot] = Some(sound);
    }

    /// Writes the lines' sum into `frames` of both outputs.
    pub(crate) fn render(&mut self, outputs: &mut [&mut [f32]; 2], frames: std::ops::Range<usize>) {
        let [left, right] = outputs;
        let (left, right) = (&mut left[frames.clone()], &mut right[frames]);
        left.fill(0.0);
        right.fill(0.0);
        for player in &mut self.players {
            for slot in &mut player.sounds {
                let Some(sound) = slot else {
                    continue;
                };
                let take = &player.line.layers[sound.layer][sound.take];
                let ended = match take.samples() {
                    Samples::I16 { channels, scale } => {
                        play(sound, channels, *scale, self.fade_len, left, right)
                    }
                    Samples::F32(channels) => {
                        play(sound, channels, 1.0, self.fade_len, left, right)
                    }
                };
                if ended {
                    *slot = None;
                }
            }
        }
    }
}

/// A sound's gain `faded` samples into its raised-cosine fade of `fade_len`, 1 while it sounds
/// whole.
pub(crate) fn fade_gain(faded: Option<u32>, fade_len: u32) -> f64 {
    faded.map_or(1.0, |faded| {
        0.5 + 0.5 * (PI * f64::from(faded) / f64::from(fade_len)).cos()
    })
}

/// Starts the fade of every sound not yet fading.
fn fade(sounds: &mut [Option<Sound>; 2]) {
    for sound in sounds.iter_mut().flatten() {
        sound.faded.get_or_insert(0);
    }
}

/// Adds the sound into the outputs; returns whether it ended: past its take's last frame, its
/// envelope under 2^-17 or its fade done.
fn play<S: Copy + Into<f32>>(
    sound: &mut Sound,
    channels: &[Box<[S]>],
    scale: f32,
    fade_len: u32,
    left: &mut [f32],
    right: &mut [f32],
) -> bool {
    let Some(first) = channels.first() else {
        return true;
    };
    let second = channels.get(1).unwrap_or(first);
    let frames = first.len() as u64;
    for (left, right) in left.iter_mut().zip(right.iter_mut()) {
        if (sound.position >> 32) >= frames {
            return true;
        }
        let gain = scale * sound.gain * sound.envelope * fade_gain(sound.faded, fade_len) as f32;
        *left += gain * sound.kernel.read(first, sound.position);
        *right += gain * sound.kernel.read(second, sound.position);
        sound.position += sound.increment;
        sound.envelope *= sound.decay;
        if sound.envelope < END_LEVEL {
            return true;
        }
        if let Some(faded) = &mut sound.faded {
            *faded += 1;
            if *faded >= fade_len {
                return true;
            }
        }
    }
    false
}

/// Whether `line` plays under `states`: the solo lines while any is solo, else every line not
/// muted.
pub(crate) fn plays(states: &[LineState], line: usize) -> bool {
    if states.contains(&LineState::Solo) {
        states[line] == LineState::Solo
    } else {
        states[line] != LineState::Muted
    }
}

/// A hit a machine's front asks for: its line, level 1–4 and the MIDI velocity that struck it, if
/// one did, with the line's Pitch and Decay at the hit.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Strike {
    pub line: usize,
    pub level: u8,
    pub velocity: Option<u8>,
    pub pitch: f32,
    pub decay: f32,
}

/// What every machine of Pitch-and-Decay lines plays from: its patterns, line states and the
/// lines' own Pitch and Decay, which a step's recorded value overrides.
pub(crate) struct Front<K: Kit> {
    patterns: Vec<Hits<K>>,
    /// One a line of `K::LINES`.
    states: Vec<LineState>,
    /// Two a line: Pitch, then Decay.
    params: Vec<f32>,
    playing: u8,
}

impl<K: Kit> Front<K> {
    pub(crate) fn new(patterns: Vec<Hits<K>>, states: &[LineState], params: &[f32]) -> Self {
        Self {
            patterns,
            states: states.to_vec(),
            params: params.to_vec(),
            playing: 0,
        }
    }

    /// Takes in a pattern step, a MIDI note on, a parameter or a pattern change, calling
    /// `strike` for each hit it asks for.
    pub(crate) fn event(&mut self, kind: EventKind, mut strike: impl FnMut(Strike)) {
        match kind {
            EventKind::Step {
                sixteenth,
                sequence: false,
                ..
            } => self.play_step(sixteenth, strike),
            EventKind::Midi(Midi::NoteOn { key, velocity, .. }) => {
                let Some(line) = K::LINES.iter().position(|line| line.key == key) else {
                    return;
                };
                if plays(&self.states, line) {
                    strike(Strike {
                        line,
                        level: velocity_level(velocity),
                        velocity: Some(velocity),
                        pitch: self.params[2 * line],
                        decay: self.params[2 * line + 1],
                    });
                }
            }
            EventKind::Param { index, value } => self.params[usize::from(index)] = value,
            EventKind::Pattern { index, .. } => self.playing = index,
            _ => {}
        }
    }

    fn play_step(&self, sixteenth: u8, mut strike: impl FnMut(Strike)) {
        let step = u16::from(sixteenth) % STEPS;
        let pattern = &self.patterns[usize::from(self.playing)];
        for (line, level, values) in pattern.step_cells(step) {
            if (level == 0) || !plays(&self.states, line) {
                continue;
            }
            let own = &self.params[2 * line..2 * line + 2];
            let value = |index: usize| {
                let desc = &VALUES[index];
                (values.as_ref()[index]).map_or(own[index], |value| desc.from_midi(value))
            };
            strike(Strike {
                line,
                level,
                velocity: None,
                pitch: value(0),
                decay: value(1),
            });
        }
    }

    /// Swaps in the state's `(index, pattern)` or its line states' `Vec`; whether the edit was
    /// one of them.
    pub(crate) fn edit(&mut self, edit: &mut Box<dyn Any + Send>) -> bool {
        if let Some((index, pattern)) = edit.downcast_mut::<(u8, Hits<K>)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
        } else if let Some(states) = edit.downcast_mut::<Vec<LineState>>() {
            std::mem::swap(states, &mut self.states);
        } else {
            return false;
        }
        true
    }
}

/// A drum machine playing its patterns' hits and MIDI notes on `Drums`.
pub(crate) struct DrumMachine<K: Kit> {
    front: Front<K>,
    drums: Drums,
}

impl<K: Kit> DrumMachine<K> {
    /// Its turns start from each layer's first take, so a render from a build repeats.
    pub(crate) fn new(
        patterns: Vec<Hits<K>>,
        states: &[LineState],
        params: &[f32],
        lines: Vec<DrumLine>,
        fs: f64,
    ) -> Self {
        Self {
            front: Front::new(patterns, states, params),
            drums: Drums::new(lines, fs),
        }
    }
}

impl<K: Kit> Module for DrumMachine<K> {
    fn process(&mut self, block: &mut Block<'_>) {
        let mut start = 0;
        for i in 0..block.events().len() {
            let event = block.events()[i];
            self.drums.render(&mut block.outputs, start..event.frame);
            start = event.frame;
            if event.kind == EventKind::Play {
                self.drums.restart_turns();
            }
            let drums = &mut self.drums;
            self.front.event(event.kind, |strike| {
                let Some(player) = drums.players.get(strike.line) else {
                    return;
                };
                // A MIDI hit's gain is `g_4 v / 127`.
                let gain = match strike.velocity {
                    Some(velocity) => player.line.gains[3] * f32::from(velocity) / 127.0,
                    None => player.line.gains[usize::from(strike.level - 1)],
                };
                drums.hit(strike.line, strike.level, gain, strike.pitch, strike.decay);
            });
        }
        let frames = block.frames();
        self.drums.render(&mut block.outputs, start..frames);
    }

    /// The edit is the front's or the lines' `Players`, which goes back holding what it
    /// replaced.
    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if !self.front.edit(&mut edit)
            && let Some(Players(players)) = edit.downcast_mut::<Players>()
        {
            std::mem::swap(players, &mut self.drums.players);
        }
        Some(edit)
    }

    fn stop(&mut self) {
        self.drums.silence();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe_drums::{ProbeKit, lines as probe_lines};
    use crate::test_events::{
        BLOCK, build_with_takes, note, note_off, process, process_stereo, step,
    };
    use crate::{MODULE_TYPES, ModuleState};
    use cleo_dsp::test_util::{RATES, period_frequency, rms_db, silent_from};
    use cleo_module::{Depth, Setup};
    use std::f64::consts::TAU;

    fn take(fs: f64, signal: Vec<f32>) -> Arc<SampleData> {
        let channels = vec![signal.into_boxed_slice()].into();
        Arc::new(SampleData::new(fs, Depth::Float, Samples::F32(channels)))
    }

    fn line(take: Arc<SampleData>, choke: Option<Choke>) -> DrumLine {
        DrumLine {
            layers: vec![vec![take]],
            gains: level_gains(1.0),
            choke,
        }
    }

    fn dc(frames: usize) -> Arc<SampleData> {
        take(44100.0, vec![1.0; frames])
    }

    /// The left output of `len` frames, each hit `(frame, line, level, pitch, decay)` at its
    /// frame, in order, at its line's gain for its level.
    fn run(drums: &mut Drums, len: usize, hits: &[(usize, usize, u8, f32, f32)]) -> Vec<f32> {
        let (mut left, mut right) = (vec![0.0; len], vec![0.0; len]);
        let mut start = 0;
        for &(frame, line, level, pitch, decay) in hits {
            drums.render(&mut [&mut left, &mut right], start..frame);
            let gain = drums.players[line].line.gains[usize::from(level - 1)];
            drums.hit(line, level, gain, pitch, decay);
            start = frame;
        }
        drums.render(&mut [&mut left, &mut right], start..len);
        assert_eq!(left, right, "a mono take on both sides");
        left
    }

    fn setup() -> Setup {
        Setup {
            fs: 44100.0,
            max_block: BLOCK,
            samples: Vec::new(),
        }
    }

    const NORMAL: [LineState; 7] = [LineState::Normal; 7];

    /// `probe-drums`' parameters at their defaults.
    fn probe_params() -> Vec<f32> {
        let params = crate::probe_drums::PROBE_DRUMS.params;
        params.iter().map(|desc| desc.default).collect()
    }

    fn probe_machine(hits: Hits<ProbeKit>, states: &[LineState]) -> DrumMachine<ProbeKit> {
        DrumMachine::new(vec![hits], states, &probe_params(), probe_lines(), 44100.0)
    }

    /// The lines holding a sound.
    fn sounding<K: Kit>(machine: &DrumMachine<K>) -> Vec<usize> {
        (machine.drums.players.iter().enumerate())
            .filter(|(_, player)| player.sounds.iter().any(Option::is_some))
            .map(|(line, _)| line)
            .collect()
    }

    /// Every drum machine of `MODULE_TYPES`, as a new state and its line count.
    fn drum_machines() -> impl Iterator<Item = (ModuleState, usize)> {
        MODULE_TYPES.iter().filter_map(|module_type| {
            let state = ModuleState::new(module_type.id).unwrap();
            let lines = (state.pattern(0)).and_then(|pattern| Some(pattern.hits()?.lines().len()));
            lines.map(|lines| (state, lines))
        })
    }

    fn fade_gain(k: usize, fade_len: u32) -> f32 {
        if k >= fade_len as usize {
            return 0.0;
        }
        (0.5 + 0.5 * (PI * k as f64 / f64::from(fade_len)).cos()) as f32
    }

    #[test]
    fn pitch_is_twelve_semitones_each_way() {
        let (hz, source_fs) = (1000.0, 48000.0);
        let sine: Vec<f32> = (0..48000)
            .map(|i| (0.5 * (TAU * hz * f64::from(i) / source_fs).sin()) as f32)
            .collect();
        for fs in RATES {
            let new = || Drums::new(vec![line(take(source_fs, sine.clone()), None)], fs);
            let mut drums = new();
            drums.hit(0, 4, 1.0, PITCH.default, 127.0);
            let sound = drums.players[0].sounds[0].unwrap();
            assert_eq!(
                sound.increment,
                fixed_point(source_fs / fs),
                "the default at {fs} Hz"
            );
            for position in [0, 32, 64, 96, 127] {
                let t = f64::from(position) / 127.0;
                let rho = (2.0 * t - 1.0).exp2();
                let mut drums = new();
                let heard = run(
                    &mut drums,
                    20000,
                    &[(0, 0, 4, PITCH.from_midi(position), 127.0)],
                );
                let sound = drums.players[0].sounds[0].unwrap();
                let ratio = sound.increment as f64 / fixed_point(1.0) as f64;
                assert!(
                    (ratio / (rho * source_fs / fs) - 1.0).abs() < 1e-6,
                    "{position}"
                );
                let frequency = period_frequency(&heard[100..], fs).unwrap();
                let cents = 1200.0 * (frequency / (rho * hz)).log2();
                assert!(cents.abs() < 1.0, "{position} at {fs} Hz: {cents} cents");
            }
        }
    }

    #[test]
    fn decay_time_constants_follow_the_curve() {
        let stated_ms = [
            (0_u8, 2.26),
            (16, 23.29),
            (32, 34.82),
            (64, 68.99),
            (96, 161.77),
        ];
        for fs in RATES {
            for (position, stated) in stated_ms {
                let mut drums = Drums::new(vec![line(dc(44100), None)], fs);
                let heard = run(&mut drums, 2000, &[(0, 0, 4, 0.0, f32::from(position))]);
                let (from, span) = (100, 400);
                let ratio = f64::from(heard[from] / heard[from + span]);
                let tau_ms = 1000.0 * span as f64 / (fs * ratio.ln());
                assert!(
                    (tau_ms / stated - 1.0).abs() < 0.01,
                    "{position} at {fs} Hz: {tau_ms} ms, stated {stated}"
                );
            }
        }
    }

    #[test]
    fn transposed_reads_leave_images_80_db_down() {
        let source_fs = 48000.0;
        let sine: Vec<f32> = (0..48000)
            .map(|i| (0.5 * (TAU * 0.45 * f64::from(i)).sin()) as f32)
            .collect();
        // r = 2 for a sample at the device's rate, 2.18 for one at 48000 Hz at 44100 Hz
        for fs in [48000.0, 44100.0] {
            let mut drums = Drums::new(vec![line(take(source_fs, sine.clone()), None)], fs);
            let heard = run(&mut drums, 20000, &[(0, 0, 4, 12.0, 127.0)]);
            let images_db = rms_db(&heard[200..]) - rms_db(&sine);
            assert!(images_db < -80.0, "at {fs} Hz: {images_db} dB");
        }
    }

    /// A hit at `first` and a hit at `second` at half the decay: until the second the first
    /// alone, then the first faded by the raised cosine plus a lone hit at the second.
    fn retrigger(first: u8, second: u8) {
        for fs in RATES {
            let new = || Drums::new(vec![line(dc(44100), None)], fs);
            let at = time::samples(decay_tau_s(64.0) * 2.0_f64.ln(), fs) as usize;
            let len = at + 1000;
            let both = run(
                &mut new(),
                len,
                &[(0, 0, first, 0.0, 64.0), (at, 0, second, 0.0, 64.0)],
            );
            let old = run(&mut new(), len, &[(0, 0, first, 0.0, 64.0)]);
            let mut lone = run(&mut new(), len - at, &[(0, 0, second, 0.0, 64.0)]);
            lone.splice(0..0, vec![0.0; at]);
            let fade_len = new().fade_len;
            assert_eq!(fade_len, time::samples(FADE_S, fs) as u32);
            for n in 0..len {
                let expected = old[n]
                    * if n < at {
                        1.0
                    } else {
                        fade_gain(n - at, fade_len)
                    }
                    + lone[n];
                assert!(
                    (both[n] - expected).abs() <= 1e-6,
                    "{n} at {fs} Hz: {}, expected {expected}",
                    both[n]
                );
            }
            assert_eq!(
                both[at + fade_len as usize..],
                lone[at + fade_len as usize..]
            );
        }
    }

    #[test]
    fn retrigger_fades_old_and_starts_new_at_its_sample() {
        retrigger(4, 4);
    }

    #[test]
    fn each_sound_keeps_its_hit_gain() {
        retrigger(4, 1);
    }

    #[test]
    fn a_third_hit_inside_the_fade_drops_the_older_fading_sound() {
        let mut drums = Drums::new(vec![line(dc(44100), None)], 44100.0);
        run(
            &mut drums,
            30,
            &[
                (0, 0, 4, 0.0, 64.0),
                (10, 0, 3, 0.0, 64.0),
                (20, 0, 2, 0.0, 64.0),
            ],
        );
        let gains: Vec<(f32, Option<u32>)> = (drums.players[0].sounds.iter())
            .map(|sound| sound.map(|sound| (sound.gain, sound.faded)).unwrap())
            .collect();
        assert_eq!(gains, [(0.25, None), (0.5, Some(10))]);
    }

    #[test]
    fn choke_fades_only_higher_ranks() {
        for fs in RATES {
            let choke = |group, rank| Some(Choke { group, rank });
            let lines = [(0, 0), (0, 1), (0, 1), (0, 2), (1, 2)]
                .map(|(group, rank)| line(dc(44100), choke(group, rank)));
            let mut drums = Drums::new(lines.into(), fs);
            let all: Vec<_> = (0..5).map(|line| (0, line, 4, 0.0, 127.0)).collect();
            run(&mut drums, 10, &all);
            drums.hit(1, 4, 1.0, 0.0, 127.0);
            let fading = |drums: &Drums| -> Vec<Vec<Option<u32>>> {
                (drums.players.iter())
                    .map(|player| player.sounds.iter().flatten().map(|s| s.faded).collect())
                    .collect()
            };
            let none = vec![None];
            assert_eq!(
                fading(&drums),
                [
                    none.clone(),
                    vec![Some(0), None],
                    none.clone(),
                    vec![Some(0)],
                    none.clone()
                ]
            );
            let fade_len = drums.fade_len as usize;
            run(&mut drums, fade_len, &[]);
            assert_eq!(
                fading(&drums),
                [none.clone(), none.clone(), none.clone(), vec![], none],
                "faded in 1 ms at {fs} Hz"
            );
        }
    }

    #[test]
    fn a_sound_reaches_zero_at_its_last_frame_or_at_2_pow_minus_17() {
        let mut drums = Drums::new(vec![line(dc(1000), None)], 44100.0);
        let heard = run(&mut drums, 2000, &[(0, 0, 4, 0.0, 127.0)]);
        assert_eq!(silent_from(&heard), Some(1000));
        assert!(drums.players[0].sounds.iter().all(Option::is_none));
        let mut drums = Drums::new(vec![line(dc(44100), None)], 44100.0);
        let heard = run(&mut drums, 4000, &[(0, 0, 4, 0.0, 0.0)]);
        let decay = time::decay_multiplier(decay_tau_s(0.0), 44100.0) as f32;
        let (mut envelope, mut last) = (1.0_f32, 0);
        while envelope * decay >= END_LEVEL {
            envelope *= decay;
            last += 1;
        }
        assert_eq!(silent_from(&heard), Some(last + 1));
        assert!(drums.players[0].sounds.iter().all(Option::is_none));
    }

    #[test]
    fn all_lines_at_their_loudest_stay_within_the_bound() {
        let lines = crate::probe_drums::lines;
        let bound: f32 = lines().iter().map(|line| line.gains[3]).sum();
        for fs in RATES {
            for pitch in [-12.0, 12.0] {
                for decay in [0.0, 127.0] {
                    let mut drums = Drums::new(lines(), fs);
                    let count = drums.players.len();
                    let hits: Vec<_> = (0..count).map(|line| (0, line, 4, pitch, decay)).collect();
                    let heard = run(&mut drums, 96000, &hits);
                    let peak = heard.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                    assert!(
                        heard.iter().all(|x| x.is_finite()) && (peak <= bound),
                        "{pitch} st, decay {decay} at {fs} Hz: {peak}"
                    );
                }
            }
        }
    }

    #[test]
    fn take_turn_restarts_with_the_transport() {
        const LAYERS: usize = 2;
        let mut state = ModuleState::new("probe-drums").unwrap();
        let mut pattern = state.pattern(0).unwrap();
        for sixteenth in 0..2 {
            pattern.hits_mut().unwrap().set_level(sixteenth, LAYERS, 4);
        }
        state.set_pattern(0, pattern);
        let setup = setup();
        let events = [
            (0, step(0)),
            (1000, step(1)),
            (2000, EventKind::Play),
            (2000, step(0)),
            (3000, step(1)),
        ];
        let heard = process(&mut *state.build(&setup), 4000, BLOCK, &events);
        let again = process(&mut *state.build(&setup), 4000, BLOCK, &events);
        assert_eq!(heard, again, "a render from a build repeats");
        // the loud layer's first takes are 4/8 and 5/8; the older sound is gone after its fade
        let at = |hit: usize| heard[hit + 50] / heard[50];
        assert!((at(1000) - 1.25).abs() < 1e-5, "{}", at(1000));
        assert_eq!(at(2000), 1.0, "the first take again");
        assert!((at(3000) - 1.25).abs() < 1e-5, "{}", at(3000));
    }

    #[test]
    fn an_unrecorded_step_plays_the_defaults() {
        let mut hits = Hits::<crate::ProbeKit>::default();
        hits.set_level(0, 0, 4);
        assert_eq!(
            PatternHits::value(&hits, 0, 0, 0),
            64,
            "Pitch 0 shown at its nearest entry"
        );
        let fs = 44100.0;
        let lines = crate::probe_drums::lines();
        let source_fs = lines[0].layers[0][0].fs();
        let states = [LineState::Normal; 7];
        let params = probe_params();
        let mut machine = DrumMachine::new(vec![hits.clone()], &states, &params, lines, fs);
        process(&mut machine, 10, BLOCK, &[(0, step(0))]);
        let sound = machine.drums.players[0].sounds[0].unwrap();
        assert_eq!(sound.increment, fixed_point(source_fs / fs));
        let decay = time::decay_multiplier(decay_tau_s(DECAY.default), fs) as f32;
        assert_eq!(sound.decay, decay);
        hits.set_level(0, 0, 0);
        assert!(hits.cells.is_empty(), "an emptied cell is dropped");
    }

    #[test]
    fn a_lines_own_values_play_where_a_step_has_none() {
        let (pitch, decay) = (2 * 2, 2 * 2 + 1); // the Layers line's
        let param = |index: u16, value: f32| EventKind::Param { index, value };
        let mut hits = Hits::<ProbeKit>::default();
        hits.set_level(0, 2, 4);
        hits.set_level(1, 2, 4);
        PatternHits::set_value(&mut hits, 1, 2, 0, 127);
        let mut machine = probe_machine(hits, &NORMAL);
        let sound = |machine: &DrumMachine<ProbeKit>| machine.drums.players[2].sounds[0].unwrap();
        let events = [(0, param(pitch, 7.0)), (0, param(decay, 0.0)), (0, step(0))];
        process(&mut machine, 1, BLOCK, &events);
        let own = sound(&machine);
        assert_eq!(own.increment, fixed_point((7.0_f64 / 12.0).exp2()));
        let decay_at_0 = time::decay_multiplier(decay_tau_s(0.0), 44100.0) as f32;
        assert_eq!(own.decay, decay_at_0);
        machine.drums.silence();
        process(&mut machine, 1, BLOCK, &[(0, step(1))]);
        assert_eq!(
            sound(&machine).increment,
            fixed_point(2.0),
            "the step's own +12"
        );
        machine.drums.silence();
        process(&mut machine, 1, BLOCK, &[(0, note(38, 127))]);
        assert_eq!(sound(&machine).increment, own.increment, "a MIDI hit");
    }

    #[test]
    fn each_key_hits_its_line() {
        for (index, line) in ProbeKit::LINES.iter().enumerate() {
            let mut machine = probe_machine(Hits::default(), &NORMAL);
            process(&mut machine, 10, BLOCK, &[(0, note(line.key, 127))]);
            assert_eq!(sounding(&machine), [index], "{}", line.name);
        }
        let mut machine = probe_machine(Hits::default(), &NORMAL);
        process(&mut machine, 10, BLOCK, &[(0, note(60, 127))]);
        assert_eq!(sounding(&machine), [], "a key of no line");
    }

    #[test]
    fn a_muted_lines_pattern_hit_is_silent() {
        let mut hits = Hits::<ProbeKit>::default();
        hits.set_level(0, 0, 4);
        hits.set_level(0, 1, 4);
        let mut muted = NORMAL;
        muted[0] = LineState::Muted;
        let mut machine = probe_machine(hits, &muted);
        process(&mut machine, 10, BLOCK, &[(0, step(0))]);
        assert_eq!(sounding(&machine), [1]);
    }

    #[test]
    fn a_sequence_bar_plays_no_pattern_hit_and_a_note_off_does_nothing() {
        let mut hits = Hits::<ProbeKit>::default();
        hits.set_level(0, 1, 4);
        let sequence = EventKind::Step {
            bar: 0,
            sixteenth: 0,
            sequence: true,
        };
        let mut machine = probe_machine(hits, &NORMAL);
        process(&mut machine, 10, BLOCK, &[(0, sequence)]);
        assert_eq!(sounding(&machine), []);
        let on = (0, note(36, 127));
        let held = process(
            &mut probe_machine(Hits::default(), &NORMAL),
            2000,
            BLOCK,
            &[on],
        );
        let off = [on, (100, note_off(36))];
        let released = process(
            &mut probe_machine(Hits::default(), &NORMAL),
            2000,
            BLOCK,
            &off,
        );
        assert_eq!(held, released);
    }

    #[test]
    fn mute_and_solo_silence_midi_hits() {
        /// The probe's output with its line states set by an edit after its build.
        fn heard(states: &[LineState], events: &[(usize, EventKind)]) -> Vec<f32> {
            let mut state = ModuleState::new("probe-drums").unwrap();
            let mut module = state.build(&setup());
            module.edit(state.set_line_states(states));
            process(&mut *module, 1000, BLOCK, events)
        }
        let (mut muted, mut solo) = (NORMAL, NORMAL);
        muted[0] = LineState::Muted;
        solo[1] = LineState::Solo;
        let sequence = EventKind::Step {
            bar: 0,
            sixteenth: 0,
            sequence: true,
        };
        for bar in [vec![], vec![(0, sequence)]] {
            let with = |keys: &[u8]| -> Vec<(usize, EventKind)> {
                let notes = keys.iter().map(|&key| (0, note(key, 127)));
                bar.iter().copied().chain(notes).collect()
            };
            let click = heard(&NORMAL, &with(&[37]));
            assert_ne!(heard(&NORMAL, &with(&[36, 37])), click);
            assert_eq!(heard(&muted, &with(&[36, 37])), click, "muted, {bar:?}");
            assert_eq!(heard(&solo, &with(&[36, 37])), click, "solo, {bar:?}");
        }
    }

    #[test]
    fn midi_velocity_picks_the_layer() {
        const LAYERS: usize = 2;
        let lines = || {
            let mut lines = probe_lines();
            lines[LAYERS].layers = (0..4).map(|_| vec![dc(100)]).collect();
            lines
        };
        let g_4 = lines()[LAYERS].gains[3];
        let key = ProbeKit::LINES[LAYERS].key;
        for (velocity, level) in [(1_u8, 1_u8), (32, 1), (33, 2), (96, 3), (97, 4), (127, 4)] {
            let mut machine = DrumMachine::<ProbeKit>::new(
                vec![Hits::default()],
                &NORMAL,
                &probe_params(),
                lines(),
                44100.0,
            );
            process(&mut machine, 10, BLOCK, &[(0, note(key, velocity))]);
            let sound = machine.drums.players[LAYERS].sounds[0].unwrap();
            assert_eq!(sound.layer, usize::from(level - 1), "velocity {velocity}");
            assert_eq!(
                sound.gain,
                g_4 * f32::from(velocity) / 127.0,
                "velocity {velocity}"
            );
        }
    }

    #[test]
    fn recorded_levels_sound_6_db_apart() {
        for loudness in [&[0.5][..], &[0.1, 0.4], &[0.01, 0.02, 0.2, 0.3, 0.8]] {
            let gains = recorded_gains(2.0, loudness);
            for (index, gain) in gains.iter().enumerate() {
                let heard = gain * loudness[layer_at(index as u8 + 1, loudness.len())];
                let wanted = 2.0 * loudness[loudness.len() - 1] / (1 << (3 - index)) as f32;
                assert!(
                    (heard - wanted).abs() < 1e-6,
                    "{loudness:?} level {}",
                    index + 1
                );
            }
        }
    }

    #[test]
    fn each_param_names_its_line() {
        for (state, lines) in drum_machines() {
            assert_eq!(state.lines().len(), lines);
            for (index, desc) in state.module_type().params.iter().enumerate() {
                let line = state.lines()[state.param_line(index).expect("a line's")];
                assert!(desc.id.starts_with(&format!("{}-", line.id)), "{}", desc.id);
            }
        }
    }

    #[test]
    fn levels_rise_in_loudness() {
        for (mut state, lines) in drum_machines() {
            for line in 0..lines {
                // shortcut: Scintilla's lines past the Cowbell are silent until their voices are
                // written.
                if (state.module_type().id == "scintilla") && (line > 6) {
                    continue;
                }
                let loudness: Vec<f64> = (1..=4)
                    .map(|level| {
                        let mut pattern = state.cleared_pattern().unwrap();
                        pattern.hits_mut().unwrap().set_level(0, line, level);
                        state.set_pattern(0, pattern);
                        let mut module = build_with_takes(&state, &setup());
                        let [left, _] = process_stereo(&mut *module, 4410, BLOCK, &[(0, step(0))]);
                        rms_db(&left)
                    })
                    .collect();
                assert!(
                    loudness.windows(2).all(|pair| pair[0] < pair[1]),
                    "{} line {line}: {loudness:?}",
                    state.module_type().id,
                );
            }
        }
    }

    #[test]
    fn moved_hit_keeps_its_level() {
        for (state, lines) in drum_machines() {
            let id = state.module_type().id;
            for level in 1..=4 {
                let mut pattern = state.cleared_pattern().unwrap();
                pattern.hits_mut().unwrap().set_level(0, 0, level);
                pattern.notes_mut().move_note((0, 0), (5, 0));
                pattern
                    .notes_mut()
                    .move_note((5, 0), (5, (lines - 1) as u8));
                let hits = pattern.hits().unwrap();
                assert_eq!(hits.level(0, 0), 0, "{id}");
                assert_eq!(hits.level(5, 0), 0, "{id}");
                assert_eq!(hits.level(5, lines - 1), level, "{id} level {level}");
            }
        }
    }
}
