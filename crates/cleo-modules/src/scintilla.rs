//! Scintilla: a drum machine of ten circuit lines, each a model of an analog drum machine's voice
//! from its service notes' main and voicing boards (Roland, TR-808 service notes, 1981): diodes
//! by Shockley's law and transistors by Ebers–Moll, each network that no op amp or follower
//! decouples condensed by the DK method and solved by Newton's method over its junctions per
//! step, capacitors by implicit Euler, the linear stages after it by the trapezoidal rule.

use crate::circuit::{CircuitLine, CircuitMachine, Voice};
use crate::drum_line::{Choke, Hits, Kit, line_names, line_param_ids, line_params};
use crate::metal::BETA_R;
use crate::rabicano::{DIODE_IS, DIODE_N};
use crate::{Line, LineState, PATTERNS, Pattern, State};
use cleo_dsp::dk::{Dk, Element};
use cleo_dsp::linear::{self, Linear};
use cleo_dsp::nodal::{GROUND, Terminal};
use cleo_module::{Kind, Module, ModuleType, ParamDesc, Setup};
use serde::{Deserialize, Serialize};
use std::any::Any;

pub(crate) static SCINTILLA: ModuleType = ModuleType {
    id: "scintilla",
    kind: Kind::Instrument,
    inputs: 0,
    params: &PARAMS,
    indicators: &[],
    uses_patterns: true,
    follows: false,
    sequences: true,
    presets: &[],
};

/// A line's id, its MIDI key and its parameters' ids.
macro_rules! line {
    ($id:literal, $key:literal) => {
        (
            Line {
                id: $id,
                name: concat!("scintilla-", $id),
                key: $key,
            },
            line_param_ids!($id),
        )
    };
}

/// General MIDI's percussion keys; the tom is its Low-Mid Tom.
const LINE_IDS: [(Line, [&str; 2]); 10] = [
    line!("bass", 36),
    line!("snare", 38),
    line!("tom", 47),
    line!("clap", 39),
    line!("rim", 37),
    line!("claves", 75),
    line!("cowbell", 56),
    line!("closed-hat", 42),
    line!("open-hat", 46),
    line!("ride", 51),
];

const LINES: [Line; 10] = {
    let mut lines = [LINE_IDS[0].0; 10];
    let mut index = 0;
    while index < lines.len() {
        lines[index] = LINE_IDS[index].0;
        index += 1;
    }
    lines
};

static PARAMS: [ParamDesc; 2 * LINES.len()] = {
    let mut ids = [["", ""]; 10];
    let mut index = 0;
    while index < ids.len() {
        ids[index] = LINE_IDS[index].1;
        index += 1;
    }
    line_params(&ids)
};

/// A closed hat cuts the open hat's ring; the ride rings on.
fn choke(id: &str) -> Option<Choke> {
    let rank = match id {
        "closed-hat" => 0,
        "open-hat" => 1,
        _ => return None,
    };
    Some(Choke { group: 0, rank })
}

/// The line's voice with its accent volts at levels 1–4 and its gain `G` in dB on the voice's
/// volts.
fn circuit_line(id: &str) -> CircuitLine {
    let line = |voice: fn() -> Box<dyn Voice>, accents, gain_db: f64| CircuitLine {
        voice,
        accents,
        gain: 10.0_f64.powf(gain_db / 20.0),
        level_gains_db: [0.0; 4],
        choke: choke(id),
    };
    match id {
        "bass" => line(|| Box::new(Bass::new()), BASS_ACCENTS, -4.3),
        // shortcut: the other lines are silent until their voices are written.
        _ => line(|| Box::new(Silent), BASS_ACCENTS, 0.0),
    }
}

fn lines() -> Vec<CircuitLine> {
    LINES.iter().map(|line| circuit_line(line.id)).collect()
}

struct Silent;

impl Voice for Silent {
    fn start(&mut self, _accent: f64, _dt: f64) {}

    fn tick(&mut self, _noise: f64) -> f64 {
        0.0
    }
}

