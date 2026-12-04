//! An analog drum machine's metal voice (Roland, TR-808 service notes, 1981, the voicing board,
//! p. 13, described on p. 6; Werner, Abel and Smith, "The TR-808 Cymbal: a Physically-Informed,
//! Circuit-Bendable, Digital Model", ICMC–SMC 2014): six Schmitt-trigger oscillators into two
//! band passes, swing VCAs chopping envelope nodes by the bands' peaks, the cymbal's three bands
//! and the two hihats, each line with its own bank. The VCAs by a dense Newton solve, the linear
//! networks by the trapezoidal rule, the envelopes by implicit Euler.

use crate::circuit::Voice;
use crate::rabicano::{BETA_F, BJT_IS, R_DIODE, VT, diode, envelope};
use cleo_dsp::linear::{Element, Linear};
use cleo_dsp::math::exp;
use cleo_dsp::nodal::{GROUND, Terminal, dense_newton};

/// The common trigger at Q6's (Q7's, Q8's) collector per level 1–4: the service notes' 7 V
/// without accent to 14 V at full accent.
pub(crate) const METAL_ACCENTS: [f64; 4] = [7.0, 9.3333, 11.6667, 14.0];
/// How long Q6, Q7 or Q8 passes the trigger: the cymbal's, taken for the hats.
const TRIGGER_S: f64 = 1e-3;
/// The analog machine's transistors' reverse beta, which the notes do not give.
pub(crate) const BETA_R: f64 = 10.0;

/// The HD14584's period over `RC` and its duty, by its typical thresholds.
const PERIOD_RC: f64 = 0.4831;
const DUTY: f64 = 0.4798;
const OSCILLATOR_V: f64 = 5.0;
/// R40 560k with C1 0.018µ, R41 560k with C2 0.01µ, R42 680k with C3 0.01µ, R43 220k with C4
/// 0.018µ; TM2 and TM1 trimmed to the notes' 1.25 and 1.85 ms.
pub(crate) const PERIODS: [f64; 6] = [
    PERIOD_RC * 560e3 * 0.018e-6,
    PERIOD_RC * 560e3 * 0.01e-6,
    PERIOD_RC * 680e3 * 0.01e-6,
    PERIOD_RC * 220e3 * 0.018e-6,
    1.25e-3,
    1.85e-3,
];
/// The oscillators' phases at a hit, in periods: they run free in the machine, so these are as
/// true as any, and fixed so a hit repeats.
const PHASES: [f64; 6] = [
    0.5118216247002567,
    0.9504636963259353,
    0.14415961271963373,
    0.9486494471372439,
    0.31183145201048545,
    0.42332644897257565,
];

/// The time a square of duty `DUTY` has been high after `x` periods from a rising edge, in
/// periods.
fn high_time(x: f64) -> f64 {
    x.floor() * DUTY + (x - x.floor()).min(DUTY)
}

/// The six oscillators, each a square from 0 to `OSCILLATOR_V`.
pub(crate) struct Oscillators {
    periods: [f64; 6],
    dt: f64,
    steps: u32,
    /// Each oscillator's time high up to this step, in periods.
    high: [f64; 6],
}

impl Oscillators {
    pub(crate) const fn new(periods: [f64; 6]) -> Self {
        Self {
            periods,
            dt: 1.0,
            steps: 0,
            high: [0.0; 6],
        }
    }

    pub(crate) fn start(&mut self, dt: f64) {
        self.dt = dt;
        self.steps = 0;
        self.high = PHASES.map(high_time);
    }

    /// Each oscillator's mean volts over the next step: its square averaged exactly, so nothing
    /// above the circuit's rate aliases.
    pub(crate) fn tick(&mut self) -> [f64; 6] {
        self.steps = self.steps.saturating_add(1);
        let t = f64::from(self.steps) * self.dt;
        std::array::from_fn(|k| {
            let f = 1.0 / self.periods[k];
            let high = high_time(f * t + PHASES[k]);
            let mean = OSCILLATOR_V * (high - self.high[k]) / (f * self.dt);
            self.high[k] = high;
            mean
        })
    }
}

/// The six oscillators and IC3's two band passes.
struct Bank {
    oscillators: Oscillators,
    net: Linear,
}

