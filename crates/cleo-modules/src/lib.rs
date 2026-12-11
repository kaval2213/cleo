//! Cleo's modules: each one's descriptor, its saved state and the `Module` that plays it.

mod circuit;
mod drum_line;
#[cfg(any(test, feature = "test-module"))]
mod probe;
#[cfg(any(test, feature = "test-module"))]
mod probe_drums;

mod angelica;
mod armida;
mod armida_presets;
mod astolfo;
#[rustfmt::skip]
mod astolfo_waves;
mod astolfo_presets;
mod atlante;
mod atlante_egs;
mod atlante_mod;
mod atlante_ops;
pub mod atlante_sysex;
mod atlante_voices;
mod baiardo;
mod brigliadoro;
mod brunello;
mod casella;
mod clorinda;
mod erminia;
mod ferrau;
mod fortuna;
mod francesca;
mod gradasso;
mod marfisa;
mod margutte;
mod margutte_control;
mod margutte_vcf;
mod melissa;
mod memoria;
mod metal;
mod note_block;
mod orrilo;
mod rabicano;
mod rinaldo;
mod rodomonte;
mod ruscello;
mod scintilla;
#[cfg(test)]
mod test_events;

pub use angelica::{
    AngelicaPattern, AngelicaState, ROWS as ANGELICA_ROWS, Step as AngelicaStep,
    TRANSPOSE as ANGELICA_TRANSPOSE, width as angelica_width,
};
pub use armida::{ArmidaChord, ArmidaPattern, ArmidaState, ChordMode};
pub use astolfo::AstolfoState;
pub use atlante::{
    AtlanteState, drawn_envelope as atlante_envelope,
    drawn_pitch_envelope as atlante_pitch_envelope, drawn_scaling as atlante_scaling,
    eg_copy as atlante_eg_copy,
};
pub use atlante_ops::{
    Graph as AtlanteGraph, algorithm_graph as atlante_graph, algorithm_layout as atlante_layout,
    shown_frequency as atlante_frequency,
};
pub use baiardo::{BaiardoKit, BaiardoState};
pub use brigliadoro::{BrigliadoroKit, BrigliadoroState};
pub use brunello::BrunelloState;
pub use casella::{
    CasellaState, SwitchTerminal as CasellaSwitchTerminal,
    switch_terminals as casella_switch_terminals,
};
pub use clorinda::ClorindaState;
pub use drum_line::Hits;
pub use erminia::ErminiaState;
pub use ferrau::{FerrauPattern, FerrauState};
pub use fortuna::{
    ENTRIES as FORTUNA_ENTRIES, FortunaState, ScratchEntry, ScratchScore, pitch as fortuna_pitch,
};
pub use francesca::FrancescaState;
pub use gradasso::GradassoState;
pub use marfisa::{MarfisaKit, MarfisaState};
pub use margutte::{MarguttePattern, MargutteState, Step as MargutteStep};
pub use melissa::MelissaState;
pub use memoria::{
    Entry as MemoriaEntry, MemoriaState, Recorder, TAKE_BLOCK, TakeBlock, TakeMessage, TakeWriter,
    recorder,
};
pub use note_block::{Note, NotePattern};
pub use orrilo::OrriloState;
#[cfg(any(test, feature = "test-module"))]
pub use probe::{ProbeEffectState, ProbeState};
#[cfg(any(test, feature = "test-module"))]
pub use probe_drums::{ProbeDrumsState, ProbeKit};
pub use rabicano::{RabicanoKit, RabicanoState};
pub use rinaldo::RinaldoState;
pub use rodomonte::{RodomontePattern, RodomonteState, width as rodomonte_width};
pub use ruscello::{
    Cell as RuscelloCell, ROWS as RUSCELLO_ROWS, RuscelloPattern, RuscelloState,
    STEPS as RUSCELLO_STEPS,
};
pub use scintilla::{ScintillaKit, ScintillaState};

use cleo_module::{Module, ModuleType, ParamDesc, SampleData, SampleSettings, Setup};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::any::Any;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

/// A pattern module's pattern count.
pub const PATTERNS: u8 = 64;

