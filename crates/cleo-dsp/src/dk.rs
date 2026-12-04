//! A nonlinear network by the DK method (Yeh, Abel and Smith, "Automated Physical Modeling of
//! Nonlinear Audio Circuits for Real-Time Audio Effects — Part I", IEEE TASLP, 2010): resistors,
//! capacitors by implicit Euler, ideal op amps, held input voltages, switches, Shockley diodes and
//! Ebers–Moll transistors. The linear part is condensed at its step, one LU solve for each set of
//! the switches' states, into the update of the capacitors' voltages and the junctions' matrices;
//! Newton's method then runs over the junctions' voltages only. The same equations as the network
//! solved whole by nodal analysis, so the same samples to rounding.

use crate::linear::eliminate;
use crate::nodal::{
    BETA_F, BJT_IS, GROUND, ITERATIONS, JUNCTION_STEP, KNEE, TOLERANCE, Terminal, VT, gauss,
    junction_exp,
};

#[derive(Clone, Copy, Debug)]
pub enum Element {
    Resistor(Terminal, Terminal, f64),
    Capacitor(Terminal, Terminal, f64),
    /// The next input: the terminal held at its volts.
    Source(Terminal),
    /// An ideal op amp: its output holds `plus` and `minus` equal.
    OpAmp {
        plus: Terminal,
        minus: Terminal,
        out: Terminal,
    },
    /// The next switch: `closed` ohms while it is closed, else `open`.
    Switch {
        a: Terminal,
        b: Terminal,
        closed: f64,
        open: f64,
    },
    Diode {
        anode: Terminal,
        cathode: Terminal,
        saturation: f64,
        emission: f64,
    },
    /// Two junctions: base to emitter, then base to collector.
    Bjt {
        base: Terminal,
        collector: Terminal,
        emitter: Terminal,
        beta_r: f64,
        pnp: bool,
    },
}

#[derive(Clone, Copy, Debug)]
enum Junction {
    Diode {
        port: usize,
        saturation: f64,
        nvt: f64,
    },
    Bjt {
        port: usize,
        beta_r: f64,
        polarity: f64,
    },
}

/// `K` junction voltages: a diode's one, a transistor's two.
pub struct Dk<const K: usize> {
    parts: Vec<Element>,
    /// Each junction voltage's terminals, positive side first.
    junction_ends: [(Terminal, Terminal); K],
    /// Each junction voltage's sign when it conducts: a PNP's are negative.
    forward: [f64; K],
    junctions: Vec<Junction>,
    outputs: Vec<Terminal>,
    nodes: usize,
    inputs: usize,
    capacitors: usize,
    switches: usize,
    /// The nodal system's unknowns: the nodes' volts, the sources' and op amps' currents.
    size: usize,
    dt: f64,
    /// For each set of switch states, row-major: the junction voltages, the capacitors' next
    /// voltages and the outputs (rows) by the capacitors' voltages, the inputs and the junctions'
    /// currents (columns).
    condensed: Vec<f64>,
    /// The capacitors' voltages.
    state: Vec<f64>,
    next: Vec<f64>,
    /// The junction voltages, Newton's start at the next step.
    junction_volts: [f64; K],
    /// The nodal system and its right sides while condensing.
    system: Vec<f64>,
}

fn index(terminal: Terminal) -> Option<usize> {
    (terminal != GROUND).then_some(usize::from(terminal))
}

