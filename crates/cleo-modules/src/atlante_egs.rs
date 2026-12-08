//! Atlante's envelope generator: what the control CPU computes from a voice's data (the DX7's
//! v1.8 firmware as ajxs's annotated disassembly reads it: the rate and level registers, the
//! keyboard level scaling, the velocity, the operator level byte at key on) and the envelope
//! chip's 12-bit counter by Raph Levien's measurements of a real DX7 (MSFA's wiki page
//! `Dx7Envelope`): the tick patterns, the attack's factor and jump, the stages, rate scaling.

use crate::atlante_ops::{FS_CHIP, OPERATORS};

/// The full scale's attenuation (1/256 octave): L 99 at OUTPUT LEVEL 99 and velocity's 15.
pub(crate) const FULL: i32 = 256;
/// The attenuation the envelope holds at: 3824 below the full scale.
pub(crate) const HOLD: i32 = 4080;
/// An attack starts at most this far above the hold: 39.98 dB.
const ATTACK_JUMP: i32 = 1700;
/// Base ticks taken per 8, by the qrate's two low bits.
const TICK_PATTERNS: [u8; 4] = [0b0101_0101, 0b0101_0111, 0b0111_0111, 0b0111_1111];
/// A level's attenuation below 20, in 1/32 octave (`99 − v` from 20 on): the firmware's table.
const LOW_LEVELS: [i32; 20] = [
    127, 122, 118, 114, 110, 107, 104, 102, 100, 98, 96, 94, 92, 90, 88, 86, 85, 84, 82, 81,
];
/// MIDI velocity `>> 2` to the velocity factor: the firmware's MIDI table read through its
/// operator table.
const VELOCITY: [i32; 32] = [
    128, 124, 118, 116, 114, 109, 106, 103, 94, 88, 82, 76, 70, 64, 58, 52, 52, 46, 46, 40, 40, 30,
    30, 21, 21, 12, 12, 4, 4, 0, 0, 0,
];
const STAGES: usize = 4;
const RELEASE: usize = 3;
const LARGEST_QRATE: i32 = 63;
pub(crate) const LARGEST_BYTE: i32 = 255;
const SMALLEST_BYTE: i32 = 4;
/// The curves' attenuation and a scaled level are held here, in 1/32 octave.
const LARGEST_SCALED: i32 = 127;
/// Below this many groups an EXP curve is linear.
const EXP_LINEAR: i32 = 10;
/// The key the page draws envelopes at.
const DRAWN_KEY: u8 = 60;

/// A level 0–99 as attenuation in 1/32 octave.
pub(crate) fn lg(level: i32) -> i32 {
    match level {
        0..20 => LOW_LEVELS[level as usize],
        _ => 99 - level,
    }
}

/// The keyboard level scaling curve `i` groups of three keys from the breakpoint: LIN (curves
/// 0 and 3) `8 i`, EXP (1 and 2) `i` below 10 and `⌊2.1 · 2^(i/4)⌋` from 10 on, both held at 255
/// where the firmware's 36-entry tables end.
fn curve(curve: i32, i: i32) -> i32 {
    let value = match curve {
        0 | 3 => 8 * i,
        _ if i < EXP_LINEAR => i,
        _ => (2.1 * (f64::from(i) / 4.0).exp2()) as i32,
    };
    value.min(LARGEST_BYTE)
}

/// One operator's registers the firmware writes: the qrates, the levels in 1/4 octave, RATE
/// SCALING.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Registers {
    qrates: [i32; STAGES],
    levels: [i32; STAGES],
    rate_scaling: i32,
}

impl Registers {
    /// From R1–R4 and L1–L4 (0–99) and RATE SCALING (0–7).
    pub(crate) fn new(rates: [i32; STAGES], levels: [i32; STAGES], rate_scaling: i32) -> Self {
        Self {
            qrates: rates.map(|rate| (164 * rate) >> 8),
            levels: levels.map(|level| lg(level) >> 1),
            rate_scaling,
        }
    }

