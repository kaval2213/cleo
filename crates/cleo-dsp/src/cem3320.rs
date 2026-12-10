//! Curtis's CEM3320 at four poles (the long data sheet of 1980): four stages, each a current gain
//! cell into its pole capacitor `C_P` and a buffer. A cell's input is a diode to ground, its
//! output `(I_REF − I_in) A_I0 e^(−V_C / V_T)`; the board makes each stage's node of `R_F` from
//! its own buffer and `R_C` from the stage before, so small-signal a stage is
//! `−(R_EQ / R_C) / (1 + s / ω)`. A stage is `C_P ċ = −g · floor(x)`, `x` the node's current
//! change from `I_REF` times `R_EQ`, `g = ω R_EQ C_P`; `floor` is the diode, which lets the cell's
//! input current fall to 0 and no lower, a softplus at `−R_EQ I_REF` whose knee is `V_T` seen
//! through the node. Each buffer follows its capacitor to its 12 Vpp swing. The resonance cell is
//! an OTA from pin 8 into stage A's node, its transconductance against pin 9's current read off
//! the sheet's Figure 6; less the stage's own `1 / R_EQ` it feeds back, saturating at the control
//! current. The chip's noise, −86 dB re its clipping, enters stage A's node.

use crate::Noise;
use crate::ir3109::{CORNER_LIMIT, solve_ladder};
use crate::math::{exp, softplus, tanh};
use std::f64::consts::PI;

/// A cell's quiescent input current, `(0.46 V_CC − 0.65 V) / 100 kΩ` at +15 V.
const I_REF: f64 = (0.46 * 15.0 - 0.65) / 100e3;
/// Each buffer's swing from its rest: 12 Vpp before it clips.
const SWING_V: f64 = 6.0;
/// Figure 6 fitted by a degenerated pair's law, `I / (56.1 mV + 432 Ω · I)`: within 5.4 % from
/// 20 to 300 µA.
const GM_VOLTS: f64 = 56.1e-3;
const GM_OHMS: f64 = 432.0;
/// The output noise at clipping's rms over this, as a current through `R_EQ`.
const NOISE_BELOW_CLIPPING: f64 = 19_952.623_149_688_8; // 10^(86 / 20)
const ITERATIONS: usize = 40;
/// Newton stops after a step under this, in volts, and takes none over `STEP_LIMIT`.
const TOLERANCE: f64 = 1e-10;
const STEP_LIMIT: f64 = 1.0;

/// The board's parts around the four stages.
#[derive(Clone, Copy, Debug)]
pub struct Cem3320Parts {
    /// `R_F` with the cell's reflected 1 MΩ.
    pub r_eq: f64,
    /// Stages B to D's gain `R_EQ / R_C`.
    pub beta: f64,
    /// The diode's knee seen through a stage's node, `V_T R_EQ (1/R_F + 1/R_C + 1/R_B)`.
    pub knee_v: f64,
}

#[derive(Clone, Debug)]
pub struct Cem3320 {
    parts: Cem3320Parts,
    rate: f64,
    /// The capacitors' voltages.
    c: [f64; 4],
    /// Each capacitor's `ċ` at the last sample, the trapezoid's history.
    slopes: [f64; 4],
    hiss: Option<Hiss>,
}

/// The chip's noise as a current into a stage's node of `R_EQ`: uniform, so its peak is `√3`
/// times its rms.
#[derive(Clone, Debug)]
pub struct Hiss {
    noise: Noise,
    peak_amps: f64,
}

impl Hiss {
    pub fn new(seed: u32, r_eq: f64) -> Self {
        Self {
            noise: Noise::new(seed),
            peak_amps: 3.0_f64.sqrt() * SWING_V / 2.0_f64.sqrt() / NOISE_BELOW_CLIPPING / r_eq,
        }
    }

    /// The next instant's current.
    pub fn amps(&mut self) -> f64 {
        self.peak_amps * f64::from(self.noise.next().expect("endless"))
    }
}