/// A factory preset holding every parameter: the descriptors' defaults, then each layer's
/// values by id in turn. An id no descriptor has fails the build.
const fn preset_values<const N: usize>(
    params: &[ParamDesc; N],
    layers: &[&[(&str, f32)]],
) -> [(&'static str, f32); N] {
    let mut values = [("", 0.0); N];
    let mut index = 0;
    while index < N {
        values[index] = (params[index].id, params[index].default);
        index += 1;
    }
    let mut layer = 0;
    while layer < layers.len() {
        let mut entry = 0;
        while entry < layers[layer].len() {
            let (id, value) = layers[layer][entry];
            let mut index = 0;
            while !same_id(params[index].id, id) {
                index += 1;
                assert!(index < N, "a preset names a parameter the module lacks");
            }
            values[index].1 = value;
            entry += 1;
        }
        layer += 1;
    }
    values
}

const fn same_id(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// Every module a song can hold.
pub static MODULE_TYPES: &[&ModuleType] = &[
    &rodomonte::RODOMONTE,
    &ferrau::FERRAU,
    &angelica::ANGELICA,
    &astolfo::ASTOLFO,
    &armida::ARMIDA,
    &margutte::MARGUTTE,
    &marfisa::MARFISA,
    &brigliadoro::BRIGLIADORO,
    &baiardo::BAIARDO,
    &rabicano::RABICANO,
    &scintilla::SCINTILLA,
    &memoria::MEMORIA,
    &ruscello::RUSCELLO,
    &fortuna::FORTUNA,
    &erminia::ERMINIA,
    &brunello::BRUNELLO,
    &atlante::ATLANTE,
    &melissa::MELISSA,
    &gradasso::GRADASSO,
    &rinaldo::RINALDO,
    &clorinda::CLORINDA,
    &orrilo::ORRILO,
    &casella::CASELLA,
    &francesca::FRANCESCA,
    #[cfg(any(test, feature = "test-module"))]
    &probe::PROBE,
    #[cfg(any(test, feature = "test-module"))]
    &probe::PROBE_EFFECT,
    #[cfg(any(test, feature = "test-module"))]
    &probe_drums::PROBE_DRUMS,
];

/// A module's saved state: its parameters' values and its own data. Serialised as its data
/// alone, without the module's id or the parameters, which the song writes beside it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ModuleState {
    Rodomonte(rodomonte::RodomonteState),
    Ferrau(ferrau::FerrauState),
    Angelica(angelica::AngelicaState),
    Astolfo(astolfo::AstolfoState),
    Armida(armida::ArmidaState),
    Margutte(margutte::MargutteState),
    Marfisa(marfisa::MarfisaState),
    Brigliadoro(brigliadoro::BrigliadoroState),
    Baiardo(baiardo::BaiardoState),
    Rabicano(rabicano::RabicanoState),
    Scintilla(scintilla::ScintillaState),
    Memoria(memoria::MemoriaState),
    Ruscello(ruscello::RuscelloState),
    Fortuna(fortuna::FortunaState),
    Erminia(erminia::ErminiaState),
    Brunello(brunello::BrunelloState),
    Atlante(atlante::AtlanteState),
    Melissa(melissa::MelissaState),
    Gradasso(gradasso::GradassoState),
    Rinaldo(rinaldo::RinaldoState),
    Clorinda(clorinda::ClorindaState),
    Orrilo(orrilo::OrriloState),
    Casella(casella::CasellaState),
    Francesca(francesca::FrancescaState),
    #[cfg(any(test, feature = "test-module"))]
    Probe(probe::ProbeState),
    #[cfg(any(test, feature = "test-module"))]
    ProbeEffect(probe::ProbeEffectState),
    #[cfg(any(test, feature = "test-module"))]
    ProbeDrums(probe_drums::ProbeDrumsState),
}

/// One pattern of a pattern module, of the module's own type: what the clipboard and undo hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Pattern {
    Rodomonte(rodomonte::RodomontePattern),
    Ferrau(ferrau::FerrauPattern),
    Angelica(angelica::AngelicaPattern),
    Astolfo(note_block::NotePattern),
    Armida(armida::ArmidaPattern),
    Margutte(margutte::MarguttePattern),
    Marfisa(drum_line::Hits<marfisa::MarfisaKit>),
    Brigliadoro(drum_line::Hits<brigliadoro::BrigliadoroKit>),
    Baiardo(drum_line::Hits<baiardo::BaiardoKit>),
    Rabicano(drum_line::Hits<rabicano::RabicanoKit>),
    Scintilla(drum_line::Hits<scintilla::ScintillaKit>),
    Ruscello(ruscello::RuscelloPattern),
    Erminia(note_block::NotePattern),
    Brunello(rodomonte::RodomontePattern),
    Atlante(note_block::NotePattern),
    Melissa(note_block::NotePattern),
    Gradasso(rodomonte::RodomontePattern),
    Rinaldo(note_block::NotePattern),
    Clorinda(note_block::NotePattern),
    Orrilo(rodomonte::RodomontePattern),
    Casella(rodomonte::RodomontePattern),
    Francesca(note_block::NotePattern),
    #[cfg(any(test, feature = "test-module"))]
    Probe([Option<u8>; probe::STEPS]),
    #[cfg(any(test, feature = "test-module"))]
    ProbeDrums(drum_line::Hits<probe_drums::ProbeKit>),
}

impl Pattern {
    /// `None` for a pattern of cells.
    pub fn notes(&self) -> Option<&dyn PatternNotes> {
        match *self {
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(ref steps) => Some(steps),
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeDrums(ref hits) => Some(hits),
            Self::Rodomonte(ref pattern) => Some(pattern),
            Self::Ferrau(ref pattern) => Some(pattern),
            Self::Angelica(ref pattern) => Some(pattern),
            Self::Astolfo(ref pattern) => Some(pattern),
            Self::Armida(ref pattern) => Some(pattern),
            Self::Margutte(ref pattern) => Some(pattern),
            Self::Marfisa(ref hits) => Some(hits),
            Self::Brigliadoro(ref hits) => Some(hits),
            Self::Baiardo(ref hits) => Some(hits),
            Self::Rabicano(ref hits) => Some(hits),
            Self::Scintilla(ref hits) => Some(hits),
            Self::Erminia(ref pattern) => Some(pattern),
            Self::Brunello(ref pattern) => Some(pattern),
            Self::Atlante(ref pattern) => Some(pattern),
            Self::Melissa(ref pattern) => Some(pattern),
            Self::Gradasso(ref pattern) => Some(pattern),
            Self::Rinaldo(ref pattern) => Some(pattern),
            Self::Clorinda(ref pattern) => Some(pattern),
            Self::Francesca(ref pattern) => Some(pattern),
            Self::Orrilo(ref pattern) => Some(pattern),
            Self::Casella(ref pattern) => Some(pattern),
            Self::Ruscello(_) => None,
        }
    }