    /// The operator page's envelope at the key 60 and the full-scale byte: the stages to L1,
    /// L2 and L3 from the hold, then to L4 from L3, each as `drawn_stage`'s points.
    pub(crate) fn drawn(&self) -> [Vec<(f64, i32)>; STAGES] {
        let group = key_group(DRAWN_KEY);
        let full = LevelByte {
            output_level: 99,
            ..LevelByte::default()
        };
        let mut envelope = Envelope {
            byte: full.byte(group, 100),
            group,
            ..Envelope::default()
        };
        let mut e = HOLD;
        std::array::from_fn(|stage| {
            envelope.stage = stage;
            let target = envelope.target(self);
            let points = drawn_stage(e, target, envelope.qrate(self));
            e = target;
            points
        })
    }
}

/// One stage from the attenuation `e` to `target` at qrate `q`, tick by tick as the counter
/// takes them, without the samples: (seconds, attenuation) at each 256-unit band an attack
/// crosses, a decay straight.
fn drawn_stage(e: i32, target: i32, q: i32) -> Vec<(f64, i32)> {
    let period = 1 << (11 - (q >> 2)).max(0);
    let ticks_a_second = f64::from(4 + (q & 3)) / 8.0 / f64::from(period) * FS_CHIP;
    let step = 1 << ((q >> 2) - 11).max(0);
    if target >= e {
        let ticks = (target - e + step - 1) / step;
        return vec![(0.0, e), (f64::from(ticks) / ticks_a_second, target)];
    }
    let mut e = e.min(HOLD - ATTACK_JUMP).max(target);
    let mut points = vec![(0.0, e)];
    let mut ticks = 0;
    while e > target {
        let band = e >> 8;
        (e, ticks) = ((e - (1 + (e >> 8)) * step).max(target), ticks + 1);
        if (e == target) || ((e >> 8) != band) {
            points.push((f64::from(ticks) / ticks_a_second, e));
        }
    }
    points
}

/// What sets an operator's level byte at key on.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LevelByte {
    pub(crate) output_level: i32,
    /// The key `breakpoint + 21`.
    pub(crate) breakpoint: i32,
    /// Left, right.
    pub(crate) depths: [i32; 2],
    /// Left, right: −LIN, −EXP, +EXP, +LIN.
    pub(crate) curves: [i32; 2],
    /// KEY VELOCITY 0–7.
    pub(crate) sensitivity: i32,
}

impl LevelByte {
    /// OUTPUT LEVEL with the keyboard level scaling at the key's `group` (its word `>> 10`), in
    /// 1/16 octave: the breakpoint's own group takes the right curve's first step.
    fn scaled(&self, group: i32) -> i32 {
        let breakpoint = key_group(self.breakpoint as u8 + 20);
        let (side, i) = if group >= breakpoint {
            (1, group + 1 - breakpoint)
        } else {
            (0, breakpoint - 1 - group)
        };
        let depth = (660 * self.depths[side]) >> 8;
        let amount = ((curve(self.curves[side], i) * depth) >> 8).min(LARGEST_SCALED);
        let level = lg(self.output_level);
        let scaled = if self.curves[side] >= 2 {
            (level - amount).max(0)
        } else {
            (level + amount).min(LARGEST_SCALED)
        };
        scaled << 1
    }

    /// The page's scaling curve: each key's scaled level, in 1/16 octave.
    pub(crate) fn drawn(&self) -> [i32; 128] {
        std::array::from_fn(|key| self.scaled(key_group(key as u8)))
    }

    /// The operator level byte at key on: velocity's term plus the scaled level, 4 to 255.
    pub(crate) fn byte(&self, group: i32, velocity: u8) -> i32 {
        let s = self.sensitivity;
        let velocity = 15 - 2 * s + ((32 * s * VELOCITY[usize::from(velocity >> 2)]) >> 8);
        (velocity + self.scaled(group)).clamp(SMALLEST_BYTE, LARGEST_BYTE)
    }
}

/// The key's group of three, which the level byte and rate scaling read.
pub(crate) fn key_group(key: u8) -> i32 {
    crate::atlante_ops::key_word(key) >> 10
}

/// The counter's step at the EGS's sample count `count` and qrate `q`: 0 between ticks.
fn step(count: u32, q: i32) -> i32 {
    let shift = (11 - (q >> 2)).max(0);
    let base = count >> shift;
    let ticks = (count & ((1 << shift) - 1)) == 0;
    if ticks && (((TICK_PATTERNS[(q & 3) as usize] >> (base & 7)) & 1) == 1) {
        1 << ((q >> 2) - 11).max(0)
    } else {
        0
    }
}

