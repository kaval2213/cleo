//! Atlante's operator chip, bit for bit as Ken Shirriff reads the die (righto.com, 2021–2022:
//! the overview, "The Yamaha DX7 synthesizer's clever exponential circuit", part III the
//! log-sine ROM, part 4 the algorithms, part V the output) with US 4554857's architecture: six
//! operators a voice from a log-sine and an exponential ROM, a 23-bit phase each, the algorithm
//! ROM's words with the M and F registers, and the DAC's 12 bits and 2-bit scale; and the
//! frequency words the control CPU writes for each voice and operator.

use std::f64::consts::{LOG2_10, PI};
use std::sync::LazyLock;

/// The chip's rate: 96 operator slots a sample (six operators for 16 voices) of its 4.71 MHz
/// clock, 20.368 µs a cycle.
pub(crate) const FS_CHIP: f64 = 49096.0;
pub(crate) const OPERATORS: usize = 6;
const PHASE_MASK: i32 = (1 << 23) - 1;
/// The sine ROM takes the phase's top 12 bits: the sign, the mirror and a 10-bit quarter.
const SINE_SHIFT: u32 = 23 - 12;
/// A modulator's output enters the phase here: 4π rad at the attenuation 256.
const MOD_SHIFT: u32 = 11;
/// The feedback's two-sample sum enters at this plus FBL: FBL 6 is π rad on the mean at 256.
const FEEDBACK_SHIFT: u32 = 2;
pub(crate) const PITCH_EG_REST: i32 = 0x4000;
/// Subtracted from the key's word and the pitch envelope's before the sum.
const KEY_OFFSET: i32 = 0x1BA8;
const RATIO_OFFSET: i32 = 0x232C;
const FIXED_OFFSET: i32 = 0x16AC;
/// The fixed word a FINE step: 0.0332 octave.
const FIXED_FINE: i32 = 136;
/// 4096 an octave, so 0.88 cents a step.
const DETUNE_STEP: i32 = 3;
const LARGEST_F: i32 = 0x3FFF;
const LARGEST_ATTENUATION: i32 = 0x3FFF;
/// The envelope's attenuation is held here before the shift into the total (part 4: "gates
/// clamp the envelope at 0").
const LARGEST_ENVELOPE: i32 = 0xFFF;
/// The carriers' compensation: log2 of their count in 2.3 bits.
const COM_LOG: [i32; OPERATORS] = [0b00000, 0b01000, 0b01101, 0b10000, 0b10011, 0b10101];
/// The M register's 15 bits.
const DAC_LIMIT: i32 = 1 << 14;
/// The DAC's output at full scale: 1.0.
pub(crate) const DAC_FULL: f64 = DAC_LIMIT as f64;

/// The algorithm ROM as part 4 reads it: a line an algorithm, the columns of operators 6 to 1
/// as SEL/ACD/COM. Column `k` acts while operator `k`'s output is at the operator's output; A
/// loads the F register with it, C and D hold, load or add it into M; SEL and COM are those of
/// operator `k − 1` (column 1's of operator 6 in the next sample).
const ALGORITHM_ROM: &str = "
1/100/0 1/000/0 1/000/1 0/001/0 1/010/1 5/011/0
1/000/0 1/000/0 1/000/1 5/001/0 1/110/1 0/011/0
1/100/0 1/000/1 0/001/0 1/010/0 1/010/1 5/011/0
1/000/0 1/000/1 0/101/0 1/010/0 1/010/1 5/011/0
1/100/2 0/001/0 1/010/2 0/011/0 1/010/2 5/011/0
1/000/2 0/101/0 1/010/2 0/011/0 1/010/2 5/011/0
1/100/0 0/001/0 2/011/1 0/001/0 1/010/1 5/011/0
1/000/0 5/001/0 2/111/1 0/001/0 1/010/1 0/011/0
1/000/0 0/001/0 2/011/1 5/001/0 1/110/1 0/011/0
0/001/0 2/011/1 5/001/0 1/110/0 1/010/1 0/011/0
0/101/0 2/011/1 0/001/0 1/010/0 1/010/1 5/011/0
0/001/0 0/011/0 2/011/1 5/001/0 1/110/1 0/011/0
0/101/0 0/011/0 2/011/1 0/001/0 1/010/1 5/011/0
0/101/0 2/011/0 1/000/1 0/001/0 1/010/1 5/011/0
0/001/0 2/011/0 1/000/1 5/001/0 1/110/1 0/011/0
1/100/0 0/001/0 1/010/0 0/011/0 2/011/0 5/001/0
1/000/0 0/001/0 1/010/0 5/011/0 2/111/0 0/001/0
1/000/0 1/000/0 5/001/0 0/111/0 2/011/0 0/001/0
1/100/2 4/001/2 0/011/0 1/010/0 1/010/2 5/011/0
0/001/0 2/011/2 5/001/0 1/110/2 4/011/2 0/011/0
1/001/3 3/001/3 5/011/0 1/110/3 4/011/3 0/011/0
1/100/3 4/001/3 4/011/3 0/011/0 1/010/3 5/011/0
1/100/3 4/001/3 0/011/0 1/010/3 0/011/3 5/011/0
1/100/4 4/001/4 4/011/4 0/011/4 0/011/4 5/011/0
1/100/4 4/001/4 0/011/4 0/011/4 0/011/4 5/011/0
0/101/0 2/011/2 0/001/0 1/010/2 0/011/2 5/011/0
0/001/0 2/011/2 5/001/0 1/110/2 0/011/2 0/011/0
5/001/0 1/110/0 1/010/2 0/011/0 1/010/2 0/011/2
1/100/3 0/001/0 1/010/3 0/011/3 0/011/3 5/011/0
5/001/0 1/110/0 1/010/3 0/011/3 0/011/3 0/011/3
1/100/4 0/001/4 0/011/4 0/011/4 0/011/4 5/011/0
0/101/5 0/011/5 0/011/5 0/011/5 0/011/5 5/011/5
";
pub(crate) const ALGORITHMS: usize = 32;

