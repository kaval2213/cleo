//! A linear network of resistors, capacitors, ideal op amps and input voltage sources, solved by
//! nodal analysis with the trapezoidal rule on each capacitor (the bilinear transform), condensed
//! at its step into a state update over one history current a capacitor: `y = C h + D u`,
//! `h' = A h + B u`.

use crate::nodal::{GROUND, Terminal};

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
}

pub struct Linear {
    parts: Vec<Element>,
    outputs: Vec<Terminal>,
    nodes: usize,
    inputs: usize,
    capacitors: usize,
    /// The nodal system's unknowns: the nodes' volts, the sources' and op amps' currents.
    size: usize,
    dt: f64,
    /// Row-major.
    a: Vec<f64>,
    b: Vec<f64>,
    c: Vec<f64>,
    d: Vec<f64>,
    /// Each capacitor's history current, `2 C / dt` times its voltage plus its current.
    h: Vec<f64>,
    next: Vec<f64>,
    /// The nodal system and its right sides while condensing.
    system: Vec<f64>,
}

fn index(terminal: Terminal) -> Option<usize> {
    (terminal != GROUND).then_some(usize::from(terminal))
}

/// Solves the first `rows` columns of the row-major `system` of `width` columns into the
/// identity by Gauss–Jordan elimination with partial pivoting, leaving the solutions on the right.
pub(crate) fn eliminate(system: &mut [f64], rows: usize, width: usize) {
    for column in 0..rows {
        let pivot = (column..rows)
            .max_by(|&i, &j| {
                let (a, b) = (system[i * width + column], system[j * width + column]);
                a.abs().total_cmp(&b.abs())
            })
            .unwrap_or(column);
        for k in 0..width {
            system.swap(column * width + k, pivot * width + k);
        }
        let inverse = 1.0 / system[column * width + column];
        for k in 0..width {
            system[column * width + k] *= inverse;
        }
        for row in (0..rows).filter(|&row| row != column) {
            let factor = system[row * width + column];
            if factor != 0.0 {
                for k in 0..width {
                    system[row * width + k] -= factor * system[column * width + k];
                }
            }
        }
    }
}

impl Linear {
    /// The network of `parts` read at `outputs`; `start` sets its step. Off the audio thread.
    pub fn new(parts: &[Element], outputs: &[Terminal]) -> Self {
        let terminals = parts.iter().flat_map(|part| match *part {
            Element::Resistor(a, b, _) | Element::Capacitor(a, b, _) => vec![a, b],
            Element::Source(a) => vec![a],
            Element::OpAmp { plus, minus, out } => vec![plus, minus, out],
        });
        let nodes = terminals.filter_map(index).max().map_or(0, |last| last + 1);
        let count = |f: fn(&Element) -> bool| parts.iter().filter(|part| f(part)).count();
        let inputs = count(|part| matches!(part, Element::Source(_)));
        let capacitors = count(|part| matches!(part, Element::Capacitor(..)));
        let opamps = count(|part| matches!(part, Element::OpAmp { .. }));
        let size = nodes + inputs + opamps;
        Self {
            parts: parts.to_vec(),
            outputs: outputs.to_vec(),
            nodes,
            inputs,
            capacitors,
            size,
            dt: 0.0,
            a: vec![0.0; capacitors * capacitors],
            b: vec![0.0; capacitors * inputs],
            c: vec![0.0; outputs.len() * capacitors],
            d: vec![0.0; outputs.len() * inputs],
            h: vec![0.0; capacitors],
            next: vec![0.0; capacitors],
            system: vec![0.0; size * (size + inputs + capacitors)],
        }
    }

    /// Back at rest, every capacitor empty, for steps of `dt`; condensed again only when `dt`
    /// changes. No allocation.
    pub fn start(&mut self, dt: f64) {
        if dt.to_bits() != self.dt.to_bits() {
            self.dt = dt;
            self.condense();
        }
        self.h.fill(0.0);
    }

    /// The nodal system's width: its unknowns, then the inputs' and capacitors' right sides.
    fn width(&self) -> usize {
        self.size + self.inputs + self.capacitors
    }