/// One operator's envelope: its 12-bit attenuation (1/256 octave, 0 the loudest) and stage,
/// with the byte and the key's group as its key on set them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Envelope {
    e: i32,
    stage: usize,
    byte: i32,
    group: i32,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            e: HOLD,
            stage: RELEASE,
            byte: 0,
            group: 0,
        }
    }
}

impl Envelope {
    /// A stage's target: 64 a level step and 16 a byte step, the byte counted from 1, so L 99
    /// at OUTPUT LEVEL 99 and byte 15 is 256.
    fn target(&self, registers: &Registers) -> i32 {
        (64 * registers.levels[self.stage] + 16 * (self.byte + 1)).min(HOLD)
    }

    fn qrate(&self, registers: &Registers) -> i32 {
        let scaling = (registers.rate_scaling * (self.group - 7).clamp(0, 31)) >> 3;
        (registers.qrates[self.stage] + scaling).min(LARGEST_QRATE)
    }

    /// Enters `stage` from wherever the attenuation is; an attack starts no quieter than the
    /// jump, never past its target.
    fn enter(&mut self, registers: &Registers, stage: usize) {
        self.stage = stage;
        let target = self.target(registers);
        if target < self.e {
            self.e = self.e.min(HOLD - ATTACK_JUMP).max(target);
        }
    }

    pub(crate) fn key_on(&mut self, registers: &Registers, byte: i32, group: i32) {
        (self.byte, self.group) = (byte, group);
        self.enter(registers, 0);
    }

    pub(crate) fn key_off(&mut self, registers: &Registers) {
        if self.stage != RELEASE {
            self.enter(registers, RELEASE);
        }
    }

    /// One sample at the EGS's sample count: a decay adds one a step, an attack takes off
    /// `1 + (e >> 8)`; reaching the target enters the next stage, L3 holding until key off.
    pub(crate) fn tick(&mut self, count: u32, registers: &Registers) -> i32 {
        let target = self.target(registers);
        let step = step(count, self.qrate(registers));
        if target < self.e {
            self.e = (self.e - (1 + (self.e >> 8)) * step).max(target);
        } else {
            self.e = (self.e + step).min(target);
        }
        if (self.e == target) && (self.stage < 2) {
            self.enter(registers, self.stage + 1);
        }
        self.e
    }
}