impl Bank {
    /// Each oscillator through 120k (R35–R50) into R53 1k, the six as their mean through 20k;
    /// `IC3b`'s band pass (C10 3.3n, R52 33k into the bridged T of C13, C14 6.8n, R56 560, R57
    /// 82k) and `IC3a`'s (C11 1n, R55 22k, C15, C16 3.3n, R58 560, R59 82k).
    fn new(periods: [f64; 6]) -> Self {
        let [oscillators, sum] = [0, 1];
        let band = |input: Terminal, c_in, r_in, c_t, r_t, r_f| {
            let [a, m, t, out] = [input, input + 1, input + 2, input + 3];
            [
                Element::Capacitor(sum, a, c_in),
                Element::Resistor(a, m, r_in),
                Element::Capacitor(m, t, c_t),
                Element::Capacitor(t, out, c_t),
                Element::Resistor(t, GROUND, r_t),
                Element::Resistor(m, out, r_f),
                Element::OpAmp {
                    plus: GROUND,
                    minus: m,
                    out,
                },
            ]
        };
        let parts = [
            Element::Source(oscillators),
            Element::Resistor(oscillators, sum, 120e3 / 6.0),
            Element::Resistor(sum, GROUND, 1e3),
        ];
        let low = band(2, 3.3e-9, 33e3, 6.8e-9, 560.0, 82e3);
        let high = band(6, 1e-9, 22e3, 3.3e-9, 560.0, 82e3);
        Self {
            oscillators: Oscillators::new(periods),
            net: Linear::new(&[&parts[..], &low[..], &high[..]].concat(), &[5, 9]),
        }
    }

    fn start(&mut self, dt: f64) {
        self.oscillators.start(dt);
        self.net.start(dt);
    }

    /// The low and high bands' volts one step on.
    fn tick(&mut self) -> [f64; 2] {
        let squares = self.oscillators.tick();
        let mut bands = [0.0; 2];
        self.net
            .tick(&[squares.iter().sum::<f64>() / 6.0], &mut bands);
        bands
    }
}

/// The swing-type VCA: a transistor (Ebers–Moll) whose base takes the band through 0.022µ, biased
/// by 2M from +15 V, its emitter on 100 Ω to ground, its collector (`c_col` to ground) pulling
/// the envelope node (`c_n` to ground, fed by a conductance from a source) down through a diode.
/// The node is the output. Newton over the three junctions' volts, `V_be`, `V_bc` and the diode's,
/// each step at most 0.1 V: a junction's exponential clipped far forward would hold Newton there.
struct SwingVca {
    c_col: f64,
    c_n: f64,
    /// The coupling capacitor, band side less base side; the collector's and the node's volts.
    v_in: f64,
    vc: f64,
    vn: f64,
    junctions: [f64; 3],
}

const C_IN: f64 = 0.022e-6;
const R_EMITTER: f64 = 100.0;
const G_BIAS: f64 = 1.0 / 2e6;
const BIAS_V: f64 = 15.0;

/// A junction's current factor `e^(v / V_T)`, its exponent clipped at 40.
fn junction(v: f64) -> f64 {
    exp((v / VT).min(40.0))
}

/// The transistor's base and collector volts and its base and collector currents at its
/// junctions' volts, each with its derivatives by `(V_be, V_bc)`.
struct Terminals {
    vb: f64,
    vc: f64,
    dvb: (f64, f64),
    dvc: (f64, f64),
    ib: f64,
    dib: (f64, f64),
    ic: f64,
    dic: (f64, f64),
}

fn terminals(vbe: f64, vbc: f64) -> Terminals {
    let (a, c) = (junction(vbe), junction(vbc));
    let ic = BJT_IS * (a - c) - BJT_IS / BETA_R * (c - 1.0);
    let ib = BJT_IS / BETA_F * (a - 1.0) + BJT_IS / BETA_R * (c - 1.0);
    let dic = (BJT_IS * a / VT, -BJT_IS * c / VT * (1.0 + 1.0 / BETA_R));
    let dib = (BJT_IS * a / (BETA_F * VT), BJT_IS * c / (BETA_R * VT));
    let vb = R_EMITTER * (ic + ib) + vbe;
    let dvb = (
        R_EMITTER * (dic.0 + dib.0) + 1.0,
        R_EMITTER * (dic.1 + dib.1),
    );
    Terminals {
        vb,
        vc: vb - vbc,
        dvb,
        dvc: (dvb.0, dvb.1 - 1.0),
        ib,
        dib,
        ic,
        dic,
    }
}