/// The common trigger per level 1–4: the fitted voltage, the machine's least, to full accent.
const BASS_ACCENTS: [f64; 4] = [4.0, 7.3333, 10.6667, 14.0];
/// Fitted to the recording: the circuit's time scale, Q43's reverse beta, C38 and C39 (the
/// envelope's length and the retriggering pulse's fall).
const BASS_TUNE: f64 = 1.4433;
const BASS_BETA_R: f64 = 8.27;
const BASS_C38: f64 = 0.1283e-6;
const BASS_C39: f64 = 0.01247e-6;
/// How long Q39 and Q40 pass the common trigger.
const TRIGGER_S: f64 = 1e-3;
const SUPPLY_V: f64 = 15.0;

// The Bass's nodes.
const TRIG: Terminal = 0;
const PLUS: Terminal = 1;
const B41: Terminal = 2;
const C41: Terminal = 3;
const ENV: Terminal = 4;
const B43: Terminal = 5;
const VC: Terminal = 6;
const RP: Terminal = 7;
const COMM: Terminal = 8;
const MINUS: Terminal = 9;
const BT: Terminal = 10;
const FB: Terminal = 11;
const M: Terminal = 12;
const X: Terminal = 13;
const SUPPLY: Terminal = 14;
const ACCENT: Terminal = 15;

const fn npn(base: Terminal, collector: Terminal, beta_r: f64) -> Element {
    Element::Bjt {
        base,
        collector,
        emitter: GROUND,
        beta_r,
        pnp: false,
    }
}

const fn diode(anode: Terminal, cathode: Terminal) -> Element {
    Element::Diode {
        anode,
        cathode,
        saturation: DIODE_IS,
        emission: DIODE_N,
    }
}

/// The trigger, the pulse shaper, the envelope, the retriggering pulse, the bridged T and its
/// feedback buffer as one network (Werner, Abel and Smith 2014's blocks), read at the T's
/// output; C38 the envelope's capacitor. Inputs: the supply, the common trigger.
fn bass_network(c38: f64) -> Dk<8> {
    use Element::{Capacitor as C, OpAmp, Resistor as R};
    Dk::new(
        &[
            Element::Source(SUPPLY),
            Element::Source(ACCENT),
            Element::Switch {
                a: ACCENT,
                b: TRIG,
                closed: 10.0,
                open: 1e9,
            },
            // The pulse shaper: C40, R163, R162, D53.
            C(TRIG, PLUS, 0.015e-6),
            R(TRIG, PLUS, 100e3),
            R(PLUS, GROUND, 4.7e3),
            diode(GROUND, PLUS),
            // The envelope: R157, R158, Q41, R156, C38, Q42, R160, R159, Q43.
            R(TRIG, B41, 8.2e3),
            R(B41, GROUND, 2.7e3),
            npn(B41, C41, BETA_R),
            R(SUPPLY, C41, 1e6),
            C(C41, GROUND, c38),
            npn(C41, ENV, BETA_R),
            R(SUPPLY, ENV, 22e3),
            R(ENV, B43, 100e3),
            npn(B43, VC, BASS_BETA_R),
            // The retriggering pulse: C39, D52, R161.
            C(ENV, RP, BASS_C39),
            diode(RP, GROUND),
            R(RP, COMM, 1e6),
            // The bridged T: R166, R165, C41, C42, R167, IC12a.
            R(COMM, VC, 6.8e3),
            R(VC, GROUND, 47e3),
            C(MINUS, COMM, 0.015e-6),
            C(COMM, BT, 0.015e-6),
            R(MINUS, BT, 1e6),
            OpAmp {
                plus: PLUS,
                minus: MINUS,
                out: BT,
            },
            // The feedback buffer: R170, R164, R169, BD DECAY (VR6 at its most), C43, IC12b.
            R(COMM, FB, 470e3),
            R(BT, M, 47e3),
            R(M, FB, 47e3),
            R(M, X, 500e3),
            C(X, FB, 33e-6),
            OpAmp {
                plus: GROUND,
                minus: M,
                out: FB,
            },
        ],
        &[BT],
    )
}

