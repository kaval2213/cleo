//! Nodal analysis of a small transistor network, one implicit Euler step a sample: resistors,
//! capacitors, Shockley diodes and Ebers–Moll transistors, solved by Newton's method over every
//! free node at once. A larger circuit is split into such networks where a junction or a large
//! impedance decouples them: each one reads its neighbours' nodes as held voltages and their
//! loads as injected currents.

use crate::math::exp;

/// The thermal voltage at 27 °C, in volts.
pub const VT: f64 = 0.02585;
/// A small-signal transistor's saturation current, in amperes.
pub const BJT_IS: f64 = 1e-14;
pub(crate) const BETA_F: f64 = 400.0;
/// Above this forward voltage a junction's voltage rises at most `JUNCTION_STEP` in one Newton
/// step, so its exponential converges; a junction going off moves freely.
pub(crate) const KNEE: f64 = 0.6;
pub(crate) const JUNCTION_STEP: f64 = 0.1;
/// Newton stops after a step under this, in volts: its error is then about the step's square over
/// `V_T`, 4e-11 V.
pub(crate) const TOLERANCE: f64 = 1e-6;
/// A junction's exponent beyond which its exponential goes on as its tangent: a held voltage's
/// jump would otherwise leave Newton a step of `n V_T` an iteration.
const EXP_LIMIT: f64 = 40.0;
pub(crate) const ITERATIONS: usize = 80;

/// A terminal: a free node below the network's `N`, a held one from `N`, or the ground.
pub type Terminal = u8;
pub const GROUND: Terminal = Terminal::MAX;

#[derive(Clone, Copy, Debug)]
pub enum Part {
    Resistor(Terminal, Terminal, f64),
    /// A resistor of the conductance in the solve's slot.
    Varying(Terminal, Terminal, usize),
    Capacitor(Terminal, Terminal, f64),
    Diode {
        anode: Terminal,
        cathode: Terminal,
        saturation: f64,
        emission: f64,
    },
    Bjt {
        base: Terminal,
        collector: Terminal,
        emitter: Terminal,
        beta_r: f64,
        pnp: bool,
    },
}

/// `N` free nodes among `M` terminals; `v` holds every terminal's voltage, the held ones as the
/// caller sets them before each solve.
pub struct Network<const N: usize, const M: usize> {
    parts: &'static [Part],
    dt: f64,
    pub v: [f64; M],
    previous: [f64; M],
}

/// e^x and its derivative, e^x continued by its tangent above `EXP_LIMIT`.
pub(crate) fn junction_exp(x: f64) -> (f64, f64) {
    let e = exp(x.min(EXP_LIMIT));
    (e * (1.0 + (x - EXP_LIMIT).max(0.0)), e)
}

fn at<const M: usize>(v: &[f64; M], terminal: Terminal) -> f64 {
    if terminal == GROUND {
        0.0
    } else {
        v[usize::from(terminal)]
    }
}

impl<const N: usize, const M: usize> Network<N, M> {
    pub fn new(parts: &'static [Part], dt: f64, initial: [f64; M]) -> Self {
        Self {
            parts,
            dt,
            v: initial,
            previous: initial,
        }
    }

    /// The current a part other than `Varying` draws from `terminal` into itself, by the solved
    /// voltages.
    pub fn current_into(&self, part: usize, terminal: Terminal) -> f64 {
        let mut f = [0.0; M];
        self.stamp(self.parts[part], &[], &mut f, None);
        f[usize::from(terminal)]
    }

    /// Advances one step: `conductances` fill the `Varying` slots, `injected` is the current each
    /// free node receives from outside the network.
    pub fn solve(&mut self, conductances: &[f64], injected: &[f64; N]) {
        for _ in 0..ITERATIONS {
            let mut f = [0.0; M];
            let mut jacobian = [[0.0; N]; N];
            for &part in self.parts {
                self.stamp(part, conductances, &mut f, Some(&mut jacobian));
            }
            let mut step: [f64; N] = std::array::from_fn(|i| injected[i] - f[i]);
            gauss(&mut jacobian, &mut step);
            let scale = self.parts.iter().fold(1.0_f64, |scale, part| match *part {
                Part::Diode { anode, cathode, .. } => {
                    scale.min(self.limit(&step, 1.0, anode, cathode))
                }
                Part::Bjt {
                    base,
                    collector,
                    emitter,
                    pnp,
                    ..
                } => {
                    let p = if pnp { -1.0 } else { 1.0 };
                    scale
                        .min(self.limit(&step, p, base, collector))
                        .min(self.limit(&step, p, base, emitter))
                }
                _ => scale,
            });
            for (v, s) in self.v.iter_mut().zip(step) {
                *v += scale * s;
            }
            if step.iter().all(|s| s.abs() < TOLERANCE) {
                break;
            }
        }
        self.previous = self.v;
    }