/// Each junction's currents from its positive terminal to its negative one and their slopes by
/// the junction voltages, which form blocks on the diagonal.
fn currents<const K: usize>(junctions: &[Junction], volts: &[f64; K]) -> ([f64; K], [[f64; K]; K]) {
    let (mut current, mut slope) = ([0.0; K], [[0.0; K]; K]);
    for &junction in junctions {
        match junction {
            Junction::Diode {
                port,
                saturation,
                nvt,
            } => {
                let (e, de) = junction_exp(volts[port] / nvt);
                current[port] = saturation * (e - 1.0);
                slope[port][port] = saturation * de / nvt;
            }
            Junction::Bjt {
                port,
                beta_r,
                polarity,
            } => {
                // A PNP's currents are an NPN's of the negated voltages, negated.
                let (fe, dfe) = junction_exp(polarity * volts[port] / VT);
                let (fc, dfc) = junction_exp(polarity * volts[port + 1] / VT);
                let ic = BJT_IS * (fe - fc) - BJT_IS / beta_r * (fc - 1.0);
                let ib = BJT_IS / BETA_F * (fe - 1.0) + BJT_IS / beta_r * (fc - 1.0);
                let dic = (BJT_IS * dfe / VT, -BJT_IS * dfc / VT * (1.0 + 1.0 / beta_r));
                let dib = (BJT_IS * dfe / (BETA_F * VT), BJT_IS * dfc / (beta_r * VT));
                // Base to emitter carries the emitter's current, base to collector the
                // collector's reversed.
                current[port] = polarity * (ib + ic);
                current[port + 1] = -polarity * ic;
                slope[port][port] = dib.0 + dic.0;
                slope[port][port + 1] = dib.1 + dic.1;
                slope[port + 1][port] = -dic.0;
                slope[port + 1][port + 1] = -dic.1;
            }
        }
    }
    (current, slope)
}

impl<const K: usize> Dk<K> {
    /// The network of `parts` read at `outputs`; `start` sets its step. Off the audio thread.
    pub fn new(parts: &[Element], outputs: &[Terminal]) -> Self {
        let mut junction_ends = Vec::new();
        let mut forward = [0.0; K];
        let mut junctions = Vec::new();
        for part in parts {
            match *part {
                Element::Diode {
                    anode,
                    cathode,
                    saturation,
                    emission,
                } => {
                    forward[junction_ends.len()] = 1.0;
                    junctions.push(Junction::Diode {
                        port: junction_ends.len(),
                        saturation,
                        nvt: emission * VT,
                    });
                    junction_ends.push((anode, cathode));
                }
                Element::Bjt {
                    base,
                    collector,
                    emitter,
                    beta_r,
                    pnp,
                } => {
                    let polarity = if pnp { -1.0 } else { 1.0 };
                    forward[junction_ends.len()] = polarity;
                    forward[junction_ends.len() + 1] = polarity;
                    junctions.push(Junction::Bjt {
                        port: junction_ends.len(),
                        beta_r,
                        polarity,
                    });
                    junction_ends.extend([(base, emitter), (base, collector)]);
                }
                _ => {}
            }
        }
        let junction_ends: [(Terminal, Terminal); K] =
            junction_ends
                .try_into()
                .unwrap_or_else(|junction_ends: Vec<_>| {
                    panic!("{} junction voltages, not {K}", junction_ends.len())
                });
        let terminals = parts.iter().flat_map(|part| match *part {
            Element::Resistor(a, b, _)
            | Element::Capacitor(a, b, _)
            | Element::Switch { a, b, .. }
            | Element::Diode {
                anode: a,
                cathode: b,
                ..
            } => vec![a, b],
            Element::Source(a) => vec![a],
            Element::OpAmp { plus, minus, out } => vec![plus, minus, out],
            Element::Bjt {
                base,
                collector,
                emitter,
                ..
            } => vec![base, collector, emitter],
        });
        let nodes = terminals.filter_map(index).max().map_or(0, |last| last + 1);
        let count = |f: fn(&Element) -> bool| parts.iter().filter(|part| f(part)).count();
        let inputs = count(|part| matches!(part, Element::Source(_)));
        let capacitors = count(|part| matches!(part, Element::Capacitor(..)));
        let opamps = count(|part| matches!(part, Element::OpAmp { .. }));
        let switches = count(|part| matches!(part, Element::Switch { .. }));
        let size = nodes + inputs + opamps;
        let mut network = Self {
            parts: parts.to_vec(),
            junction_ends,
            forward,
            junctions,
            outputs: outputs.to_vec(),
            nodes,
            inputs,
            capacitors,
            switches,
            size,
            dt: 0.0,
            condensed: Vec::new(),
            state: vec![0.0; capacitors],
            next: vec![0.0; capacitors],
            junction_volts: [0.0; K],
            system: Vec::new(),
        };
        network.condensed = vec![0.0; (1 << switches) * network.rows() * network.columns()];
        network.system = vec![0.0; size * (size + network.columns())];
        network
    }

