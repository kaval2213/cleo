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

use crate::margutte_vcf::{MEG_DROP, cutoff_current};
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

// The accent's two paths from ACCENT's wiper (VR7, 50k B, pin 1 to ground; IC12A, 4066 pins 1
// and 2, puts the MEG line on its top while accented, together its upper part): R119 47k onto C36
// 0.033 µF, R120 22k and D27 into IC15's pin 1, held; and D24, R46 47k into RESONANCE's second
// gang (VR4, pin 1; pin 3 on C13 1 µF), its wiper through R72 100k into Q10's base, which R71 2.2k
// ties to the base's node without R72's current, held.
mod accent {
    use super::{GROUND, Part, c, d, r};
    pub const W7: u8 = 0;
    pub const X36: u8 = 1;
    pub const A27: u8 = 2;
    pub const K24: u8 = 3;
    pub const A: u8 = 4;
    pub const W: u8 = 5;
    pub const C13: u8 = 6;
    pub const M: u8 = 7;
    pub const LINE: u8 = 8;
    pub const PIN1: u8 = 9;
    pub const M0: u8 = 10;
    pub const R120: f64 = 22e3;
    pub const R72: f64 = 100e3;
    pub const PARTS: &[Part] = &[
        Part::Varying(LINE, W7, 0),
        Part::Varying(W7, GROUND, 1),
        r(W7, X36, 47e3),
        c(X36, GROUND, 0.033e-6),
        r(X36, A27, R120),
        d(A27, PIN1),
        d(W7, K24),
        r(K24, A, 47e3),
        Part::Varying(A, W, 2),
        Part::Varying(W, C13, 3),
        c(C13, GROUND, 1e-6),
        r(W, M, R72),
        r(M, M0, 2.2e3),
    ];
}

/// The current IC15's pin 1 is taken at, its mirror's diode: within 30 mV over the accent's range.
const PIN1_AMPERES: f64 = 50e-6;
/// IC12A's on resistance.
const SWITCH_OHMS: f64 = 10.0;

/// A 50k pot's part, an ohm at its end.
fn pot_ohms(share: f64) -> f64 {
    (50e3 * share).max(1.0)
}

/// The accent's level and sweep paths with the ladder's current they set: solved with
/// `cutoff_current` one round a sample, the network holding Q10's base from the sample before.
pub(crate) struct AccentPaths {
    network: Network<8, 11>,
    /// Q10's base less R72's drop across R71, from the last `cutoff_current`.
    m0: f64,
}

impl AccentPaths {
    /// At rest for C62 at `meg` and Q10's base at `m0`: C13 sits at the base.
    pub(crate) fn new(fs: f64, meg: f64, m0: f64) -> Self {
        let line = (meg - MEG_DROP).max(0.0);
        let pin1 = VT * (PIN1_AMPERES / BJT_IS).ln();
        let initial = [0.0, 0.0, pin1, m0, m0, m0, m0, m0, line, pin1, m0];
        Self {
            network: Network::new(accent::PARTS, 1.0 / fs, initial),
            m0,
        }
    }

    /// Advances a sample from C62's voltage, the accent latch and the ACCENT, CUTOFF, ENV MOD and
    /// RESONANCE positions 0–1. Returns D27's current into IC15's pin 1 and the ladder's `I_f`.
    pub(crate) fn tick(
        &mut self,
        meg: f64,
        accented: bool,
        level: f64,
        cutoff: f64,
        env_mod: f64,
        resonance: f64,
    ) -> (f64, f64) {
        let v = &mut self.network.v;
        v[usize::from(accent::LINE)] = (meg - MEG_DROP).max(0.0);
        v[usize::from(accent::M0)] = self.m0;
        let switch = if accented {
            1.0 / (SWITCH_OHMS + pot_ohms(1.0 - level))
        } else {
            0.0
        };
        let conductances = [
            switch,
            1.0 / pot_ohms(level),
            1.0 / pot_ohms(resonance),
            1.0 / pot_ohms(1.0 - resonance),
        ];
        self.network.solve(&conductances, &[0.0; 8]);
        let (i_f, m0) = cutoff_current(cutoff, env_mod, meg, self.i72());
        self.m0 = m0;
        let v = &self.network.v;
        let d27 =
            (v[usize::from(accent::X36)] - v[usize::from(accent::A27)]).max(0.0) / accent::R120;
        (d27, i_f)
    }

    /// R72's current into Q10's base.
    fn i72(&self) -> f64 {
        let v = &self.network.v;
        (v[usize::from(accent::W)] - v[usize::from(accent::M)]) / accent::R72
    }

    #[cfg(test)]
    fn c13(&self) -> f64 {
        self.network.v[usize::from(accent::C13)]
    }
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
    use crate::margutte_vcf::ladder_hz;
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

    /// A sixteenth at 130 BPM, in samples.
    fn sixteenth(fs: f64) -> usize {
        (60.0 / 130.0 / 4.0 * fs).round() as usize
    }

    fn accent_paths(fs: f64, control: &Control, cutoff: f64, env_mod: f64) -> AccentPaths {
        let (_, m0) = cutoff_current(cutoff, env_mod, control.meg(), 0.0);
        AccentPaths::new(fs, control.meg(), m0)
    }