/// One column of the algorithm ROM.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Column {
    /// The next operator's modulation: 0 none, 1 this output, 2 the adder's sum, 3 M before
    /// its update, 4 F, 5 the feedback.
    pub(crate) sel: u8,
    pub(crate) a: bool,
    pub(crate) c: bool,
    pub(crate) d: bool,
    pub(crate) com: u8,
}

/// The columns of operators 1 to 6.
pub(crate) type Algorithm = [Column; OPERATORS];

pub(crate) struct Roms {
    /// `2^(i/1024)` in 12 bits with its leading 1 (the ROM holds `2^x − 1`).
    pub(crate) exp: [i32; 1024],
    /// A quarter sine's attenuation in 1/1024 octave; the `.5002` is the die's rounding.
    pub(crate) log_sin: [i32; 1024],
    pub(crate) algorithms: [Algorithm; ALGORITHMS],
}

impl Roms {
    fn new() -> Self {
        let exp = std::array::from_fn(|i| ((i as f64 / 1024.0).exp2() * 2048.0).round() as i32);
        let log_sin = std::array::from_fn(|n| {
            let sine = ((n as f64 + 0.5) / 1024.0 * PI / 2.0).sin();
            (-sine.log2() * 1024.0 + 0.5002) as i32
        });
        let mut algorithms = [Algorithm::default(); ALGORITHMS];
        for (algorithm, line) in algorithms.iter_mut().zip(ALGORITHM_ROM.trim().lines()) {
            for (k, word) in (1..=OPERATORS).rev().zip(line.split_whitespace()) {
                let bits = word.as_bytes();
                let digit = |i: usize| bits[i] - b'0';
                algorithm[k - 1] = Column {
                    sel: digit(0),
                    a: digit(2) == 1,
                    c: digit(3) == 1,
                    d: digit(4) == 1,
                    com: digit(6),
                };
            }
        }
        Self {
            exp,
            log_sin,
            algorithms,
        }
    }

    /// An operator's output from its 12-bit sine index and its total attenuation (1/1024
    /// octave, 0 the loudest), 0 to ±16372 in two's complement.
    fn operator(&self, index: i32, attenuation: i32) -> i32 {
        let mut quarter = index & 0x3FF;
        if (index & 0x400) != 0 {
            quarter ^= 0x3FF;
        }
        let total = (self.log_sin[quarter as usize] + attenuation).min(LARGEST_ATTENUATION);
        let x = LARGEST_ATTENUATION - total;
        let magnitude = (self.exp[(x & 0x3FF) as usize] << (x >> 10)) >> 13;
        if (index & 0x800) != 0 {
            -magnitude
        } else {
            magnitude
        }
    }

    /// The phase increment of the 14-bit frequency `f` (Q10 log2): `f = inc · fs / 2^23`.
    pub(crate) fn increment(&self, f: i32) -> i32 {
        (self.exp[(f & 0x3FF) as usize] << (f >> 10)) >> 5
    }
}