/// Tone: R171, R172 shorted by BD TONE at its bright end (a 1 Ω floor), C45; Level: C47 into BD
/// LEVEL, taken as 100k at full; the output: C49, R177, R176 and Q44 following. Read at Q44.
fn bass_output() -> Linear {
    use linear::Element::{Capacitor as C, Resistor as R, Source};
    Linear::new(
        &[
            Source(0),
            R(0, 1, 220.0),
            R(1, 2, 1.0),
            C(2, GROUND, 0.1e-6),
            C(2, 3, 0.47e-6),
            R(3, GROUND, 100e3),
            C(3, 4, 0.47e-6),
            R(4, 5, 82e3),
            R(5, GROUND, 100e3),
        ],
        &[5],
    )
}

/// The bass drum (main board, p. 9) at Q44's emitter, in volts.
struct Bass {
    network: Dk<8>,
    output: Linear,
    tune: f64,
    accent: f64,
    dt: f64,
    step: u32,
}

impl Bass {
    fn new() -> Self {
        Self::with_parts(BASS_TUNE, BASS_C38)
    }

    fn with_parts(tune: f64, c38: f64) -> Self {
        Self {
            network: bass_network(c38),
            output: bass_output(),
            tune,
            accent: 0.0,
            dt: 0.0,
            step: 0,
        }
    }
}

impl Voice for Bass {
    fn start(&mut self, accent: f64, dt: f64) {
        self.dt = dt * self.tune;
        self.network.start(self.dt);
        self.output.start(self.dt);
        self.accent = accent;
        self.step = 0;
    }

    fn tick(&mut self, _noise: f64) -> f64 {
        let closed = f64::from(self.step) * self.dt < TRIGGER_S;
        let (mut t, mut y) = ([0.0], [0.0]);
        self.network
            .tick(&[SUPPLY_V, self.accent], usize::from(closed), &mut t);
        self.output.tick(&t, &mut y);
        self.step = self.step.saturating_add(1);
        y[0]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScintillaKit;

impl Kit for ScintillaKit {
    const LINES: &'static [Line] = &LINES;
    const NAMES: &'static [&'static str] = &line_names(&LINES);
    type Values = [Option<u8>; 2];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScintillaState {
    #[serde(skip)]
    params: Vec<f32>,
    #[serde(with = "crate::patterns")]
    patterns: Vec<Hits<ScintillaKit>>,
    #[serde(deserialize_with = "crate::drum_line::line_states::<ScintillaKit, _>")]
    lines: Vec<LineState>,
}

impl Default for ScintillaState {
    fn default() -> Self {
        Self {
            params: PARAMS.iter().map(|desc| desc.default).collect(),
            patterns: vec![Hits::default(); usize::from(PATTERNS)],
            lines: vec![LineState::Normal; LINES.len()],
        }
    }
}

impl State for ScintillaState {
    fn module_type(&self) -> &'static ModuleType {
        &SCINTILLA
    }

    fn params(&self) -> &[f32] {
        &self.params
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut self.params
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        Box::new(CircuitMachine::new(
            self.patterns.clone(),
            &self.lines,
            &self.params,
            lines(),
            setup,
        ))
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Scintilla(
            self.patterns[usize::from(index)].clone(),
        ))
    }

