//! Scintilla: a drum machine of ten circuit lines, each a model of an analog drum machine's voice
//! from its service notes' main and voicing boards (Roland, TR-808 service notes, 1981): diodes
//! by Shockley's law and transistors by Ebers–Moll, each network that no op amp or follower
//! decouples condensed by the DK method and solved by Newton's method over its junctions per
//! step, capacitors by implicit Euler, the linear stages after it by the trapezoidal rule.

use crate::circuit::{CircuitLine, CircuitMachine, Voice};
use crate::drum_line::{Choke, Hits, Kit, line_names, line_param_ids, line_params};
use crate::metal::BETA_R;
use crate::rabicano::{Analog, DIODE_IS, DIODE_N, Section, sallen_key_lowpass};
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
        "bass" => line(|| Box::new(Bass::new()), ACCENTS, -4.3),
        "snare" => line(|| Box::new(Snare::new()), SNARE_ACCENTS, -7.2),
        "tom" => line(|| Box::new(Tom::new()), ACCENTS, -16.2),
        // shortcut: the other lines are silent until their voices are written.
        _ => line(|| Box::new(Silent), ACCENTS, 0.0),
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

/// The common trigger per level 1–4: the machine's least to full accent.
const ACCENTS: [f64; 4] = [4.0, 7.3333, 10.6667, 14.0];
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