    pub fn notes_mut(&mut self) -> Option<&mut dyn PatternNotes> {
        match *self {
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(ref mut steps) => Some(steps),
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeDrums(ref mut hits) => Some(hits),
            Self::Rodomonte(ref mut pattern) => Some(pattern),
            Self::Ferrau(ref mut pattern) => Some(pattern),
            Self::Angelica(ref mut pattern) => Some(pattern),
            Self::Astolfo(ref mut pattern) => Some(pattern),
            Self::Armida(ref mut pattern) => Some(pattern),
            Self::Margutte(ref mut pattern) => Some(pattern),
            Self::Marfisa(ref mut hits) => Some(hits),
            Self::Brigliadoro(ref mut hits) => Some(hits),
            Self::Baiardo(ref mut hits) => Some(hits),
            Self::Rabicano(ref mut hits) => Some(hits),
            Self::Scintilla(ref mut hits) => Some(hits),
            Self::Erminia(ref mut pattern) => Some(pattern),
            Self::Brunello(ref mut pattern) => Some(pattern),
            Self::Atlante(ref mut pattern) => Some(pattern),
            Self::Melissa(ref mut pattern) => Some(pattern),
            Self::Gradasso(ref mut pattern) => Some(pattern),
            Self::Rinaldo(ref mut pattern) => Some(pattern),
            Self::Clorinda(ref mut pattern) => Some(pattern),
            Self::Francesca(ref mut pattern) => Some(pattern),
            Self::Orrilo(ref mut pattern) => Some(pattern),
            Self::Casella(ref mut pattern) => Some(pattern),
            Self::Ruscello(_) => None,
        }
    }

    /// Its length in sixteenths.
    pub fn steps(&self) -> u16 {
        match self {
            Self::Ruscello(_) => ruscello::STEPS as u16,
            _ => self
                .notes()
                .expect("every other pattern holds notes")
                .steps(),
        }
    }

    /// A drum machine's levels a line and step, `None` for a pattern of notes alone.
    pub fn hits(&self) -> Option<&dyn PatternHits> {
        match *self {
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeDrums(ref hits) => Some(hits),
            Self::Marfisa(ref hits) => Some(hits),
            Self::Brigliadoro(ref hits) => Some(hits),
            Self::Baiardo(ref hits) => Some(hits),
            Self::Rabicano(ref hits) => Some(hits),
            Self::Scintilla(ref hits) => Some(hits),
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(_) => None,
            Self::Rodomonte(_)
            | Self::Ferrau(_)
            | Self::Angelica(_)
            | Self::Astolfo(_)
            | Self::Armida(_)
            | Self::Margutte(_)
            | Self::Erminia(_)
            | Self::Brunello(_)
            | Self::Atlante(_)
            | Self::Melissa(_)
            | Self::Gradasso(_)
            | Self::Rinaldo(_)
            | Self::Clorinda(_)
            | Self::Orrilo(_)
            | Self::Casella(_)
            | Self::Francesca(_)
            | Self::Ruscello(_) => None,
        }
    }

    pub fn hits_mut(&mut self) -> Option<&mut dyn PatternHits> {
        match *self {
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeDrums(ref mut hits) => Some(hits),
            Self::Marfisa(ref mut hits) => Some(hits),
            Self::Brigliadoro(ref mut hits) => Some(hits),
            Self::Baiardo(ref mut hits) => Some(hits),
            Self::Rabicano(ref mut hits) => Some(hits),
            Self::Scintilla(ref mut hits) => Some(hits),
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(_) => None,
            Self::Rodomonte(_)
            | Self::Ferrau(_)
            | Self::Angelica(_)
            | Self::Astolfo(_)
            | Self::Armida(_)
            | Self::Margutte(_)
            | Self::Erminia(_)
            | Self::Brunello(_)
            | Self::Atlante(_)
            | Self::Melissa(_)
            | Self::Gradasso(_)
            | Self::Rinaldo(_)
            | Self::Clorinda(_)
            | Self::Orrilo(_)
            | Self::Casella(_)
            | Self::Francesca(_)
            | Self::Ruscello(_) => None,
        }
    }
}

/// A pattern's note as the editors read it; a step is a sixteenth from the pattern's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PatternNote {
    pub step: u16,
    pub key: u8,
    pub length: u16,
    pub velocity: u8,
    /// The module's own, such as `SLIDE`.
    pub flags: u8,
}

impl PatternNote {
    /// The note glides from the note before it, the gate held.
    pub const SLIDE: u8 = 1;
}

/// A pattern's value lane: a value of each note, or of each step whether it holds a note.
#[derive(Debug)]
pub struct Lane {
    /// Its catalogue key; `<label>-short` names the lane's column.
    pub label: &'static str,
    pub range: RangeInclusive<u8>,
    pub steps: bool,
}

impl Lane {
    pub const VELOCITY: Self = Self {
        label: "lane-velocity",
        range: 1..=127,
        steps: false,
    };
    pub const VIBRATO: Self = Self {
        label: "lane-vibrato",
        range: 0..=127,
        steps: false,
    };
    pub const VOLUME: Self = Self {
        label: "lane-volume",
        range: 0..=127,
        steps: false,
    };
    pub const CUTOFF: Self = Self {
        label: "lane-cutoff",
        range: 0..=127,
        steps: false,
    };
    pub const BALANCE: Self = Self {
        label: "lane-balance",
        range: 0..=127,
        steps: false,
    };
    /// Off or on.
    pub const ACCENT: Self = Self {
        label: "lane-accent",
        range: 0..=1,
        steps: true,
    };
}