    /// Six sixteenths at 130 BPM from GATE's rise, the first four accented, GATE high for half of
    /// each; DECAY, CUTOFF and ENV MOD 0.5. Per sample: the VEG's current, D27's and `I_f`.
    fn accented_sixteenths(fs: f64, level: f64, resonance: f64) -> Vec<(f64, f64, f64)> {
        let step = sixteenth(fs);
        let mut control = Control::new(fs, 0.5);
        let mut paths = accent_paths(fs, &control, 0.5, 0.5);
        (0..6 * step)
            .map(|k| {
                let accented = k < 4 * step;
                let veg = control.tick(k % step < step / 2, accented);
                let (d27, i_f) = paths.tick(control.meg(), accented, level, 0.5, 0.5, resonance);
                (veg, d27, i_f)
            })
            .collect()
    }

    #[test]
    fn accent_lifts_the_vca_s_peak_and_its_gate_end_by_its_level() {
        let db = |a: f64, b: f64| 20.0 * (a / b).log10();
        let cases = [(0.0, 0.0, 0.0), (0.5, 5.47, 2.55), (1.0, 10.81, 6.38)];
        for fs in RATES {
            let step = sixteenth(fs);
            for (level, peak_db, end_db) in cases {
                let run = accented_sixteenths(fs, level, 0.5);
                let first = &run[..step];
                let veg = first.iter().map(|s| s.0).fold(0.0, f64::max);
                let peak = first.iter().map(|s| s.0 + s.1).fold(0.0, f64::max);
                let (end_veg, end_d27) = (first[step / 2].0, first[step / 2].1);
                assert_within_1_percent(veg * 1e6, 48.6, "the VEG's peak", fs);
                let (peak, end) = (db(peak, veg), db(end_veg + end_d27, end_veg));
                let at = format!("ACCENT {level} at {fs} Hz: {peak:.2} dB, {end:.2} dB");
                assert!((peak - peak_db).abs() < 0.1, "{at}");
                assert!((end - end_db).abs() < 0.1, "{at}");
            }
        }
    }

    /// The ladder's natural frequency at its peak in each sixteenth, ACCENT 1.
    #[test]
    fn accents_in_a_row_raise_the_ladder_step_by_step_by_resonance() {
        let table = [
            (0.0, [8867.0, 11250.0, 12169.0, 12502.0, 1844.0, 1366.0]),
            (0.5, [3218.0, 4494.0, 4918.0, 5041.0, 1808.0, 1304.0]),
            (1.0, [1675.0, 2238.0, 2373.0, 2399.0, 1798.0, 1243.0]),
        ];
        for fs in RATES {
            for (resonance, peaks) in table {
                let run = accented_sixteenths(fs, 1.0, resonance);
                for (k, (step, stated)) in run.chunks(sixteenth(fs)).zip(peaks).enumerate() {
                    let i_f = step.iter().map(|s| s.2).fold(0.0, f64::max);
                    let what = format!("RESONANCE {resonance}, step {}: Hz", k + 1);
                    assert_within_1_percent(ladder_hz(i_f), stated, &what, fs);
                }
            }
        }
    }

    #[test]
    fn at_accent_0_an_accent_adds_no_current_and_leaves_r72_s() {
        let fs = 44100.0;
        let step = sixteenth(fs);
        for resonance in [0.0, 1.0] {
            let mut control = Control::new(fs, 0.5);
            let mut paths = [(); 2].map(|()| accent_paths(fs, &control, 0.5, 0.5));
            for k in 0..4 * step {
                control.tick(k % step < step / 2, false);
                let (d27, _) = paths[0].tick(control.meg(), true, 0.0, 0.5, 0.5, resonance);
                paths[1].tick(control.meg(), false, 0.0, 0.5, 0.5, resonance);
                let (accented, plain) = (paths[0].i72(), paths[1].i72());
                let at = format!("RESONANCE {resonance}, sample {k}: {accented} against {plain} A");
                assert_eq!(d27, 0.0, "{at}");
                assert!((accented - plain).abs() < 1e-12, "{at}");
            }
        }
    }

    /// Sixteen accented sixteenths with GATE held, as slid steps, then four with GATE low, at the
    /// controls' ends; C13 charges only through D24 from ACCENT's wiper.
    #[test]
    fn c13_stays_under_the_meg_line_s_peak_and_every_value_finite() {
        let fs = 44100.0;
        let step = sixteenth(fs);
        // ACCENT, RESONANCE, CUTOFF, ENV MOD, DECAY.
        let rows = [
            (1.0, 1.0, 1.0, 1.0, 1.0),
            (1.0, 1.0, 0.0, 0.0, 0.0),
            (1.0, 0.0, 1.0, 1.0, 0.0),
            (1.0, 0.0, 0.0, 0.0, 1.0),
            (0.0, 1.0, 0.0, 1.0, 1.0),
        ];
        for (level, resonance, cutoff, env_mod, decay) in rows {
            let mut control = Control::new(fs, decay as f32);
            let mut paths = accent_paths(fs, &control, cutoff, env_mod);
            let (mut line_peak, mut c13_peak) = (0.0_f64, 0.0_f64);
            for k in 0..20 * step {
                let held = k < 16 * step;
                let veg = control.tick(held, held);
                let meg = control.meg();
                let (d27, i_f) = paths.tick(meg, held, level, cutoff, env_mod, resonance);
                let at = format!(
                    "ACCENT {level} RESONANCE {resonance} CUTOFF {cutoff} ENV MOD {env_mod} \
                     DECAY {decay}, sample {k}"
                );
                assert!(
                    veg.is_finite() && d27.is_finite() && i_f.is_finite(),
                    "{at}"
                );
                line_peak = line_peak.max(meg - MEG_DROP);
                c13_peak = c13_peak.max(paths.c13());
            }
            assert!(
                c13_peak < line_peak,
                "ACCENT {level} RESONANCE {resonance}: C13 {c13_peak} V, the line {line_peak} V"
            );
        }
    }
}