pub(crate) static ROMS: LazyLock<Roms> = LazyLock::new(Roms::new);

/// The key's word, 4096 an octave: 16 codes an octave for 12 keys, the low byte the code's two
/// low bits repeated.
pub(crate) fn key_word(key: u8) -> i32 {
    let code = if key == 0 {
        0
    } else {
        let key = i32::from(key) - 1;
        4 * (key / 3) + key % 3
    };
    let low = code & 3;
    (code << 8) | (low << 6) | (low << 4) | (low << 2)
}

/// The voice's word: the key's word (the portamento's or glissando's) with the pitch envelope's
/// level, `tune` MASTER TUNE's (0x100 its middle).
pub(crate) fn voice_word(key_word: i32, pitch_eg: i32, tune: i32) -> i32 {
    (key_word + pitch_eg - KEY_OFFSET).max(0) + tune
}

/// An operator's frequency settings, as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tuning {
    pub(crate) fixed: bool,
    pub(crate) coarse: i32,
    pub(crate) fine: i32,
    pub(crate) detune: i32,
}

impl Tuning {
    /// The operator's word, bit 0 (the fixed flag) cleared: RATIO's from COARSE (0.5 at 0) and
    /// FINE, FIXED's from COARSE's decade and FINE.
    pub(crate) fn word(self) -> i32 {
        if self.fixed {
            let decade = (4096.0 * LOG2_10 * f64::from(self.coarse & 3)).round() as i32;
            return (FIXED_OFFSET + decade + FIXED_FINE * self.fine) & 0xFFFE;
        }
        let ratio = if self.coarse == 0 {
            0.5
        } else {
            f64::from(self.coarse)
        };
        let coarse = (4 * (1024.0 * ratio.log2()).round() as i32) & 0xFFFF;
        let fine = (4096.0 * (1.0 + f64::from(self.fine) / 100.0).log2()) as i32;
        (RATIO_OFFSET + coarse + fine) & 0xFFFE
    }

    /// The 14-bit frequency the chip takes: the operator's word with DETUNE and the pitch
    /// modulation word (16384 an octave, so `>> 2`), plus the voice's in RATIO.
    pub(crate) fn f(self, voice_word: i32, pitch: i32) -> i32 {
        let mut word = self.word() + DETUNE_STEP * (self.detune - 7) + (pitch >> 2);
        if !self.fixed {
            word += voice_word;
        }
        (word >> 2).clamp(0, LARGEST_F)
    }
}

/// The operator page's frequency: RATIO's multiple of the key's, `c (1 + f / 100)` with `c` 0.5
/// at COARSE 0, or FIXED's Hz, `10^(c mod 4) · 2^(136 f / 4096)`.
pub fn shown_frequency(fixed: bool, coarse: u8, fine: u8) -> f64 {
    if fixed {
        let fine = f64::from(FIXED_FINE * i32::from(fine)) / 4096.0;
        return 10f64.powi(i32::from(coarse % 4)) * fine.exp2();
    }
    let ratio = if coarse == 0 { 0.5 } else { f64::from(coarse) };
    ratio * (1.0 + f64::from(fine) / 100.0)
}

/// One voice of the chip: six phases and the M, F and F′ registers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Voice {
    phase: [i32; OPERATORS],
    increment: [i32; OPERATORS],
    /// Each operator's attenuation from the envelope chip: its envelope's 12 bits with the
    /// amplitude modulation's term (1/256 octave, 0 the loudest).
    pub(crate) attenuation: [i32; OPERATORS],
    m: i32,
    f_last: i32,
    f_prev: i32,
    modulation: i32,
}

impl Voice {
    /// Sets each operator's 14-bit frequency, operator 1 first.
    pub(crate) fn set_f(&mut self, f: [i32; OPERATORS]) {
        self.increment = f.map(|f| ROMS.increment(f));
    }

    /// A note on: the registers cleared; with `sync` (OSC KEY SYNC) the phases at 0.
    pub(crate) fn start(&mut self, sync: bool) {
        if sync {
            self.phase = [0; OPERATORS];
        }
        (self.m, self.f_last, self.f_prev, self.modulation) = (0, 0, 0, 0);
    }

    /// A silent sample: the phases run on.
    pub(crate) fn advance(&mut self) {
        for (phase, increment) in self.phase.iter_mut().zip(self.increment) {
            *phase = (*phase + increment) & PHASE_MASK;
        }
    }

