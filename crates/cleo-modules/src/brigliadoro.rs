//! Brigliadoro: an acoustic drum kit sample player of 41 lines from Virtuosity Drums, each take
//! its kick, snare and overhead microphones summed, each line's layers soft to loud and their
//! takes in turn.

use crate::drum_line::{
    Choke, DrumLine, DrumMachine, Hits, Kit, Players, line_names, line_param_ids, line_params,
    sample_lines,
};
use crate::{Line, LineState, PATTERNS, Pattern, State, Takes};
use cleo_module::{Kind, Module, ModuleType, ParamDesc, Setup};
use serde::{Deserialize, Serialize};
use std::any::Any;

pub(crate) static BRIGLIADORO: ModuleType = ModuleType {
    id: "brigliadoro",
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
                name: concat!("brigliadoro-", $id),
                key: $key,
            },
            $gain_db,
            line_param_ids!($id),
        )
    };
}

/// The lines in their tables' order: the original's, the added drum articulations, the added
/// cymbal articulations. General MIDI's percussion key where it names the instrument, the
/// others from 82 up in this order.
const LINE_GAINS: [(Line, f32, [&str; 2]); 41] = [
    line!("bass-drum", 36, 11.6),
    line!("snare-1", 38, 14.6),
    line!("snare-2", 40, 14.7),
    line!("closed-hat", 42, 18.7),
    line!("rim", 37, 24.4),
    line!("open-hat", 46, 13.1),
    line!("half-open-hat", 82, 22.3),
    line!("tom-low", 45, 14.5),
    line!("tom-high", 48, 12.5),
    line!("ride", 51, 20.5),
    line!("crash", 49, 14.0),
    line!("bass-drum-snares-on", 35, 11.6),
    line!("tom-high-off-centre", 83, 12.5),
    line!("tom-low-off-centre", 84, 14.5),
    line!("tom-low-rimshot", 85, 14.5),
    line!("tom-low-half-muted", 86, 14.5),
    line!("tom-low-muted", 87, 14.5),
    line!("tom-low-cross-stick", 88, 14.5),
    line!("snare-1-off-centre", 89, 14.6),
    line!("snare-1-rimshot", 90, 14.6),
    line!("snare-1-stick-shot", 91, 14.6),
    line!("snare-1-stick-shot-2", 92, 14.6),
    line!("snare-1-half-muted", 93, 14.6),
    line!("snare-1-muted", 94, 14.6),
    line!("snare-1-flam", 95, 14.6),
    line!("snare-1-buzz", 96, 14.6),
    line!("snare-2-off-centre", 97, 14.7),
    line!("snare-2-cross-stick", 98, 14.7),
    line!("snare-2-stick-shot", 99, 14.7),
    line!("snare-2-stick-shot-2", 100, 14.7),
    line!("snare-2-half-muted", 101, 14.7),
    line!("snare-2-muted", 102, 14.7),
    line!("snare-2-flam", 103, 14.7),
    line!("snare-2-buzz", 104, 14.7),
    line!("pedal-hat", 44, 18.7),
    line!("three-quarter-hat", 105, 13.1),
    line!("splash-hat", 106, 13.1),
    line!("ride-bell", 53, 20.5),
    line!("flat-ride", 59, 20.5),
    line!("crash-sizzle", 107, 14.0),
    line!("flat-ride-crash", 57, 14.0),
];

const LINES: [Line; 41] = {
    let mut lines = [LINE_GAINS[0].0; 41];
    let mut index = 0;
    while index < lines.len() {
        lines[index] = LINE_GAINS[index].0;
        index += 1;
    }
    lines
};

static PARAMS: [ParamDesc; 2 * LINES.len()] = {
    let mut ids = [["", ""]; 41];
    let mut index = 0;
    while index < ids.len() {
        ids[index] = LINE_GAINS[index].2;
        index += 1;
    }
    line_params(&ids)
};