    /// Writes into the zeroed `system` the nodal equations `G v = drive u + incidence h`, each
    /// capacitor a conductance of `per_farad` times its farads.
    fn stamp(&self, system: &mut [f64], per_farad: f64) {
        let (n, rows, width) = (self.inputs, self.size, self.width());
        let mut add = |row: Option<usize>, column: Option<usize>, value: f64| {
            if let (Some(row), Some(column)) = (row, column) {
                system[row * width + column] += value;
            }
        };
        let (mut input, mut capacitor, mut opamp) = (0, 0, 0);
        for part in &self.parts {
            let (a, b, g) = match *part {
                Element::Resistor(a, b, ohms) => (a, b, 1.0 / ohms),
                Element::Capacitor(a, b, farads) => {
                    let column = Some(rows + n + capacitor);
                    add(index(a), column, 1.0);
                    add(index(b), column, -1.0);
                    capacitor += 1;
                    (a, b, per_farad * farads)
                }
                Element::Source(a) => {
                    let row = Some(self.nodes + input);
                    add(row, index(a), 1.0);
                    add(index(a), row, 1.0);
                    add(row, Some(rows + input), 1.0);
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
            };
            let (a, b) = (index(a), index(b));
            add(a, a, g);
            add(b, b, g);
            add(a, b, -g);
            add(b, a, -g);
        }
    }

    /// The nodal system solved for `v` by its columns, `v = P u + Q h`, so `y = P[outputs] u +
    /// Q[outputs] h` and, each capacitor's current being `2 C / dt · v − h`,
    /// `h' = 2 · 2 C / dt · (P u + Q h) across it − h`.
    fn condense(&mut self) {
        let (n, m, rows, width) = (self.inputs, self.capacitors, self.size, self.width());
        let mut system = std::mem::take(&mut self.system);
        system.fill(0.0);
        self.stamp(&mut system, 2.0 / self.dt);
        eliminate(&mut system, rows, width);
        let solution = |node: Option<usize>, k: usize| {
            node.map_or(0.0, |node| system[node * width + rows + k])
        };
        let mut capacitor = 0;
        for part in &self.parts {
            if let Element::Capacitor(a, b, farads) = *part {
                let twice = 4.0 * farads / self.dt;
                let across = |k: usize| solution(index(a), k) - solution(index(b), k);
                for k in 0..n {
                    self.b[capacitor * n + k] = twice * across(k);
                }
                for l in 0..m {
                    let own = if l == capacitor { 1.0 } else { 0.0 };
                    self.a[capacitor * m + l] = twice * across(n + l) - own;
                }
                capacitor += 1;
            }
        }
        for (o, &out) in self.outputs.iter().enumerate() {
            for k in 0..n {
                self.d[o * n + k] = solution(index(out), k);
            }
            for l in 0..m {
                self.c[o * m + l] = solution(index(out), n + l);
            }
        }
        self.system = system;
    }

    /// The outputs' volts at this step for `inputs`, then one step on.
    pub fn tick(&mut self, inputs: &[f64], outputs: &mut [f64]) {
        let (n, m) = (self.inputs, self.capacitors);
        for (o, y) in outputs.iter_mut().enumerate() {
            let from_inputs: f64 = (0..n).map(|k| self.d[o * n + k] * inputs[k]).sum();
            let from_states: f64 = (0..m).map(|l| self.c[o * m + l] * self.h[l]).sum();
            *y = from_inputs + from_states;
        }
        for (j, next) in self.next.iter_mut().enumerate() {
            let from_inputs: f64 = (0..n).map(|k| self.b[j * n + k] * inputs[k]).sum();
            let from_states: f64 = (0..m).map(|l| self.a[j * m + l] * self.h[l]).sum();
            *next = from_inputs + from_states;
        }
        std::mem::swap(&mut self.h, &mut self.next);
    }
}

#[cfg(any(test, feature = "test-util"))]
impl Linear {
    /// The gain from `input` to `output` at `hz` of the circuit's time: the condensed network's
    /// at its step, and the analog network's, solved at `j 2π hz` from its nodal equations.
    pub fn gains(&self, input: usize, output: usize, hz: f64) -> [f64; 2] {
        use std::f64::consts::TAU;
        let (n, m, size, width) = (self.inputs, self.capacitors, self.size, self.width());
        // A complex system `(re + j im) x = rhs` as the real one `[re −im; im re]` of twice
        // the unknowns, the right side real.
        let complex = |re: &dyn Fn(usize, usize) -> f64,
                       im: &dyn Fn(usize, usize) -> f64,
                       rhs: &dyn Fn(usize) -> f64,
                       rows: usize| {
            let wide = 2 * rows + 1;
            let mut system = vec![0.0; 2 * rows * wide];
            for i in 0..rows {
                for j in 0..rows {
                    system[i * wide + j] = re(i, j);
                    system[i * wide + rows + j] = -im(i, j);
                    system[(rows + i) * wide + j] = im(i, j);
                    system[(rows + i) * wide + rows + j] = re(i, j);
                }
                system[i * wide + 2 * rows] = rhs(i);
            }
            eliminate(&mut system, 2 * rows, wide);
            move |i: usize| {
                (
                    system[i * wide + 2 * rows],
                    system[(rows + i) * wide + 2 * rows],
                )
            }
        };
        // The condensed network's `D + C (z − A)⁻¹ B` at `z = e^(jωT)`.
        let w = TAU * hz * self.dt;
        let eye = |i: usize, j: usize| if i == j { 1.0 } else { 0.0 };
        let states = complex(
            &|i, j| w.cos() * eye(i, j) - self.a[i * m + j],
            &|i, j| w.sin() * eye(i, j),
            &|i| self.b[i * n + input],
            m,
        );
        let (mut re, mut im) = (self.d[output * n + input], 0.0);
        for l in 0..m {
            let (x, y) = states(l);
            re += self.c[output * m + l] * x;
            im += self.c[output * m + l] * y;
        }
        let digital = re.hypot(im);
        // The analog network: `G` with the capacitors out, `C` their farads.
        let (mut g, mut c) = (vec![0.0; size * width], vec![0.0; size * width]);
        self.stamp(&mut g, 0.0);
        self.stamp(&mut c, 1.0);
        let node = index(self.outputs[output]).expect("an output is a node");
        let analog = complex(
            &|i, j| g[i * width + j],
            &|i, j| TAU * hz * (c[i * width + j] - g[i * width + j]),
            &|i| g[i * width + size + input],
            size,
        )(node);
        [digital, analog.0.hypot(analog.1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_rc_low_pass_steps_by_the_trapezoidal_rule() {
        let mut network = Linear::new(
            &[
                Element::Source(0),
                Element::Resistor(0, 1, 1e3),
                Element::Capacitor(1, GROUND, 1e-6),
            ],
            &[1],
        );
        let dt = 1e-5;
        network.start(dt);
        let alpha = dt / (2.0 * 1e-3);
        let (mut expected, mut out) = (0.0, [0.0]);
        for step in 0..200 {
            network.tick(&[1.0], &mut out);
            // y_n = ((1 − α) y_{n−1} + α (u_n + u_{n−1})) / (1 + α), the input 0 before.
            let before = if step == 0 { 0.0 } else { 1.0 };
            expected = ((1.0 - alpha) * expected + alpha * (1.0 + before)) / (1.0 + alpha);
            assert!((out[0] - expected).abs() < 1e-12, "step {step}");
        }
    }

    #[test]
    fn an_inverting_amplifier_gains_minus_its_ratio() {
        let mut network = Linear::new(
            &[
                Element::Source(0),
                Element::Resistor(0, 1, 10e3),
                Element::Resistor(1, 2, 22e3),
                Element::OpAmp {
                    plus: GROUND,
                    minus: 1,
                    out: 2,
                },
            ],
            &[2],
        );
        network.start(1e-5);
        let mut out = [0.0];
        network.tick(&[0.5], &mut out);
        assert!((out[0] + 1.1).abs() < 1e-12, "{}", out[0]);
    }

    #[test]
    fn a_sallen_key_high_pass_meets_its_analog_response() {
        // Unity gain, 1 kHz and Q 0.5 by C 10n and R 15.9k, so 6 dB down at its corner; the
        // bilinear transform's warp stays under 0.1 dB up to a twentieth of the rate.
        let mut network = Linear::new(
            &[
                Element::Source(0),
                Element::Capacitor(0, 1, 10e-9),
                Element::Capacitor(1, 2, 10e-9),
                Element::Resistor(2, GROUND, 15.9e3),
                Element::Resistor(1, 3, 15.9e3),
                Element::OpAmp {
                    plus: 2,
                    minus: 3,
                    out: 3,
                },
            ],
            &[3],
        );
        let rate = 352800.0;
        network.start(1.0 / rate);
        for hz in [100.0, 1000.0, 5000.0, 17640.0] {
            let [digital, analog] = network.gains(0, 0, hz);
            let db = 20.0 * (digital / analog).log10();
            assert!(db.abs() < 0.1, "{hz} Hz: {db} dB");
        }
        let [_, at_corner] = network.gains(0, 0, 1.0 / (std::f64::consts::TAU * 15.9e3 * 10e-9));
        assert!(
            (20.0 * at_corner.log10() + 6.02).abs() < 0.01,
            "{at_corner}"
        );
    }
}