impl SwingVca {
    fn new(c_col: f64, c_n: f64) -> Self {
        let (vbe, vbc) = (0.6, 0.6);
        Self {
            c_col,
            c_n,
            v_in: -0.6,
            vc: 0.0,
            vn: 0.0,
            junctions: [vbe, vbc, -terminals(vbe, vbc).vc],
        }
    }

    fn start(&mut self) {
        *self = Self::new(self.c_col, self.c_n);
    }

    /// The node's volts one step `dt` on, the band at `v_band`, the node fed from `v_s` through
    /// `g_s`.
    fn step(&mut self, v_band: f64, v_s: f64, g_s: f64, dt: f64) -> f64 {
        let (g_coupling, g_collector, g_storage) = (C_IN / dt, self.c_col / dt, self.c_n / dt);
        let (coupling, collector_before, node_before) = (self.v_in, self.vc, self.vn);
        // Stopped at a step under 1e-6 V, whose error is then about its square over `V_T`.
        let limits = [0.1; 3];
        dense_newton(&mut self.junctions, &limits, 1e-6, 40, |&[vbe, vbc, vd]| {
            let t = terminals(vbe, vbc);
            let vn = vd + t.vc;
            let (i_d, g_d) = diode(vd);
            let (g_base, g_node) = (g_coupling + G_BIAS, g_s + g_storage);
            let residuals = [
                g_coupling * (v_band - t.vb - coupling) + G_BIAS * (BIAS_V - t.vb) - t.ib,
                i_d - t.ic - g_collector * (t.vc - collector_before),
                g_s * (v_s - vn) - i_d - g_storage * (vn - node_before),
            ];
            let jacobian = [
                [
                    -g_base * t.dvb.0 - t.dib.0,
                    -g_base * t.dvb.1 - t.dib.1,
                    0.0,
                ],
                [
                    -g_collector * t.dvc.0 - t.dic.0,
                    -g_collector * t.dvc.1 - t.dic.1,
                    g_d,
                ],
                [-g_node * t.dvc.0, -g_node * t.dvc.1, -g_node - g_d],
            ];
            (residuals, jacobian)
        });
        let [vbe, vbc, vd] = self.junctions;
        let t = terminals(vbe, vbc);
        (self.v_in, self.vc, self.vn) = (v_band - t.vb, t.vc, vd + t.vc);
        self.vn
    }
}

/// A cymbal's settings: its time scale (every frequency times it, every time divided by it), its
/// Decay (VR2) and Level (VR6) as resistances, its Tone (VR4) as the wiper's share from pin 1,
/// its bank's periods.
pub(crate) struct CymbalSettings {
    pub tune: f64,
    pub decay: f64,
    pub tone: f64,
    pub level: f64,
    pub periods: [f64; 6],
}

/// The cymbal: three bands, each a swing VCA on its envelope, through their high passes, the
/// tone stage and IC6, at IC6's output in volts.
pub(crate) struct Cymbal {
    settings: &'static CymbalSettings,
    accent: f64,
    dt: f64,
    steps: u32,
    bank: Bank,
    /// Q16 (high), Q17 (mid), Q18 (low).
    vcas: [SwingVca; 3],
    smooth: f64,
    v37: f64,
    v38: f64,
    v39: f64,
    v40: f64,
    v41: f64,
    v45: f64,
    output: Linear,
}

/// Q19's smoothing of the trigger and Q20's drop following C41 (Werner 2014's fits).
const Q19_DROP_V: f64 = 0.7258;
const Q19_POLE_S: f64 = 1.0244e-4;
const Q20_DROP_V: f64 = 0.6195;
/// R91 33k to Q17's node, and R92 33k with R89 10k dividing Q20's output for it.
const R91: f64 = 33e3;
const R91_DIVIDER: f64 = 33e3 + 7674.0;

impl Cymbal {
    pub(crate) fn new(settings: &'static CymbalSettings) -> Self {
        Self {
            settings,
            accent: 0.0,
            dt: 1.0,
            steps: 0,
            bank: Bank::new(settings.periods),
            vcas: [
                SwingVca::new(1.5e-9, 1.5e-9),
                SwingVca::new(1.5e-9, 1.5e-9),
                SwingVca::new(0.0, 0.0),
            ],
            smooth: 0.0,
            v37: 0.0,
            v38: 0.0,
            v39: 0.0,
            v40: 0.0,
            v41: 0.0,
            v45: 0.0,
            output: cymbal_output(settings.tone, settings.level),
        }
    }
}