/// A cell's input current against its diode, as volts through `ohms`: `x` the node's current
/// change from `I_REF` times `ohms`, a softplus at `−ohms · I_REF` with the knee `knee_v`; and its
/// slope.
pub fn cell_floor(x: f64, ohms: f64, knee_v: f64) -> (f64, f64) {
    let floor_v = -ohms * I_REF;
    let z = (x - floor_v) / knee_v;
    (floor_v + knee_v * softplus(z), 1.0 / (1.0 + exp(-z)))
}

impl Cem3320 {
    /// `seed` `None` leaves out the chip's noise.
    pub fn new(parts: Cem3320Parts, rate: f64, seed: Option<u32>) -> Self {
        Self {
            parts,
            rate,
            c: [0.0; 4],
            slopes: [0.0; 4],
            hiss: seed.map(|seed| Hiss::new(seed, parts.r_eq)),
        }
    }

    /// Every capacitor discharged.
    pub const fn rest(&mut self) {
        self.c = [0.0; 4];
        self.slopes = [0.0; 4];
    }

    /// The resonance cell's transconductance at pin 9's current.
    pub const fn transconductance(i_cr: f64) -> f64 {
        i_cr / (GM_VOLTS + GM_OHMS * i_cr)
    }

    /// One sample with the stages' corner at `corner_hz`, `input_amps` into stage A's node and
    /// `i_cr` into pin 9, pin 8 at `pin8_gain` times OUT D plus `pin8_offset`; returns OUT D. The
    /// trapezoidal rule is prewarped at the corner; Newton starts from the last sample's solution.
    pub fn tick(
        &mut self,
        corner_hz: f64,
        input_amps: f64,
        i_cr: f64,
        pin8_gain: f64,
        pin8_offset: f64,
    ) -> f64 {
        let Cem3320Parts { r_eq, beta, knee_v } = self.parts;
        let hz = corner_hz.min(CORNER_LIMIT * self.rate);
        let omega = 2.0 * PI * hz;
        let g = (PI * hz / self.rate).tan();
        let half_step = g / omega;
        let hiss = (self.hiss.as_mut()).map_or(0.0, Hiss::amps);
        let x_in = r_eq * (input_amps + hiss);
        let floor = |x: f64| cell_floor(x, r_eq, knee_v);
        let gm = (Self::transconductance(i_cr) - 1.0 / r_eq).max(0.0);
        // the feedback into stage A's node, `−I_CR tanh(G v_8 / I_CR)`, in volts through R_EQ
        let feedback = |b4: f64| {
            if i_cr <= 0.0 {
                return (0.0, 0.0);
            }
            let t = tanh(gm * (pin8_gain * b4 + pin8_offset) / i_cr);
            (-r_eq * i_cr * t, -r_eq * gm * pin8_gain * (1.0 - t * t))
        };
        let nodes = |b: [f64; 4], fed: f64| {
            [
                x_in + fed + b[0],
                beta * b[0] + b[1],
                beta * b[1] + b[2],
                beta * b[2] + b[3],
            ]
        };
        let start: [f64; 4] = std::array::from_fn(|k| self.c[k] + half_step * self.slopes[k]);
        let mut c = self.c;
        for _ in 0..ITERATIONS {
            let (b, db) = (c.map(|c| buffer(c).0), c.map(|c| buffer(c).1));
            let (fed, d_fed) = feedback(b[3]);
            let (low, d_low): ([f64; 4], [f64; 4]) = {
                let x = nodes(b, fed).map(floor);
                (x.map(|x| x.0), x.map(|x| x.1))
            };
            let residual: [f64; 4] = std::array::from_fn(|k| c[k] - start[k] + g * low[k]);
            let step = solve_ladder(
                residual,
                std::array::from_fn(|k| 1.0 + g * d_low[k] * db[k]),
                [1, 2, 3].map(|k| g * d_low[k] * beta * db[k - 1]),
                g * d_low[0] * d_fed * db[3],
            )
            .map(|e| e.clamp(-STEP_LIMIT, STEP_LIMIT));
            for (c, e) in c.iter_mut().zip(step) {
                *c += e;
            }
            if step.iter().all(|e| e.abs() < TOLERANCE) {
                break;
            }
        }
        let b = c.map(|c| buffer(c).0);
        let x = nodes(b, feedback(b[3]).0);
        self.slopes = x.map(|x| -omega * floor(x).0);
        self.c = c;
        b[3]
    }
}