    fn rows(&self) -> usize {
        K + self.capacitors + self.outputs.len()
    }

    fn columns(&self) -> usize {
        self.capacitors + self.inputs + K
    }

    /// Back at rest, every capacitor empty and every node at 0 V, for steps of `dt`; condensed
    /// again only when `dt` changes. No allocation.
    pub fn start(&mut self, dt: f64) {
        if dt.to_bits() != self.dt.to_bits() {
            self.dt = dt;
            for closed in 0..1 << self.switches {
                self.condense(closed);
            }
        }
        self.state.fill(0.0);
        self.junction_volts = [0.0; K];
    }

    /// As `start`, but with the nodes of `rest` at their volts and every other at 0 V: the
    /// capacitors charged across them, Newton's first start at their junction voltages. For a
    /// network whose rest is not 0 V (a capacitor charged by a junction's bias).
    pub fn start_at(&mut self, dt: f64, rest: &[(Terminal, f64)]) {
        self.start(dt);
        let volts = |terminal: Terminal| {
            rest.iter()
                .find(|&&(node, _)| node == terminal)
                .map_or(0.0, |&(_, volts)| volts)
        };
        let capacitors = self.parts.iter().filter_map(|part| match *part {
            Element::Capacitor(a, b, _) => Some((a, b)),
            _ => None,
        });
        for (charge, (a, b)) in self.state.iter_mut().zip(capacitors) {
            *charge = volts(a) - volts(b);
        }
        for (junction, &(a, b)) in self.junction_volts.iter_mut().zip(&self.junction_ends) {
            *junction = volts(a) - volts(b);
        }
    }

    /// Solves the nodal equations `G v + Nᵀ i = H_c x + H_u u` (each capacitor a conductance
    /// `C / dt` and its history current, `N` the junction voltages' incidence) for `v` by the
    /// columns of the right side, and keeps the rows of the junction voltages, the capacitors'
    /// voltages and the outputs.
    fn condense(&mut self, closed: usize) {
        let (m, n, rows) = (self.capacitors, self.inputs, self.size);
        let width = rows + self.columns();
        let mut system = std::mem::take(&mut self.system);
        system.fill(0.0);
        let mut add = |row: Option<usize>, column: Option<usize>, value: f64| {
            if let (Some(row), Some(column)) = (row, column) {
                system[row * width + column] += value;
            }
        };
        let (mut input, mut capacitor, mut opamp, mut switch) = (0, 0, 0, 0);
        for part in &self.parts {
            let (a, b, g) = match *part {
                Element::Resistor(a, b, ohms) => (a, b, 1.0 / ohms),
                Element::Capacitor(a, b, farads) => {
                    let g = farads / self.dt;
                    let column = Some(rows + capacitor);
                    add(index(a), column, g);
                    add(index(b), column, -g);
                    capacitor += 1;
                    (a, b, g)
                }
                Element::Switch {
                    a,
                    b,
                    closed: on,
                    open,
                } => {
                    let ohms = if (closed & (1 << switch)) != 0 {
                        on
                    } else {
                        open
                    };
                    switch += 1;
                    (a, b, 1.0 / ohms)
                }
                Element::Source(a) => {
                    let row = Some(self.nodes + input);
                    add(row, index(a), 1.0);
                    add(index(a), row, 1.0);
                    add(row, Some(rows + m + input), 1.0);
                    input += 1;
                    continue;
                }
                Element::OpAmp { plus, minus, out } => {
                    let row = Some(self.nodes + n + opamp);
                    add(index(out), row, 1.0);
                    add(row, index(plus), 1.0);
                    add(row, index(minus), -1.0);
                    opamp += 1;
                    continue;
                }
                Element::Diode { .. } | Element::Bjt { .. } => continue,
            };
            let (a, b) = (index(a), index(b));
            add(a, a, g);
            add(b, b, g);
            add(a, b, -g);
            add(b, a, -g);
        }
        for (port, &(a, b)) in self.junction_ends.iter().enumerate() {
            let column = Some(rows + m + n + port);
            add(index(a), column, 1.0);
            add(index(b), column, -1.0);
        }
        eliminate(&mut system, rows, width);
        let columns = self.columns();
        let across = |a: Terminal, b: Terminal, column: usize| {
            let at =
                |t: Terminal| index(t).map_or(0.0, |node| system[node * width + rows + column]);
            at(a) - at(b)
        };
        let capacitors = self.parts.iter().filter_map(|part| match *part {
            Element::Capacitor(a, b, _) => Some((a, b)),
            _ => None,
        });
        let outputs = self.outputs.iter().map(|&out| (out, GROUND));
        let block = closed * self.rows() * columns;
        let picked = self
            .junction_ends
            .iter()
            .copied()
            .chain(capacitors)
            .chain(outputs);
        for (row, (a, b)) in picked.enumerate() {
            for column in 0..columns {
                self.condensed[block + row * columns + column] = across(a, b, column);
            }
        }
        self.system = system;
    }