/// The high node through C49 3.3n and R106 6.8k into `IC5a`'s Sallen–Key high pass (C53, C54 1n,
/// R109, R108 18k, a gain of 1 + 39k / 22k); the mid node into `IC5b`'s (C51, C52 1n, R113, R107
/// 18k, a gain of 2); the low node into Q25's (C48, C59 1.5n, R127 82k, R124 22k, an emitter
/// follower). Tone (VR4 20k, its wiper grounded) between the high band's C55 0.01µ and R112 22k
/// and the others' R125 2.2k (C56 0.01µ, R120 10k; C58 0.01µ, R123 100k, C57 3.3n, R121 10k);
/// R119 22k and R129 15k into C90 0.01µ and IC6, fed back by R128 470k, C77 220p, and C78 33µ in
/// series with Level.
fn cymbal_output(tone: f64, level: f64) -> Linear {
    use Element::{Capacitor as C, OpAmp, Resistor as R, Source};
    let [
        high,
        mid,
        low,
        y1,
        x1,
        p1,
        o1,
        m1,
        x2,
        p2,
        o2,
        m2,
        x3,
        p3,
        o3,
    ]: [Terminal; 15] = std::array::from_fn(|k| k as Terminal);
    let [a1, pin1, sum, w3, pin3, a2, a3, l, vg, out, f]: [Terminal; 11] =
        std::array::from_fn(|k| 15 + k as Terminal);
    let parts = [
        Source(high),
        Source(mid),
        Source(low),
        C(high, y1, 3.3e-9),
        R(y1, GROUND, 6.8e3),
        C(y1, x1, 1e-9),
        C(x1, p1, 1e-9),
        R(p1, GROUND, 18e3),
        R(x1, o1, 18e3),
        OpAmp {
            plus: p1,
            minus: m1,
            out: o1,
        },
        R(m1, GROUND, 22e3),
        R(m1, o1, 39e3),
        C(mid, x2, 1e-9),
        C(x2, p2, 1e-9),
        R(p2, GROUND, 18e3),
        R(x2, o2, 18e3),
        OpAmp {
            plus: p2,
            minus: m2,
            out: o2,
        },
        R(m2, GROUND, 39e3),
        R(m2, o2, 39e3),
        C(low, x3, 1.5e-9),
        C(x3, p3, 1.5e-9),
        R(p3, GROUND, 82e3),
        R(x3, o3, 22e3),
        OpAmp {
            plus: p3,
            minus: o3,
            out: o3,
        },
        C(o1, a1, 0.01e-6),
        R(a1, pin1, 22e3),
        R(pin1, sum, 22e3),
        R(pin1, GROUND, tone * 20e3),
        R(GROUND, w3, (1.0 - tone) * 20e3),
        R(w3, pin3, 2.2e3),
        C(o2, a2, 0.01e-6),
        R(a2, pin3, 10e3),
        C(o3, a3, 0.01e-6),
        R(a3, l, 100e3),
        C(l, GROUND, 3.3e-9),
        R(l, pin3, 10e3),
        R(pin3, sum, 15e3),
        C(sum, vg, 0.01e-6),
        OpAmp {
            plus: GROUND,
            minus: vg,
            out,
        },
        R(vg, out, 470e3),
        C(vg, out, 220e-12),
        C(vg, f, 33e-6),
        R(f, out, level),
    ];
    Linear::new(&parts, &[out])
}

