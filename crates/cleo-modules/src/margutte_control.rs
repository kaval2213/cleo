//! Margutte's gate and envelope circuits at the sample rate: the gate's switch and its delay
//! (node N), the trigger's pulse, the filter's envelope (C62 through DECAY) and the amplifier's
//! envelope (C41, C42) with the transistor that sets the VCA's control current.
//!
//! Solved block after block, each a `Network` of its own, in the order the signal runs: the
//! gate, the trigger with C62's charge, the amplifier's envelope, the control current, C62's
//! discharge. A block reads the blocks before it at this sample as held voltages; the loads the
//! later blocks put on it (D36, D35, Q31's base, C62's discharge, Q38's base on C54) come one
//! sample late, as injected currents or a held voltage: each is small against its node's drive or
//! slow against the sample.

use cleo_dsp::nodal::{BJT_IS, GROUND, Network, Part, VT};

const VCC: f64 = 12.0;
/// IC16's reference, the CPU's logic level: GATE's high.
const REF: f64 = 5.333;
/// The transistors' reverse beta: they saturate as switches.
const BETA_R: f64 = 5.0;
const DIODE: (f64, f64) = (2.52e-9, 1.752);

const fn r(a: u8, b: u8, ohms: f64) -> Part {
    Part::Resistor(a, b, ohms)
}

const fn c(a: u8, b: u8, farads: f64) -> Part {
    Part::Capacitor(a, b, farads)
}

const fn d(anode: u8, cathode: u8) -> Part {
    Part::Diode {
        anode,
        cathode,
        saturation: DIODE.0,
        emission: DIODE.1,
    }
}

const fn bjt(base: u8, collector: u8, emitter: u8, pnp: bool) -> Part {
    Part::Bjt {
        base,
        collector,
        emitter,
        beta_r: BETA_R,
        pnp,
    }
}

// The gate: Q37 (R146 22k, R144 10k) pulls Q36's base (R142 10k, C72 10 µF to +12 V) through
// R143 10k; Q36's collector is node N on R145 10k. C54 0.047 µF from Q37's collector into R148.
mod gate {
    use super::{GROUND, Part, bjt, c, r};
    pub const B37: u8 = 0;
    pub const K: u8 = 1;
    pub const B36: u8 = 2;
    pub const N: u8 = 3;
    pub const X54: u8 = 4;
    pub const GATE: u8 = 5;
    pub const VCC: u8 = 6;
    pub const B38: u8 = 7;
    pub const PARTS: &[Part] = &[
        r(GATE, B37, 22e3),
        r(B37, GROUND, 10e3),
        bjt(B37, K, GROUND, false),
        r(K, B36, 10e3),
        r(B36, VCC, 10e3),
        c(B36, VCC, 10e-6),
        bjt(B36, N, VCC, true),
        r(N, GROUND, 10e3),
        // The line's leakage, so Q37's collector rests at +12 V without a load.
        r(VCC, K, 1e6),
        c(K, X54, 0.047e-6),
        r(X54, B38, 10e3),
    ];
}

// The trigger: Q38 (R148, R149 10k; R150 22 Ω and C55 47 µF its supply) pulses R151 22k at the
// gate's rise, charging C62 1 µF through D37 and R152 100 Ω.
mod trigger {
    use super::{GROUND, Part, bjt, c, d, r};
    pub const B38: u8 = 0;
    pub const S38: u8 = 1;
    pub const P: u8 = 2;
    pub const D37: u8 = 3;
    pub const MEG: u8 = 4;
    pub const X54: u8 = 5;
    pub const VCC: u8 = 6;
    pub const PARTS: &[Part] = &[
        r(X54, B38, 10e3),
        r(B38, S38, 10e3),
        r(VCC, S38, 22.0),
        c(S38, GROUND, 47e-6),
        bjt(B38, P, S38, true),
        r(P, GROUND, 22e3),
        d(P, D37),
        r(D37, MEG, 100.0),
        c(MEG, GROUND, 1e-6),
    ];
}

// The amplifier's envelope: the pulse charges C41 0.1 µF through D36 and R134 22k; Q32 (R130,
// R132 100 Ω) empties C42 1 µF, which R123 1.5M refills from +12 V.
mod veg {
    use super::{GROUND, Part, bjt, c, d, r};
    pub const D36: u8 = 0;
    pub const B32: u8 = 1;
    pub const C32: u8 = 2;
    pub const E32: u8 = 3;
    pub const VEG: u8 = 4;
    pub const P: u8 = 5;
    pub const VCC: u8 = 6;
    pub const DIODE: usize = 0;
    pub const PARTS: &[Part] = &[
        d(P, D36),
        r(D36, B32, 22e3),
        c(B32, GROUND, 0.1e-6),
        bjt(B32, C32, E32, false),
        r(E32, GROUND, 100.0),
        r(C32, VEG, 100.0),
        c(VEG, GROUND, 1e-6),
        r(VCC, VEG, 1.5e6),
    ];
}

