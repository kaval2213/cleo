//! Marfisa: a percussion sample player of 61 lines from Virtuosity Drums and the Versilian
//! Community Sample Library, each line's layers soft to loud and their takes in turn.

use crate::drum_line::{
    Choke, DrumLine, DrumMachine, Hits, Kit, Players, level_gains, line_names, line_param_ids,
    line_params, recorded_gains,
};
use crate::{Line, LineState, PATTERNS, Pattern, State, Takes};
use cleo_module::{Kind, Module, ModuleType, ParamDesc, Setup};
use serde::{Deserialize, Serialize};
use std::any::Any;

pub(crate) static MARFISA: ModuleType = ModuleType {
    id: "marfisa",
    kind: Kind::Instrument,
    inputs: 0,
    params: &PARAMS,
    indicators: &[],
    uses_patterns: true,
    follows: false,
    sequences: true,
    presets: &[],
};

/// A line's resource id, its MIDI key, its level 4 gain `G` in dB on its takes' scale and its
/// parameters' ids.
macro_rules! line {
    ($id:literal, $key:literal, $gain_db:literal) => {
        (
            Line {
                id: $id,
                name: concat!("marfisa-", $id),
                key: $key,
            },
            $gain_db,
            line_param_ids!($id),
        )
    };
}

/// The lines in their tables' order: the original's, the added ones in both libraries, VCSL's
/// own, VCSL's orchestral percussion. General MIDI's percussion key where it names the
/// instrument, the others from 82 up in this order.
const LINE_GAINS: [(Line, f32, [&str; 2]); 61] = [
    line!("conga-1", 64, 24.0),
    line!("conga-2", 63, 12.3),
    line!("cabasa", 69, 28.6),
    line!("shaker", 82, 34.8),
    line!("derbuka-1", 83, 20.5),
    line!("derbuka-2", 84, 12.5),
    line!("timbal-low", 66, 10.0),
    line!("timbal-high", 65, 8.9),
    line!("temple-block-low", 77, 14.1),
    line!("temple-block-high", 76, 14.1),
    line!("bongo-high", 60, 20.8),
    line!("bongo-low", 61, 18.8),
    line!("agogo-high", 67, 21.6),
    line!("agogo-low", 68, 27.7),
    line!("cowbell", 56, 9.3),
    line!("claves", 75, 19.5),
    line!("guiro-short", 73, 39.1),
    line!("guiro-long", 74, 45.2),
    line!("large-shaker", 85, 19.5),
    line!("tambourine", 54, 22.2),
    line!("triangle-mute", 80, 40.7),
    line!("triangle-open", 81, 24.3),
    line!("vibraslap", 58, 29.0),
    line!("sleigh-bells", 86, 30.2),
    line!("bell-tree", 87, 37.0),
    line!("whistle-short", 71, 11.3),
    line!("whistle-long", 72, 12.8),
    line!("cuica-open", 79, 0.4),
    line!("cuica-mute", 78, 14.9),
    line!("cajon-high", 88, 5.8),
    line!("cajon-low", 89, 1.7),
    line!("frame-drum-low", 90, 14.1),
    line!("frame-drum-low-mute", 91, 16.4),
    line!("frame-drum-high", 92, 23.8),
    line!("frame-drum-high-mute", 93, 23.6),
    line!("slit-drum-low", 94, 18.3),
    line!("slit-drum-high", 95, 17.2),
    line!("clap", 39, 8.7),
    line!("solo-clap", 96, 13.7),
    line!("anvil", 97, 14.3),
    line!("brake-drum", 98, 6.9),
    line!("ratchet", 99, 26.9),
    line!("ratchet-roll", 100, 23.0),
    line!("flexatone", 101, 30.8),
    line!("flexatone-slap", 102, 35.6),
    line!("slapstick", 103, 12.8),
    line!("finger-cymbals", 104, 42.9),
    line!("mark-trees", 105, 27.9),
    line!("gong", 106, 7.9),
    line!("timpani-low", 107, 18.8),
    line!("timpani-high", 108, 8.8),
    line!("concert-bass-drum", 35, 7.2),
    line!("concert-bass-drum-mute", 36, 1.6),
    line!("clash-cymbals", 109, 6.8),
    line!("clash-cymbals-choked", 110, 9.1),
    line!("suspended-cymbal-1", 49, 12.0),
    line!("suspended-cymbal-2", 57, 9.5),
    line!("concert-snare", 38, 4.9),
    line!("field-snare", 111, 13.9),
    line!("tom-high", 48, 11.7),
    line!("tom-low", 45, 12.8),
];