impl Voice for Cymbal {
    fn start(&mut self, accent: f64, dt: f64) {
        let dt = dt * self.settings.tune;
        (self.accent, self.dt, self.steps) = (accent, dt, 0);
        self.bank.start(dt);
        self.vcas.iter_mut().for_each(SwingVca::start);
        self.smooth = 0.0;
        (self.v37, self.v38, self.v39, self.v40, self.v41, self.v45) =
            (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        self.output.start(dt);
    }

    fn tick(&mut self, _noise: f64) -> f64 {
        let dt = self.dt;
        let time = f64::from(self.steps) * dt;
        self.steps = self.steps.saturating_add(1);
        let trigger = if time < TRIGGER_S { self.accent } else { 0.0 };
        let pole = dt / Q19_POLE_S;
        self.smooth = (self.smooth + pole * (trigger - Q19_DROP_V).max(0.0)) / (1.0 + pole);
        let ve20 = (self.v41 - Q20_DROP_V).max(0.0);
        let g_mid = 1.0 / R91 + 1.0 / R91_DIVIDER;
        let [low_band, high_band] = self.bank.tick();
        let [high_vca, mid_vca, low_vca] = &mut self.vcas;
        // Q16's node at D5 through R94 39k from C38; Q17's at D11 through R90 33k from C39 and
        // R91 from Q20's divider; Q18's at D12 through R104 22k from C45.
        let high = high_vca.step(high_band, self.v38, 1.0 / 39e3, dt);
        let mid_source = (self.v39 / 33e3 + ve20 * 10.0 / 43.0 / R91_DIVIDER) / g_mid;
        let mid = mid_vca.step(high_band, mid_source, g_mid, dt);
        let low = low_vca.step(low_band, self.v45, 1.0 / 22e3, dt);
        // D6 charges C38 1µ (R87 22k with C37 2.2µ loads it); D7 charges C40 1µ, then R88 33k
        // feeds C39 0.47µ; D8 charges C41 1µ, discharged by R93 470k and Decay; Q20 follows C41
        // into R105 33k and C45 2.2µ.
        let loads = [(1.0 / 39e3, high), (1.0 / 22e3, self.v37)];
        self.v38 = envelope(self.v38, self.smooth, 1e-6, dt, R_DIODE, &loads);
        self.v37 = (2.2e-6 * self.v37 / dt + self.v38 / 22e3) / (2.2e-6 / dt + 1.0 / 22e3);
        let loads = [(1.0 / 33e3, self.v39)];
        self.v40 = envelope(self.v40, self.smooth, 1e-6, dt, R_DIODE, &loads);
        self.v39 =
            (0.47e-6 * self.v39 / dt + self.v40 / 33e3 + mid / 33e3) / (0.47e-6 / dt + 2.0 / 33e3);
        let loads = [(1.0 / (470e3 + self.settings.decay), 0.0)];
        self.v41 = envelope(self.v41, self.smooth, 1e-6, dt, R_DIODE, &loads);
        self.v45 = (2.2e-6 * self.v45 / dt + ve20 / 33e3 + low / 22e3)
            / (2.2e-6 / dt + 1.0 / 33e3 + 1.0 / 22e3);
        let mut out = [0.0];
        self.output.tick(&[high, mid, low], &mut out);
        out[0]
    }
}

/// A hihat's settings: its time scale, its level knob (VR7, VR8) as a resistance, the open hat's
/// Decay (VR3) as a resistance (`None` for the closed hat), its bank's periods.
pub(crate) struct HatSettings {
    pub tune: f64,
    pub level: f64,
    pub open: Option<f64>,
    pub periods: [f64; 6],
}

/// The open hihat (Q7, Q24, Q21–Q22, Q29, Q27, Q26, `IC7a`) or the closed (Q8, Q28, Q30, Q31,
/// `IC7b`), on the bank's high band, at IC7's output in volts. The closed hat's cutting the open
/// one (Q23, R173) is the lines' choke.
pub(crate) struct Hat {
    settings: &'static HatSettings,
    accent: f64,
    dt: f64,
    steps: u32,
    bank: Bank,
    vca: SwingVca,
    /// C62 (open) or C63 (closed), and the open hat's C60.
    envelope: f64,
    c60: f64,
    output: Linear,
}

impl Hat {
    pub(crate) fn new(settings: &'static HatSettings) -> Self {
        Self {
            settings,
            accent: 0.0,
            dt: 1.0,
            steps: 0,
            bank: Bank::new(settings.periods),
            vca: SwingVca::new(1.5e-9, 1.5e-9),
            envelope: 0.0,
            c60: C60_REST_V,
            output: hat_output(settings),
        }
    }
}

/// C60 charged through R132 and Decay towards +15 V at rest.
const C60_REST_V: f64 = 15.0 * (1.0 - 1e-9);

/// Q26's Sallen–Key high pass (C66, C68 1.5n, R147 2.7k, R146 68k, an emitter follower) and C80
/// 470p with R160 39k into `IC7a`; the closed hat's Q31 (C72, C73 1n, R153 2.7k, R155 68k) and C74
/// 470p with R162 33k into `IC7b`; R159 (R161) 470k, C79 (C82) 220p and C81 (C83) 33µ in series
/// with Level back.
fn hat_output(settings: &HatSettings) -> Linear {
    use Element::{Capacitor as C, OpAmp, Resistor as R, Source};
    let (c, r_in) = match settings.open {
        Some(_) => (1.5e-9, 39e3),
        None => (1e-9, 33e3),
    };
    let [node, x, p, o, a, vg, out, f]: [Terminal; 8] = std::array::from_fn(|k| k as Terminal);
    let parts = [
        Source(node),
        C(node, x, c),
        C(x, p, c),
        R(p, GROUND, 68e3),
        R(x, o, 2.7e3),
        OpAmp {
            plus: p,
            minus: o,
            out: o,
        },
        C(o, a, 470e-12),
        R(a, vg, r_in),
        OpAmp {
            plus: GROUND,
            minus: vg,
            out,
        },
        R(vg, out, 470e3),
        C(vg, out, 220e-12),
        C(vg, f, 33e-6),
        R(f, out, settings.level),
    ];
    Linear::new(&parts, &[out])
}

impl Voice for Hat {
    fn start(&mut self, accent: f64, dt: f64) {
        let dt = dt * self.settings.tune;
        (self.accent, self.dt, self.steps) = (accent, dt, 0);
        self.bank.start(dt);
        self.vca.start();
        (self.envelope, self.c60) = (0.0, C60_REST_V);
        self.output.start(dt);
    }