    /// One sample: operators 6 to 1 through the algorithm's columns, the sum M after column 1.
    pub(crate) fn tick(&mut self, roms: &Roms, algorithm: &Algorithm, feedback: u32) -> i32 {
        for k in (1..=OPERATORS).rev() {
            let i = k - 1;
            // operator k's COM is in column k + 1, operator 6's in column 1
            let com = COM_LOG[usize::from(algorithm[k % OPERATORS].com)] << 5;
            let level = (self.attenuation[i] + com).min(LARGEST_ENVELOPE);
            let index = ((self.phase[i] + self.modulation) & PHASE_MASK) >> SINE_SHIFT;
            let y = roms.operator(index, level << 2);
            self.phase[i] = (self.phase[i] + self.increment[i]) & PHASE_MASK;
            let column = algorithm[i];
            let total = if column.c { self.m } else { 0 } + if column.d { y } else { 0 };
            self.modulation = match column.sel {
                1 => y << MOD_SHIFT,
                2 => total << MOD_SHIFT,
                3 => self.m << MOD_SHIFT,
                4 => self.f_last << MOD_SHIFT,
                5 if feedback > 0 => (self.f_last + self.f_prev) << (FEEDBACK_SHIFT + feedback),
                _ => 0,
            };
            if column.a {
                (self.f_prev, self.f_last) = (self.f_last, y);
            }
            self.m = total;
        }
        self.m
    }
}

/// Part V's output: M as 15 bits, shifted left 0 to 3 by its leading sign bits (two always
/// left), its top 12 bits to the DAC, the scaler dividing by the shift again; in M's units.
pub(crate) fn dac(m: i32) -> i32 {
    let v = m.clamp(-DAC_LIMIT, DAC_LIMIT - 1);
    let magnitude = if v < 0 { !v } else { v };
    let shift = 13_u32
        .saturating_sub(magnitude.cast_unsigned().bit_width())
        .min(3);
    ((v << shift) & !7) >> shift
}

/// An algorithm as its picture shows it, bit `k − 1` of a set operator `k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Graph {
    /// Each operator's modulators, operator 1 first; the feedback's target has none.
    pub modulators: [u8; OPERATORS],
    /// The feedback's sources and its target operator.
    pub feedback: Option<(u8, usize)>,
    pub carriers: u8,
}

/// Algorithm `algorithm`'s (0–31) graph: the ROM's words run on sets of operators instead of
/// samples, two passes, so column 1's SEL reaches operator 6.
pub fn algorithm_graph(algorithm: usize) -> Graph {
    let (mut m, mut f_last, mut f_prev, mut modulation) = (0_u8, 0_u8, 0_u8, 0_u8);
    let mut modulators = [0; OPERATORS];
    let mut feedback = None;
    for _ in 0..2 {
        for k in (1..=OPERATORS).rev() {
            modulators[k - 1] = modulation;
            let y = 1 << (k - 1);
            let column = ROMS.algorithms[algorithm][k - 1];
            let total = if column.c { m } else { 0 } | if column.d { y } else { 0 };
            modulation = match column.sel {
                1 => y,
                2 => total,
                3 => m,
                4 => f_last,
                5 => f_last | f_prev,
                _ => 0,
            };
            if column.sel == 5 {
                feedback = Some((modulation, if k > 1 { k - 1 } else { 6 }));
            }
            if column.a {
                (f_prev, f_last) = (f_last, y);
            }
            m = total;
        }
    }
    if let Some((_, target)) = feedback {
        modulators[target - 1] = 0;
    }
    Graph {
        modulators,
        feedback,
        carriers: m,
    }
}