    /// The share of `step` that raises the junction from `a` to `b` (forward for `polarity` 1, its
    /// reverse for -1) at most `JUNCTION_STEP` above the larger of its voltage and `KNEE`.
    fn limit(&self, step: &[f64; N], polarity: f64, a: Terminal, b: Terminal) -> f64 {
        let of = |t: Terminal| step.get(usize::from(t)).copied().unwrap_or_default();
        let rise = polarity * (of(a) - of(b));
        let now = polarity * (at(&self.v, a) - at(&self.v, b));
        let ceiling = now.max(KNEE) + JUNCTION_STEP;
        if now + rise > ceiling {
            (ceiling - now) / rise
        } else {
            1.0
        }
    }

    /// Adds the part's currents out of each terminal to `f` and, given one, their derivatives by
    /// the free nodes to `jacobian`.
    fn stamp(
        &self,
        part: Part,
        conductances: &[f64],
        f: &mut [f64; M],
        mut jacobian: Option<&mut [[f64; N]; N]>,
    ) {
        let v = &self.v;
        let mut add = |node: Terminal, current: f64, slopes: &[(Terminal, f64)]| {
            if node == GROUND {
                return;
            }
            f[usize::from(node)] += current;
            if let Some(jacobian) = jacobian.as_deref_mut()
                && usize::from(node) < N
            {
                for &(by, slope) in slopes {
                    if (by != GROUND) && (usize::from(by) < N) {
                        jacobian[usize::from(node)][usize::from(by)] += slope;
                    }
                }
            }
        };
        let mut two_terminal = |a: Terminal, b: Terminal, current: f64, slope: f64| {
            add(a, current, &[(a, slope), (b, -slope)]);
            add(b, -current, &[(a, -slope), (b, slope)]);
        };
        match part {
            Part::Resistor(a, b, ohms) => {
                two_terminal(a, b, (at(v, a) - at(v, b)) / ohms, 1.0 / ohms);
            }
            Part::Varying(a, b, slot) => {
                let g = conductances.get(slot).copied().unwrap_or_default();
                two_terminal(a, b, (at(v, a) - at(v, b)) * g, g);
            }
            Part::Capacitor(a, b, farads) => {
                let g = farads / self.dt;
                let now = at(v, a) - at(v, b);
                let before = at(&self.previous, a) - at(&self.previous, b);
                two_terminal(a, b, g * (now - before), g);
            }
            Part::Diode {
                anode,
                cathode,
                saturation,
                emission,
            } => {
                let nvt = emission * VT;
                let (e, de) = junction_exp((at(v, anode) - at(v, cathode)) / nvt);
                two_terminal(
                    anode,
                    cathode,
                    saturation * (e - 1.0),
                    saturation * de / nvt,
                );
            }
            Part::Bjt {
                base,
                collector,
                emitter,
                beta_r,
                pnp,
            } => {
                // A PNP's currents are an NPN's of the negated voltages, negated.
                let p = if pnp { -1.0 } else { 1.0 };
                let (fe, dfe) = junction_exp(p * (at(v, base) - at(v, emitter)) / VT);
                let (fc, dfc) = junction_exp(p * (at(v, base) - at(v, collector)) / VT);
                let ic = BJT_IS * (fe - fc) - BJT_IS / beta_r * (fc - 1.0);
                let ib = BJT_IS / BETA_F * (fe - 1.0) + BJT_IS / beta_r * (fc - 1.0);
                let dic = (BJT_IS * dfe / VT, -BJT_IS * dfc / VT * (1.0 + 1.0 / beta_r));
                let dib = (BJT_IS * dfe / (BETA_F * VT), BJT_IS * dfc / (beta_r * VT));
                let die = (-dic.0 - dib.0, -dic.1 - dib.1);
                for (node, current, (by_be, by_bc)) in [
                    (base, ib, dib),
                    (collector, ic, dic),
                    (emitter, -ic - ib, die),
                ] {
                    add(
                        node,
                        p * current,
                        &[
                            (base, by_be + by_bc),
                            (collector, -by_bc),
                            (emitter, -by_be),
                        ],
                    );
                }
            }
        }
    }
}