/// A hit cuts the more open hats' ring, as Virtuosity Drums' hi-hat silence groups do; the
/// splash and the open hat leave each other ringing.
fn choke(id: &str) -> Option<Choke> {
    let rank = match id {
        "pedal-hat" => 0,
        "closed-hat" => 1,
        "half-open-hat" => 2,
        "three-quarter-hat" => 3,
        "open-hat" | "splash-hat" => 4,
        _ => return None,
    };
    Some(Choke { group: 0, rank })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrigliadoroKit;

impl Kit for BrigliadoroKit {
    const LINES: &'static [Line] = &LINES;
    const NAMES: &'static [&'static str] = &line_names(&LINES);
    type Values = [Option<u8>; 2];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrigliadoroState {
    #[serde(skip)]
    params: Vec<f32>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<Hits<BrigliadoroKit>>,
    #[serde(deserialize_with = "crate::drum_line::line_states::<BrigliadoroKit, _>")]
    lines: Vec<LineState>,
}

impl Default for BrigliadoroState {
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
    sample_lines(&LINE_GAINS, choke, takes)
}

impl State for BrigliadoroState {
    fn module_type(&self) -> &'static ModuleType {
        &BRIGLIADORO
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
        Some(Pattern::Brigliadoro(
            self.patterns[usize::from(index)].clone(),
        ))
    }

    fn resources(&self) -> Option<&'static str> {
        Some("brigliadoro")
    }

    fn takes_loaded(&self, takes: &Takes) -> Box<dyn Any + Send> {
        Box::new(Players::from(lines(takes)))
    }

    fn lines(&self) -> &'static [Line] {
        BrigliadoroKit::LINES
    }

    fn line_states(&self) -> &[LineState] {
        &self.lines
    }

    fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        self.lines.copy_from_slice(states);
        Box::new(self.lines.clone())
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Brigliadoro(hits) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = hits.clone();
        Box::new((index, hits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleState;
    use crate::test_events::{BLOCK, build_with_takes, note, process};
    use cleo_dsp::test_util::RATES;
    use cleo_module::EventKind;
    use std::collections::BTreeSet;

    /// The General MIDI keys of "Keys"; the other lines take 82 up in the tables' order.
    const GENERAL_MIDI: [(u8, &str); 15] = [
        (35, "bass-drum-snares-on"),
        (36, "bass-drum"),
        (37, "rim"),
        (38, "snare-1"),
        (40, "snare-2"),
        (42, "closed-hat"),
        (44, "pedal-hat"),
        (45, "tom-low"),
        (46, "open-hat"),
        (48, "tom-high"),
        (49, "crash"),
        (51, "ride"),
        (53, "ride-bell"),
        (57, "flat-ride-crash"),
        (59, "flat-ride"),
    ];

    /// The hats closed to open, each with its rank.
    const HATS: [(&str, u8); 6] = [
        ("pedal-hat", 0),
        ("closed-hat", 1),
        ("half-open-hat", 2),
        ("three-quarter-hat", 3),
        ("open-hat", 4),
        ("splash-hat", 4),
    ];

    fn setup(fs: f64) -> Setup {
        Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
            settings: Vec::new(),
        }
    }

    fn key(id: &str) -> u8 {
        LINES.iter().find(|line| line.id == id).unwrap().key
    }

    fn render(events: &[(usize, EventKind)]) -> Vec<f32> {
        let state = ModuleState::new("brigliadoro").unwrap();
        process(
            &mut *build_with_takes(&state, &setup(44100.0)),
            4410,
            BLOCK,
            events,
        )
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
        assert_eq!(from, 108, "26 lines from 82");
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
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), 82);
    }

    #[test]
    fn line_ids_are_the_resource_tables() {
        let toml = include_str!("../../../resources/resources.toml");
        let table = toml
            .split_once("[brigliadoro.loudness]")
            .and_then(|(_, rest)| rest.split("\n[").next())
            .expect("resources.toml has Brigliadoro's loudness");
        let resources: BTreeSet<&str> = (table.lines())
            .filter_map(|row| row.split_once(" = "))
            .map(|(id, _)| id)
            .collect();
        let ids: BTreeSet<&str> = LINES.iter().map(|line| line.id).collect();
        assert_eq!(ids, resources);
    }

    /// Each hat rings, then another hat hits: the first is cut exactly when its rank is higher,
    /// else both sound as their sum.
    #[test]
    fn a_hat_hit_fades_only_the_more_open_hats() {
        let (first_at, second_at, heard_at) = (0, 1000, 1500);
        for (first, first_rank) in HATS {
            for (second, second_rank) in HATS.into_iter().filter(|&(hat, _)| hat != first) {
                let alone = render(&[(first_at, note(key(first), 127))]);
                let after = render(&[(second_at, note(key(second), 127))]);
                let both = render(&[
                    (first_at, note(key(first), 127)),
                    (second_at, note(key(second), 127)),
                ]);
                let cut = first_rank > second_rank;
                let wanted = if cut {
                    after[heard_at]
                } else {
                    alone[heard_at] + after[heard_at]
                };
                assert!(alone[heard_at] > 0.01, "{first} still rings");
                assert!(
                    (both[heard_at] - wanted).abs() < 1e-5,
                    "{second} after {first}: {} for {wanted}",
                    both[heard_at],
                );
            }
        }
    }

    #[test]
    fn sixteen_sounds_stay_within_the_bound() {
        let loud = [
            "bass-drum",
            "snare-1",
            "snare-2",
            "rim",
            "tom-low",
            "tom-high",
            "ride",
            "crash",
        ];
        let all = lines(&Takes::new());
        let bound: f32 = (loud.iter())
            .map(|&id| all[LINES.iter().position(|line| line.id == id).unwrap()].gains[3])
            .sum();
        // each line again inside its first sound's 1 ms fade
        let events: Vec<(usize, EventKind)> = [0, 20]
            .into_iter()
            .flat_map(|frame| loud.map(|id| (frame, note(key(id), 127))))
            .collect();
        let state = ModuleState::new("brigliadoro").unwrap();
        for fs in RATES {
            let mut module = build_with_takes(&state, &setup(fs));
            let heard = process(&mut *module, 4096, BLOCK, &events);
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