    fn lines(&self) -> &'static [Line] {
        ScintillaKit::LINES
    }

    fn line_states(&self) -> &[LineState] {
        &self.lines
    }

    fn set_line_states(&mut self, states: &[LineState]) -> Box<dyn Any + Send> {
        self.lines.copy_from_slice(states);
        Box::new(self.lines.clone())
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Scintilla(hits) = pattern else {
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
    use crate::circuit::factor_log2;
    use crate::drum_line::{DECAY, PITCH};
    use crate::rabicano::VT;
    use crate::test_events::{BLOCK, process, step};
    use cleo_dsp::test_util::{RATES, period_frequency, silent_from};
    use cleo_module::EventKind;

    /// shortcut: the lines past the Bass are silent until their voices are written; the tests
    /// over every line take these.
    const VOICED: usize = 1;

    /// The rate a circuit runs at for `fs`.
    fn circuit_rate(fs: f64) -> f64 {
        fs * f64::from(1 << factor_log2(fs))
    }

    /// The highest RMS over 50 ms.
    fn loudness(y: &[f64], rate: f64) -> f64 {
        let window = (0.05 * rate) as usize;
        let mut sum: f64 = y[..window].iter().map(|x| x * x).sum();
        let mut most = sum;
        for k in window..y.len() {
            sum += y[k] * y[k] - y[k - window] * y[k - window];
            most = most.max(sum);
        }
        (most / window as f64).sqrt()
    }

    #[test]
    fn every_key_is_as_listed() {
        let keys = [
            ("bass", 36),
            ("rim", 37),
            ("snare", 38),
            ("clap", 39),
            ("closed-hat", 42),
            ("open-hat", 46),
            ("tom", 47),
            ("ride", 51),
            ("cowbell", 56),
            ("claves", 75),
        ];
        for (id, key) in keys {
            let line = LINES.iter().find(|line| line.id == id).unwrap();
            assert_eq!(line.key, key, "{id}");
        }
        assert_eq!(LINES.len(), keys.len());
    }

    /// The frequency of the highest gain of the bridged T with its feedback buffer and the
    /// retriggering pulse's load, its centre leg `r_ground` to ground, from its non-inverting
    /// input to its output.
    fn bridged_t_peak(r_ground: f64) -> f64 {
        use linear::Element::{Capacitor as C, OpAmp, Resistor as R, Source};
        let (plus, comm, minus, out, fb, m, x, rp) = (0, 1, 2, 3, 4, 5, 6, 7);
        let mut t = Linear::new(
            &[
                Source(plus),
                R(comm, GROUND, r_ground),
                // The retriggering pulse's R161 and C39, D52 off and Venv still.
                R(comm, rp, 1e6),
                C(rp, GROUND, BASS_C39),
                C(minus, comm, 0.015e-6),
                C(comm, out, 0.015e-6),
                R(minus, out, 1e6),
                OpAmp { plus, minus, out },
                R(comm, fb, 470e3),
                R(out, m, 47e3),
                R(m, fb, 47e3),
                R(m, x, 500e3),
                C(x, fb, 33e-6),
                OpAmp {
                    plus: GROUND,
                    minus: m,
                    out: fb,
                },
            ],
            &[out],
        );
        t.start(1e-6);
        let gain = |hz: f64| t.gains(0, 0, hz)[1];
        // Golden-section search over 20–500 Hz, the gain having one peak there.
        let (mut low, mut high) = (20.0_f64, 500.0_f64);
        let ratio = (5.0_f64.sqrt() - 1.0) / 2.0;
        for _ in 0..100 {
            let (a, b) = (high - ratio * (high - low), low + ratio * (high - low));
            if gain(a) < gain(b) {
                low = a;
            } else {
                high = b;
            }
        }
        f64::midpoint(low, high)
    }

    /// The Bass at `fs`'s circuit rate with this `tune` and C38, hit at level 1, so the ring
    /// stays too small for Q43's collector junction to conduct: its output's frequency over
    /// `from` to `to` seconds.
    fn bass_frequency(fs: f64, tune: f64, c38: f64, from: f64, to: f64) -> f64 {
        let rate = circuit_rate(fs);
        let mut bass = Bass::with_parts(tune, c38);
        bass.start(BASS_ACCENTS[0], 1.0 / rate);
        let y: Vec<f32> = (0..(to * rate) as usize)
            .map(|_| bass.tick(0.0) as f32)
            .skip((from * rate) as usize)
            .collect();
        period_frequency(&y, rate).unwrap()
    }

    #[test]
    fn the_bass_rests_at_the_bridged_ts_peak() {
        let peak = bridged_t_peak(6.8e3 + 47e3);
        for fs in RATES {
            let cents = 1200.0 * (bass_frequency(fs, 1.0, BASS_C38, 0.6, 1.2) / peak).log2();
            assert!(
                cents.abs() < 1.0,
                "at {fs} Hz: {cents} cents from {peak} Hz"
            );
        }
    }

    /// C38 too large to charge holds Venv high, so Q43 grounds R165 for the whole ring, through
    /// its saturated collector's `V_T / (I_B (1 + β_R))`, its base fed by R160 and R159.
    #[test]
    fn the_attack_rings_at_the_peak_of_r166_alone() {
        let base_current = (SUPPLY_V - 0.7) / (22e3 + 100e3);
        let saturated = VT / (base_current * (1.0 + BASS_BETA_R));
        let peak = bridged_t_peak(6.8e3 + saturated);
        for fs in RATES {
            let cents = 1200.0 * (bass_frequency(fs, 1.0, 1.0, 0.01, 0.1) / peak).log2();
            assert!(
                cents.abs() < 1.0,
                "at {fs} Hz: {cents} cents from {peak} Hz"
            );
        }
    }

    fn setup(fs: f64) -> Setup {
        Setup {
            fs,
            max_block: BLOCK,
            samples: Vec::new(),
        }
    }

    /// `len` frames of `lines` hit at `level` on step 0, each with this Pitch and Decay.
    fn render(fs: f64, lines: &[usize], level: u8, pitch: f32, decay: f32, len: usize) -> Vec<f32> {
        let mut state = ModuleState::new("scintilla").unwrap();
        let mut pattern = state.cleared_pattern().unwrap();
        let param = |index: usize, value| {
            (
                0,
                EventKind::Param {
                    index: index as u16,
                    value,
                },
            )
        };
        let mut events = Vec::new();
        for &line in lines {
            pattern.hits_mut().unwrap().set_level(0, line, level);
            events.extend([param(2 * line, pitch), param(2 * line + 1, decay)]);
        }
        state.set_pattern(0, pattern);
        events.push((0, step(0)));
        process(&mut *state.build(&setup(fs)), len, BLOCK, &events)
    }

    #[test]
    fn the_bass_at_level_4_is_8_5_db_over_level_1() {
        for fs in RATES {
            let heard = |level| {
                let y = render(
                    fs,
                    &[0],
                    level,
                    PITCH.default,
                    DECAY.max,
                    (0.4 * fs) as usize,
                );
                loudness(&y.iter().map(|&x| f64::from(x)).collect::<Vec<_>>(), fs)
            };
            let db = 20.0 * (heard(4) / heard(1)).log10();
            assert!((db - 8.5).abs() < 0.1, "{db} dB at {fs} Hz");
        }
    }

    #[test]
    fn the_tail_reaches_exactly_zero() {
        for line in 0..VOICED {
            let heard = render(44100.0, &[line], 4, PITCH.default, DECAY.default, 66150);
            let end = silent_from(&heard).unwrap();
            assert!((1..heard.len()).contains(&end), "line {line}: {end}");
        }
    }

    #[test]
    fn every_level_and_extreme_stays_finite_and_within_30_dbfs() {
        let bound = 10.0_f32.powf(30.0 / 20.0);
        for line in 0..VOICED {
            for fs in RATES {
                for level in 1..=4 {
                    for (pitch, decay) in [
                        (PITCH.min, DECAY.min),
                        (PITCH.min, DECAY.max),
                        (PITCH.max, DECAY.min),
                        (PITCH.max, DECAY.max),
                    ] {
                        let heard = render(fs, &[line], level, pitch, decay, (0.5 * fs) as usize);
                        let peak = heard.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                        assert!(
                            heard.iter().all(|x| x.is_finite()) && (peak > 0.0) && (peak <= bound),
                            "line {line}, level {level}, Pitch {pitch}, Decay {decay} at {fs} Hz: {peak}"
                        );
                    }
                }
            }
        }
    }
}