// The control current: Q31 (2SA733) at C42 through R131 220k, R133 2.2k and D35 from node N into
// IC15's pin 1, its current mirror's diode-connected transistor to ground, which only sinks.
mod iabc {
    use super::{BJT_IS, GROUND, Part, bjt, d, r};
    pub const A35: u8 = 0;
    pub const E31: u8 = 1;
    pub const C31: u8 = 2;
    pub const N: u8 = 3;
    pub const VEG: u8 = 4;
    pub const DIODE: usize = 0;
    pub const Q31: usize = 2;
    pub const PARTS: &[Part] = &[
        d(N, A35),
        r(A35, E31, 2.2e3 + 220e3),
        bjt(VEG, C31, E31, true),
        Part::Diode {
            anode: C31,
            cathode: GROUND,
            saturation: BJT_IS,
            emission: 1.0,
        },
    ];
}

// The filter envelope's discharge: C62 through R138 68k and DECAY (VR6, 1M A, a rheostat) into
// D28, D29 and D26 to ground, D26 held on by R117 22k from the reference.
mod decay {
    use super::{GROUND, Part, d, r};
    pub const R138: u8 = 0;
    pub const D28: u8 = 1;
    pub const D29: u8 = 2;
    pub const D26: u8 = 3;
    pub const MEG: u8 = 4;
    pub const REF: u8 = 5;
    pub const R138_PART: usize = 0;
    pub const PARTS: &[Part] = &[
        r(MEG, R138, 68e3),
        Part::Varying(R138, D28, 0),
        d(D28, D29),
        d(D29, D26),
        r(REF, D26, 22e3),
        d(D26, GROUND),
    ];
}

/// An A (audio) taper's resistance share from the wiper to its low end: exponential, 15 % at the
/// middle.
pub(crate) fn taper_a(p: f64) -> f64 {
    let k = (1.0_f64 / 0.15 - 1.0).powi(2);
    (k.powf(p) - 1.0) / (k - 1.0)
}

/// DECAY's rheostat at its end or shorted: an ohm, so its conductance stays finite.
const SHORTED_SIEMENS: f64 = 1.0;

/// The time the circuits settle from their rest's estimate when built.
const SETTLE_S: f64 = 0.1;

pub(crate) struct Control {
    gate: Network<5, 8>,
    trigger: Network<5, 7>,
    veg: Network<5, 7>,
    iabc: Network<3, 5>,
    decay: Network<4, 6>,
    /// DECAY's conductance.
    decay_siemens: f64,
}

impl Control {
    /// The circuits at rest with GATE low; `decay` is DECAY's position 0–1.
    pub(crate) fn new(fs: f64, decay: f32) -> Self {
        let dt = 1.0 / fs;
        let mut control = Self {
            gate: Network::new(gate::PARTS, dt, [0.0, VCC, VCC, 0.0, VCC, 0.0, VCC, VCC]),
            trigger: Network::new(trigger::PARTS, dt, [VCC, VCC, 0.0, 0.0, 1.2, VCC, VCC]),
            veg: Network::new(veg::PARTS, dt, [0.0, 0.0, 0.0, 0.0, VCC - 0.1, 0.0, VCC]),
            iabc: Network::new(iabc::PARTS, dt, [0.0; 5]),
            decay: Network::new(decay::PARTS, dt, [1.2, 1.2, 0.85, 0.51, 1.2, REF]),
            decay_siemens: 0.0,
        };
        control.set_decay(decay);
        for _ in 0..(SETTLE_S * fs) as usize {
            control.tick(false, false);
        }
        control
    }

    pub(crate) fn set_decay(&mut self, p: f32) {
        self.decay_siemens = 1.0 / (1e6 * taper_a(f64::from(p))).max(1.0 / SHORTED_SIEMENS);
    }

    /// Node N, the VCA's gate.
    pub(crate) fn n(&self) -> f64 {
        self.gate.v[usize::from(gate::N)]
    }

    /// C62, the filter envelope's capacitor.
    pub(crate) fn meg(&self) -> f64 {
        self.trigger.v[usize::from(trigger::MEG)]
    }