/// What a pattern holds as notes: each module's pattern says what it stores. A note is found
/// by its step and key; what the pattern cannot hold of an edit it drops.
pub trait PatternNotes {
    /// By step.
    fn notes(&self) -> Vec<PatternNote>;
    fn steps(&self) -> u16;
    fn keys(&self) -> RangeInclusive<u8>;

    /// A drum machine's line names' catalogue keys, from the lowest key up.
    fn names(&self) -> Option<&'static [&'static str]> {
        None
    }

    /// Whether a note can last more than one step.
    fn lengths(&self) -> bool {
        false
    }

    /// Whether a note can slide from the note before it (`PatternNote::SLIDE`).
    fn slides(&self) -> bool {
        false
    }

    fn set_slide(&mut self, _at: (u16, u8), _on: bool) {}

    fn lanes(&self) -> &'static [Lane] {
        &[]
    }

    /// The value in `lanes()[lane]` of the note at `at`, or of the step `at.0` in a step lane.
    fn value(&self, _at: (u16, u8), _lane: usize) -> u8 {
        0
    }

    fn set_value(&mut self, _at: (u16, u8), _lane: usize, _value: u8) {}

    /// The lengths in bars the pattern can take, `None` where it has one length.
    fn bars(&self) -> Option<&'static [u8]> {
        None
    }

    /// A note past the new end stays whole: the module caps it when it reads it.
    fn set_steps(&mut self, _steps: u16) {}

    fn add(&mut self, note: PatternNote);
    /// Moves the note at `(step, key)` with what the pattern keeps of it.
    fn move_note(&mut self, from: (u16, u8), to: (u16, u8));
    fn resize(&mut self, at: (u16, u8), length: u16);
    fn set_velocity(&mut self, at: (u16, u8), velocity: u8);
    fn delete(&mut self, at: (u16, u8));
}

/// A drum machine's line: its id in the machine's resource table, its name's catalogue key and
/// its MIDI key.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub id: &'static str,
    pub name: &'static str,
    pub key: u8,
}

/// What a drum machine's pattern holds: a level 0–4 a line and step, 0 no hit.
pub trait PatternHits {
    fn lines(&self) -> &'static [Line];
    fn steps(&self) -> u16;
    fn level(&self, step: u16, line: usize) -> u8;
    fn set_level(&mut self, step: u16, line: usize, level: u8);

    /// The line's per-step controls, each step's value taken at its hit.
    fn values(&self, _line: usize) -> &'static [ParamDesc] {
        &[]
    }

    /// The step's recorded value 0–127 in `values(line)[index]`, `None` where the step plays
    /// the line's own.
    fn value(&self, _step: u16, _line: usize, _index: usize) -> Option<u8> {
        None
    }

    fn set_value(&mut self, _step: u16, _line: usize, _index: usize, _value: u8) {}
}

/// A drum line's state in its module, which plays the solo lines while any is solo, else
/// every line not muted. Saved as its number, an unknown one read as `Normal`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum LineState {
    #[default]
    Normal = 0,
    Muted = 1,
    Solo = 2,
}

impl From<u8> for LineState {
    fn from(value: u8) -> Self {
        match value {
            1 => Self::Muted,
            2 => Self::Solo,
            _ => Self::Normal,
        }
    }
}

impl From<LineState> for u8 {
    fn from(state: LineState) -> Self {
        state as Self
    }
}

/// A drum machine's recorded line from the resource folder.
#[derive(Debug, PartialEq)]
pub struct Recorded {
    /// Soft to loud, each its takes.
    pub layers: Vec<Vec<Arc<SampleData>>>,
    /// Each layer's loudness, its takes' median of the highest 50 ms RMS.
    pub loudness: Vec<f32>,
}

/// A machine's recorded lines by their resource id; a line missing plays silent.
pub type Takes = BTreeMap<String, Recorded>;

/// A pattern module's patterns in a file: every one but the empty ones, by its index.
mod patterns {
    use super::{BTreeMap, Deserialize, Deserializer, PATTERNS, Serialize, Serializer};

    pub fn serialize<S: Serializer, P: Serialize + Default + PartialEq>(
        patterns: &[P],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let empty = P::default();
        serializer
            .collect_map((patterns.iter().enumerate()).filter(|(_, pattern)| **pattern != empty))
    }

    /// An index past the module's patterns is ignored.
    pub fn deserialize<'de, D: Deserializer<'de>, P: Deserialize<'de> + Default + Clone>(
        deserializer: D,
    ) -> Result<Vec<P>, D::Error> {
        let mut patterns = vec![P::default(); usize::from(PATTERNS)];
        for (index, pattern) in BTreeMap::<usize, P>::deserialize(deserializer)? {
            if let Some(slot) = patterns.get_mut(index) {
                *slot = pattern;
            }
        }
        Ok(patterns)
    }
}

/// A knob's exponential curve from 0 at `t` 0 to 1 at `t` 1, steeper for a larger `k`.
fn exp_curve(t: f64, k: f64) -> f64 {
    (k * t).exp_m1() / k.exp_m1()
}

/// What a module does on a preset's load beside setting the preset's values.
pub struct PresetLoad {
    /// The module's edit for `Command::Edit`, sent before the values.
    pub edit: Box<dyn Any + Send>,
    /// Module controls set with the values, by index.
    pub module_controls: &'static [(usize, f32)],
}

