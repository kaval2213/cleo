//! Scintilla: a drum machine of ten circuit lines, each a model of an analog drum machine's voice
//! from its service notes' main and voicing boards (Roland, TR-808 service notes, 1981): diodes
//! by Shockley's law and transistors by Ebers–Moll, each network that no op amp or follower
//! decouples condensed by the DK method and solved by Newton's method over its junctions per
//! step, capacitors by implicit Euler, the linear stages after it by the trapezoidal rule.

use crate::circuit::{CircuitLine, CircuitMachine, Voice};
use crate::drum_line::{Choke, Hits, Kit, line_names, line_param_ids, line_params};
use crate::metal::{
    BETA_R, Cymbal, CymbalSettings, Hat, HatSettings, METAL_ACCENTS, Oscillators, PERIODS,
};
use crate::rabicano::{
    Analog, BETA_F, BridgedT, DIODE_IS, DIODE_N, Section, VT, rc_highpass, sallen_key_lowpass,
};
use crate::{Line, LineState, PATTERNS, Pattern, State};
use cleo_dsp::dk::{Dk, Element};
use cleo_dsp::linear::{self, Linear};
use cleo_dsp::math::{exp, tanh};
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
        "clap" => CircuitLine {
            level_gains_db: CLAP_LEVEL_GAINS_DB,
            ..line(|| Box::new(Clap::new()), ACCENTS, -14.8)
        },
        "rim" => line(|| Box::new(Rim::new(Sw11::RimShot)), RIM_ACCENTS, -7.3),
        "claves" => line(|| Box::new(Rim::new(Sw11::Claves)), ACCENTS, -3.1),
        "cowbell" => line(|| Box::new(Cowbell::new()), METAL_ACCENTS, -2.7),
        "closed-hat" => line(|| Box::new(Hat::new(&CLOSED_HAT)), METAL_ACCENTS, 0.1),
        "open-hat" => line(|| Box::new(Hat::new(&OPEN_HAT)), METAL_ACCENTS, -8.0),
        "ride" => line(|| Box::new(Cymbal::new(&RIDE)), METAL_ACCENTS, -9.3),
        _ => unreachable!("{id} is not a Scintilla line"),
    }
}