    /// Advances a sample with the CPU's GATE high or low; an accent shorts DECAY (IC12B). Returns
    /// the VCA's control current in amperes, which the mirror only sinks.
    pub(crate) fn tick(&mut self, gate_high: bool, accented: bool) -> f64 {
        let d35 = self.iabc.current_into(iabc::DIODE, iabc::N);
        let q31_base = self.iabc.current_into(iabc::Q31, iabc::VEG);
        let d36 = self.veg.current_into(veg::DIODE, veg::P);
        let r138 = self.decay.current_into(decay::R138_PART, decay::MEG);

        self.gate.v[usize::from(gate::GATE)] = if gate_high { REF } else { 0.0 };
        self.gate.v[usize::from(gate::B38)] = self.trigger.v[usize::from(trigger::B38)];
        self.gate.solve(&[], &[0.0, 0.0, 0.0, -d35, 0.0]);

        self.trigger.v[usize::from(trigger::X54)] = self.gate.v[usize::from(gate::X54)];
        self.trigger.solve(&[], &[0.0, 0.0, -d36, 0.0, -r138]);

        self.veg.v[usize::from(veg::P)] = self.trigger.v[usize::from(trigger::P)];
        self.veg.solve(&[], &[0.0, 0.0, 0.0, 0.0, -q31_base]);

        self.iabc.v[usize::from(iabc::N)] = self.n();
        self.iabc.v[usize::from(iabc::VEG)] = self.veg.v[usize::from(veg::VEG)];
        self.iabc.solve(&[], &[0.0; 3]);

        self.decay.v[usize::from(decay::MEG)] = self.meg();
        let decay = if accented {
            SHORTED_SIEMENS
        } else {
            self.decay_siemens
        };
        self.decay.solve(&[decay], &[0.0; 4]);

        let pin = self.iabc.v[usize::from(iabc::C31)];
        (BJT_IS * (cleo_dsp::math::exp(pin / VT) - 1.0)).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::margutte_vcf::MEG_DROP;
    use cleo_dsp::test_util::RATES;

    struct Run {
        fs: f64,
        n: Vec<f64>,
        meg: Vec<f64>,
        iabc: Vec<f64>,
    }

    /// GATE high for `high_s` from the start, then low until `len_s`, accented throughout or not.
    fn run(fs: f64, decay: f32, accented: bool, high_s: f64, len_s: f64) -> Run {
        let mut control = Control::new(fs, decay);
        let high = (high_s * fs) as usize;
        let mut run = Run {
            fs,
            n: vec![],
            meg: vec![],
            iabc: vec![],
        };
        for k in 0..(len_s * fs) as usize {
            run.iabc.push(control.tick(k < high, accented));
            run.n.push(control.n());
            run.meg.push(control.meg());
        }
        run
    }

    impl Run {
        fn ms(&self, samples: usize) -> f64 {
            1000.0 * samples as f64 / self.fs
        }

        /// The first sample from `from` where the control current is under `ratio` of `reference`.
        fn iabc_under(&self, from: usize, reference: f64, ratio: f64) -> usize {
            from + self.iabc[from..]
                .iter()
                .position(|&i| i < ratio * reference)
                .unwrap()
        }
    }

    fn assert_within_1_percent(measured: f64, stated: f64, what: &str, fs: f64) {
        assert!(
            (measured / stated - 1.0).abs() < 0.01,
            "{what} at {fs} Hz: {measured} against {stated}"
        );
    }

    #[test]
    fn node_n_opens_5_7_ms_after_gate_and_the_vca_closes_14_ms_after_it_falls() {
        for fs in RATES {
            let run = run(fs, 0.0, false, 0.1, 0.15);
            let opens = run.n.iter().position(|&n| n > 6.0).unwrap();
            assert_within_1_percent(run.ms(opens), 5.7, "node N above 6 V", fs);
            let falls = (0.1 * fs) as usize;
            let closed = run.iabc_under(falls, run.iabc[falls - 1], 1e-3);
            assert_within_1_percent(run.ms(closed - falls), 14.0, "-60 dB", fs);
        }
    }

    #[test]
    fn veg_gives_47_7_ua_at_10_ms_and_falls_60_db_by_4_92_s_with_the_gate_held() {
        for fs in RATES {
            let run = run(fs, 0.0, false, 5.1, 5.1);
            let at_10_ms = run.iabc[(0.01 * fs) as usize];
            assert_within_1_percent(at_10_ms * 1e6, 47.7, "Iabc at 10 ms", fs);
            let peak = run.iabc.iter().copied().fold(0.0, f64::max);
            let gone = run.iabc_under((0.05 * fs) as usize, peak, 1e-3);
            assert_within_1_percent(run.ms(gone), 4917.0, "-60 dB", fs);
        }
    }

    #[test]
    fn meg_line_falls_to_10_percent_by_decay_and_in_168_ms_accented() {
        let cases = [
            (0.0, false, 168.0, 0.4),
            (0.25, false, 273.0, 0.5),
            (0.5, false, 517.0, 0.8),
            (0.75, false, 1083.0, 1.4),
            (1.0, false, 2397.0, 2.7),
            (1.0, true, 168.0, 0.4),
        ];
        for fs in RATES {
            for (decay, accented, stated_ms, len_s) in cases {
                let run = run(fs, decay, accented, 0.1, len_s);
                let line: Vec<f64> = run.meg.iter().map(|m| (m - MEG_DROP).max(0.0)).collect();
                let (top, &peak) = (line.iter().enumerate())
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .unwrap();
                let low = top + line[top..].iter().position(|&l| l < 0.1 * peak).unwrap();
                let what = format!("DECAY {decay} accented {accented}: to 10 %");
                assert_within_1_percent(run.ms(low - top), stated_ms, &what, fs);
            }
        }
    }
}