    fn tick(&mut self, _noise: f64) -> f64 {
        let dt = self.dt;
        let time = f64::from(self.steps) * dt;
        self.steps = self.steps.saturating_add(1);
        let trigger = if time < TRIGGER_S { self.accent } else { 0.0 };
        let [_, band] = self.bank.tick();
        let node = if let Some(decay) = self.settings.open {
            // Q29 follows C62 into R144 33k to the VCA's node.
            let source = (self.envelope - 0.6).max(0.0);
            let node = self.vca.step(band, source, 1.0 / 33e3, dt);
            // Q21 empties C60 at a hit; C60 charges through R132 100k and Decay towards
            // Q22's base (R133 10k), which then holds it at 0.6 V.
            if trigger > 0.0 {
                self.c60 = 0.0;
            } else {
                let r = 100e3 + decay;
                let (mut g, mut i) = (1.0 / r, 15.0 / r);
                if self.c60 > 0.6 {
                    (g, i) = (g + 1.0 / 10e3, i + 0.6 / 10e3);
                }
                self.c60 = (10e-6 * self.c60 / dt + i) / (10e-6 / dt + g);
            }
            // Q22 dumps C62 through R134 100k as far as its base current lets it.
            let held = self.envelope.max(0.0);
            let i134 = (held / 100e3).min(BETA_F * (self.c60 - 0.6).max(0.0) / 10e3);
            let g134 = if self.envelope > 0.0 {
                i134 / self.envelope
            } else {
                0.0
            };
            // Q24 charges C62 0.47µ from Q7's collector (R135 10k, R137 470); R139 1M.
            let loads = [(1.0 / 1e6, 0.0), (g134, 0.0)];
            let r_source = 470.0 + 10e3 / BETA_F;
            self.envelope = envelope(self.envelope, trigger, 0.47e-6, dt, r_source, &loads);
            node
        } else {
            // R142 33k from C63, which Q28 charges from Q8's collector (R141 33k, R138 470).
            let node = self.vca.step(band, self.envelope, 1.0 / 33e3, dt);
            let loads = [(1.0 / 33e3, node)];
            let r_source = 470.0 + 33e3 / BETA_F;
            self.envelope = envelope(self.envelope, trigger, 0.47e-6, dt, r_source, &loads);
            node
        };
        let mut out = [0.0];
        self.output.tick(&[node], &mut out);
        out[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::circuit::factor_log2;
    use crate::rabicano::{CLOSED_HAT, CRASH, OPEN_HAT, RIDE};
    use crate::scintilla;
    use cleo_dsp::test_util::{RATES, period_frequency};

    fn circuit_rate(fs: f64) -> f64 {
        fs * f64::from(1 << factor_log2(fs))
    }

    /// Each bank's periods with each of its lines' time scales.
    const BANKS: [([f64; 6], f64); 5] = [
        (PERIODS, CLOSED_HAT.tune),
        (PERIODS, OPEN_HAT.tune),
        (PERIODS, CRASH.tune),
        (PERIODS, RIDE.tune),
        (scintilla::METAL_PERIODS, 1.0),
    ];

    #[test]
    fn each_oscillator_runs_at_its_tuned_frequency_and_duty() {
        for (fs, (periods, tune)) in RATES
            .into_iter()
            .flat_map(|fs| BANKS.map(|bank| (fs, bank)))
        {
            let rate = circuit_rate(fs);
            let mut oscillators = Oscillators::new(periods);
            oscillators.start(tune / rate);
            let squares: Vec<[f64; 6]> = (0..rate as usize).map(|_| oscillators.tick()).collect();
            for (k, period) in periods.iter().enumerate() {
                let hz = tune / period;
                let square: Vec<f32> = squares.iter().map(|s| s[k] as f32).collect();
                let cents = 1200.0 * (period_frequency(&square, rate).unwrap() / hz).log2();
                // Whole periods, so the mean is the duty to a step's share.
                let whole = ((hz.floor() / hz) * rate).round() as usize;
                let mean: f64 = squares[..whole].iter().map(|s| s[k]).sum::<f64>() / whole as f64;
                let duty = mean / OSCILLATOR_V;
                assert!(
                    (cents.abs() < 1.0) && ((duty / DUTY - 1.0).abs() < 1e-3),
                    "oscillator {k}, tune {tune} at {fs} Hz: {cents} cents, duty {duty}"
                );
            }
        }
    }

    /// The network's gain from `input` to `output` against its analog response, at the heard
    /// frequencies from 100 Hz to 20 kHz for a line of `tune`: within 0.2 dB, the trapezoidal
    /// rule's warp of frequency taking up to 0.18 dB at 20 kHz at 8 × 44100 Hz.
    fn assert_meets_nodal_response(
        name: &str,
        net: &mut Linear,
        inputs: usize,
        outputs: usize,
        tune: f64,
    ) {
        for fs in RATES {
            let rate = circuit_rate(fs);
            net.start(tune / rate);
            for (input, step) in (0..inputs).flat_map(|input| (0..=46).map(move |k| (input, k))) {
                let heard = (100.0 * 2.0_f64.powf(f64::from(step) / 6.0)).min(20e3);
                for output in 0..outputs {
                    let [digital, analog] = net.gains(input, output, heard / tune);
                    let db = 20.0 * (digital / analog).log10();
                    assert!(
                        db.abs() < 0.2,
                        "{name} {input} to {output} at {heard} Hz, {fs} Hz: {db} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn the_band_passes_and_high_passes_meet_their_nodal_responses() {
        for (periods, tune) in BANKS {
            assert_meets_nodal_response("bank", &mut Bank::new(periods).net, 1, 2, tune);
        }
        for (name, settings) in [
            ("closed hat", &CLOSED_HAT),
            ("open hat", &OPEN_HAT),
            ("scintilla closed hat", &scintilla::CLOSED_HAT),
            ("scintilla open hat", &scintilla::OPEN_HAT),
        ] {
            assert_meets_nodal_response(name, &mut hat_output(settings), 1, 1, settings.tune);
        }
        for (name, s) in [
            ("crash", &CRASH),
            ("ride", &RIDE),
            ("scintilla ride", &scintilla::RIDE),
        ] {
            assert_meets_nodal_response(name, &mut cymbal_output(s.tone, s.level), 3, 1, s.tune);
        }
    }

    #[test]
    fn the_open_hat_rings_until_c60_reaches_0_6_v() {
        for (fs, settings) in RATES
            .into_iter()
            .flat_map(|fs| [(fs, &OPEN_HAT), (fs, &scintilla::OPEN_HAT)])
        {
            let tau = 10e-6 * (100e3 + settings.open.unwrap());
            let ring = (TRIGGER_S + tau * (15.0_f64 / (15.0 - 0.6)).ln()) / settings.tune;
            let rate = circuit_rate(fs);
            let mut hat = Hat::new(settings);
            hat.start(METAL_ACCENTS[3], 1.0 / rate);
            let steps = (0..(1.5 * ring * rate) as usize)
                .position(|_| {
                    hat.tick(0.0);
                    hat.c60 >= 0.6
                })
                .unwrap();
            let heard = steps as f64 / rate;
            assert!(
                (heard / ring - 1.0).abs() < 0.01,
                "at {fs} Hz: {heard} s against {ring} s"
            );
        }
    }
}