fn lines() -> Vec<CircuitLine> {
    LINES.iter().map(|line| circuit_line(line.id)).collect()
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

/// Fitted to the recording: the circuit's time scale, how long IC23 repeats the strikes (C140's
/// window), TM3's wiper (C.P. OFFSET), W.N.'s RMS volts, C144 (the strikes' period).
const CLAP_TUNE: f64 = 0.938;
const CLAP_WINDOW_S: f64 = 33.75e-3;
const CLAP_OFFSET_V: f64 = -9.7;
const CLAP_NOISE_V: f64 = 1.578;
const CLAP_C144: f64 = 0.341e-6;
/// On top of the accent, which the circuit hears by 4 dB only, so level 1 is 7 dB under level 4.
const CLAP_LEVEL_GAINS_DB: [f64; 4] = [-3.2, -2.6, -1.4, 0.0];
/// W.N. through R332 27k with C127 1.8n across it into IC21's multiple-feedback band pass (R333
/// 10k to ground, C128, C129 4.7n, R334 100k): 1253 Hz, Q 1.55, and through C127 a shelf above.
const CLAP_BAND: Analog = {
    let (g_in, g_ground, g_feedback, c127, c) =
        (1.0 / 27e3, 1.0 / 10e3, 1.0 / 100e3, 1.8e-9, 4.7e-9);
    (
        [-c127 * c, -g_in * c, 0.0],
        [
            c * c,
            g_feedback * (2.0 * c + c127),
            g_feedback * (g_in + g_ground),
        ],
    )
};
/// To the BA662's pin 2: C136 0.022µ, R372 39k, R382 1k to ground.
const CLAP_OTA_INPUT: Analog = rc_highpass(40e3 * 0.022e-6);
/// IC23's pin 4 while pin 1 sinks: R354 5.6k, R355 2.7k from −15 V.
const CLAP_PIN_4_V: f64 = -15.0 * 5.6 / (5.6 + 2.7);
/// Q70's base, emitter, C138 and C139 at rest: R369 330 and R200 1k from −15 V, no base current.
const CLAP_TAIL_REST_V: f64 = -15.0 * 330.0 / 1330.0;

// The tail's nodes.
const TAIL_Y: Terminal = 0;
const TAIL_B70: Terminal = 1;
const TAIL_E69: Terminal = 2;
const TAIL_C139: Terminal = 3;
const TAIL_C138: Terminal = 4;
const TAIL_C70: Terminal = 5;
const TAIL_E70: Terminal = 6;
const TAIL_X: Terminal = 7;
const TAIL_BAND: Terminal = 8;
const TAIL_SOURCE: Terminal = 9;
const TAIL_NEGATIVE: Terminal = 10;
const TAIL_SUPPLY: Terminal = 11;

/// Q70, the tail's VCA, with its envelope: the band through R342 15k (R346 680 to ground) and
/// C137 0.033µ to its base; D69 charges C139 0.018µ from Q69's emitter during the trigger, R348
/// 1M into C138 0.047µ, R349 1M into the base; R369 330 and R200 1k to −15 V at the emitter,
/// R363 10k and C146 0.018µ at the collector, C152 4.7n and R376 47k into IC19's virtual ground.
/// Read at the collector. Inputs: the band, the trigger less Q69's base, −15 V, the supply.
fn clap_tail() -> Dk<3> {
    use Element::{Capacitor as C, Resistor as R};
    Dk::new(
        &[
            Element::Source(TAIL_BAND),
            Element::Source(TAIL_SOURCE),
            Element::Source(TAIL_NEGATIVE),
            Element::Source(TAIL_SUPPLY),
            R(TAIL_BAND, TAIL_Y, 15e3),
            R(TAIL_Y, GROUND, 680.0),
            C(TAIL_Y, TAIL_B70, 0.033e-6),
            Element::Switch {
                a: TAIL_SOURCE,
                b: TAIL_E69,
                closed: 10.0,
                open: 1e9,
            },
            diode(TAIL_E69, TAIL_C139),
            C(TAIL_C139, GROUND, 0.018e-6),
            R(TAIL_C139, TAIL_C138, 1e6),
            C(TAIL_C138, GROUND, 0.047e-6),
            R(TAIL_C138, TAIL_B70, 1e6),
            npn(TAIL_B70, TAIL_C70, TAIL_E70, BETA_R),
            R(TAIL_E70, GROUND, 330.0),
            R(TAIL_E70, TAIL_NEGATIVE, 1e3),
            R(TAIL_SUPPLY, TAIL_C70, 10e3),
            C(TAIL_C70, GROUND, 0.018e-6),
            C(TAIL_C70, TAIL_X, 4.7e-9),
            R(TAIL_X, GROUND, 47e3),
        ],
        &[TAIL_C70],
    )
}

/// The BA662's buffer through C150 1n, R378 100k and Q70's collector less its supply through
/// C152 4.7n, R376 47k into IC19; R375 470k, C149 220p and CP/MA LEVEL (VR17, 100k, at full) with
/// C145 33µ back. Read at IC19.
fn clap_output() -> Linear {
    use linear::Element::{Capacitor as C, OpAmp, Resistor as R, Source};
    let (ota, tail, p, x, sum, out, level) = (0, 1, 2, 3, 4, 5, 6);
    Linear::new(
        &[
            Source(ota),
            Source(tail),
            C(ota, p, 1e-9),
            R(p, sum, 100e3),
            C(tail, x, 4.7e-9),
            R(x, sum, 47e3),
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

/// The hand clap (main board, p. 9; its description p. 6 with Fig. 13), with the notes' portion
/// changed (R200 1k from Q70's emitter to −15 V), at IC19's output in volts: the band and the
/// strikes' input as linear sections, IC23 with C141, C142, C144 and Q73 a step at a time with
/// the comparators ideal, the PNP pair and the BA662 by their equations, the tail one network.
struct Clap {
    band: Section,
    ota_input: Section,
    tail: Dk<3>,
    output: Linear,
    accent: f64,
    dt: f64,
    step: u32,
    /// C144, the strikes' sawtooth.
    c144: f64,
    /// C142's charge from pin 2 to pin 5.
    c142: f64,
    /// Q73's base side of C141.
    c141: f64,
    /// IC23's pin 2 and pin 1 at the last step.
    pin_2: f64,
    pin_1: f64,
}

impl Clap {
    fn new() -> Self {
        Self {
            band: Section::new(CLAP_BAND, 1.0),
            ota_input: Section::new(CLAP_OTA_INPUT, 1.0),
            tail: clap_tail(),
            output: clap_output(),
            accent: 0.0,
            dt: 0.0,
            step: 0,
            c144: 0.0,
            c142: 0.0,
            c141: 0.0,
            pin_2: 0.0,
            pin_1: 0.0,
        }
    }
}

impl Voice for Clap {
    fn start(&mut self, accent: f64, dt: f64) {
        let dt = dt * CLAP_TUNE;
        self.band = Section::new(CLAP_BAND, dt);
        self.ota_input = Section::new(CLAP_OTA_INPUT, dt);
        let rest = CLAP_TAIL_REST_V;
        self.tail.start_at(
            dt,
            &[
                (TAIL_B70, rest),
                (TAIL_E70, rest),
                (TAIL_C138, rest),
                (TAIL_C139, rest),
                (TAIL_C70, SUPPLY_V),
            ],
        );
        self.output.start(dt);
        self.accent = accent;
        self.dt = dt;
        self.step = 0;
        // At rest C142 holds pin 5 at C144 over pin 2, which sinks; C141's far side sits at
        // Q73's base.
        (self.c144, self.c142, self.c141, self.pin_2, self.pin_1) = (0.0, 15.0, -14.4, -15.0, 0.0);
    }

    fn tick(&mut self, noise: f64) -> f64 {
        let dt = self.dt;
        let time = f64::from(self.step) * dt;
        let band = self.band.tick(CLAP_NOISE_V * 3.0_f64.sqrt() * noise);
        let ota_in = self.ota_input.tick(band) / 40.0;
        // IC23's pin 1 sinks, and pin 13 is open, while C140 rises through R350 1M: the window.
        let window = time < CLAP_WINDOW_S;
        let pin_1 = if window { -15.0 } else { 0.0 };
        // C141 1n from pin 1, D70 holding its far side above −15.6 V, R357 68k into Q73's base.
        if self.step > 0 {
            let a = dt / (68e3 * 1e-9);
            self.c141 = ((self.c141 + pin_1 - self.pin_1 - a * 14.4) / (1.0 + a)).max(-15.6);
        }
        self.pin_1 = pin_1;
        // Pin 2 is open (R359 10k up, R358 68k into the base: −1.85 V) while pin 5 is above pin
        // 4; C142 220p from pin 2 to pin 5, R356 1M from C144: the narrow pulses.
        let pin_4 = if window { CLAP_PIN_4_V } else { 0.0 };
        self.pin_2 = if self.pin_2 + self.c142 > pin_4 {
            -1.85
        } else {
            -15.0
        };
        let a = dt / (1e6 * 220e-12);
        self.c142 = (self.c142 + a * (self.c144 - self.pin_2)) / (1.0 + a);
        // Q73 pulls C144 to −15 V through R367 330, as far as its base current allows; D71 and
        // R365 82k from pin 13 while it is open, and R367, R368 470k, R371 15k, discharge it.
        let base = ((self.pin_2 + 14.4).max(0.0) + (self.c141 + 14.4).max(0.0)) / 68e3;
        let q73 = (BETA_F * base).min((self.c144 + 14.9).max(0.0) / 330.0);
        let d71 = if window {
            (-0.6 - self.c144).max(0.0) / 82e3
        } else {
            0.0
        };
        self.c144 += dt / CLAP_C144 * (d71 - self.c144 / 485e3 - q73);
        // Q72 takes C144 through R368, R371 against Q71's base: TM3 through R370 47k and C143 1µ
        // (charged by D68 from the trigger, out through R362 330k) over R364 2.2k; R366 15k from
        // +15 V feeds the pair, whose collector current drives the BA662's output current into
        // R383 82k.
        let c143 = (self.accent - 1.2)
            * if time < TRIGGER_S {
                time / TRIGGER_S
            } else {
                exp(-(time - TRIGGER_S) / (1e-6 * 332e3))
            };
        let q71 = (CLAP_OFFSET_V / 47e3 + c143 / 330e3) / (1.0 / 47e3 + 1.0 / 330e3 + 1.0 / 2.2e3);
        let q72 = (self.c144 - 330.0 * q73) * 15.0 / 485.0;
        let tail_current = (14.4 - q72.max(q71)) / 15e3;
        let control = tail_current / (1.0 + exp(((q72 - q71) / VT).min(80.0)));
        let ota = -82e3 * control * tanh(ota_in / (2.0 * VT));
        let closed = time < TRIGGER_S;
        let mut collector = [0.0];
        self.tail.tick(
            &[band, self.accent - 0.6, -SUPPLY_V, SUPPLY_V],
            usize::from(closed),
            &mut collector,
        );
        let mut y = [0.0];
        self.output.tick(&[ota, collector[0] - SUPPLY_V], &mut y);
        self.step = self.step.saturating_add(1);
        y[0]
    }
}

/// Fitted to the recordings: Q74's pinch-off voltage (how long IC19 passes a hit, from the
/// claves' end), R313 (the claves' decay; the printed 390k oscillates) and R324 (unprinted: the
/// rim shot's level and low cut); per line the circuit's time scale.
const RIM_PINCH_V: f64 = -1.645;
const RIM_R313: f64 = 544e3;
const RIM_R324: f64 = 84e3;
const RIM_SHOT_TUNE: f64 = 0.9705;
const CLAVES_TUNE: f64 = 0.9725;
/// The rim shot's common trigger per level 1–4: the fit to full accent.
const RIM_ACCENTS: [f64; 4] = [4.25, 7.5, 10.75, 14.0];
/// At rest R321 2.2M saturates Q62, which passes no collector current, and R323 22k draws
/// 0.65 mA through Q63: Q62's base `V_T ln(I_B / (I_S (1 / β_F + 1 / (1 + β_R))))` and Q63's
/// emitter `−V_T ln(I_E / I_S)`, which C120, C121 and C122 hold.
const RIM_B62_REST_V: f64 = 0.586_052_053_424_289_8;
const RIM_E63_REST_V: f64 = -0.643_712_567_443_123_6;
/// Q74's 2SK30A-Y (`I_DSS` 1.2–3 mA).
const Q74_IDSS: f64 = 2e-3;

/// Q74's channel near 0 V drain to source, `V_p² / (2 I_DSS (V_gs − V_p))`, open below the
/// pinch-off.
fn q74_ohms(gate: f64) -> f64 {
    if gate > RIM_PINCH_V {
        RIM_PINCH_V * RIM_PINCH_V / (2.0 * Q74_IDSS * (gate - RIM_PINCH_V))
    } else {
        1e9
    }
}

// The trigger's nodes.
const RT_P: Terminal = 0;
const RT_H: Terminal = 1;
const RT_I: Terminal = 2;
const RT_P21: Terminal = 3;
const RT_J: Terminal = 4;
const RT_K: Terminal = 5;
const RT_P20: Terminal = 6;
const RT_B61: Terminal = 7;
const RT_GATE: Terminal = 8;
const RT_ACCENT: Terminal = 9;
const RT_NEGATIVE: Terminal = 10;

/// Q59 and Q60 pass the common trigger to P (R300 22k to ground); C111 0.01µ (R307 100k), D62
/// and R301 47k into IC21's non-inverting input (R302 10k); C114 1n (R306 22k), D64 and R310
/// 33k into `IC20a`'s (R311 10k); C112 0.022µ into Q61's base (R304 47k to −15 V), which pulls
/// C113 0.047µ (R305 1M, R327 470k) to −15 V: Q74's gate. Read at P, both non-inverting inputs
/// and the gate. Inputs: the common trigger, −15 V.
fn rim_trigger() -> Dk<4> {
    use Element::{Capacitor as C, Resistor as R};
    Dk::new(
        &[
            Element::Source(RT_ACCENT),
            Element::Source(RT_NEGATIVE),
            Element::Switch {
                a: RT_ACCENT,
                b: RT_P,
                closed: 10.0,
                open: 1e9,
            },
            R(RT_P, GROUND, 22e3),
            C(RT_P, RT_H, 0.01e-6),
            R(RT_H, GROUND, 100e3),
            diode(RT_H, RT_I),
            R(RT_I, RT_P21, 47e3),
            R(RT_P21, GROUND, 10e3),
            C(RT_P, RT_J, 0.001e-6),
            R(RT_J, GROUND, 22e3),
            diode(RT_J, RT_K),
            R(RT_K, RT_P20, 33e3),
            R(RT_P20, GROUND, 10e3),
            C(RT_P, RT_B61, 0.022e-6),
            R(RT_B61, RT_NEGATIVE, 47e3),
            npn(RT_B61, RT_GATE, RT_NEGATIVE, BETA_R),
            C(RT_GATE, GROUND, 0.047e-6),
            R(RT_GATE, GROUND, 1e6),
            R(RT_GATE, GROUND, 470e3),
        ],
        &[RT_P, RT_P21, RT_P20, RT_GATE],
    )
}

// The rim shot's nodes.
const RS_A: Terminal = 0;
const RS_E: Terminal = 1;
const RS_F: Terminal = 2;
const RS_Q: Terminal = 3;
const RS_S: Terminal = 4;
const RS_B62: Terminal = 5;
const RS_R: Terminal = 6;
const RS_B63: Terminal = 7;
const RS_E63: Terminal = 8;
const RS_U: Terminal = 9;
const RS_W: Terminal = 10;
const RS_IC20B: Terminal = 11;
const RS_P: Terminal = 12;
const RS_IC21: Terminal = 13;
const RS_SUPPLY: Terminal = 14;
const RS_NEGATIVE: Terminal = 15;

/// At RS: the envelope (D61, R107 1k, C24 0.47µ charged from P during the trigger, R108 10k,
/// D63) into Q62's collector; `IC20b`'s output through R320 22k and IC21's through R318 220k into
/// R317 10k and through C120 10µ to Q62's base (R321 2.2M from +15 V); the Sallen–Key high pass
/// (C121, C122 4.7n, R322 10k, R325 330k) on Q62's collector into Q63, a follower with R323 22k
/// to −15 V; R324, C125 0.01µ and R326 10k into IC19's virtual ground. Read at R326. Inputs:
/// `IC20b`, P, IC21, +15 V, −15 V.
fn rim_shot_network() -> Dk<6> {
    use Element::{Capacitor as C, Resistor as R};
    Dk::new(
        &[
            Element::Source(RS_IC20B),
            Element::Source(RS_P),
            Element::Source(RS_IC21),
            Element::Source(RS_SUPPLY),
            Element::Source(RS_NEGATIVE),
            diode(RS_P, RS_A),
            R(RS_A, RS_E, 1e3),
            C(RS_E, GROUND, 0.47e-6),
            R(RS_E, RS_F, 10e3),
            diode(RS_F, RS_Q),
            R(RS_IC21, RS_S, 220e3),
            R(RS_IC20B, RS_S, 22e3),
            R(RS_S, GROUND, 10e3),
            C(RS_S, RS_B62, 10e-6),
            R(RS_SUPPLY, RS_B62, 2.2e6),
            npn(RS_B62, RS_Q, GROUND, BETA_R),
            C(RS_Q, RS_R, 4.7e-9),
            R(RS_R, RS_E63, 10e3),
            C(RS_R, RS_B63, 4.7e-9),
            R(RS_B63, GROUND, 330e3),
            npn(RS_B63, RS_SUPPLY, RS_E63, BETA_R),
            R(RS_E63, RS_NEGATIVE, 22e3),
            R(RS_E63, RS_U, RIM_R324),
            C(RS_U, RS_W, 0.01e-6),
            R(RS_W, GROUND, 10e3),
        ],
        &[RS_W],
    )
}

/// SW11's two positions.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sw11 {
    RimShot,
    Claves,
}

/// IC21: C116, C115 0.0047µ, R315 5.6k, R316 1M.
fn ic21(dt: f64) -> BridgedT {
    BridgedT::new([0.0047e-6; 2], 5.6e3, 1e6, f64::INFINITY, dt)
}

/// `IC20a`: C119, C117 0.0022µ, R312 1k, R308 820k; at RS C118 0.0022µ beside C117, at CL R313
/// from `IC20b`, which inverts `IC20a` (R314, R309 33k).
fn ic20(at: Sw11, dt: f64) -> BridgedT {
    match at {
        Sw11::RimShot => BridgedT::new([0.0044e-6, 0.0022e-6], 1e3, 820e3, f64::INFINITY, dt),
        Sw11::Claves => BridgedT::new([0.0022e-6; 2], 1e3, 820e3, RIM_R313, dt),
    }
}

/// The rim shot or claves (main board, p. 9, SW11 at RS or CL; their description p. 6), at
/// IC19's output in volts: the trigger, the pulses and Q61 one network; the bridged T's by
/// the trapezoidal rule with their rails; at RS Q62 with its envelope, the high pass and Q63 one
/// network, at CL `IC20b` through R319 220k; IC19 with Q74's channel across RS/CL LEVEL a step at a
/// time, its inverting input a virtual ground that decouples it.
struct Rim {
    at: Sw11,
    trigger: Dk<4>,
    ic21: BridgedT,
    ic20: BridgedT,
    shot: Dk<6>,
    accent: f64,
    dt: f64,
    step: u32,
    /// C125 at CL.
    c125: f64,
    /// IC19's output, which C153 holds, and C126's far side.
    out: f64,
    level: f64,
}

impl Rim {
    fn new(at: Sw11) -> Self {
        Self {
            at,
            trigger: rim_trigger(),
            ic21: ic21(1.0),
            ic20: ic20(at, 1.0),
            shot: rim_shot_network(),
            accent: 0.0,
            dt: 0.0,
            step: 0,
            c125: 0.0,
            out: 0.0,
            level: 0.0,
        }
    }
}

impl Voice for Rim {
    fn start(&mut self, accent: f64, dt: f64) {
        let dt = dt
            * match self.at {
                Sw11::RimShot => RIM_SHOT_TUNE,
                Sw11::Claves => CLAVES_TUNE,
            };
        self.trigger.start_at(dt, &[(RT_B61, -SUPPLY_V)]);
        self.ic21 = ic21(dt);
        self.ic20 = ic20(self.at, dt);
        self.shot.start_at(
            dt,
            &[
                (RS_B62, RIM_B62_REST_V),
                (RS_E63, RIM_E63_REST_V),
                (RS_R, RIM_E63_REST_V),
            ],
        );
        self.accent = accent;
        self.dt = dt;
        self.step = 0;
        (self.c125, self.out, self.level) = (0.0, 0.0, 0.0);
    }

    fn tick(&mut self, _noise: f64) -> f64 {
        let dt = self.dt;
        let closed = f64::from(self.step) * dt < TRIGGER_S;
        self.step = self.step.saturating_add(1);
        let mut nodes = [0.0; 4];
        self.trigger
            .tick(&[self.accent, -SUPPLY_V], usize::from(closed), &mut nodes);
        let [p, p21, p20, gate] = nodes;
        let ic20b = -self.ic20.step(p20);
        let into_ic19 = match self.at {
            Sw11::RimShot => {
                let ic21 = self.ic21.step(p21);
                let mut r326 = [0.0];
                self.shot
                    .tick(&[ic20b, p, ic21, SUPPLY_V, -SUPPLY_V], 0, &mut r326);
                r326[0] / 10e3
            }
            Sw11::Claves => {
                // R319, C125 and R326 in series.
                let a = dt / (230e3 * 0.01e-6);
                self.c125 = (self.c125 + a * ic20b) / (1.0 + a);
                (ic20b - self.c125) / 230e3
            }
        };
        // IC19: R330 470k and C153 22p from the output, C126 33µ to RS/CL LEVEL (VR16, 100k, at
        // full) with Q74 across it back to the output.
        let (c153, c126) = (22e-12 / dt, 33e-6 / dt);
        let level = 1.0 / 100e3 + 1.0 / q74_ohms(gate);
        let series = level * c126 / (level + c126);
        self.out =
            (c153 * self.out + series * self.level - into_ic19) / (1.0 / 470e3 + c153 + series);
        self.level = (c126 * self.level + level * self.out) / (c126 + level);
        self.out
    }
}

/// The metal oscillators with TM2 and TM1 trimmed to the recording's cowbell, 846.6 and
/// 570.5 Hz: the cowbell's, the hats' and the ride's.
pub(crate) const METAL_PERIODS: [f64; 6] = [
    PERIODS[0],
    PERIODS[1],
    PERIODS[2],
    PERIODS[3],
    1.0 / 846.6,
    1.0 / 570.5,
];

/// Fitted to the recording at the circuit's own time scale: the hats' level knobs (VR8, VR7) and
/// the open hat's Decay (VR3); the ride's Decay (VR2) at its shortest, its Tone (VR4) and Level
/// (VR6).
pub(crate) static CLOSED_HAT: HatSettings = HatSettings {
    tune: 1.0,
    level: 100e3,
    open: None,
    periods: METAL_PERIODS,
};
pub(crate) static OPEN_HAT: HatSettings = HatSettings {
    tune: 1.0,
    level: 100e3,
    open: Some(1.3e6),
    periods: METAL_PERIODS,
};
pub(crate) static RIDE: CymbalSettings = CymbalSettings {
    tune: 1.0,
    decay: 0.0,
    tone: 0.925,
    level: 100e3,
    periods: METAL_PERIODS,
};
/// At rest R30 (R32) 470k saturates Q15 (Q14), which passes no collector current: its base
/// `V_T ln(I_B / (I_S (1 / β_F + 1 / (1 + β_R))))` at `I_B` from 0.6 V under the supply; C32
/// (C33) holds R62 (R64) 33k and R63 (R65) 2.2k's divider of the square's top less R30's current
/// through them in parallel, where the base conducts only on the square's top.
const COWBELL_BASE_REST_V: f64 = 0.625_924_096_924_750_9;
const COWBELL_DIVIDER_REST_V: f64 = 0.249_422_273_297_675_1;
/// A collector that only junctions meet leaks to ground, so the condensing solve sees it; 1 TΩ
/// moves the voice by 1e-7 of its peak, and a larger one by the solve's rounding.
const COLLECTOR_LEAK_OHMS: f64 = 1e12;

// The cowbell's nodes.
const CB_Q5: Terminal = 0;
const CB_D2: Terminal = 1;
const CB_ENV: Terminal = 2;
const CB_C34: Terminal = 3;
const CB_D15: Terminal = 4;
const CB_B15: Terminal = 5;
const CB_K15: Terminal = 6;
const CB_E15: Terminal = 7;
const CB_N15: Terminal = 8;
const CB_I15: Terminal = 9;
const CB_D14: Terminal = 10;
const CB_B14: Terminal = 11;
const CB_K14: Terminal = 12;
const CB_E14: Terminal = 13;
const CB_N14: Terminal = 14;
const CB_I14: Terminal = 15;
const CB_X: Terminal = 16;
const CB_M: Terminal = 17;
const CB_O: Terminal = 18;
const CB_A: Terminal = 19;
const CB_W: Terminal = 20;
const CB_OUT: Terminal = 21;
const CB_ACCENT: Terminal = 22;
const CB_SUPPLY: Terminal = 23;
const CB_TM1: Terminal = 24;
const CB_TM2: Terminal = 25;

/// Q5 passes IC2's common trigger through R122 1k and D2 into C9 0.47µ; R82 33k into C34 1µ, the
/// attack's fast fall. Each oscillator through R62 (R64) 33k, R63 (R65) 2.2k to ground and C32
/// (C33) 10µ to Q15's (Q14's) base, R30 (R32) 470k from +15 V, R31 (R33) 100 at the emitter; R28
/// (R29) 100k from C9 pulled down through D3 (D4) by the collector, and through R26 (R27) 10k and
/// C30 (C31) 2.2n into IC2's multiple-feedback band pass (R24 2.2k to ground, C28 0.01µ, C29 3.3n,
/// R25 470k); C75 1µ, R116 8.2k, CB LEVEL (VR5, 5k, at full), C76 0.022µ and R117 22k into IC6, a
/// follower. Read at C9, C34 and IC6's input. Inputs: the common trigger, +15 V, TM1's and TM2's
/// oscillators.
fn cowbell_network() -> Dk<7> {
    use Element::{Capacitor as C, OpAmp, Resistor as R};
    let vca = |osc, d, b, k, e, n, i| {
        [
            R(osc, d, 33e3),
            R(d, GROUND, 2.2e3),
            C(d, b, 10e-6),
            R(CB_SUPPLY, b, 470e3),
            npn(b, k, e, BETA_R),
            R(k, GROUND, COLLECTOR_LEAK_OHMS),
            R(e, GROUND, 100.0),
            R(CB_ENV, n, 100e3),
            diode(n, k),
            R(n, i, 10e3),
            C(i, CB_X, 2.2e-9),
        ]
    };
    let front = [
        Element::Source(CB_ACCENT),
        Element::Source(CB_SUPPLY),
        Element::Source(CB_TM1),
        Element::Source(CB_TM2),
        Element::Switch {
            a: CB_ACCENT,
            b: CB_Q5,
            closed: 10.0,
            open: 1e9,
        },
        R(CB_Q5, CB_D2, 1e3),
        diode(CB_D2, CB_ENV),
        C(CB_ENV, GROUND, 0.47e-6),
        R(CB_ENV, CB_C34, 33e3),
        C(CB_C34, GROUND, 1e-6),
    ];
    let q15 = vca(CB_TM1, CB_D15, CB_B15, CB_K15, CB_E15, CB_N15, CB_I15);
    let q14 = vca(CB_TM2, CB_D14, CB_B14, CB_K14, CB_E14, CB_N14, CB_I14);
    let back = [
        R(CB_X, GROUND, 2.2e3),
        C(CB_X, CB_M, 0.01e-6),
        C(CB_X, CB_O, 0.0033e-6),
        R(CB_M, CB_O, 470e3),
        OpAmp {
            plus: GROUND,
            minus: CB_M,
            out: CB_O,
        },
        C(CB_O, CB_A, 1e-6),
        R(CB_A, CB_W, 8.2e3),
        R(CB_W, GROUND, 5e3),
        C(CB_W, CB_OUT, 0.022e-6),
        R(CB_OUT, GROUND, 22e3),
    ];
    Dk::new(
        &[&front[..], &q15[..], &q14[..], &back[..]].concat(),
        &[CB_ENV, CB_C34, CB_OUT],
    )
}

/// The cowbell (voicing board, p. 13; its description p. 6), with the notes' changed values, at
/// IC6's output in volts: the trigger, the envelope, both swing VCAs and the band pass with the
/// output one network, TM1's and TM2's oscillators its held inputs.
struct Cowbell {
    oscillators: Oscillators,
    network: Dk<7>,
    accent: f64,
    dt: f64,
    step: u32,
}

impl Cowbell {
    fn new() -> Self {
        Self {
            oscillators: Oscillators::new(METAL_PERIODS),
            network: cowbell_network(),
            accent: 0.0,
            dt: 0.0,
            step: 0,
        }
    }

    /// C9's, C34's and IC6's volts at this step with TM1's and TM2's oscillators at these volts,
    /// then one step on.
    fn step(&mut self, tm1: f64, tm2: f64) -> [f64; 3] {
        let closed = f64::from(self.step) * self.dt < TRIGGER_S;
        self.step = self.step.saturating_add(1);
        let mut nodes = [0.0; 3];
        self.network.tick(
            &[self.accent, SUPPLY_V, tm1, tm2],
            usize::from(closed),
            &mut nodes,
        );
        nodes
    }
}

impl Voice for Cowbell {
    fn start(&mut self, accent: f64, dt: f64) {
        self.oscillators.start(dt);
        let (base, divider) = (COWBELL_BASE_REST_V, COWBELL_DIVIDER_REST_V);
        self.network.start_at(
            dt,
            &[
                (CB_B15, base),
                (CB_B14, base),
                (CB_D15, divider),
                (CB_D14, divider),
            ],
        );
        self.accent = accent;
        self.dt = dt;
        self.step = 0;
    }

    fn tick(&mut self, _noise: f64) -> f64 {
        let squares = self.oscillators.tick();
        self.step(squares[5], squares[4])[2]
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
    use crate::rabicano::BJT_IS;
    use crate::test_events::{BLOCK, note, process, step};
    use cleo_dsp::Noise;
    use cleo_dsp::test_util::{LEFT_SEED, RATES, period_frequency, silent_from};
    use cleo_module::EventKind;
    use std::f64::consts::TAU;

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

    /// The frequency in `low` to `high` Hz of the highest gain of the network of `parts` from
    /// its first input to its first output, `out`.
    fn peak(parts: &[linear::Element], out: Terminal, [mut low, mut high]: [f64; 2]) -> f64 {
        let mut t = Linear::new(parts, &[out]);
        t.start(1e-6);
        let gain = |hz: f64| t.gains(0, 0, hz)[1];
        // Golden-section search, the gain having one peak there.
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
            [20.0, 500.0],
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
            [20.0, 500.0],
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
    fn the_claps_band_is_as_stated() {
        let (b, a) = CLAP_BAND;
        let centre = (a[2] / a[0]).sqrt() / TAU;
        let q = (a[0] * a[2]).sqrt() / a[1];
        let shelf = -b[0] / a[0];
        for (heard, stated, what) in [
            (centre, 1253.0, "centre"),
            (q, 1.55, "Q"),
            (shelf, 0.38, "shelf"),
        ] {
            assert!((heard / stated - 1.0).abs() < 0.01, "{what}: {heard}");
        }
    }

    /// Q73's base current starts a strike: four while the window is open, the last as it
    /// closes, at every level.
    #[test]
    fn the_clap_strikes_five_times() {
        let stated = [0.0, 10.58, 20.95, 31.32, 35.98];
        for fs in RATES {
            let rate = circuit_rate(fs);
            for accent in ACCENTS {
                let mut clap = Clap::new();
                clap.start(accent, 1.0 / rate);
                let mut striking = false;
                let mut strikes = Vec::new();
                for step in 0..(0.1 * rate) as usize {
                    clap.tick(0.0);
                    let now = (clap.pin_2 > -14.4) || (clap.c141 > -14.3);
                    if now && !striking {
                        strikes.push(step as f64 / rate * 1e3);
                    }
                    striking = now;
                }
                assert!(
                    (strikes.len() == stated.len())
                        && strikes
                            .iter()
                            .zip(stated)
                            .all(|(heard, ms)| (heard - ms).abs() < 0.1),
                    "at {fs} Hz, accent {accent}: {strikes:?} ms"
                );
            }
        }
    }

    /// Untriggered, Q70 sits at its bias with its emitter's voltage on its base, so the band's
    /// noise on its base leaves the collector at the supply.
    #[test]
    fn the_claps_tail_rests_passing_no_noise() {
        assert!(
            (CLAP_TAIL_REST_V + 3.72).abs() < 0.005,
            "{CLAP_TAIL_REST_V} V"
        );
        let rate = circuit_rate(44100.0);
        let rest = CLAP_TAIL_REST_V;
        let mut tail = clap_tail();
        tail.start_at(
            1.0 / rate,
            &[
                (TAIL_B70, rest),
                (TAIL_E70, rest),
                (TAIL_C138, rest),
                (TAIL_C139, rest),
                (TAIL_C70, SUPPLY_V),
            ],
        );
        let mut band = Section::new(CLAP_BAND, 1.0 / rate);
        let mut noise = Noise::new(LEFT_SEED);
        for step in 0..(0.1 * rate) as usize {
            let white = CLAP_NOISE_V * 3.0_f64.sqrt() * f64::from(noise.next().unwrap());
            let mut collector = [0.0];
            tail.tick(
                &[band.tick(white), 0.0, -SUPPLY_V, SUPPLY_V],
                0,
                &mut collector,
            );
            assert!(
                (collector[0] - SUPPLY_V).abs() < 1e-6,
                "step {step}: {} V",
                collector[0]
            );
        }
    }

    #[test]
    fn the_rim_shots_rest_is_as_stated() {
        let saturated = 1.0 / BETA_F + 1.0 / (BETA_R + 1.0);
        let base = VT * ((SUPPLY_V - 0.585) / 2.2e6 / (BJT_IS * saturated)).ln();
        let emitter = -VT * (14.36 / 22e3 / BJT_IS).ln();
        assert!(
            ((base - RIM_B62_REST_V).abs() < 1e-12) && ((emitter - RIM_E63_REST_V).abs() < 1e-12),
            "{base} V, {emitter} V"
        );
    }

    /// Each bridged T's poles, the roots of `a₂ s² + a₁ s + a₀` with `a₂ = c_in c_out R_f`,
    /// `a₁ = c_in + c_out − c_in R_f / R_b` and `a₀ = 1 / R_g + 1 / R_b`: their centre and Q as
    /// stated, the T's free ring at their damped frequency, decaying at their rate, unscaled
    /// (`tune` 1).
    #[test]
    fn the_rims_bridged_ts_ring_as_their_transfer_functions() {
        // The T (IC21, or `IC20a` at SW11's position), its `c_out`, `c_in`, `R_g`, `R_f`, `R_b`,
        // and its stated centre and Q.
        let ts = [
            (
                "IC21",
                None,
                [0.0047e-6, 0.0047e-6, 5.6e3, 1e6, f64::INFINITY],
                [452.0, 6.7],
            ),
            (
                "IC20a at RS",
                Some(Sw11::RimShot),
                [0.0044e-6, 0.0022e-6, 1e3, 820e3, f64::INFINITY],
                [1786.0, 13.5],
            ),
            (
                "IC20a at CL",
                Some(Sw11::Claves),
                [0.0022e-6, 0.0022e-6, 1e3, 820e3, RIM_R313],
                [2526.0, 58.0],
            ),
        ];
        for (name, at, [c_out, c_in, r_ground, r_feedback, r_back], [hz, q]) in ts {
            let a2 = c_in * c_out * r_feedback;
            let a1 = c_in + c_out - c_in * r_feedback / r_back;
            let a0 = 1.0 / r_ground + 1.0 / r_back;
            let (omega, quality) = ((a0 / a2).sqrt(), (a0 * a2).sqrt() / a1);
            assert!(
                ((omega / TAU / hz - 1.0).abs() < 0.01) && ((quality / q - 1.0).abs() < 0.01),
                "{name}: {} Hz, Q {quality}",
                omega / TAU
            );
            let damped = omega * (1.0 - 1.0 / (4.0 * quality * quality)).sqrt() / TAU;
            let tau = 2.0 * quality / omega;
            for fs in RATES {
                let rate = circuit_rate(fs);
                // An impulse well below the rails.
                let mut t = at.map_or_else(|| ic21(1.0 / rate), |at| ic20(at, 1.0 / rate));
                let y: Vec<f64> = (0..(4.0 * tau * rate) as usize)
                    .map(|k| t.step(if k == 0 { 1e-3 } else { 0.0 }))
                    .collect();
                // Each cycle from a rising zero crossing, so its peak lies at the same phase.
                let rises: Vec<usize> = (1..y.len())
                    .filter(|&k| (y[k - 1] < 0.0) && (y[k] >= 0.0))
                    .collect();
                let (first, last) = (rises[0], rises[rises.len() - 1]);
                let heard = (rises.len() - 1) as f64 * rate / (last - first) as f64;
                let cycle_peak = |i: usize| {
                    y[rises[i]..rises[i + 1]]
                        .iter()
                        .fold(0.0_f64, |peak, x| peak.max(x.abs()))
                };
                let cycles = rises.len() - 2;
                let decay = (rises[cycles] - first) as f64
                    / rate
                    / (cycle_peak(0) / cycle_peak(cycles)).ln();
                assert!(
                    ((heard / damped - 1.0).abs() < 0.01) && ((decay / tau - 1.0).abs() < 0.01),
                    "{name} at {fs} Hz: {heard} Hz against {damped}, {decay} s against {tau}"
                );
            }
        }
    }

    /// Q61 holds Q74's gate under its pinch-off, so IC19 passes the claves, for 34 ms heard.
    #[test]
    fn ic19_passes_the_claves_for_34_ms() {
        for fs in RATES {
            let rate = circuit_rate(fs);
            let dt = CLAVES_TUNE / rate;
            let mut trigger = rim_trigger();
            trigger.start_at(dt, &[(RT_B61, -SUPPLY_V)]);
            let mut nodes = [0.0; 4];
            let muted: Vec<bool> = (0..(0.1 * rate) as usize)
                .map(|step| {
                    let closed = step as f64 * dt < TRIGGER_S;
                    trigger.tick(&[ACCENTS[0], -SUPPLY_V], usize::from(closed), &mut nodes);
                    nodes[3] > RIM_PINCH_V
                })
                .collect();
            let passing = muted.iter().rposition(|&muted| !muted);
            let ms = (passing.unwrap() + 1) as f64 / rate * 1e3;
            assert!((ms - 34.0).abs() < 0.5, "at {fs} Hz: {ms} ms");
        }
    }

    /// IC2's band pass from one chopped envelope, the other's R27 and C31 to ground: its peak and
    /// its Q by the half-power points.
    #[test]
    fn the_cowbells_band_pass_is_as_stated() {
        use linear::Element::{Capacitor as C, OpAmp, Resistor as R, Source};
        let (input, i, x, m, out, j) = (0, 1, 2, 3, 4, 5);
        let parts = [
            Source(input),
            R(input, i, 10e3),
            C(i, x, 2.2e-9),
            R(x, j, 10e3),
            C(j, GROUND, 2.2e-9),
            R(x, GROUND, 2.2e3),
            C(x, m, 0.01e-6),
            C(x, out, 0.0033e-6),
            R(m, out, 470e3),
            OpAmp {
                plus: GROUND,
                minus: m,
                out,
            },
        ];
        let centre = peak(&parts, out, [300.0, 3000.0]);
        let mut t = Linear::new(&parts, &[out]);
        t.start(1e-6);
        let gain = |hz: f64| t.gains(0, 0, hz)[1];
        let half = gain(centre) / std::f64::consts::SQRT_2;
        let edge = |mut inside: f64, mut outside: f64| {
            for _ in 0..100 {
                let middle = f64::midpoint(inside, outside);
                if gain(middle) > half {
                    inside = middle;
                } else {
                    outside = middle;
                }
            }
            inside
        };
        let q = centre / (edge(centre, 3000.0) - edge(centre, 300.0));
        assert!(
            ((centre / 874.0 - 1.0).abs() < 0.01) && ((q / 4.5 - 1.0).abs() < 0.01),
            "{centre} Hz, Q {q}"
        );
    }

    #[test]
    fn the_cowbells_rest_is_as_stated() {
        let saturated = 1.0 / BETA_F + 1.0 / (BETA_R + 1.0);
        let base = VT * ((SUPPLY_V - 0.6) / 470e3 / (BJT_IS * saturated)).ln();
        let divider = 5.0 * 2.2 / 35.2 - (SUPPLY_V - base) / 470e3 * (33e3 * 2.2e3 / 35.2e3);
        assert!(
            ((base - COWBELL_BASE_REST_V).abs() < 1e-12)
                && ((divider - COWBELL_DIVIDER_REST_V).abs() < 1e-12),
            "{base} V, {divider} V"
        );
    }

    /// With the oscillators held at −15 V, so neither VCA's base conducts nor loads C9 (at 0 V
    /// C32 charges until it does), C9 empties into C34 through R82 at `R82 C9 C34 / (C9 + C34)`.
    #[test]
    fn the_cowbells_envelope_falls_fast_at_10_6_ms() {
        for fs in RATES {
            let rate = circuit_rate(fs);
            let mut cowbell = Cowbell::new();
            cowbell.start(METAL_ACCENTS[3], 1.0 / rate);
            let across: Vec<f64> = (0..(0.03 * rate) as usize)
                .map(|_| {
                    let [c9, c34, _] = cowbell.step(-SUPPLY_V, -SUPPLY_V);
                    c9 - c34
                })
                .collect();
            let (from, to) = ((0.005 * rate) as usize, (0.025 * rate) as usize);
            let tau = (to - from) as f64 / rate / (across[from] / across[to]).ln();
            assert!((tau / 10.6e-3 - 1.0).abs() < 0.01, "at {fs} Hz: {tau} s");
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
            settings: Vec::new(),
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
        for (line, stated) in [
            (0, 8.5),
            (1, 9.1),
            (2, 14.5),
            (3, 7.0),
            (4, 13.5),
            (5, 10.1),
            (6, 7.1),
            (7, 5.6),
            (8, 6.3),
            (9, 7.2),
        ] {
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
    fn a_closed_hat_fades_a_sounding_open_hat_in_1_ms() {
        let (open, closed) = (LINES[8].key, LINES[7].key);
        for fs in RATES {
            let at = (0.05 * fs) as usize;
            let len = at + (0.01 * fs) as usize;
            let heard = |events: &[(usize, EventKind)]| {
                let state = ModuleState::new("scintilla").unwrap();
                process(&mut *state.build(&setup(fs)), len, BLOCK, events)
            };
            let both = heard(&[(0, note(open, 127)), (at, note(closed, 127))]);
            let closed_alone = heard(&[(at, note(closed, 127))]);
            let open_hat: Vec<f32> = both.iter().zip(&closed_alone).map(|(a, b)| a - b).collect();
            assert!(
                open_hat[at - 10..at].iter().any(|&x| x != 0.0),
                "at {fs} Hz"
            );
            let faded = at + (0.001 * fs).ceil() as usize + 1;
            assert!(
                open_hat[faded..].iter().all(|&x| x == 0.0),
                "at {fs} Hz: {:?}",
                silent_from(&open_hat)
            );
        }
    }

    #[test]
    fn the_tail_reaches_exactly_zero() {
        for line in 0..LINES.len() {
            let heard = render(44100.0, &[line], 4, PITCH.default, DECAY.default, 66150);
            let end = silent_from(&heard).unwrap();
            assert!((1..heard.len()).contains(&end), "line {line}: {end}");
        }
    }

    #[test]
    fn every_level_and_extreme_stays_finite_and_within_30_dbfs() {
        let bound = 10.0_f32.powf(30.0 / 20.0);
        // A thread a line: the metal lines' renders are long.
        std::thread::scope(|scope| {
            for line in 0..LINES.len() {
                scope.spawn(move || {
                    for (fs, level) in RATES.into_iter().flat_map(|fs| (1..=4).map(move |level| (fs, level))) {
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
                });
            }
        });
    }

    #[test]
    fn every_line_together_stays_finite_and_within_36_dbfs() {
        let bound = 10.0_f32.powf(36.0 / 20.0);
        let every: Vec<usize> = (0..LINES.len()).collect();
        // A thread a rate and extreme: the metal lines' renders are long.
        std::thread::scope(|scope| {
            for fs in RATES {
                for (pitch, decay) in [
                    (PITCH.min, DECAY.min),
                    (PITCH.min, DECAY.max),
                    (PITCH.max, DECAY.min),
                    (PITCH.max, DECAY.max),
                ] {
                    let every = &every;
                    scope.spawn(move || {
                        let heard = render(fs, every, 4, pitch, decay, (0.5 * fs) as usize);
                        let peak = heard.iter().fold(0.0_f32, |peak, &x| peak.max(x.abs()));
                        assert!(
                            heard.iter().all(|x| x.is_finite()) && (peak <= bound),
                            "Pitch {pitch}, Decay {decay} at {fs} Hz: {peak}"
                        );
                    });
                }
            }
        });
    }
}