/// Solves `a x = b` in place into `b`, by Gaussian elimination with partial pivoting.
pub fn gauss<const N: usize>(a: &mut [[f64; N]; N], b: &mut [f64; N]) {
    for column in 0..N {
        let pivot = (column..N)
            .max_by(|&i, &j| a[i][column].abs().total_cmp(&a[j][column].abs()))
            .unwrap_or(column);
        a.swap(column, pivot);
        b.swap(column, pivot);
        for row in column + 1..N {
            let factor = a[row][column] / a[column][column];
            for k in column..N {
                a[row][k] -= factor * a[column][k];
            }
            b[row] -= factor * b[column];
        }
    }
    for row in (0..N).rev() {
        let sum: f64 = (row + 1..N).map(|k| a[row][k] * b[k]).sum();
        b[row] = (b[row] - sum) / a[row][row];
    }
}

/// Newton's method over `N` unknowns from `x`: `f` gives the residuals at `x` and their
/// Jacobian. Each step is shortened so no unknown moves more than its `limits` entry (an
/// exponential junction's voltage), until every unknown's whole step is under `tolerance` or
/// after `iterations`.
pub fn dense_newton<const N: usize>(
    x: &mut [f64; N],
    limits: &[f64; N],
    tolerance: f64,
    iterations: usize,
    mut f: impl FnMut(&[f64; N]) -> ([f64; N], [[f64; N]; N]),
) {
    for _ in 0..iterations {
        let (residuals, mut jacobian) = f(x);
        let mut step = residuals.map(|r| -r);
        gauss(&mut jacobian, &mut step);
        let scale =
            (step.iter().zip(limits)).fold(1.0_f64, |scale, (s, limit)| scale.min(limit / s.abs()));
        for (x, s) in x.iter_mut().zip(step) {
            *x += scale * s;
        }
        if step.iter().all(|s| s.abs() < tolerance) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_rc_step_follows_implicit_euler() {
        const PARTS: &[Part] = &[Part::Resistor(1, 0, 1e3), Part::Capacitor(0, GROUND, 1e-6)];
        let dt = 1e-5;
        let mut network = Network::<1, 2>::new(PARTS, dt, [0.0, 1.0]);
        for n in 1..=200 {
            network.solve(&[], &[0.0]);
            let expected = 1.0 - (1.0 + dt / 1e-3_f64).powi(-n);
            assert!((network.v[0] - expected).abs() < 1e-12, "step {n}");
        }
    }

    #[test]
    fn a_diode_and_resistor_meet_shockley() {
        const PARTS: &[Part] = &[
            Part::Resistor(1, 0, 1e3),
            Part::Diode {
                anode: 0,
                cathode: GROUND,
                saturation: 2.52e-9,
                emission: 1.752,
            },
        ];
        let mut network = Network::<1, 2>::new(PARTS, 1e-5, [0.0, 5.0]);
        network.solve(&[], &[0.0]);
        let v = network.v[0];
        let diode = 2.52e-9 * ((v / (1.752 * VT)).exp() - 1.0);
        assert!((diode - (5.0 - v) / 1e3).abs() < 1e-12, "{v}");
    }

    #[test]
    fn an_emitter_follower_sits_one_vbe_below_its_base() {
        const PARTS: &[Part] = &[
            Part::Bjt {
                base: 1,
                collector: 2,
                emitter: 0,
                beta_r: 5.0,
                pnp: false,
            },
            Part::Resistor(0, GROUND, 10e3),
        ];
        let mut network = Network::<1, 3>::new(PARTS, 1e-5, [4.0, 5.0, 12.0]);
        network.solve(&[], &[0.0]);
        let ie = network.v[0] / 10e3;
        let vbe = VT * (ie / BJT_IS * BETA_F / (BETA_F + 1.0)).ln();
        assert!(
            (network.v[0] - (5.0 - vbe)).abs() < 1e-6,
            "{}",
            network.v[0]
        );
        assert!((network.current_into(1, 0) - ie).abs() < 1e-12);
    }

    #[test]
    fn dense_newton_finds_a_root_in_limited_steps() {
        // x² + y² = 4 and x = y, from far off: the first steps are cut to 0.5 in x.
        let mut x = [10.0, 0.0];
        let mut visited = Vec::new();
        dense_newton(&mut x, &[0.5, f64::INFINITY], 1e-12, 60, |&[a, b]| {
            visited.push(a);
            (
                [a * a + b * b - 4.0, a - b],
                [[2.0 * a, 2.0 * b], [1.0, -1.0]],
            )
        });
        let root = 2.0_f64.sqrt();
        assert!(
            ((x[0] - root).abs() < 1e-12) && ((x[1] - root).abs() < 1e-12),
            "{x:?}"
        );
        assert_eq!(visited[1], 9.5);
        assert!(visited.windows(2).all(|w| (w[0] - w[1]).abs() <= 0.5));
    }
}