/// What every module's state type does; the pattern methods are a pattern module's.
trait State {
    fn module_type(&self) -> &'static ModuleType;
    /// One value a `ParamDesc`, in the descriptor's order.
    fn params(&self) -> &[f32];
    fn params_mut(&mut self) -> &mut [f32];
    fn build(&self, setup: &Setup) -> Box<dyn Module>;

    fn pattern(&self, _index: u8) -> Option<Pattern> {
        None
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        None
    }

    /// The song samples the module plays, in the order `Setup::samples` hands their data.
    fn sample_ids(&self) -> Vec<u32> {
        Vec::new()
    }

    /// Forgets the song sample; returns the module's edit that stops it playing, `None` when
    /// the module does not use it.
    fn drop_sample(&mut self, _id: u32) -> Option<Box<dyn Any + Send>> {
        None
    }

    /// Returns the module's edit that plays the song sample's data arrived late (a decoded
    /// MP3), `None` when the module does not use it.
    fn sample_loaded(&self, _id: u32, _data: Arc<SampleData>) -> Option<Box<dyn Any + Send>> {
        None
    }

    /// Returns the module's edit that plays the song sample with its changed settings, `None`
    /// when the module does not use it or reads no settings.
    fn sample_settings(&self, _id: u32, _settings: SampleSettings) -> Option<Box<dyn Any + Send>> {
        None
    }

    /// Its table in the resource folder's `resources.toml`, `None` for a module without takes.
    fn resources(&self) -> Option<&'static str> {
        None
    }

    /// Returns the module's edit that plays its table's takes.
    fn takes_loaded(&self, _takes: &Takes) -> Box<dyn Any + Send> {
        panic!("{} has no takes", self.module_type().id)
    }

    /// A drum machine's, as its patterns' `PatternHits::lines`.
    fn lines(&self) -> &'static [Line] {
        &[]
    }

    /// A drum machine's line whose own control is the parameter at `index`: Pitch and Decay,
    /// two a line in line order.
    fn param_line(&self, index: usize) -> Option<usize> {
        let line = index / 2;
        (line < self.lines().len()).then_some(line)
    }

    /// The ids of the parameters a preset leaves out: tunings the machine does not store.
    fn module_controls(&self) -> &'static [&'static str] {
        &[]
    }

    /// The semitones MIDI pitch bend reaches at its ends.
    fn bend_semitones(&self) -> f32 {
        2.0
    }

    fn preset_load(&self) -> Option<PresetLoad> {
        None
    }

    /// A drum machine's, one a line of its patterns' `PatternHits::lines`.
    fn line_states(&self) -> &[LineState] {
        &[]
    }

    /// Returns the module's edit that plays the states, as many as `line_states`.
    fn set_line_states(&mut self, _states: &[LineState]) -> Box<dyn Any + Send> {
        panic!("{} has no drum lines", self.module_type().id)
    }

    /// Returns the module's edit that plays the pattern; `pattern` is the module's type.
    fn set_pattern(&mut self, _index: u8, _pattern: Pattern) -> Box<dyn Any + Send> {
        panic!("{} has no patterns", self.module_type().id)
    }
}

impl ModuleState {
    /// A new module's state, `None` for an id no module has.
    pub fn new(id: &str) -> Option<Self> {
        match id {
            "rodomonte" => Some(Self::Rodomonte(rodomonte::RodomonteState::default())),
            "ferrau" => Some(Self::Ferrau(ferrau::FerrauState::default())),
            "angelica" => Some(Self::Angelica(angelica::AngelicaState::default())),
            "astolfo" => Some(Self::Astolfo(astolfo::AstolfoState::default())),
            "armida" => Some(Self::Armida(armida::ArmidaState::default())),
            "margutte" => Some(Self::Margutte(margutte::MargutteState::default())),
            "marfisa" => Some(Self::Marfisa(marfisa::MarfisaState::default())),
            "brigliadoro" => Some(Self::Brigliadoro(brigliadoro::BrigliadoroState::default())),
            "baiardo" => Some(Self::Baiardo(baiardo::BaiardoState::default())),
            "rabicano" => Some(Self::Rabicano(rabicano::RabicanoState::default())),
            "scintilla" => Some(Self::Scintilla(scintilla::ScintillaState::default())),
            "memoria" => Some(Self::Memoria(memoria::MemoriaState::default())),
            "ruscello" => Some(Self::Ruscello(ruscello::RuscelloState::default())),
            "fortuna" => Some(Self::Fortuna(fortuna::FortunaState::default())),
            "erminia" => Some(Self::Erminia(erminia::ErminiaState::default())),
            "brunello" => Some(Self::Brunello(brunello::BrunelloState::default())),
            "atlante" => Some(Self::Atlante(atlante::AtlanteState::default())),
            "melissa" => Some(Self::Melissa(melissa::MelissaState::default())),
            "gradasso" => Some(Self::Gradasso(gradasso::GradassoState::default())),
            "rinaldo" => Some(Self::Rinaldo(rinaldo::RinaldoState::default())),
            "clorinda" => Some(Self::Clorinda(clorinda::ClorindaState::default())),
            "orrilo" => Some(Self::Orrilo(orrilo::OrriloState::default())),
            "casella" => Some(Self::Casella(casella::CasellaState::default())),
            "francesca" => Some(Self::Francesca(francesca::FrancescaState::default())),
            #[cfg(any(test, feature = "test-module"))]
            "probe" => Some(Self::Probe(probe::ProbeState::default())),
            #[cfg(any(test, feature = "test-module"))]
            "probe-effect" => Some(Self::ProbeEffect(probe::ProbeEffectState::default())),
            #[cfg(any(test, feature = "test-module"))]
            "probe-drums" => Some(Self::ProbeDrums(probe_drums::ProbeDrumsState::default())),
            _ => None,
        }
    }