/// A voice's six envelopes, operator 1 first.
pub(crate) type Envelopes = [Envelope; OPERATORS];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::atlante_vectors;

    /// The firmware's `TABLE_KBD_SCALING_CURVE_LIN` and `_EXP`.
    const FIRMWARE_LIN: [i32; 36] = [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160,
        168, 178, 184, 192, 200, 208, 216, 224, 232, 240, 248, 255, 255, 255, 255,
    ];
    const FIRMWARE_EXP: [i32; 36] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 14, 16, 19, 23, 28, 33, 39, 47, 57, 67, 80, 95, 113, 134,
        160, 190, 224, 255, 255, 255, 255, 255, 255, 255, 255,
    ];
    /// The firmware's `TABLE_MIDI_VEL` and `TABLE_OP_VOLUME_VELOCITY_SCALE`.
    const FIRMWARE_MIDI_VELOCITY: [usize; 32] = [
        110, 100, 90, 85, 80, 75, 70, 65, 58, 54, 50, 46, 42, 38, 34, 30, 28, 26, 24, 22, 20, 18,
        16, 14, 12, 10, 8, 6, 4, 2, 1, 0,
    ];
    const FIRMWARE_VELOCITY_SCALE: [i32; 32] = [
        0, 4, 12, 21, 30, 40, 46, 52, 58, 64, 70, 76, 82, 88, 94, 100, 103, 106, 109, 112, 114,
        116, 118, 120, 122, 124, 126, 128, 130, 131, 132, 133,
    ];

    fn plain(output_level: i32) -> LevelByte {
        LevelByte {
            output_level,
            breakpoint: 39,
            ..LevelByte::default()
        }
    }

    #[test]
    fn levels_and_velocity_are_the_firmware_s_tables() {
        assert_eq!([lg(0), lg(19), lg(20), lg(99)], [127, 81, 79, 0]);
        let composed = FIRMWARE_MIDI_VELOCITY.map(|i| FIRMWARE_VELOCITY_SCALE[i >> 2]);
        assert_eq!(composed, VELOCITY);
    }

    #[test]
    fn the_scaling_curves_are_their_formulas_and_differ_from_the_firmware_s_at_five_entries() {
        let differences = |kind: i32, table: &[i32; 36]| -> Vec<(i32, i32, i32)> {
            (0..36)
                .map(|i| (i, curve(kind, i), table[i as usize]))
                .filter(|(_, ours, theirs)| ours != theirs)
                .collect()
        };
        assert_eq!(differences(0, &FIRMWARE_LIN), [(22, 176, 178)]);
        assert_eq!(
            differences(1, &FIRMWARE_EXP),
            [(19, 56, 57), (21, 79, 80), (25, 159, 160), (27, 226, 224)]
        );
        assert_eq!(
            [curve(3, 99), curve(2, 99)],
            [255, 255],
            "held past the tables"
        );
    }

    #[test]
    fn the_operator_byte_follows_the_firmware_s_routine() {
        let scaled = |output_level, depths, curves| LevelByte {
            depths,
            curves,
            ..plain(output_level)
        };
        let cases = [
            // velocity and its holds: 15 at sensitivity 0, at least 4, at most 255
            (plain(99), 60, 100, 0, 15),
            (
                LevelByte {
                    sensitivity: 7,
                    ..plain(99)
                },
                60,
                127,
                0,
                4,
            ),
            (
                LevelByte {
                    sensitivity: 7,
                    ..plain(99)
                },
                60,
                1,
                0,
                113,
            ),
            (plain(0), 60, 100, 254, 255),
            // − LIN far left held at 127, + LIN far right held at 0
            (scaled(30, [99, 0], [0, 0]), 21, 100, 254, 255),
            (scaled(90, [0, 99], [0, 3]), 108, 100, 0, 15),
            // the breakpoint's group (keys 58–60) takes the right curve's first step
            (scaled(70, [99, 99], [0, 0]), 57, 100, 58, 73),
            (scaled(70, [99, 99], [0, 0]), 58, 100, 72, 87),
            (scaled(70, [99, 99], [0, 0]), 60, 100, 72, 87),
            (scaled(70, [99, 99], [0, 0]), 61, 100, 88, 103),
            (
                LevelByte {
                    sensitivity: 2,
                    ..scaled(85, [40, 60], [2, 1])
                },
                36,
                100,
                24,
                38,
            ),
            // the curves' ends held at 255 where the firmware reads past its tables
            (
                LevelByte {
                    breakpoint: 0,
                    ..scaled(50, [0, 99], [0, 1])
                },
                127,
                100,
                254,
                255,
            ),
            (
                LevelByte {
                    breakpoint: 99,
                    ..scaled(50, [99, 0], [1, 0])
                },
                0,
                100,
                254,
                255,
            ),
        ];
        for (level, key, velocity, scaled, byte) in cases {
            let group = key_group(key);
            assert_eq!(level.scaled(group), scaled, "{level:?} at {key}");
            assert_eq!(level.byte(group, velocity), byte, "{level:?} at {key}");
        }
    }

    #[test]
    fn a_decay_steps_by_its_pattern_at_every_qrate() {
        for q in 0..=LARGEST_QRATE {
            let shift = (11 - (q >> 2)).max(0);
            let steps: i32 = (0..1 << 20).map(|count| step(count, q)).sum();
            assert_eq!(steps, (4 + (q & 3)) << ((q >> 2) + 6), "qrate {q}");
            let ticks = (0..8_u32 << shift).filter(|&c| step(c, q) > 0).count();
            assert_eq!(ticks, 4 + (q & 3) as usize, "qrate {q}: ticks in 8");
        }
    }

    fn registers(rates: [i32; 4], levels: [i32; 4]) -> Registers {
        Registers::new(rates, levels, 0)
    }

    #[test]
    fn an_attack_jumps_from_the_hold_and_steps_by_its_factor() {
        let registers = registers([40, 99, 99, 99], [99, 99, 99, 0]);
        let mut envelope = Envelope::default();
        envelope.key_on(&registers, 15, 19);
        assert_eq!(envelope.e, HOLD - ATTACK_JUMP, "the jump");
        let before = envelope.e;
        assert_eq!(envelope.tick(0, &registers), before - (1 + (before >> 8)));
        let mut louder = Envelope {
            e: 1000,
            ..Envelope::default()
        };
        louder.key_on(&registers, 15, 19);
        assert_eq!(louder.e, 1000, "from where it is");
        let mut past = Envelope {
            e: 257,
            ..Envelope::default()
        };
        past.key_on(&registers, 15, 19);
        assert_eq!(past.tick(0, &registers), 256, "never past the target");
    }

    #[test]
    fn stages_follow_their_targets_and_keys_from_any_level() {
        let registers = registers([99, 99, 99, 99], [99, 50, 80, 0]);
        let targets = [256, 1792, 832, HOLD];
        let mut envelope = Envelope::default();
        envelope.key_on(&registers, 15, 19);
        let mut stages = vec![(envelope.stage, envelope.e)];
        for count in 0..10_000 {
            envelope.tick(count, &registers);
            if stages.last().unwrap().0 != envelope.stage {
                stages.push((envelope.stage, envelope.e));
            }
        }
        assert_eq!(stages, [(0, 2380), (1, targets[0]), (2, targets[1])]);
        assert_eq!(envelope.e, targets[2], "L3 holds");
        envelope.key_off(&registers);
        assert_eq!((envelope.stage, envelope.e), (RELEASE, targets[2]));
        envelope.key_off(&registers);
        assert_eq!(envelope.stage, RELEASE, "a second key off changes nothing");
        for count in 0..2000 {
            envelope.tick(count, &registers);
        }
        assert_eq!(envelope.e, HOLD, "released to the hold");
        // a key off in the attack and a key on in the release go on from where it is
        envelope.key_on(&registers, 15, 19);
        envelope.tick(0, &registers);
        let attacking = envelope.e;
        envelope.key_off(&registers);
        assert_eq!(envelope.e, attacking);
        let releasing = envelope.tick(0, &registers);
        envelope.key_on(&registers, 15, 19);
        assert_eq!(envelope.e, releasing);
    }

    /// Samples from key on until `done` holds.
    fn samples_until(rates: [i32; 4], levels: [i32; 4], start: i32, done: i32) -> u32 {
        let registers = registers(rates, levels);
        let mut envelope = Envelope {
            e: start,
            ..Envelope::default()
        };
        envelope.key_on(&registers, 15, 19);
        (0..u32::MAX)
            .find(|&count| envelope.tick(count, &registers) == done)
            .unwrap()
    }

    #[test]
    fn decays_and_attacks_take_their_times_within_one_sample() {
        // full to the hold: 3824 steps at (4 + q mod 4) / 8 · 2^(q/4 − 11) a sample
        for (rate, seconds) in [
            (0, 319.0),
            (25, 19.9),
            (50, 1.25),
            (75, 0.0779),
            (99, 0.00556),
        ] {
            let q = (164 * rate) >> 8;
            let per_sample = f64::from(4 + (q & 3)) / 8.0 * f64::from((q >> 2) - 11).exp2();
            let expected = 3824.0 / per_sample;
            let counted = samples_until([99, rate, 99, 99], [99, 0, 0, 0], 256, HOLD);
            let counted = f64::from(counted - samples_until([99, 99, 99, 99], [99; 4], 256, 256));
            assert!(
                (counted - expected).abs() <= 1.0,
                "R {rate}: {counted} against {expected}"
            );
            let error = (counted / FS_CHIP - seconds).abs() / seconds;
            assert!(error < 0.005, "R {rate}: {} s", counted / FS_CHIP);
        }
        // the hold to full, as the model counts it
        for (rate, samples) in [(99, 32), (80, 269), (60, 2528), (40, 24256), (20, 242_688)] {
            let counted = samples_until([rate, 99, 99, 99], [99, 99, 99, 0], HOLD, 256);
            assert!(counted.abs_diff(samples) <= 1, "R {rate}: {counted}");
        }
    }

    #[test]
    fn the_drawn_stage_times_are_the_counted_ones_within_1_percent_and_a_tick_period() {
        let full = FULL;
        for (rate, l1, start) in [
            (40, 99, HOLD),
            (60, 99, HOLD),
            (99, 99, HOLD),
            (60, 70, full),
            (75, 0, full),
        ] {
            let registers = registers([rate, 99, 99, 99], [l1, l1, l1, 0]);
            let target = Envelope {
                byte: 15,
                stage: 0,
                ..Envelope::default()
            }
            .target(&registers);
            let counted = f64::from(samples_until(
                [rate, 99, 99, 99],
                [l1, l1, l1, 0],
                start,
                target,
            )) / FS_CHIP;
            let points = drawn_stage(start, target, registers.qrates[0]);
            let (drawn, end) = *points.last().unwrap();
            assert_eq!(end, target, "R {rate} L {l1}");
            let period = f64::from(1 << (11 - (registers.qrates[0] >> 2)).max(0)) / FS_CHIP;
            assert!(
                (drawn - counted).abs() <= 0.01 * counted + period,
                "R {rate} L {l1}: drawn {drawn} s, counted {counted} s"
            );
        }
    }

    #[test]
    fn the_drawn_envelope_runs_from_the_hold_through_its_levels_to_l4() {
        let drawn = registers([99, 50, 30, 60], [99, 50, 80, 0]).drawn();
        let ends = drawn.each_ref().map(|points| points.last().unwrap().1);
        assert_eq!(ends, [256, 1792, 832, HOLD]);
        assert_eq!(drawn[0][0], (0.0, HOLD - ATTACK_JUMP), "the attack's jump");
        assert!(drawn[0].len() > 2, "a point a band");
        assert_eq!(drawn[1].len(), 2, "a decay straight");
    }

    #[test]
    fn no_attenuation_leaves_0_to_4080() {
        let mut seed = 2_463_534_242_u32;
        let mut next = |top: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % (top + 1)).cast_signed()
        };
        for _ in 0..200 {
            let rates = std::array::from_fn(|_| next(99));
            let levels = std::array::from_fn(|_| next(99));
            let registers = Registers::new(rates, levels, next(7));
            let (byte, group) = (next(255).max(4), next(42));
            let mut envelope = Envelope {
                e: next(4080),
                ..Envelope::default()
            };
            for count in 0..20_000 {
                match next(2000) {
                    0 => envelope.key_on(&registers, byte, group),
                    1 => envelope.key_off(&registers),
                    _ => {}
                }
                let e = envelope.tick(count, &registers);
                assert!((0..=HOLD).contains(&e), "{e}");
            }
        }
    }

    /// A vectors' case: the operator's settings, its byte and its attenuation's runs.
    fn egs_case(name: &str, text: &str) {
        let mut lines =
            (text.lines())
                .filter(|line| !line.starts_with('#'))
                .map(|line| -> Vec<i32> {
                    line.split_whitespace()
                        .map(|x| x.parse().unwrap())
                        .collect()
                });
        let mut line = || lines.next().unwrap();
        let [key, velocity, sensitivity, rate_scaling, output_level] = line()[..] else {
            panic!("{name}: the key line")
        };
        let [breakpoint, left, right, left_curve, right_curve] = line()[..] else {
            panic!("{name}: the scaling line")
        };
        let eg = line();
        let [samples, off, start, clock] = line()[..] else {
            panic!("{name}: the samples line")
        };
        let level = LevelByte {
            output_level,
            breakpoint,
            depths: [left, right],
            curves: [left_curve, right_curve],
            sensitivity,
        };
        let group = key_group(key as u8);
        let byte = level.byte(group, velocity as u8);
        assert_eq!(byte, line()[0], "{name}: the byte");
        let registers = Registers::new(
            eg[..4].try_into().unwrap(),
            eg[4..].try_into().unwrap(),
            rate_scaling,
        );
        let mut envelope = Envelope {
            e: start,
            ..Envelope::default()
        };
        envelope.key_on(&registers, byte, group);
        let expected: Vec<i32> = lines
            .flat_map(|run| std::iter::repeat_n(run[0], run[1] as usize))
            .collect();
        assert_eq!(expected.len(), samples as usize, "{name}");
        for (i, &e) in expected.iter().enumerate() {
            if i == off as usize {
                envelope.key_off(&registers);
            }
            let count = (clock as u32).wrapping_add(i as u32);
            assert_eq!(envelope.tick(count, &registers), e, "{name}, sample {i}");
        }
    }

    #[test]
    fn the_envelopes_equal_the_model_s_vectors() {
        let cases = [
            "egs-decay",
            "egs-attack-decay-release",
            "egs-attack-at-ol-80",
            "egs-slow-attack",
            "egs-attack-at-ol-60",
            "egs-release-in-the-attack",
            "egs-to-the-hold-and-back",
            "egs-rate-scaling",
            "egs-velocity-and-right-exp",
            "egs-left-lin-from-a-level",
        ];
        for name in cases {
            egs_case(name, &atlante_vectors(name));
        }
    }
}