const fn npn(base: Terminal, collector: Terminal, emitter: Terminal, beta_r: f64) -> Element {
    Element::Bjt {
        base,
        collector,
        emitter,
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

/// A 1S188FM germanium point-contact diode, taken as a 1N34A of this saturation current.
const fn germanium(anode: Terminal, cathode: Terminal, saturation: f64) -> Element {
    Element::Diode {
        anode,
        cathode,
        saturation,
        emission: 1.3,
    }
}

const GERMANIUM_IS: f64 = 2e-7;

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
            npn(B41, C41, GROUND, BETA_R),
            R(SUPPLY, C41, 1e6),
            C(C41, GROUND, c38),
            npn(C41, ENV, GROUND, BETA_R),
            R(SUPPLY, ENV, 22e3),
            R(ENV, B43, 100e3),
            npn(B43, VC, GROUND, BASS_BETA_R),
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

/// The common trigger per level 1–4: the fitted voltage to full accent.
const SNARE_ACCENTS: [f64; 4] = [
    5.2,
    5.2 + (14.0 - 5.2) * 1.0 / 3.0,
    5.2 + (14.0 - 5.2) * 2.0 / 3.0,
    14.0,
];
/// Fitted to the recording: the circuit's time scale, SD TONE's wiper from `IC14a`'s end, W.N.'s
/// RMS volts.
const SNARE_TUNE: f64 = 0.9802;
const SNARE_TONE: f64 = 0.72;
const SNARE_NOISE_V: f64 = 1.656;

/// The trigger, both bridged T's, Snappy's envelope chopped by Q48 and its high pass as one
/// network, with the notes' changed portion (C58 0.056µ, C61 0.015µ, R191 10k), SNAPPY at its
/// most; read at `IC14a`'s, `IC14b`'s and Q49's outputs. Inputs: the supply, the common trigger, W.N.
fn snare_network() -> Dk<5> {
    use Element::{Capacitor as C, OpAmp, Resistor as R};
    const P: Terminal = 0;
    const A1: Terminal = 1;
    const M1: Terminal = 2;
    const C1: Terminal = 3;
    const O1: Terminal = 4;
    const A2: Terminal = 5;
    const M2: Terminal = 6;
    const C2: Terminal = 7;
    const O2: Terminal = 8;
    const W: Terminal = 9;
    const R199: Terminal = 10;
    const B47: Terminal = 11;
    const E47: Terminal = 12;
    const N52: Terminal = 13;
    const N: Terminal = 14;
    const K48: Terminal = 15;
    const B48: Terminal = 16;
    const E48: Terminal = 17;
    const X: Terminal = 18;
    const B49: Terminal = 19;
    const E49: Terminal = 20;
    const SUPPLY: Terminal = 21;
    const ACCENT: Terminal = 22;
    const WN: Terminal = 23;
    Dk::new(
        &[
            Element::Source(SUPPLY),
            Element::Source(ACCENT),
            Element::Source(WN),
            // Q45, Q46.
            Element::Switch {
                a: ACCENT,
                b: P,
                closed: 10.0,
                open: 1e9,
            },
            // The low tone: R189, C57, R190 into IC14a; its bridged T C58, C59, R196, R197.
            R(P, A1, 100e3),
            C(P, A1, 0.0068e-6),
            R(A1, GROUND, 680.0),
            C(M1, C1, 0.056e-6),
            C(C1, O1, 0.027e-6),
            R(C1, GROUND, 680.0),
            R(M1, O1, 820e3),
            OpAmp {
                plus: A1,
                minus: M1,
                out: O1,
            },
            // The high tone: R191, R192 into IC14b; its bridged T C60, C61, R195, R198.
            R(P, A2, 10e3),
            R(A2, GROUND, 220.0),
            C(M2, C2, 0.0068e-6),
            C(C2, O2, 0.015e-6),
            R(C2, GROUND, 2.2e3),
            R(M2, O2, 1e6),
            OpAmp {
                plus: A2,
                minus: M2,
                out: O2,
            },
            // SNAPPY (VR9) at its most with R199, R186 into Q47, which charges C51; R184, C52,
            // R185, C53 to node N; D54, C54 to Q48's collector, R188 its emitter's; R194 biases
            // its base, C56 feeds it W.N.
            R(P, W, 1.0),
            R(W, R199, 10e3),
            R(R199, GROUND, 1e3),
            R(W, B47, 33e3),
            npn(B47, SUPPLY, E47, BETA_R),
            C(E47, GROUND, 0.47e-6),
            R(E47, N52, 15e3),
            C(N52, GROUND, 0.1e-6),
            R(N52, N, 15e3),
            C(N, GROUND, 0.001e-6),
            diode(N, K48),
            C(K48, GROUND, 0.0027e-6),
            npn(B48, K48, E48, BETA_R),
            R(E48, GROUND, 100.0),
            R(SUPPLY, B48, 2.2e6),
            C(WN, B48, 0.022e-6),
            // The Sallen–Key high pass: C66, C67, R201, R202, Q49 an ideal follower.
            C(N, X, 0.0018e-6),
            C(X, B49, 0.0018e-6),
            R(B49, GROUND, 47e3),
            R(X, E49, 22e3),
            OpAmp {
                plus: B49,
                minus: E49,
                out: E49,
            },
        ],
        &[O1, O2, E49],
    )
}

/// C63, C65 to SD TONE's ends (VR8), its wiper through R204, and the snappy through C69 and R205
/// into IC13; R210, C70 and SD LEVEL (VR7, 100k, at full) with C68 back. Read at IC13.
fn snare_output() -> Linear {
    use linear::Element::{Capacitor as C, OpAmp, Resistor as R, Source};
    let (low, high, snappy, t1, wiper, t3, sum, s, out, level) = (0, 1, 2, 3, 4, 5, 6, 7, 8, 9);
    Linear::new(
        &[
            Source(low),
            Source(high),
            Source(snappy),
            C(low, t1, 0.047e-6),
            R(t1, wiper, SNARE_TONE * 100e3),
            R(wiper, t3, (1.0 - SNARE_TONE) * 100e3),
            C(high, t3, 0.047e-6),
            R(wiper, sum, 100e3),
            C(snappy, s, 0.01e-6),
            R(s, sum, 27e3),
            OpAmp {
                plus: GROUND,
                minus: sum,
                out,
            },
            R(sum, out, 470e3),
            C(sum, out, 220e-12),
            R(sum, level, 100e3),
            C(level, out, 33e-6),
        ],
        &[out],
    )
}

/// The snare drum (main board, p. 9) at IC13's output, in volts.
struct Snare {
    network: Dk<5>,
    output: Linear,
    accent: f64,
    dt: f64,
    step: u32,
}

impl Snare {
    fn new() -> Self {
        Self {
            network: snare_network(),
            output: snare_output(),
            accent: 0.0,
            dt: 0.0,
            step: 0,
        }
    }
}

impl Voice for Snare {
    fn start(&mut self, accent: f64, dt: f64) {
        self.dt = dt * SNARE_TUNE;
        self.network.start(self.dt);
        self.output.start(self.dt);
        self.accent = accent;
        self.step = 0;
    }

    fn tick(&mut self, noise: f64) -> f64 {
        let closed = f64::from(self.step) * self.dt < TRIGGER_S;
        let white = SNARE_NOISE_V * 3.0_f64.sqrt() * noise;
        let (mut tones, mut y) = ([0.0; 3], [0.0]);
        self.network.tick(
            &[SUPPLY_V, self.accent, white],
            usize::from(closed),
            &mut tones,
        );
        self.output.tick(&tones, &mut y);
        self.step = self.step.saturating_add(1);
        y[0]
    }
}

/// Fitted to the recording: the circuit's time scale, MT/MC TUNING's share from its wiper to
/// ground, W.N.'s RMS volts on the way to P.N.
const TOM_TUNE: f64 = 0.982;
const TOM_TUNING: f64 = 0.308;
const TOM_NOISE_V: f64 = 0.0531;

/// P.N.: W.N. through the Sallen–Key low pass R132, R133, C32, C33 (main board, p. 8).
const PINK: Analog = sallen_key_lowpass(22e3, 22e3, 0.039e-6, 0.018e-6);

/// The trigger, the pulse, the bridged T with its germanium diodes (of this saturation current)
/// and its feedback, the noise's envelope and Q55 up to C96 as one network, SW9 at MT; read at
/// the mix and at `IC17a`'s output. Inputs: the supply, the common trigger, P.N.
fn tom_network(germanium_is: f64) -> Dk<6> {
    use Element::{Capacitor as C, OpAmp, Resistor as R};
    const P: Terminal = 0;
    const A: Terminal = 1;
    const PLUS: Terminal = 2;
    const M: Terminal = 3;
    const CENTRE: Terminal = 4;
    const O: Terminal = 5;
    const W: Terminal = 6;
    const D: Terminal = 7;
    const O2: Terminal = 8;
    const N2: Terminal = 9;
    const E0: Terminal = 10;
    const E: Terminal = 11;
    const F: Terminal = 12;
    const B55: Terminal = 13;
    const G: Terminal = 14;
    const COL: Terminal = 15;
    const H: Terminal = 16;
    const J: Terminal = 17;
    const MIX: Terminal = 18;
    const SUPPLY: Terminal = 19;
    const ACCENT: Terminal = 20;
    const PN: Terminal = 21;
    Dk::new(
        &[
            Element::Source(SUPPLY),
            Element::Source(ACCENT),
            Element::Source(PN),
            // Q53, Q54 and R251.
            Element::Switch {
                a: ACCENT,
                b: P,
                closed: 10.0,
                open: 1e9,
            },
            R(P, GROUND, 4.7e3),
            // The pulse: C86, D58, R255, R254 into IC17a.
            C(P, A, 0.0027e-6),
            diode(GROUND, A),
            R(A, PLUS, 22e3),
            R(PLUS, GROUND, 6.8e3),
            // Its bridged T: C90 and C89, C92 and C91, R257.
            C(M, CENTRE, 0.027e-6 + 0.0082e-6),
            C(CENTRE, O, 0.012e-6 + 0.027e-6),
            R(M, O, 820e3),
            OpAmp {
                plus: PLUS,
                minus: M,
                out: O,
            },
            // R260, D82, D83, MT/MC TUNING (VR13).
            R(CENTRE, W, 1e3),
            germanium(CENTRE, D, germanium_is),
            germanium(D, CENTRE, germanium_is),
            R(D, W, (1.0 - TOM_TUNING) * 500.0),
            R(W, GROUND, TOM_TUNING * 500.0),
            // The feedback: R259, R258, R256, IC17b.
            R(CENTRE, O2, 820e3),
            R(O, N2, 33e3),
            R(N2, O2, 33e3),
            OpAmp {
                plus: GROUND,
                minus: N2,
                out: O2,
            },
            // The noise's envelope: R244, D57, C85, R247, R248, C84; R245 from P.N., R246.
            R(P, E0, 4.7e3),
            diode(E0, E),
            C(E, GROUND, 0.033e-6),
            R(E, F, 2.2e6),
            R(F, B55, 33e3),
            C(F, G, 0.047e-6),
            R(PN, G, 15e3),
            R(G, GROUND, 3.3e3),
            // Q55, R252, C87, R249, R250, C88; the mix R261, R262.
            npn(B55, COL, GROUND, BETA_R),
            R(SUPPLY, COL, 4.7e3),
            C(COL, H, 0.033e-6),
            R(H, GROUND, 22e3),
            R(H, J, 22e3),
            C(J, GROUND, 0.015e-6),
            R(J, MIX, 100e3),
            R(O2, MIX, 100e3),
        ],
        &[MIX, O],
    )
}

/// C96 into IC16; R266, C97 and MT/MC LEVEL (VR12, 100k, at full) with C95 back. Read at IC16.
fn tom_output() -> Linear {
    use linear::Element::{Capacitor as C, OpAmp, Resistor as R, Source};
    let (mix, sum, out, level) = (0, 1, 2, 3);
    Linear::new(
        &[
            Source(mix),
            C(mix, sum, 0.039e-6),
            OpAmp {
                plus: GROUND,
                minus: sum,
                out,
            },
            R(sum, out, 470e3),
            C(sum, out, 1e-9),
            R(sum, level, 100e3),
            C(level, out, 33e-6),
        ],
        &[out],
    )
}

/// The mid tom (main board, p. 9) at IC16's output, in volts.
struct Tom {
    network: Dk<6>,
    output: Linear,
    pink: Section,
    accent: f64,
    dt: f64,
    step: u32,
}

impl Tom {
    fn new() -> Self {
        Self::with_germanium(GERMANIUM_IS)
    }

    fn with_germanium(saturation: f64) -> Self {
        Self {
            network: tom_network(saturation),
            output: tom_output(),
            pink: Section::new(PINK, 1.0),
            accent: 0.0,
            dt: 0.0,
            step: 0,
        }
    }

    /// The mix and the bridged T's output one step on.
    fn step(&mut self, noise: f64) -> [f64; 2] {
        let closed = f64::from(self.step) * self.dt < TRIGGER_S;
        let pink = self.pink.tick(TOM_NOISE_V * 3.0_f64.sqrt() * noise);
        let mut volts = [0.0; 2];
        self.network.tick(
            &[SUPPLY_V, self.accent, pink],
            usize::from(closed),
            &mut volts,
        );
        self.step = self.step.saturating_add(1);
        volts
    }
}

impl Voice for Tom {
    fn start(&mut self, accent: f64, dt: f64) {
        self.dt = dt * TOM_TUNE;
        self.network.start(self.dt);
        self.output.start(self.dt);
        self.pink = Section::new(PINK, self.dt);
        self.accent = accent;
        self.step = 0;
    }

    fn tick(&mut self, noise: f64) -> f64 {
        let [mix, _] = self.step(noise);
        let mut y = [0.0];
        self.output.tick(&[mix], &mut y);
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
    use cleo_dsp::Noise;
    use cleo_dsp::test_util::{LEFT_SEED, RATES, period_frequency, silent_from};
    use cleo_module::EventKind;
    use std::f64::consts::TAU;

    /// shortcut: the lines past the Tom are silent until their voices are written; the tests
    /// over every line take these.
    const VOICED: usize = 3;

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

    /// The frequency in 20–500 Hz of the highest gain of the network of `parts` from its first
    /// input to its first output, `out`.
    fn peak(parts: &[linear::Element], out: Terminal) -> f64 {
        let mut t = Linear::new(parts, &[out]);
        t.start(1e-6);
        let gain = |hz: f64| t.gains(0, 0, hz)[1];
        // Golden-section search, the gain having one peak there.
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

    /// The frequency of the highest gain of the bridged T with its feedback buffer and the
    /// retriggering pulse's load, its centre leg `r_ground` to ground, from its non-inverting
    /// input to its output.
    fn bridged_t_peak(r_ground: f64) -> f64 {
        use linear::Element::{Capacitor as C, OpAmp, Resistor as R, Source};
        let (plus, comm, minus, out, fb, m, x, rp) = (0, 1, 2, 3, 4, 5, 6, 7);
        peak(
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
            out,
        )
    }

    /// The Bass at `fs`'s circuit rate with this `tune` and C38, hit at level 1, so the ring
    /// stays too small for Q43's collector junction to conduct: its output's frequency over
    /// `from` to `to` seconds.
    fn bass_frequency(fs: f64, tune: f64, c38: f64, from: f64, to: f64) -> f64 {
        let rate = circuit_rate(fs);
        let mut bass = Bass::with_parts(tune, c38);
        bass.start(ACCENTS[0], 1.0 / rate);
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

    /// The free ring of a bridged T in an op amp's feedback, its poles' damped frequency: `c_in`
    /// from the inverting input and `c_out` from the output to the centre, `r_ground` from the
    /// centre to ground, `r_across` from the inverting input to the output.
    fn bridged_t_ring(c_in: f64, c_out: f64, r_ground: f64, r_across: f64) -> f64 {
        let square = c_in * c_out * r_ground * r_across;
        let q = square.sqrt() / ((c_in + c_out) * r_ground);
        (1.0 - 1.0 / (4.0 * q * q)).sqrt() / (TAU * square.sqrt())
    }

    /// The frequency of `tick`'s values over `from` to `to` seconds at `fs`'s circuit rate, by
    /// their rising zero crossings, which a decaying ring spaces evenly.
    fn ring(fs: f64, from: f64, to: f64, mut tick: impl FnMut() -> f64) -> f64 {
        let rate = circuit_rate(fs);
        let y: Vec<f64> = (0..(to * rate) as usize)
            .map(|_| tick())
            .skip((from * rate) as usize)
            .collect();
        let crossings: Vec<f64> = y
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| (pair[0] < 0.0) && (pair[1] >= 0.0))
            .map(|(i, pair)| i as f64 + pair[0] / (pair[0] - pair[1]))
            .collect();
        let (first, last) = (crossings[0], crossings[crossings.len() - 1]);
        (crossings.len() - 1) as f64 * rate / (last - first)
    }

    fn assert_cents(heard: f64, stated: f64, what: &str) {
        let cents = 1200.0 * (heard / stated).log2();
        assert!(cents.abs() < 1.0, "{what}: {cents} cents from {stated} Hz");
    }

    /// Each tone at the notes' changed values, unscaled (`tune` 1), without noise.
    #[test]
    fn the_snares_tones_ring_at_their_bridged_ts_poles() {
        let tones = [
            (
                0,
                bridged_t_ring(0.056e-6, 0.027e-6, 680.0, 820e3),
                0.005,
                0.1,
            ),
            (
                1,
                bridged_t_ring(0.0068e-6, 0.015e-6, 2.2e3, 1e6),
                0.003,
                0.05,
            ),
        ];
        for fs in RATES {
            for (output, stated, from, to) in tones {
                let mut network = snare_network();
                network.start(1.0 / circuit_rate(fs));
                let mut step = 0;
                let heard = ring(fs, from, to, || {
                    let closed = f64::from(step) / circuit_rate(fs) < TRIGGER_S;
                    step += 1;
                    let mut tones = [0.0; 3];
                    network.tick(
                        &[SUPPLY_V, SNARE_ACCENTS[0], 0.0],
                        usize::from(closed),
                        &mut tones,
                    );
                    tones[output]
                });
                assert_cents(heard, stated, &format!("tone {output} at {fs} Hz"));
            }
        }
    }

    /// The bridged T with the diodes open and the feedback, unscaled (`tune` 1), without noise.
    #[test]
    fn the_toms_ring_rests_at_its_bridged_ts_peak() {
        use linear::Element::{Capacitor as C, OpAmp, Resistor as R, Source};
        let (plus, minus, centre, out, wiper, inverted, n2) = (0, 1, 2, 3, 4, 5, 6);
        let stated = peak(
            &[
                Source(plus),
                C(minus, centre, 0.027e-6 + 0.0082e-6),
                C(centre, out, 0.012e-6 + 0.027e-6),
                R(minus, out, 820e3),
                OpAmp { plus, minus, out },
                R(centre, wiper, 1e3),
                R(wiper, GROUND, TOM_TUNING * 500.0),
                R(centre, inverted, 820e3),
                R(out, n2, 33e3),
                R(n2, inverted, 33e3),
                OpAmp {
                    plus: GROUND,
                    minus: n2,
                    out: inverted,
                },
            ],
            out,
        );
        for fs in RATES {
            let mut tom = Tom::with_germanium(1e-30);
            tom.start(ACCENTS[0], 1.0 / circuit_rate(fs) / TOM_TUNE);
            let heard = ring(fs, 0.05, 0.5, || tom.step(0.0)[1]);
            assert_cents(heard, stated, &format!("at {fs} Hz"));
        }
    }

    /// The softer the hit, the less the diodes bend the pitch.
    #[test]
    fn the_toms_pitch_at_12_ms_rises_with_the_level() {
        for fs in RATES {
            let pitches: Vec<f64> = ACCENTS
                .into_iter()
                .map(|accent| {
                    let mut tom = Tom::new();
                    tom.start(accent, 1.0 / circuit_rate(fs));
                    ring(fs, 0.002, 0.022, || tom.step(0.0)[1])
                })
                .collect();
            assert!(
                pitches.windows(2).all(|pair| pair[0] < pair[1]),
                "at {fs} Hz: {pitches:?}"
            );
        }
    }

    #[test]
    fn the_noise_is_as_stated() {
        let (b, a) = PINK;
        assert_eq!(b, [0.0, 0.0, 1.0]);
        let corner = 1.0 / (TAU * a[0].sqrt());
        let q = a[0].sqrt() / a[1];
        assert!((corner / 273.0 - 1.0).abs() < 0.01, "{corner} Hz");
        assert!((q / 0.74 - 1.0).abs() < 0.01, "Q {q}");
        let len = 1 << 20;
        let mut noise = Noise::new(LEFT_SEED);
        let square: f64 = (0..len)
            .map(|_| f64::from(noise.next().unwrap()).powi(2))
            .sum();
        let rms = 3.0_f64.sqrt() * (square / f64::from(len)).sqrt();
        assert!((rms - 1.0).abs() < 0.01, "W.N. at {rms} of its RMS");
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

    /// Heard as the machine plays them, the snare's noise included.
    #[test]
    fn level_4_is_over_level_1_as_stated() {
        for (line, stated) in [(0, 8.5), (1, 9.1), (2, 14.5)] {
            for fs in RATES {
                let heard = |level| {
                    let y = render(
                        fs,
                        &[line],
                        level,
                        PITCH.default,
                        DECAY.max,
                        (0.4 * fs) as usize,
                    );
                    loudness(&y.iter().map(|&x| f64::from(x)).collect::<Vec<_>>(), fs)
                };
                let db = 20.0 * (heard(4) / heard(1)).log10();
                assert!((db - stated).abs() < 0.1, "line {line}: {db} dB at {fs} Hz");
            }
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