    pub fn module_type(&self) -> &'static ModuleType {
        self.state().module_type()
    }

    /// A new module's state with the data its `Serialize` wrote, `None` for an id no module has.
    /// A field missing takes the new module's default, an unknown one is ignored.
    pub fn read<'de, D: Deserializer<'de>>(
        id: &str,
        deserializer: D,
    ) -> Result<Option<Self>, D::Error> {
        Ok(match id {
            "rodomonte" => Some(Self::Rodomonte(Deserialize::deserialize(deserializer)?)),
            "ferrau" => Some(Self::Ferrau(Deserialize::deserialize(deserializer)?)),
            "angelica" => Some(Self::Angelica(Deserialize::deserialize(deserializer)?)),
            "astolfo" => Some(Self::Astolfo(Deserialize::deserialize(deserializer)?)),
            "armida" => Some(Self::Armida(Deserialize::deserialize(deserializer)?)),
            "margutte" => Some(Self::Margutte(Deserialize::deserialize(deserializer)?)),
            "marfisa" => Some(Self::Marfisa(Deserialize::deserialize(deserializer)?)),
            "brigliadoro" => Some(Self::Brigliadoro(Deserialize::deserialize(deserializer)?)),
            "baiardo" => Some(Self::Baiardo(Deserialize::deserialize(deserializer)?)),
            "rabicano" => Some(Self::Rabicano(Deserialize::deserialize(deserializer)?)),
            "scintilla" => Some(Self::Scintilla(Deserialize::deserialize(deserializer)?)),
            "memoria" => Some(Self::Memoria(Deserialize::deserialize(deserializer)?)),
            "ruscello" => Some(Self::Ruscello(Deserialize::deserialize(deserializer)?)),
            "fortuna" => Some(Self::Fortuna(Deserialize::deserialize(deserializer)?)),
            "erminia" => Some(Self::Erminia(Deserialize::deserialize(deserializer)?)),
            "brunello" => Some(Self::Brunello(Deserialize::deserialize(deserializer)?)),
            "atlante" => Some(Self::Atlante(Deserialize::deserialize(deserializer)?)),
            "melissa" => Some(Self::Melissa(Deserialize::deserialize(deserializer)?)),
            "gradasso" => Some(Self::Gradasso(Deserialize::deserialize(deserializer)?)),
            "rinaldo" => Some(Self::Rinaldo(Deserialize::deserialize(deserializer)?)),
            "clorinda" => Some(Self::Clorinda(Deserialize::deserialize(deserializer)?)),
            "orrilo" => Some(Self::Orrilo(Deserialize::deserialize(deserializer)?)),
            "casella" => Some(Self::Casella(Deserialize::deserialize(deserializer)?)),
            "francesca" => Some(Self::Francesca(Deserialize::deserialize(deserializer)?)),
            #[cfg(any(test, feature = "test-module"))]
            "probe" => Some(Self::Probe(Deserialize::deserialize(deserializer)?)),
            #[cfg(any(test, feature = "test-module"))]
            "probe-effect" => Some(Self::ProbeEffect(Deserialize::deserialize(deserializer)?)),
            #[cfg(any(test, feature = "test-module"))]
            "probe-drums" => Some(Self::ProbeDrums(Deserialize::deserialize(deserializer)?)),
            _ => {
                serde::de::IgnoredAny::deserialize(deserializer)?;
                None
            }
        })
    }

    pub fn params(&self) -> &[f32] {
        self.state().params()
    }

    /// The edge rule: a value outside the parameter's range is clamped, a NaN is its default.
    pub fn set_param(&mut self, index: usize, value: f32) {
        let desc = &self.module_type().params[index];
        self.state_mut().params_mut()[index] = if value.is_nan() {
            desc.default
        } else {
            value.clamp(desc.min, desc.max)
        };
    }

    pub fn build(&self, setup: &Setup) -> Box<dyn Module> {
        self.state().build(setup)
    }

    /// The song samples the module plays, in the order `build` takes their data.
    pub fn sample_ids(&self) -> Vec<u32> {
        self.state().sample_ids()
    }

    /// Forgets a deleted song sample; returns the edit that stops the module playing it,
    /// `None` when it does not use it.
    pub fn drop_sample(&mut self, id: u32) -> Option<Box<dyn Any + Send>> {
        self.state_mut().drop_sample(id)
    }

    /// The edit that plays a song sample's data arrived late, `None` when the module does not
    /// use the sample.
    pub fn sample_loaded(&self, id: u32, data: Arc<SampleData>) -> Option<Box<dyn Any + Send>> {
        self.state().sample_loaded(id, data)
    }

    /// The edit that plays a song sample with its changed settings, `None` when the module does
    /// not use the sample or reads no settings.
    pub fn sample_settings(
        &self,
        id: u32,
        settings: SampleSettings,
    ) -> Option<Box<dyn Any + Send>> {
        self.state().sample_settings(id, settings)
    }

    /// Its table in the resource folder's `resources.toml`, `None` for a module without takes.
    pub fn resources(&self) -> Option<&'static str> {
        self.state().resources()
    }

    /// The edit that plays the takes of its `resources` table.
    pub fn takes_loaded(&self, takes: &Takes) -> Box<dyn Any + Send> {
        self.state().takes_loaded(takes)
    }

    /// One of the `PATTERNS`, `None` for a module without patterns.
    pub fn pattern(&self, index: u8) -> Option<Pattern> {
        self.state().pattern(index)
    }

    /// The module's own pattern of that index, which reset restores.
    pub fn factory_pattern(&self, index: u8) -> Option<Pattern> {
        self.state().factory_pattern(index)
    }

    /// The module's pattern that plays nothing, which clear writes.
    pub fn cleared_pattern(&self) -> Option<Pattern> {
        match *self {
            Self::Rodomonte(_) => Some(Pattern::Rodomonte(rodomonte::RodomontePattern::default())),
            Self::Ferrau(_) => Some(Pattern::Ferrau(ferrau::FerrauPattern::default())),
            Self::Angelica(_) => Some(Pattern::Angelica(angelica::AngelicaPattern::default())),
            Self::Astolfo(_) => Some(Pattern::Astolfo(note_block::NotePattern::default())),
            Self::Armida(_) => Some(Pattern::Armida(armida::ArmidaPattern::default())),
            Self::Margutte(_) => Some(Pattern::Margutte(margutte::MarguttePattern::default())),
            Self::Marfisa(_) => Some(Pattern::Marfisa(drum_line::Hits::default())),
            Self::Brigliadoro(_) => Some(Pattern::Brigliadoro(drum_line::Hits::default())),
            Self::Baiardo(_) => Some(Pattern::Baiardo(drum_line::Hits::default())),
            Self::Rabicano(_) => Some(Pattern::Rabicano(drum_line::Hits::default())),
            Self::Scintilla(_) => Some(Pattern::Scintilla(drum_line::Hits::default())),
            Self::Memoria(_) | Self::Fortuna(_) => None,
            Self::Ruscello(_) => Some(Pattern::Ruscello(ruscello::RuscelloPattern::default())),
            Self::Erminia(_) => Some(Pattern::Erminia(note_block::NotePattern::default())),
            Self::Brunello(_) => Some(Pattern::Brunello(rodomonte::RodomontePattern::default())),
            Self::Atlante(_) => Some(Pattern::Atlante(note_block::NotePattern::default())),
            Self::Melissa(_) => Some(Pattern::Melissa(note_block::NotePattern::default())),
            Self::Gradasso(_) => Some(Pattern::Gradasso(rodomonte::RodomontePattern::default())),
            Self::Rinaldo(_) => Some(Pattern::Rinaldo(note_block::NotePattern::default())),
            Self::Clorinda(_) => Some(Pattern::Clorinda(note_block::NotePattern::default())),
            Self::Orrilo(_) => Some(Pattern::Orrilo(rodomonte::RodomontePattern::default())),
            Self::Casella(_) => Some(Pattern::Casella(rodomonte::RodomontePattern::default())),
            Self::Francesca(_) => Some(Pattern::Francesca(note_block::NotePattern::default())),
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(_) => Some(Pattern::Probe([None; probe::STEPS])),
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeEffect(_) => None,
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeDrums(_) => Some(Pattern::ProbeDrums(drum_line::Hits::default())),
        }
    }

    /// Whether the module can take the pattern: one of its own type.
    pub fn accepts(&self, pattern: &Pattern) -> bool {
        self.pattern(0)
            .is_some_and(|own| std::mem::discriminant(&own) == std::mem::discriminant(pattern))
    }

    /// Writes a pattern it `accepts`; returns the edit that makes its module play it, for
    /// `Command::Edit`.
    pub fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        assert!(self.accepts(&pattern), "a pattern of another module type");
        self.state_mut().set_pattern(index, pattern)
    }

    /// A drum machine's lines, as its patterns' `PatternHits::lines`; empty for any other module.
    pub fn lines(&self) -> &'static [Line] {
        self.state().lines()
    }

    /// The drum machine's line whose own control is the parameter at `index`, `None` for any
    /// other parameter.
    pub fn param_line(&self, index: usize) -> Option<usize> {
        self.state().param_line(index)
    }

    /// The ids of the parameters a preset leaves out: tunings the machine does not store.
    pub fn module_controls(&self) -> &'static [&'static str] {
        self.state().module_controls()
    }

    /// The semitones MIDI pitch bend reaches at its ends, at the module's current values.
    pub fn bend_semitones(&self) -> f32 {
        self.state().bend_semitones()
    }

    /// What a preset's load does beside setting its values, if anything.
    pub fn preset_load(&self) -> Option<PresetLoad> {
        self.state().preset_load()
    }

    /// A drum machine's line states, one a line of its patterns' `PatternHits::lines`; empty
    /// for any other module.
    pub fn line_states(&self) -> &[LineState] {
        self.state().line_states()
    }

    /// Writes as many states as `line_states` gives; returns the edit that makes its module play
    /// them, for `Command::Edit`.
    pub fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        assert_eq!(
            states.len(),
            self.line_states().len(),
            "a state a drum line",
        );
        self.state_mut().set_line_states(states)
    }

    fn state(&self) -> &dyn State {
        match *self {
            Self::Rodomonte(ref state) => state,
            Self::Ferrau(ref state) => state,
            Self::Angelica(ref state) => state,
            Self::Astolfo(ref state) => state,
            Self::Armida(ref state) => state,
            Self::Margutte(ref state) => state,
            Self::Marfisa(ref state) => state,
            Self::Brigliadoro(ref state) => state,
            Self::Baiardo(ref state) => state,
            Self::Rabicano(ref state) => state,
            Self::Scintilla(ref state) => state,
            Self::Memoria(ref state) => state,
            Self::Ruscello(ref state) => state,
            Self::Fortuna(ref state) => state,
            Self::Erminia(ref state) => state,
            Self::Brunello(ref state) => state,
            Self::Atlante(ref state) => state,
            Self::Melissa(ref state) => state,
            Self::Gradasso(ref state) => state,
            Self::Rinaldo(ref state) => state,
            Self::Clorinda(ref state) => state,
            Self::Orrilo(ref state) => state,
            Self::Casella(ref state) => state,
            Self::Francesca(ref state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(ref state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeEffect(ref state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeDrums(ref state) => state,
        }
    }

    fn state_mut(&mut self) -> &mut dyn State {
        match *self {
            Self::Rodomonte(ref mut state) => state,
            Self::Ferrau(ref mut state) => state,
            Self::Angelica(ref mut state) => state,
            Self::Astolfo(ref mut state) => state,
            Self::Armida(ref mut state) => state,
            Self::Margutte(ref mut state) => state,
            Self::Marfisa(ref mut state) => state,
            Self::Brigliadoro(ref mut state) => state,
            Self::Baiardo(ref mut state) => state,
            Self::Rabicano(ref mut state) => state,
            Self::Scintilla(ref mut state) => state,
            Self::Memoria(ref mut state) => state,
            Self::Ruscello(ref mut state) => state,
            Self::Fortuna(ref mut state) => state,
            Self::Erminia(ref mut state) => state,
            Self::Brunello(ref mut state) => state,
            Self::Atlante(ref mut state) => state,
            Self::Melissa(ref mut state) => state,
            Self::Gradasso(ref mut state) => state,
            Self::Rinaldo(ref mut state) => state,
            Self::Clorinda(ref mut state) => state,
            Self::Orrilo(ref mut state) => state,
            Self::Casella(ref mut state) => state,
            Self::Francesca(ref mut state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::Probe(ref mut state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeEffect(ref mut state) => state,
            #[cfg(any(test, feature = "test-module"))]
            Self::ProbeDrums(ref mut state) => state,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_module::Steps;

    #[test]
    fn every_type_has_its_own_id_and_new_state() {
        for (i, module_type) in MODULE_TYPES.iter().enumerate() {
            assert!(
                MODULE_TYPES[..i]
                    .iter()
                    .all(|other| other.id != module_type.id),
                "{} is listed twice",
                module_type.id,
            );
            let state = ModuleState::new(module_type.id).expect("every listed type has a state");
            assert_eq!(state.module_type().id, module_type.id);
            let defaults: Vec<f32> = module_type.params.iter().map(|desc| desc.default).collect();
            assert_eq!(state.params(), defaults);
        }
        assert_eq!(ModuleState::new("no such module"), None);
    }

    #[test]
    fn new_module_patterns_are_empty() {
        for module_type in MODULE_TYPES {
            let state = ModuleState::new(module_type.id).unwrap();
            for index in 0..PATTERNS {
                assert_eq!(
                    state.pattern(index),
                    state.cleared_pattern(),
                    "{} pattern {index}",
                    module_type.id,
                );
            }
        }
    }

    #[test]
    fn factory_presets_hold_values_on_their_descriptors_steps() {
        for module_type in MODULE_TYPES {
            for preset in module_type.presets {
                for &(id, value) in preset.values {
                    let desc = (module_type.params.iter())
                        .find(|desc| desc.id == id)
                        .unwrap_or_else(|| panic!("{} has no {id}", module_type.id));
                    let t = (value - desc.min) / (desc.max - desc.min);
                    let steps = match desc.steps {
                        Steps::Continuous => None,
                        Steps::Count(count) => Some(f32::from(count)),
                        Steps::Labels(labels) => Some(labels.len() as f32),
                    };
                    let on_step = steps.is_none_or(|steps| {
                        let step = t * (steps - 1.0);
                        (step - step.round()).abs() < 1e-4
                    });
                    assert!(
                        (0.0..=1.0).contains(&t) && on_step,
                        "{} {} {id} = {value}",
                        module_type.id,
                        preset.name,
                    );
                }
            }
        }
        for module_type in [&astolfo::ASTOLFO, &armida::ARMIDA] {
            for preset in module_type.presets {
                let ids = preset.values.iter().map(|&(id, _)| id);
                assert!(
                    ids.eq(module_type.params.iter().map(|desc| desc.id)),
                    "{} holds every parameter",
                    preset.name,
                );
            }
        }
    }

    #[test]
    fn armidas_first_preset_is_her_default() {
        let first = armida::ARMIDA.presets[0].values.iter().copied();
        assert!(
            first.eq(armida::ARMIDA
                .params
                .iter()
                .map(|desc| (desc.id, desc.default)))
        );
    }

    #[test]
    fn set_param_clamps_and_takes_the_default_for_nan() {
        let mut state = ModuleState::new("probe").unwrap();
        state.set_param(0, 2.0);
        assert_eq!(state.params()[0], 1.0);
        state.set_param(0, -1.0);
        assert_eq!(state.params()[0], 0.0);
        state.set_param(0, f32::NAN);
        assert_eq!(state.params()[0], probe::PROBE.params[0].default);
    }

    #[test]
    fn only_a_pattern_module_of_the_type_accepts_its_pattern() {
        let probe = ModuleState::new("probe").unwrap();
        let effect = ModuleState::new("probe-effect").unwrap();
        let pattern = probe.pattern(3).unwrap();
        assert!(probe.accepts(&pattern));
        assert!(!effect.accepts(&pattern));
        assert_eq!(effect.pattern(3), None);
    }
}