const LINES: [Line; 61] = {
    let mut lines = [LINE_GAINS[0].0; 61];
    let mut index = 0;
    while index < lines.len() {
        lines[index] = LINE_GAINS[index].0;
        index += 1;
    }
    lines
};

static PARAMS: [ParamDesc; 2 * LINES.len()] = {
    let mut ids = [["", ""]; 61];
    let mut index = 0;
    while index < ids.len() {
        ids[index] = LINE_GAINS[index].2;
        index += 1;
    }
    line_params(&ids)
};

/// A closing sound cuts the more open one's ring: the triangles, as Virtuosity Drums plays
/// them, and the clash cymbals, as a player's hand does.
fn choke(id: &str) -> Option<Choke> {
    let (group, rank) = match id {
        "triangle-mute" => (0, 0),
        "triangle-open" => (0, 1),
        "clash-cymbals-choked" => (1, 0),
        "clash-cymbals" => (1, 1),
        _ => return None,
    };
    Some(Choke { group, rank })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarfisaKit;

impl Kit for MarfisaKit {
    const LINES: &'static [Line] = &LINES;
    const NAMES: &'static [&'static str] = &line_names(&LINES);
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MarfisaState {
    #[serde(skip)]
    params: Vec<f32>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<Hits<MarfisaKit>>,
    #[serde(deserialize_with = "crate::drum_line::line_states::<MarfisaKit, _>")]
    lines: Vec<LineState>,
}

impl Default for MarfisaState {
    fn default() -> Self {
        Self {
            params: PARAMS.iter().map(|desc| desc.default).collect(),
            patterns: vec![Hits::default(); usize::from(PATTERNS)],
            lines: vec![LineState::Normal; LINES.len()],
        }
    }
}

/// The lines playing `takes`; a line missing from them is silent.
fn lines(takes: &Takes) -> Vec<DrumLine> {
    (LINE_GAINS.iter())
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

impl State for MarfisaState {
    fn module_type(&self) -> &'static ModuleType {
        &MARFISA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    /// Silent until its takes arrive.
    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(DrumMachine::new(
            self.patterns.clone(),
            &self.lines,
            &self.params,
            lines(&Takes::new()),
            setup.fs,
        ))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Marfisa(self.patterns[usize::from(index)].clone()))
    }

    fn resources(&self) -> Option<&'static str> {
        Some("marfisa")
    }

    fn takes_loaded(&self, takes: &Takes) -> Box<dyn Any + Send> {
        Box::new(Players::from(lines(takes)))
    }

    fn lines(&self) -> &'static [Line] {
        MarfisaKit::LINES
    }

    fn line_states(&self) -> &[LineState] {
        &self.lines
    }

    fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        self.lines.copy_from_slice(states);
        Box::new(self.lines.clone())
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Marfisa(hits) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = hits.clone();
        Box::new((index, hits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drum_line::{DECAY, decay_tau_s};
    use crate::test_events::{BLOCK, build_with_takes, process, step};
    use crate::{ModuleState, Recorded};
    use cleo_dsp::test_util::{RATES, silent_from};
    use cleo_dsp::time;
    use cleo_module::{Depth, SampleData, Samples};
    use std::collections::BTreeSet;
    use std::sync::Arc;

    /// The General MIDI keys of "Keys"; the other lines take 82 up in the tables' order.
    const GENERAL_MIDI: [(u8, &str); 31] = [
        (35, "concert-bass-drum"),
        (36, "concert-bass-drum-mute"),
        (38, "concert-snare"),
        (39, "clap"),
        (45, "tom-low"),
        (48, "tom-high"),
        (49, "suspended-cymbal-1"),
        (54, "tambourine"),
        (56, "cowbell"),
        (57, "suspended-cymbal-2"),
        (58, "vibraslap"),
        (60, "bongo-high"),
        (61, "bongo-low"),
        (63, "conga-2"),
        (64, "conga-1"),
        (65, "timbal-high"),
        (66, "timbal-low"),
        (67, "agogo-high"),
        (68, "agogo-low"),
        (69, "cabasa"),
        (71, "whistle-short"),
        (72, "whistle-long"),
        (73, "guiro-short"),
        (74, "guiro-long"),
        (75, "claves"),
        (76, "temple-block-high"),
        (77, "temple-block-low"),
        (78, "cuica-mute"),
        (79, "cuica-open"),
        (80, "triangle-mute"),
        (81, "triangle-open"),
    ];

    fn setup(fs: f64) -> Setup {
        Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
        }
    }

    /// A state whose pattern 0 hits `lines` at level 4 on its first step.
    fn hitting(lines: impl IntoIterator<Item = usize>) -> ModuleState {
        let mut state = ModuleState::new("marfisa").unwrap();
        let mut pattern = state.cleared_pattern().unwrap();
        for line in lines {
            pattern.hits_mut().unwrap().set_level(0, line, 4);
        }
        state.set_pattern(0, pattern);
        state
    }

    #[test]
    fn every_line_has_its_key_and_no_key_is_twice() {
        let mut from = 82;
        for line in &LINES {
            let general = GENERAL_MIDI.iter().find(|&&(_, id)| id == line.id);
            let key = general.map_or_else(
                || {
                    from += 1;
                    from - 1
                },
                |&(key, _)| key,
            );
            assert_eq!(line.key, key, "{}", line.id);
        }
        assert_eq!(from, 112, "30 lines from 82");
        let keys: BTreeSet<u8> = LINES.iter().map(|line| line.key).collect();
        assert_eq!(keys.len(), LINES.len());
        assert!(
            GENERAL_MIDI
                .iter()
                .all(|&(_, id)| LINES.iter().any(|line| line.id == id))
        );
    }

    #[test]
    fn each_line_has_its_pitch_and_decay() {
        let ids: Vec<&str> = PARAMS.iter().map(|desc| desc.id).collect();
        let wanted: Vec<String> = (LINES.iter())
            .flat_map(|line| [format!("{}-pitch", line.id), format!("{}-decay", line.id)])
            .collect();
        assert_eq!(ids, wanted);
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), 122);
    }

    #[test]
    fn line_ids_are_the_resource_tables() {
        let toml = include_str!("../../../resources/resources.toml");
        let table = toml
            .split_once("[marfisa.loudness]\n")
            .and_then(|(_, rest)| rest.split("\n[").next())
            .expect("resources.toml has Marfisa's loudness");
        let resources: BTreeSet<&str> = (table.lines())
            .filter_map(|row| row.split_once(" = "))
            .map(|(id, _)| id)
            .collect();
        let ids: BTreeSet<&str> = LINES.iter().map(|line| line.id).collect();
        assert_eq!(ids, resources);
    }

    #[test]
    fn a_line_without_takes_is_silent_and_the_others_play() {
        let state = hitting(0..LINES.len());
        let mut silent = build_with_takes(&state, &setup(44100.0));
        let take = Arc::new(SampleData::new(
            44100.0,
            Depth::Float,
            Samples::F32(vec![vec![0.5; 4410].into_boxed_slice()].into()),
        ));
        let conga = Recorded {
            layers: vec![vec![take]],
            loudness: vec![1.0],
        };
        let takes = Takes::from([("conga-1".to_owned(), conga)]);
        silent.edit(state.takes_loaded(&takes));
        let heard = process(&mut *silent, 4410, BLOCK, &[(0, step(0))]);
        let decay = time::decay_multiplier(decay_tau_s(DECAY.default), 44100.0);
        let wanted = 0.5 * 10.0_f64.powf(24.0 / 20.0) * decay.powi(100);
        assert!(
            (f64::from(heard[100]) - wanted).abs() < 1e-4,
            "{}",
            heard[100]
        );
        let unloaded = process(
            &mut *state.build(&setup(44100.0)),
            4410,
            BLOCK,
            &[(0, step(0))],
        );
        assert_eq!(
            silent_from(&unloaded),
            Some(0),
            "silent until its takes arrive"
        );
    }

    #[test]
    fn all_lines_at_level_4_stay_within_the_bound() {
        let bound: f32 = lines(&Takes::new()).iter().map(|line| line.gains[3]).sum();
        let state = hitting(0..LINES.len());
        for fs in RATES {
            let mut module = build_with_takes(&state, &setup(fs));
            let heard = process(&mut *module, 4096, BLOCK, &[(0, step(0))]);
            let peak = heard.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
            assert!(
                peak > 0.9 * bound,
                "every line plays at {fs} Hz: {peak} of {bound}"
            );
            assert!(
                heard.iter().all(|x| x.is_finite()) && (peak <= bound),
                "{peak} over {bound} at {fs} Hz",
            );
        }
    }
}