/// A buffer at its capacitor's `c`, `c / (1 + (c / 6 V)^8)^(1/8)`, and its slope.
pub fn buffer(c: f64) -> (f64, f64) {
    let r2 = (c / SWING_V) * (c / SWING_V);
    let r8 = (r2 * r2) * (r2 * r2);
    let root = (1.0 + r8).sqrt().sqrt().sqrt();
    (c / root, 1.0 / ((1.0 + r8) * root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::RATES;

    /// A board with no feedback path but its stages.
    const PARTS: Cem3320Parts = Cem3320Parts {
        r_eq: 90_909.090_909_090_9,
        beta: 90_909.090_909_090_9 / 91e3,
        knee_v: 0.058_772_810_522_810_53,
    };

    #[test]
    fn the_buffer_clips_at_6_v_and_is_0_48_percent_low_at_4_v() {
        assert!((buffer(4.0).0 / 4.0 - 0.995_23).abs() < 1e-4);
        assert!((buffer(100.0).0 - SWING_V).abs() < 1e-3);
        let h = 1e-6;
        let slope = (buffer(3.0 + h).0 - buffer(3.0 - h).0) / (2.0 * h);
        assert!((slope - buffer(3.0).1).abs() < 1e-8);
    }

    /// OUT D's gain in dB for a small sine current at `hz`, re `R_EQ β³`.
    fn gain_db(corner_hz: f64, hz: f64, rate: f64) -> f64 {
        let mut chip = Cem3320::new(PARTS, rate, None);
        let amplitude = 1e-6;
        let len = (rate * (24.0 / hz).max(0.05)) as usize;
        let (mut re, mut im) = (0.0, 0.0);
        for n in 0..len {
            let phase = 2.0 * PI * hz * n as f64 / rate;
            let y = chip.tick(corner_hz, amplitude * phase.sin(), 0.0, 0.0, 0.0);
            if n >= len / 2 {
                re += y * phase.cos();
                im += y * phase.sin();
            }
        }
        let count = (len - len / 2) as f64;
        let scale = PARTS.r_eq * PARTS.beta.powi(3) * amplitude;
        20.0 * ((re * re + im * im).sqrt() * 2.0 / count / scale).log10()
    }

    #[test]
    fn small_signal_is_four_poles_at_the_corner() {
        for fs in RATES {
            let rate = 4.0 * fs;
            for (corner_hz, ratio) in [(100.0, 0.5_f64), (1000.0, 1.0), (1000.0, 2.0), (10e3, 0.5)]
            {
                let expected = -40.0 * (1.0 + ratio * ratio).log10();
                let off = gain_db(corner_hz, corner_hz * ratio, rate) - expected;
                assert!(off.abs() < 0.1, "{fs} Hz, {corner_hz} Hz × {ratio}: {off}");
            }
        }
    }

    #[test]
    fn a_step_below_the_floor_slews_stage_a_at_the_corner_times_5_68_v() {
        for fs in RATES {
            let rate = 4.0 * fs;
            let corner_hz = 1000.0;
            let mut chip = Cem3320::new(PARTS, rate, None);
            // stage A's node far below the floor: its cell gives all of I_REF, ċ = ω · 5.68 V
            let mut last = chip.c[0];
            for n in 0..(0.05e-3 * rate) as usize {
                chip.tick(corner_hz, -100e-6, 0.0, 0.0, 0.0);
                if n > 2 {
                    let slew = (chip.c[0] - last) * rate;
                    let expected = 2.0 * PI * corner_hz * PARTS.r_eq * I_REF;
                    assert!((slew / expected - 1.0).abs() < 0.01, "{fs} Hz, {n}: {slew}");
                }
                last = chip.c[0];
            }
        }
    }
}