    /// The outputs' volts at this step for `inputs` with the switches whose bits are set in
    /// `closed` closed, then one step on.
    pub fn tick(&mut self, inputs: &[f64], closed: usize, outputs: &mut [f64]) {
        let (m, n, columns) = (self.capacitors, self.inputs, self.columns());
        let block = &self.condensed[closed * self.rows() * columns..][..self.rows() * columns];
        let state = &self.state;
        let known = |row: usize| {
            let coefficients = &block[row * columns..];
            let from_state: f64 = (0..m).map(|l| coefficients[l] * state[l]).sum();
            let from_inputs: f64 = (0..n).map(|k| coefficients[m + k] * inputs[k]).sum();
            from_state + from_inputs
        };
        let by_current = |row: usize, current: &[f64; K]| {
            let coefficients = &block[row * columns + m + n..];
            (0..K).map(|c| coefficients[c] * current[c]).sum::<f64>()
        };
        let free: [f64; K] = std::array::from_fn(known);
        let (junctions, volts) = (&self.junctions, &mut self.junction_volts);
        // v = free − M i(v), Newton on its residual; a conducting junction's voltage rises at
        // most `JUNCTION_STEP` past the knee in one step, so its exponential converges.
        for _ in 0..ITERATIONS {
            let (current, slope) = currents(junctions, volts);
            let mut step: [f64; K] =
                std::array::from_fn(|r| free[r] - volts[r] - by_current(r, &current));
            let mut jacobian: [[f64; K]; K] = std::array::from_fn(|r| {
                std::array::from_fn(|c| {
                    let own = if r == c { 1.0 } else { 0.0 };
                    own + (0..K)
                        .map(|j| block[r * columns + m + n + j] * slope[j][c])
                        .sum::<f64>()
                })
            });
            gauss(&mut jacobian, &mut step);
            let scale = (0..K).fold(1.0_f64, |scale, r| {
                let (now, rise) = (self.forward[r] * volts[r], self.forward[r] * step[r]);
                let ceiling = now.max(KNEE) + JUNCTION_STEP;
                if now + rise > ceiling {
                    scale.min((ceiling - now) / rise)
                } else {
                    scale
                }
            });
            for (v, s) in volts.iter_mut().zip(step) {
                *v += scale * s;
            }
            if step.iter().all(|s| s.abs() < TOLERANCE) {
                break;
            }
        }
        let (current, _) = currents(junctions, &self.junction_volts);
        for (l, next) in self.next.iter_mut().enumerate() {
            *next = known(K + l) - by_current(K + l, &current);
        }
        for (o, y) in outputs.iter_mut().enumerate() {
            *y = known(K + m + o) - by_current(K + m + o, &current);
        }
        std::mem::swap(&mut self.state, &mut self.next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodal::{Network, Part};

    #[test]
    fn a_diode_and_resistor_meet_shockley() {
        let mut network = Dk::<1>::new(
            &[
                Element::Source(1),
                Element::Resistor(1, 0, 1e3),
                Element::Diode {
                    anode: 0,
                    cathode: GROUND,
                    saturation: 2.52e-9,
                    emission: 1.752,
                },
            ],
            &[0],
        );
        network.start(1e-5);
        let mut v = [0.0];
        network.tick(&[5.0], 0, &mut v);
        let diode = 2.52e-9 * ((v[0] / (1.752 * VT)).exp() - 1.0);
        assert!((diode - (5.0 - v[0]) / 1e3).abs() < 1e-10, "{}", v[0]);
    }

    /// A capacitor started at 2 V empties through a resistor by implicit Euler, the reverse
    /// diode beside it passing its saturation current.
    #[test]
    fn it_starts_from_the_given_rest() {
        let mut network = Dk::<1>::new(
            &[
                Element::Capacitor(0, GROUND, 1e-6),
                Element::Resistor(0, GROUND, 1e3),
                Element::Diode {
                    anode: GROUND,
                    cathode: 0,
                    saturation: 2.52e-9,
                    emission: 1.752,
                },
            ],
            &[0],
        );
        network.start_at(1e-5, &[(0, 2.0)]);
        let mut v = [0.0];
        network.tick(&[], 0, &mut v);
        let stated = (2.0 * 0.1 - 2.52e-9) / (0.1 + 1e-3);
        assert!((v[0] - stated).abs() < 1e-12, "{} against {stated}", v[0]);
    }

    /// An envelope of two transistors, a capacitor and a trigger switch, closed for 1 ms, solved
    /// whole by nodal analysis and condensed: the same voltages.
    #[test]
    fn it_steps_as_the_network_solved_whole() {
        const WHOLE: &[Part] = &[
            Part::Varying(4, 0, 0),
            Part::Resistor(0, 1, 8.2e3),
            Part::Resistor(1, GROUND, 2.7e3),
            Part::Bjt {
                base: 1,
                collector: 2,
                emitter: GROUND,
                beta_r: 10.0,
                pnp: false,
            },
            Part::Resistor(5, 2, 1e6),
            Part::Capacitor(2, GROUND, 0.1e-6),
            Part::Bjt {
                base: 2,
                collector: 3,
                emitter: GROUND,
                beta_r: 10.0,
                pnp: false,
            },
            Part::Resistor(5, 3, 22e3),
        ];
        let dt = 1.0 / 352800.0;
        let mut whole = Network::<4, 6>::new(WHOLE, dt, [0.0, 0.0, 0.0, 0.0, 14.0, 15.0]);
        let mut condensed = Dk::<4>::new(
            &[
                Element::Source(4),
                Element::Source(5),
                Element::Switch {
                    a: 4,
                    b: 0,
                    closed: 10.0,
                    open: 1e9,
                },
                Element::Resistor(0, 1, 8.2e3),
                Element::Resistor(1, GROUND, 2.7e3),
                Element::Bjt {
                    base: 1,
                    collector: 2,
                    emitter: GROUND,
                    beta_r: 10.0,
                    pnp: false,
                },
                Element::Resistor(5, 2, 1e6),
                Element::Capacitor(2, GROUND, 0.1e-6),
                Element::Bjt {
                    base: 2,
                    collector: 3,
                    emitter: GROUND,
                    beta_r: 10.0,
                    pnp: false,
                },
                Element::Resistor(5, 3, 22e3),
            ],
            &[2, 3],
        );
        condensed.start(dt);
        let mut out = [0.0; 2];
        let (mut lowest, mut highest) = (f64::INFINITY, f64::NEG_INFINITY);
        for step in 0..(0.02 / dt) as usize {
            let closed = step < (1e-3 / dt) as usize;
            whole.solve(&[if closed { 0.1 } else { 1e-9 }], &[0.0; 4]);
            condensed.tick(&[14.0, 15.0], usize::from(closed), &mut out);
            for (node, y) in [2, 3].into_iter().zip(out) {
                assert!(
                    (y - whole.v[node]).abs() < 1e-8,
                    "step {step}, node {node}: {y} against {}",
                    whole.v[node]
                );
            }
            (lowest, highest) = (lowest.min(out[1]), highest.max(out[1]));
        }
        // The collector swings from on to off: the junctions are exercised.
        assert!((lowest < 0.5) && (highest > 10.0), "{lowest} to {highest}");
    }
}