/// Each operator's cell (column, row) in algorithm `algorithm`'s (0–31) picture, operator 1
/// first: the carriers on row 0 left to right, each modulator a row above its highest target,
/// in the first free column from its leftmost target's.
pub fn algorithm_layout(algorithm: usize) -> [(usize, usize); OPERATORS] {
    let graph = algorithm_graph(algorithm);
    let targets = |j: usize| (0..OPERATORS).filter(move |&k| (graph.modulators[k] >> j) & 1 == 1);
    let mut rows: [Option<usize>; OPERATORS] =
        std::array::from_fn(|k| ((graph.carriers >> k) & 1 == 1).then_some(0));
    while rows.contains(&None) {
        for j in 0..OPERATORS {
            let below: Option<Vec<usize>> = targets(j).map(|k| rows[k]).collect();
            if rows[j].is_none() {
                rows[j] = below
                    .and_then(|below| below.into_iter().max())
                    .map(|row| row + 1);
            }
        }
    }
    let rows = rows.map(Option::unwrap_or_default);
    let mut order: [usize; OPERATORS] = std::array::from_fn(|k| k);
    order.sort_by_key(|&k| (rows[k], k));
    let mut cells = [None; OPERATORS];
    for k in order {
        let leftmost = targets(k)
            .filter_map(|t| cells[t])
            .map(|(column, _)| column)
            .min();
        let mut column = leftmost.unwrap_or(0);
        while cells.contains(&Some((column, rows[k]))) {
            column += 1;
        }
        cells[k] = Some((column, rows[k]));
    }
    cells.map(Option::unwrap_or_default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::atlante_vectors;

    fn frequency(f: i32) -> f64 {
        f64::from(ROMS.increment(f)) * FS_CHIP / f64::from(1 << 23)
    }

    fn ratio(coarse: i32) -> Tuning {
        Tuning {
            fixed: false,
            coarse,
            fine: 0,
            detune: 7,
        }
    }

    fn at_rest(key: u8) -> i32 {
        voice_word(key_word(key), PITCH_EG_REST, 0x100)
    }

    /// The die's rows of 32 for each output bit but `skip`: 256 groups as 8 rows of 32, the row
    /// picked by the group's top 3 bits. Returns the rows with a 1 and the rows all 0.
    fn rows(values: &[i32], bits: u32, skip: Option<u32>) -> (u32, u32) {
        let (mut used, mut zeros) = (0, 0);
        for bit in (0..bits).filter(|&bit| Some(bit) != skip) {
            for row in values.chunks(32) {
                if row.iter().any(|&v| ((v >> bit) & 1) == 1) {
                    used += 1;
                } else {
                    zeros += 1;
                }
            }
        }
        (used, zeros)
    }

    #[test]
    fn the_exponential_rom_fills_the_die_s_128_rows() {
        let exp = &ROMS.exp;
        assert_eq!(
            (exp[0], exp[1023]),
            (2048, 4093),
            "12 bits with the leading 1"
        );
        let absolute: Vec<i32> = (0..256).map(|g| exp[g * 4] - 2048).collect();
        let deltas: Vec<Vec<i32>> = (1..4)
            .map(|k| (0..256).map(|g| exp[g * 4 + k] - exp[g * 4]).collect())
            .collect();
        let widest: Vec<i32> = deltas.iter().map(|d| *d.iter().max().unwrap()).collect();
        assert_eq!(widest, [3, 6, 9], "the deltas' 2, 3 and 4 bits");
        let absolute_zero = rows(&absolute, 11, None).1;
        let widths = [2, 3, 4];
        let delta_zero: u32 = (deltas.iter().zip(widths))
            .map(|(d, w)| rows(d, w, None).1)
            .sum();
        let forced = (deltas.iter().zip(widths))
            .flat_map(|(d, w)| (0..w).map(move |bit| (d, bit)))
            .filter(|&(d, bit)| {
                let all_ones = |half: &[i32]| half.iter().all(|&v| ((v >> bit) & 1) == 1);
                all_ones(&d[..128]) || all_ones(&d[128..])
            })
            .count() as u32;
        let die_rows = 11 * 8 - absolute_zero + 9 * 8 - delta_zero - 4 * forced;
        assert_eq!(
            (absolute_zero, delta_zero, forced, die_rows),
            (8, 12, 3, 128)
        );
    }

    #[test]
    fn the_log_sine_rom_fills_the_die_s_5344_bits_and_its_rounding_moves_entry_233() {
        let log_sin = &ROMS.log_sin;
        let rounded = |n: usize| {
            let sine = ((n as f64 + 0.5) / 1024.0 * PI / 2.0).sin();
            (-sine.log2() * 1024.0).round() as i32
        };
        let moved: Vec<usize> = (0..1024).filter(|&n| log_sin[n] != rounded(n)).collect();
        assert_eq!(moved, [233]);
        assert_eq!((log_sin[0], log_sin[233], log_sin[1023]), (10597, 1549, 0));
        let absolute: Vec<i32> = (0..256).map(|g| log_sin[g * 4 + 3]).collect();
        let deltas: Vec<Vec<i32>> = (0..3)
            .map(|k| {
                (0..256)
                    .map(|g| log_sin[g * 4 + k] - log_sin[g * 4 + 3])
                    .collect()
            })
            .collect();
        let widths: Vec<u32> = (deltas.iter())
            .map(|d| 32 - d.iter().max().unwrap().leading_zeros())
            .collect();
        assert!(*absolute.iter().max().unwrap() < (1 << 13));
        assert_eq!(widths, [12, 11, 9], "the deltas' widths");
        assert!(
            deltas[0].iter().all(|&d| ((d >> 10) & 1) == 0),
            "a second bit always 0"
        );
        assert!(
            deltas[1].iter().all(|&d| ((d >> 9) & 1) == 0),
            "a second bit always 0"
        );
        let bits = 32
            * (rows(&absolute, 13, None).0
                + rows(&deltas[0], 12, Some(10)).0
                + rows(&deltas[1], 11, Some(9)).0
                + rows(&deltas[2], 9, None).0);
        assert_eq!(bits, 5344);
    }

    #[test]
    fn the_words_are_their_formulas_and_a4_s_f_10443_is_440_123_hz() {
        let keys = [0, 1, 60, 69, 127].map(key_word);
        assert_eq!(keys, [0, 0, 20136, 23208, 43008]);
        let coarse = [0, 1, 2, 11, 31].map(|c| ratio(c).word());
        assert_eq!(
            coarse,
            [4908, 9004, 13100, 23172, 29296],
            "COARSE 0 wraps at 16 bits"
        );
        let fine = [1, 50, 99].map(|fine| Tuning { fine, ..ratio(1) }.word());
        assert_eq!(fine, [9062, 11400, 13070]);
        let fixed = [0, 1, 2, 3].map(|coarse| {
            let tuning = Tuning {
                fixed: true,
                ..ratio(coarse)
            };
            tuning.word()
        });
        assert_eq!(fixed, [5804, 19410, 33016, 46624]);
        let a4 = ratio(1).f(at_rest(69), 0);
        assert_eq!(a4, 10443);
        assert!((frequency(a4) - 440.123).abs() < 0.0005);
        assert!((frequency(ratio(1).f(at_rest(60), 0)) - 261.639).abs() < 0.0005);
    }

    #[test]
    fn the_shown_frequency_is_the_word_s_within_a_step() {
        let tuning = |fixed, coarse: u8, fine: u8| Tuning {
            fixed,
            coarse: i32::from(coarse),
            fine: i32::from(fine),
            detune: 7,
        };
        for (fixed, coarse, fine) in [
            (false, 0, 0),
            (false, 1, 50),
            (false, 31, 99),
            (true, 3, 99),
        ] {
            let octaves =
                f64::from(tuning(fixed, coarse, fine).word() - tuning(fixed, 1, 0).word());
            let shown = shown_frequency(fixed, coarse, fine) / shown_frequency(fixed, 1, 0);
            let off = (shown.log2() - octaves / 4096.0).abs();
            assert!(off < 2.0 / 4096.0, "{fixed} {coarse} {fine}: {off} octaves");
        }
    }

    #[test]
    fn fixed_mode_takes_no_key_and_detune_steps_unevenly() {
        let fixed = [(0, 0), (1, 0), (2, 50), (3, 99)].map(|(coarse, fine)| {
            let tuning = Tuning {
                fixed: true,
                fine,
                ..ratio(coarse)
            };
            assert_eq!(tuning.f(at_rest(30), 0), tuning.f(at_rest(90), 0));
            frequency(tuning.f(at_rest(69), 0))
        });
        for (hz, expected) in fixed.iter().zip([0.99496, 9.99641, 316.0458, 9762.864]) {
            assert!(
                (hz / expected - 1.0).abs() < 1e-5,
                "{hz} Hz, not {expected}"
            );
        }
        let cents = [0, 8, 14].map(|detune| {
            let f = Tuning { detune, ..ratio(1) }.f(at_rest(69), 0);
            1200.0 * (frequency(f) / frequency(ratio(1).f(at_rest(69), 0))).log2()
        });
        for (cents, expected) in cents.iter().zip([-7.383, 0.0, 5.884]) {
            assert!(
                (cents - expected).abs() < 0.001,
                "{cents} cents, not {expected}"
            );
        }
    }

    #[test]
    fn every_key_from_12_at_ratio_1_is_within_0_09_to_1_37_cents_above_equal_temperament() {
        for key in 12..=127 {
            let hz = frequency(ratio(1).f(at_rest(key), 0));
            let cents = 1200.0 * (hz / (440.0 * ((f64::from(key) - 69.0) / 12.0).exp2())).log2();
            assert!((0.089..1.361).contains(&cents), "key {key}: {cents} cents");
        }
    }

    fn set(operators: &[usize]) -> u8 {
        operators.iter().map(|k| 1 << (k - 1)).sum()
    }

    #[test]
    fn the_rom_s_graphs_give_each_carrier_its_com_and_the_chart_s_algorithms() {
        for (n, algorithm) in ROMS.algorithms.iter().enumerate() {
            let Graph {
                feedback, carriers, ..
            } = algorithm_graph(n);
            assert!(feedback.is_some(), "algorithm {}: one feedback", n + 1);
            for k in (1..=OPERATORS).filter(|k| (carriers >> (k - 1)) & 1 == 1) {
                let com = u32::from(algorithm[k % OPERATORS].com);
                assert_eq!(com + 1, carriers.count_ones(), "algorithm {}", n + 1);
            }
        }
        let graph_of = |n: usize| algorithm_graph(n - 1);
        let graph = |modulators, carriers| Graph {
            modulators,
            feedback: Some((set(&[6]), 6)),
            carriers,
        };
        let one = [set(&[2]), 0, set(&[4]), set(&[5]), set(&[6]), 0];
        assert_eq!(graph_of(1), graph(one, set(&[1, 3])));
        assert_eq!(
            graph_of(4).feedback,
            Some((set(&[4]), 6)),
            "the loop 6, 5, 4 back to 6"
        );
        assert_eq!(
            graph_of(6).feedback,
            Some((set(&[5]), 6)),
            "the loop 6, 5 back to 6"
        );
        let sixteen = [set(&[2, 3, 5]), 0, set(&[4]), 0, set(&[6]), 0];
        assert_eq!(graph_of(16), graph(sixteen, set(&[1])));
        let all = set(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(graph_of(32), graph([0; OPERATORS], all));
    }

    #[test]
    fn every_layout_fits_six_columns_and_four_rows_one_operator_a_cell_modulators_above() {
        for n in 0..ALGORITHMS {
            let cells = algorithm_layout(n);
            let graph = algorithm_graph(n);
            for (k, &(column, row)) in cells.iter().enumerate() {
                assert!(
                    (column < 6) && (row < 4),
                    "algorithm {}: OP{}",
                    n + 1,
                    k + 1
                );
                assert_eq!(
                    cells.iter().filter(|&&cell| cell == (column, row)).count(),
                    1,
                    "algorithm {}: one operator a cell",
                    n + 1
                );
                for j in (0..OPERATORS).filter(|j| (graph.modulators[k] >> j) & 1 == 1) {
                    assert!(cells[j].1 > row, "algorithm {}: OP{} above", n + 1, j + 1);
                }
            }
            let (sources, target) = graph.feedback.unwrap();
            let highest = (0..OPERATORS)
                .filter(|j| (sources >> j) & 1 == 1)
                .map(|j| cells[j].1);
            assert!(
                highest.max() <= Some(cells[target - 1].1),
                "algorithm {}: the loop runs up",
                n + 1
            );
        }
        let cell = |k: usize, column, row| (k, (column, row));
        let chart = |n: usize, expected: &[(usize, (usize, usize))]| {
            let cells = algorithm_layout(n - 1);
            for &(k, at) in expected {
                assert_eq!(cells[k - 1], at, "algorithm {n}: OP{k}");
            }
        };
        let sixteen = [
            cell(1, 0, 0),
            cell(2, 0, 1),
            cell(3, 1, 1),
            cell(5, 2, 1),
            cell(4, 1, 2),
            cell(6, 2, 2),
        ];
        chart(16, &sixteen);
        let one = [
            cell(1, 0, 0),
            cell(2, 0, 1),
            cell(3, 1, 0),
            cell(4, 1, 1),
            cell(5, 1, 2),
            cell(6, 1, 3),
        ];
        chart(1, &one);
        let four = [
            cell(1, 0, 0),
            cell(2, 0, 1),
            cell(3, 0, 2),
            cell(4, 1, 0),
            cell(5, 1, 1),
            cell(6, 1, 2),
        ];
        chart(4, &four);
        let six = [
            cell(1, 0, 0),
            cell(2, 0, 1),
            cell(3, 1, 0),
            cell(4, 1, 1),
            cell(5, 2, 0),
            cell(6, 2, 1),
        ];
        chart(6, &six);
        chart(32, &std::array::from_fn::<_, 6, _>(|k| cell(k + 1, k, 0)));
    }

    /// A vectors' case: the voice's inputs and each sample's M and DAC output.
    struct Case {
        algorithm: usize,
        feedback: u32,
        f: [i32; OPERATORS],
        attenuation: [i32; OPERATORS],
        samples: Vec<[i32; 2]>,
    }

    fn case(text: &str) -> Case {
        let mut lines =
            (text.lines())
                .filter(|line| !line.starts_with('#'))
                .map(|line| -> Vec<i32> {
                    line.split_whitespace()
                        .map(|x| x.parse().unwrap())
                        .collect()
                });
        let head = lines.next().unwrap();
        Case {
            algorithm: head[0] as usize,
            feedback: head[1] as u32,
            f: lines.next().unwrap().try_into().unwrap(),
            attenuation: lines.next().unwrap().try_into().unwrap(),
            samples: lines.map(|pair| pair.try_into().unwrap()).collect(),
        }
    }

    #[test]
    fn the_streams_equal_the_model_s_vectors() {
        let cases = [
            "stack-2-1",
            "stack-6-5-4-3",
            "two-stacks",
            "sum-of-modulators",
            "feedback-6-into-4",
            "delayed-6-into-4",
            "loop-6-5-4",
            "all-carriers",
            "feedback-7-alone",
            "feedback-7-stack",
            "fixed-and-detune",
            "full-alg-32-fbl-7",
        ];
        for name in cases {
            let case = case(&atlante_vectors(name));
            assert_eq!(case.samples.len(), 4096, "{name}");
            let mut voice = Voice {
                attenuation: case.attenuation,
                ..Voice::default()
            };
            voice.set_f(case.f);
            let algorithm = &ROMS.algorithms[case.algorithm - 1];
            for (n, &expected) in case.samples.iter().enumerate() {
                let m = voice.tick(&ROMS, algorithm, case.feedback);
                assert_eq!([m, dac(m)], expected, "{name}, sample {n}");
            }
        }
    }

    fn rms(signal: impl Iterator<Item = i32>) -> f64 {
        let (sum, count) = signal.fold((0.0, 0), |(sum, count), x| {
            (sum + f64::from(x).powi(2), count + 1)
        });
        (sum / f64::from(count)).sqrt()
    }

    /// Operator 1 alone, a carrier in every algorithm, at the attenuation 256.
    fn carrier(algorithm: &Algorithm) -> f64 {
        // 2^15 samples at 2^-8 cycles a sample: whole periods
        let mut voice = Voice {
            increment: [1 << 15, 0, 0, 0, 0, 0],
            attenuation: [256, 4095, 4095, 4095, 4095, 4095],
            ..Voice::default()
        };
        rms((0..1 << 15).map(|_| voice.tick(&ROMS, algorithm, 0)))
    }

    #[test]
    fn com_lowers_a_carrier_by_the_count_of_carriers_within_0_01_db() {
        let alone = carrier(&ROMS.algorithms[15]);
        for algorithm in &ROMS.algorithms {
            let com = usize::from(algorithm[1].com);
            let db = 20.0 * (carrier(algorithm) / alone).log10();
            let expected = [0.0, -6.02, -9.78, -12.04, -14.30, -15.80][com];
            assert!((db - expected).abs() < 0.01, "COM {com}: {db} dB");
        }
    }

    #[test]
    fn the_dac_keeps_11_bits_and_its_scale_by_the_leading_sign_bits() {
        let cases = [
            (0, 0),
            (1023, 1023),
            (1025, 1024),
            (2047, 2046),
            (2049, 2048),
            (4095, 4092),
            (4097, 4096),
            (16383, 16376),
            (20000, 16376),
            (-1024, -1024),
            (-1025, -1026),
            (-2049, -2052),
            (-16384, -16384),
            (-20000, -16384),
        ];
        for (m, out) in cases {
            assert_eq!(dac(m), out, "M {m}");
        }
    }

    #[test]
    fn the_total_attenuation_16383_gives_exactly_0() {
        assert!((0..4096).all(|index| ROMS.operator(index, LARGEST_ATTENUATION) == 0));
        assert_eq!(ROMS.operator(0x3FF, 0), 16372, "the full output");
    }

    #[test]
    fn every_operator_at_full_in_algorithm_32_at_feedback_7_never_overflows() {
        for key in [24, 60, 108] {
            let mut voice = Voice::default();
            let tunings = [1, 2, 3, 4, 5, 6].map(|coarse| ratio(coarse).f(at_rest(key), 0));
            voice.set_f(tunings);
            voice.start(true);
            for _ in 0..FS_CHIP as usize {
                let m = voice.tick(&ROMS, &ROMS.algorithms[31], 7);
                assert!(m.abs() <= 6 * 16372);
            }
        }
    }
}
