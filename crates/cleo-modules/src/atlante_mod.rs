//! Atlante's modulation: what the control CPU computes on its timer (the DX7's v1.8 firmware as
//! ajxs's annotated disassembly reads it): each voice's pitch envelope, the one LFO, the MIDI
//! controllers and the bend, written to the envelope chip as each voice's word, one pitch
//! modulation word and one amplitude byte for all voices.

use crate::atlante_ops::{FS_CHIP, PITCH_EG_REST};
use std::cmp::Ordering;

/// The timer: tick `t` falls on the first chip sample `c` with `c · TICK_STEP ≥ t · TICK_PERIOD`,
/// 384.4 Hz (the LFO at speed 0, 11 a tick on a 16-bit phase, takes Levien's 15.5 s a cycle).
const TICK_STEP: i64 = 131_072;
const TICK_PERIOD: i64 = 341 * FS_CHIP as i64;
/// A voice's pitch EG takes every second tick.
const UPDATE_SECONDS: f64 = 2.0 * TICK_PERIOD as f64 / TICK_STEP as f64 / FS_CHIP;

/// The firmware's `TABLE_PITCH_EG_RATE`: a pitch EG level's step an update.
pub(crate) const PITCH_EG_RATE: [i32; 100] = [
    1, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 15, 16,
    16, 17, 18, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 30, 31, 33, 34, 36, 37, 38, 39, 41, 42,
    44, 46, 47, 49, 51, 53, 54, 56, 58, 60, 62, 64, 66, 68, 70, 72, 74, 76, 79, 82, 85, 88, 91, 94,
    98, 102, 106, 110, 115, 120, 125, 130, 135, 141, 147, 153, 159, 165, 171, 178, 185, 193, 202,
    211, 232, 243, 254, 255,
];
/// The pitch EG level's top byte for L 0–16 and 86–99, where it leaves `L + 78`.
const PITCH_EG_LOW: [i32; 17] = [
    0, 12, 24, 33, 43, 52, 60, 67, 72, 76, 79, 82, 85, 87, 89, 91, 93,
];
const PITCH_EG_HIGH: [i32; 14] = [
    166, 168, 171, 174, 177, 181, 186, 193, 201, 210, 220, 231, 243, 255,
];
/// The firmware's `TABLE_PITCH_MOD_SENS`: PMS's scale of the LFO, over 256.
const PITCH_MOD_SENS: [i32; 8] = [0, 10, 20, 33, 55, 92, 153, 255];
/// The firmware's `TABLE_PITCH_BEND_CENTS`: RANGE's scale, 21.5 a semitone.
const BEND_CENTS: [i32; 13] = [0, 22, 43, 65, 86, 107, 129, 151, 172, 194, 215, 236, 255];
/// STEP's scale of the bend's travel into steps.
const BEND_STEPS: [i32; 12] = [25, 13, 9, 7, 5, 5, 3, 3, 3, 3, 3, 3];
const LARGEST_BEND: i32 = 0x3FFF;
const BYTE: i32 = 255;
const HELD: usize = 3;
const RELEASE: usize = 4;
const DONE: usize = 5;

/// The firmware's 0–99 to 0–255.
pub(crate) fn scale99(value: i32) -> i32 {
    (660 * value) >> 8
}

/// The timer on the chip's sample count.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Timer {
    due: i64,
}

impl Timer {
    /// One chip sample: whether a tick falls on it.
    pub(crate) fn sample(&mut self) -> bool {
        let ticks = self.due <= 0;
        if ticks {
            self.due += TICK_PERIOD;
        }
        self.due -= TICK_STEP;
        ticks
    }
}

/// A pitch EG level 0–99 in the voice word's units (4096 an octave): `(L + 78) << 7` from 17 to
/// 85, 1/32 octave a step and `0x4000` at 50, the firmware's curve at the ends.
pub(crate) fn pitch_eg_level(level: i32) -> i32 {
    let top = match level {
        0..17 => PITCH_EG_LOW[level as usize],
        86.. => PITCH_EG_HIGH[(level - 86) as usize],
        _ => level + 78,
    };
    top << 7
}

/// The pitch EG's registers: each stage's step an update and its target level.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PitchRegisters {
    steps: [i32; 4],
    targets: [i32; 4],
}

impl PitchRegisters {
    pub(crate) fn new(rates: [i32; 4], levels: [i32; 4]) -> Self {
        Self {
            steps: rates.map(|rate| PITCH_EG_RATE[rate as usize]),
            targets: levels.map(pitch_eg_level),
        }
    }

    /// The operator page's pitch envelope: the stages to L1, L2 and L3 from L4, then to L4 from
    /// L3, each as (seconds, level) at its start and its end, the level moving a step an update
    /// between them.
    pub(crate) fn drawn(&self) -> [Vec<(f64, i32)>; 4] {
        std::array::from_fn(|stage| {
            let start = self.targets[(stage + 3) % 4];
            let stage = if stage == HELD { RELEASE } else { stage };
            let mut eg = PitchEg {
                level: start,
                stage,
            };
            let mut updates = 0;
            while eg.stage == stage {
                eg.update(self);
                updates += 1;
            }
            vec![
                (0.0, start),
                (f64::from(updates) * UPDATE_SECONDS, eg.level),
            ]
        })
    }
}

/// One voice's pitch envelope: its level and stage (0–2 toward L1–L3, L3 held, the release
/// toward L4, done).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PitchEg {
    pub(crate) level: i32,
    stage: usize,
}

impl Default for PitchEg {
    fn default() -> Self {
        Self {
            level: PITCH_EG_REST,
            stage: DONE,
        }
    }
}

impl PitchEg {
    /// A key on: the level at L4, toward L1.
    pub(crate) fn key_on(&mut self, registers: &PitchRegisters) {
        (self.level, self.stage) = (registers.targets[3], 0);
    }

    /// A key off: toward L4 from wherever the level is.
    pub(crate) fn key_off(&mut self) {
        self.stage = self.stage.max(RELEASE);
    }

    /// One update: a stage ends when the level's high byte reaches the target's (or the level
    /// goes below 0), the level then set to the target.
    pub(crate) fn update(&mut self, registers: &PitchRegisters) {
        if (self.stage == HELD) || (self.stage == DONE) {
            return;
        }
        let stage = self.stage.min(3);
        let (step, target) = (registers.steps[stage], registers.targets[stage]);
        let ended = match self.level.cmp(&target) {
            Ordering::Greater => {
                self.level -= step;
                (self.level < 0) || ((self.level >> 8) <= (target >> 8))
            }
            Ordering::Less => {
                self.level += step;
                (self.level >> 8) >= (target >> 8)
            }
            Ordering::Equal => true,
        };
        if ended {
            (self.level, self.stage) = (target, self.stage + 1);
        }
    }
}

/// The LFO's speed as its phase's step a tick.
fn lfo_increment(speed: i32) -> i32 {
    let a = if speed == 0 { 1 } else { scale99(speed) };
    if a < 160 {
        11 * a
    } else {
        a * (((a - 160) >> 2) + 11)
    }
}

/// The LFO's delay as its counter's step a tick: `99 − DELAY` as a 3-bit exponent and a 4-bit
/// mantissa.
fn lfo_delay_increment(delay: i32) -> i32 {
    let d = 99 - delay;
    (((d & 15) | 16) << 9) >> (7 - (d >> 4))
}

/// The LFO's six waves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wave {
    Triangle,
    SawDown,
    SawUp,
    Square,
    Sine,
    SampleAndHold,
}

/// The registers the LFO and the modulation words read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LfoRegisters {
    pub(crate) wave: Wave,
    increment: i32,
    delay_increment: i32,
    delayed: bool,
    sync: bool,
    /// PMD and AMD on 0–255.
    pmd: i32,
    amd: i32,
    sensitivity: i32,
}

impl LfoRegisters {
    /// From SPEED, DELAY, PMD, AMD (0–99), KEY SYNC, the wave and PMS (0–7).
    pub(crate) fn new(
        [speed, delay, pmd, amd]: [i32; 4],
        sync: bool,
        wave: Wave,
        pms: i32,
    ) -> Self {
        Self {
            wave,
            increment: lfo_increment(speed),
            delay_increment: lfo_delay_increment(delay),
            delayed: delay > 0,
            sync,
            pmd: scale99(pmd),
            amd: scale99(amd),
            sensitivity: PITCH_MOD_SENS[pms as usize],
        }
    }
}

/// `round(127 sin((i + ½) π / 128))`, a quarter of the sine in 64 points.
fn lfo_sine(i: i32) -> i32 {
    (127.0 * ((f64::from(i) + 0.5) * std::f64::consts::PI / 128.0).sin()).round() as i32
}

/// The one LFO: its 16-bit phase, the delay's counter and fade, the sample and hold's generator
/// and its amplitude byte.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lfo {
    phase: i32,
    delay: i32,
    fade: i32,
    generator: i32,
    byte: i32,
}

impl Default for Lfo {
    fn default() -> Self {
        Self {
            phase: 0,
            delay: 0xFFFF,
            fade: BYTE,
            generator: 0,
            byte: 0,
        }
    }
}

impl Lfo {
    /// A key on: the delay restarts unless DELAY is 0, the phase at `0x7FFF` with KEY SYNC.
    pub(crate) fn key_on(&mut self, registers: &LfoRegisters) {
        if registers.delayed {
            (self.delay, self.fade) = (0, 0);
        }
        if registers.sync {
            self.phase = 0x7FFF;
        }
    }

    /// One tick: the signed 8-bit amplitude and the 8-bit fade.
    pub(crate) fn tick(&mut self, registers: &LfoRegisters) -> (i32, i32) {
        let increment = registers.delay_increment;
        self.delay += increment;
        if self.delay > 0xFFFF {
            self.fade = (self.fade + (increment >> 8).max(1)).min(BYTE);
            self.delay = 0xFFFF;
        }
        let crossed = (self.phase < 0x8000) && (self.phase + registers.increment >= 0x8000);
        self.phase = (self.phase + registers.increment) & 0xFFFF;
        let high = self.phase >> 8;
        let second_half = (high & 0x80) != 0;
        self.byte = match registers.wave {
            Wave::Triangle => {
                let t = (self.phase >> 7) & BYTE;
                ((if second_half { t ^ BYTE } else { t }) + 128) & BYTE
            }
            Wave::SawDown => high ^ BYTE,
            Wave::SawUp => high,
            Wave::Square => {
                if second_half {
                    0x80
                } else {
                    0x7F
                }
            }
            Wave::Sine => {
                let quarter = high & 63;
                let v = lfo_sine(if (high & 64) != 0 {
                    quarter ^ 63
                } else {
                    quarter
                });
                if second_half { v ^ BYTE } else { v }
            }
            Wave::SampleAndHold if crossed => {
                self.generator = (self.generator * 179 + 17) & BYTE;
                self.generator
            }
            Wave::SampleAndHold => self.byte,
        };
        (i32::from((self.byte as u8).cast_signed()), self.fade)
    }
}

/// The pitch modulation word, a tick: `(P + PMD · fade)`, held at 255, times the LFO scaled by
/// PMS (toward zero), halved, plus the bend; 16384 an octave.
fn pitch_mod(amplitude: i32, fade: i32, registers: &LfoRegisters, pitch: i32, bend: i32) -> i32 {
    let factor = (pitch + ((registers.pmd * fade) >> 8)).min(BYTE);
    let lfo = (amplitude * registers.sensitivity) / 256;
    ((lfo * factor) >> 1) + bend
}

/// The amplitude byte, a tick: the depth from AMD, the fade and `A`, held at `255 − B`, the LFO
/// from its crest through the depth plus `B`, as the attenuation `AMP[255 − x]` (32 an octave).
fn amp_mod(amplitude: i32, fade: i32, registers: &LfoRegisters, amp: i32, bias: i32) -> i32 {
    let depth = (((registers.amd * fade) >> 8) + amp).min(BYTE);
    let depth = (depth + bias).min(BYTE) - bias;
    let x = ((depth * (127 - amplitude)) >> 8) + bias;
    amp_attenuation(BYTE - x.min(BYTE))
}

/// `⌊256 − 32 log2 i⌋`, 255 at 0 and 1.
fn amp_attenuation(i: i32) -> i32 {
    if i < 2 {
        return BYTE;
    }
    (256.0 - 32.0 * f64::from(i).log2()) as i32
}

/// A MIDI controller's settings: RANGE on 0–255 and its three switches.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Source {
    pub(crate) range: i32,
    pub(crate) pitch: bool,
    pub(crate) amp: bool,
    pub(crate) bias: bool,
}

/// The wheel, foot, breath and aftertouch inputs (0–254) through their settings: `P` and `A`, the
/// scaled inputs switched to pitch and amplitude, and the EG bias `B`, the ranges switched to EG
/// BIAS less their inputs; each sum held at 255.
fn sources(inputs: [i32; 4], sources: &[Source; 4]) -> (i32, i32, i32) {
    let mut sums = [0; 4];
    for (&input, source) in inputs.iter().zip(sources) {
        let scaled = (source.range * input) >> 8;
        for (sum, (on, value)) in sums.iter_mut().zip([
            (source.pitch, scaled),
            (source.amp, scaled),
            (source.bias, source.range),
            (source.bias, scaled),
        ]) {
            if on {
                *sum += value;
            }
        }
    }
    let [pitch, amp, range, input] = sums.map(|sum| sum.min(BYTE));
    (pitch, amp, (range - input).max(0))
}

/// The firmware's bend curve on MIDI's 7 bits: the identity, 63–65 all 64, 41 and 87 skipped.
fn bend_curve(msb: i32) -> i32 {
    match msb {
        41..64 => msb + 1,
        64 => 64,
        65..88 => msb - 1,
        _ => msb,
    }
}

/// The bend's word from MIDI's 7 most significant bits, 16384 an octave: through RANGE 0–12, or
/// with STEP 1–12 an octave each way in steps of STEP semitones.
pub(crate) fn pitch_bend(msb: u8, range: i32, step: i32) -> i32 {
    let a = ((bend_curve(i32::from(msb)) << 1) ^ 0x80) & BYTE;
    let negative = (a & 0x80) != 0;
    // |s| by one's complement for a negative s
    let magnitude = if negative { a ^ BYTE } else { a };
    if step > 0 {
        let count = (magnitude * BEND_STEPS[(step - 1) as usize]) >> 8;
        let v = count * (step * 16384 / 12).min(LARGEST_BEND);
        return if negative && (count > 0) { !v } else { v };
    }
    let mut v = if range == 12 {
        let v = if a == 126 { 0x7FFF } else { a << 8 };
        ((v << 1) | i32::from(negative)) & 0xFFFF
    } else {
        let v = ((magnitude << 1) & BYTE) * BEND_CENTS[range as usize];
        if negative { v ^ 0xFFFF } else { v }
    };
    v >>= 2;
    if negative {
        v |= 0xC000;
    }
    i32::from((v as u16).cast_signed())
}

/// The CPU's modulation: the timer, the LFO, the controllers' inputs, the bend, and the pitch
/// modulation word and amplitude byte it writes for all voices.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cpu {
    timer: Timer,
    ticks: u32,
    pub(crate) lfo: Lfo,
    /// The wheel, foot, breath and aftertouch: MIDI's values doubled.
    pub(crate) inputs: [i32; 4],
    pub(crate) bend: i32,
    pub(crate) pitch: i32,
    pub(crate) amplitude: i32,
}

impl Cpu {
    /// One chip sample: on a tick, the LFO and the two words, giving the tick's parity (each
    /// voice's pitch EG updates on 0; voices 0–7 get their word on 0, 8–15 on 1).
    pub(crate) fn sample(&mut self, lfo: &LfoRegisters, settings: &[Source; 4]) -> Option<usize> {
        if !self.timer.sample() {
            return None;
        }
        let parity = (self.ticks & 1) as usize;
        self.ticks = self.ticks.wrapping_add(1);
        let (amplitude, fade) = self.lfo.tick(lfo);
        let (pitch, amp, bias) = sources(self.inputs, settings);
        self.pitch = pitch_mod(amplitude, fade, lfo, pitch, self.bend);
        self.amplitude = amp_mod(amplitude, fade, lfo, amp, bias);
        Some(parity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The firmware's `TABLE_PITCH_EG_LEVEL`, `TABLE_LFO_SIN` and `TABLE_PITCH_BEND`, from
    /// ajxs's annotated disassembly of the v1.8 firmware.
    const FIRMWARE_PITCH_EG_LEVEL: [i32; 100] = [
        0, 12, 24, 33, 43, 52, 60, 67, 72, 76, 79, 82, 85, 87, 89, 91, 93, 95, 96, 97, 98, 99, 100,
        101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118,
        119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136,
        137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154,
        155, 156, 157, 158, 159, 160, 161, 162, 163, 166, 168, 171, 174, 177, 181, 186, 193, 201,
        210, 220, 231, 243, 255,
    ];
    const FIRMWARE_LFO_SIN: [i32; 64] = [
        2, 5, 8, 11, 14, 17, 20, 23, 26, 29, 32, 35, 38, 41, 44, 47, 50, 53, 56, 58, 61, 64, 67,
        69, 72, 74, 77, 79, 82, 84, 86, 89, 91, 93, 95, 97, 99, 101, 103, 105, 106, 108, 110, 111,
        113, 114, 115, 117, 118, 119, 120, 121, 122, 123, 124, 124, 125, 125, 126, 126, 127, 127,
        127, 127,
    ];
    const FIRMWARE_PITCH_BEND: [i32; 128] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 42, 43, 44, 45, 46, 47, 48,
        49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 64, 64, 65, 66, 67, 68, 69,
        70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 88, 89, 90, 91, 92, 93,
        94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112,
        113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127,
    ];
    /// Where the firmware's `TABLE_AMP_MOD` differs from the formula: (index, firmware's).
    const FIRMWARE_AMP_DIFFERENCES: [(i32, i32); 11] = [
        (185, 15),
        (206, 9),
        (210, 8),
        (215, 7),
        (219, 6),
        (224, 5),
        (229, 4),
        (234, 3),
        (239, 2),
        (245, 1),
        (250, 0),
    ];
    const OCTAVE: f64 = 4096.0;

    fn cents(level: i32) -> f64 {
        f64::from(level - PITCH_EG_REST) / OCTAVE * 1200.0
    }

    #[test]
    fn the_tables_are_their_formulas_and_the_firmware_s() {
        let levels: Vec<i32> = (0..100).map(|l| pitch_eg_level(l) >> 7).collect();
        assert_eq!(levels, FIRMWARE_PITCH_EG_LEVEL);
        assert_eq!(pitch_eg_level(50), PITCH_EG_REST);
        let ends = [0, 17, 85, 99].map(|l| cents(pitch_eg_level(l)));
        assert_eq!(ends, [-4800.0, -1237.5, 1312.5, 4762.5]);
        assert_eq!((0..64).map(lfo_sine).collect::<Vec<_>>(), FIRMWARE_LFO_SIN);
        assert_eq!(
            (0..128).map(bend_curve).collect::<Vec<_>>(),
            FIRMWARE_PITCH_BEND
        );
        let differences: Vec<(i32, i32)> = FIRMWARE_AMP_DIFFERENCES
            .iter()
            .map(|&(i, _)| (i, amp_attenuation(i)))
            .collect();
        let expected: Vec<(i32, i32)> = FIRMWARE_AMP_DIFFERENCES
            .iter()
            .map(|&(i, firmware)| (i, firmware + if i == 185 { -1 } else { 1 }))
            .collect();
        assert_eq!(differences, expected, "each off by one");
        assert_eq!([amp_attenuation(0), amp_attenuation(1)], [255, 255]);
        assert_eq!([amp_attenuation(2), amp_attenuation(255)], [224, 0]);
    }

    /// The pitch EG's levels from a key on, an update each, with its key off at `off`.
    fn pitch_updates(rates: [i32; 4], levels: [i32; 4], n: usize, off: usize) -> Vec<i32> {
        let registers = PitchRegisters::new(rates, levels);
        let mut eg = PitchEg::default();
        eg.key_on(&registers);
        (0..n)
            .map(|i| {
                if i == off {
                    eg.key_off();
                }
                eg.update(&registers);
                eg.level
            })
            .collect()
    }

    #[test]
    fn the_pitch_eg_ends_a_stage_at_the_target_s_high_byte_and_jumps() {
        let first = |target: i32| pitch_updates([0, 99, 99, 99], [target; 4], 1, usize::MAX)[0];
        // from L 50 (0x4000) at R 0, 1 an update: L 51 (0x4080) shares the high byte, so the
        // rise ends at once, 1/32 octave early; L 48 (0x3F00) ends at 0x3FFF, 1/16 octave early
        assert_eq!(first(51), pitch_eg_level(51));
        assert_eq!(first(48), pitch_eg_level(48));
        // a target whose low byte is 0 is reached step by step: L 52 (0x4100) in 256 updates
        let rising = pitch_updates([0, 99, 99, 99], [52, 52, 52, 50], 300, usize::MAX);
        let reached = rising.iter().position(|&l| l == pitch_eg_level(52));
        assert_eq!(reached, Some(255));
        assert_eq!(rising[254], PITCH_EG_REST + 255);
        // L 1 (1536) down to L 0 at R 99, 255 an update: the high byte meets 0 at 6, then 0
        let bottom = pitch_updates([99, 99, 99, 99], [0, 0, 0, 1], 7, usize::MAX);
        assert_eq!(bottom, [1281, 1026, 771, 516, 261, 0, 0]);
    }

    #[test]
    fn a_key_on_starts_at_l4_and_a_key_off_from_any_stage_goes_to_l4() {
        let registers = PitchRegisters::new([50, 50, 50, 50], [99, 0, 70, 30]);
        let mut eg = PitchEg::default();
        assert_eq!(eg.level, PITCH_EG_REST, "at rest");
        eg.update(&registers);
        assert_eq!(eg.level, PITCH_EG_REST, "no key, no change");
        eg.key_on(&registers);
        assert_eq!(eg.level, pitch_eg_level(30));
        for off in [1, 300, 1000, 5000] {
            let levels = pitch_updates([50, 50, 50, 50], [99, 0, 70, 30], off + 3000, off);
            assert_eq!(levels.last(), Some(&pitch_eg_level(30)), "off at {off}");
        }
        // L3 held until the key off
        let levels = pitch_updates([99, 99, 99, 99], [99, 0, 70, 30], 3000, 2000);
        assert_eq!(levels[1999], pitch_eg_level(70));
    }

    #[test]
    fn the_pitch_eg_s_slopes_are_its_rates_within_one_update() {
        let tick_hz = TICK_STEP as f64 * FS_CHIP / TICK_PERIOD as f64;
        for (rate, octaves_per_second) in [
            (0, 0.0469),
            (25, 0.657),
            (50, 1.92),
            (75, 4.41),
            (99, 11.96),
        ] {
            // L 50 to L 82, an octave up to a target whose low byte is 0
            let levels = pitch_updates([rate, 99, 99, 99], [82, 82, 82, 50], 1 << 13, usize::MAX);
            let updates = levels
                .iter()
                .position(|&l| l == pitch_eg_level(82))
                .unwrap()
                + 1;
            let steps = (OCTAVE / f64::from(PITCH_EG_RATE[rate as usize])).ceil() as usize;
            assert!(updates.abs_diff(steps) <= 1, "R {rate}: {updates} updates");
            let slope = f64::from(PITCH_EG_RATE[rate as usize]) * tick_hz / 2.0 / OCTAVE;
            let error = (slope - octaves_per_second).abs() / octaves_per_second;
            assert!(error < 0.005, "R {rate}: {slope} octaves/s");
        }
    }

    #[test]
    fn the_drawn_pitch_envelope_takes_the_updates_the_eg_counts() {
        let (rates, levels) = ([0, 50, 99, 25], [52, 30, 99, 50]);
        let drawn = PitchRegisters::new(rates, levels).drawn();
        let off = 10_000;
        let run = pitch_updates(rates, levels, 2 * off, off);
        let mut from = 0;
        let mut start = pitch_eg_level(50);
        for (stage, points) in drawn.iter().enumerate() {
            let target = pitch_eg_level(levels[stage]);
            assert_eq!(points[0], (0.0, start), "stage {stage}");
            assert_eq!(points[1].1, target, "stage {stage}");
            if stage == 3 {
                from = off;
            }
            let end = from + run[from..].iter().position(|&l| l == target).unwrap();
            let drawn = (points[1].0 / UPDATE_SECONDS).round() as usize;
            assert_eq!(drawn, end + 1 - from, "stage {stage}");
            (from, start) = (end + 1, target);
        }
    }

    #[test]
    fn the_timer_ticks_at_384_4_hz_from_the_first_sample() {
        let mut timer = Timer::default();
        let ticks: Vec<usize> = (0..FS_CHIP as usize * 10)
            .filter(|_| timer.sample())
            .collect();
        assert_eq!(ticks[..3], [0, 128, 256]);
        assert_eq!(ticks.len(), 3844, "65536 / 170.5 a second");
    }

    fn registers(speed: i32, delay: i32, sync: bool, wave: Wave) -> LfoRegisters {
        LfoRegisters::new([speed, delay, 99, 99], sync, wave, 7)
    }

    #[test]
    fn the_lfo_s_speeds_are_its_increments() {
        let tick_hz = TICK_STEP as f64 * FS_CHIP / TICK_PERIOD as f64;
        for (speed, hz) in [
            (0, 0.0645),
            (20, 3.29),
            (40, 6.65),
            (60, 9.94),
            (70, 16.9),
            (80, 26.6),
            (99, 50.9),
        ] {
            let measured = f64::from(lfo_increment(speed)) * tick_hz / 65536.0;
            assert!(
                (measured - hz).abs() / hz < 0.005,
                "speed {speed}: {measured} Hz"
            );
        }
        assert_eq!([lfo_increment(0), lfo_increment(60)], [11, 154 * 11]);
        assert_eq!(lfo_increment(99), 255 * (23 + 11));
    }

    /// The LFO's amplitude after the tick that brings its phase to `phase`.
    fn amplitude_at(wave: Wave, phase: i32) -> i32 {
        let registers = registers(0, 0, false, wave);
        let mut lfo = Lfo {
            phase: phase - registers.increment,
            ..Lfo::default()
        };
        lfo.tick(&registers).0
    }

    #[test]
    fn the_waves_take_their_values_at_each_phase_s_boundary() {
        use Wave::*;
        let phases = [
            0x0000, 0x3FFF, 0x4000, 0x7FFF, 0x8000, 0xBFFF, 0xC000, 0xFFFF,
        ];
        let expected = [
            (Triangle, [-128, -1, 0, 127, 127, 0, -1, -128]),
            (SawDown, [-1, -64, -65, -128, 127, 64, 63, 0]),
            (SawUp, [0, 63, 64, 127, -128, -65, -64, -1]),
            (Square, [127, 127, 127, 127, -128, -128, -128, -128]),
            (Sine, [2, 127, 127, 2, -3, -128, -128, -3]),
        ];
        for (wave, values) in expected {
            assert_eq!(
                phases.map(|phase| amplitude_at(wave, phase)),
                values,
                "{wave:?}"
            );
        }
    }

    #[test]
    fn sample_and_hold_takes_the_generator_s_next_value_each_cycle() {
        let registers = registers(99, 0, false, Wave::SampleAndHold);
        let mut lfo = Lfo::default();
        let mut held = Vec::new();
        for _ in 0..200 {
            let (amplitude, _) = lfo.tick(&registers);
            if held.last() != Some(&amplitude) {
                held.push(amplitude);
            }
        }
        // 0 · 179 + 17, then 17 · 179 + 17 mod 256, …, as signed bytes
        let mut x = 0;
        let sequence: Vec<i32> = (0..held.len() - 1)
            .map(|_| {
                x = (x * 179 + 17) & 255;
                i32::from((x as u8).cast_signed())
            })
            .collect();
        assert_eq!(held[0], 0);
        assert_eq!(held[1..], sequence);
    }

    #[test]
    fn the_delay_starts_and_fills_the_fade_by_delay() {
        let tick_ms = TICK_PERIOD as f64 / TICK_STEP as f64 / FS_CHIP * 1000.0;
        for (delay, start_ms, full_ms) in [
            (20, 86.0, 180.0),
            (50, 312.0, 643.0),
            (80, 1121.0, 1782.0),
            (99, 2661.0, 3322.0),
        ] {
            let registers = registers(30, delay, true, Wave::Sine);
            let mut lfo = Lfo::default();
            lfo.key_on(&registers);
            let fades: Vec<i32> = (0..2000).map(|_| lfo.tick(&registers).1).collect();
            let start = fades.iter().position(|&f| f > 0).unwrap() as f64 * tick_ms;
            let full = fades.iter().position(|&f| f == 255).unwrap() as f64 * tick_ms;
            assert!(
                (start - start_ms).abs() < 1.5,
                "DELAY {delay}: from {start} ms"
            );
            assert!(
                (full - full_ms).abs() < 1.5,
                "DELAY {delay}: full at {full} ms"
            );
        }
        let mut lfo = Lfo::default();
        lfo.key_on(&registers(30, 0, true, Wave::Sine));
        assert_eq!(
            lfo.tick(&registers(30, 0, true, Wave::Sine)).1,
            255,
            "DELAY 0"
        );
    }

    #[test]
    fn key_sync_sets_the_phase_to_7fff() {
        let mut lfo = Lfo::default();
        lfo.key_on(&registers(30, 0, true, Wave::SawUp));
        assert_eq!(lfo.phase, 0x7FFF);
        let mut free = Lfo {
            phase: 1234,
            ..Lfo::default()
        };
        free.key_on(&registers(30, 0, false, Wave::SawUp));
        assert_eq!(free.phase, 1234);
    }

    #[test]
    fn the_modulation_words_at_their_extremes_stay_in_16_bits() {
        let full = LfoRegisters::new([99, 0, 99, 99], true, Wave::Square, 7);
        let top = pitch_mod(127, 255, &full, 255, pitch_bend(127, 12, 0));
        assert_eq!(top, 32448, "below 32767");
        let bottom = pitch_mod(-128, 255, &full, 255, pitch_bend(0, 12, 0));
        assert!(bottom >= -32768, "{bottom}");
        // PMS 7 at PMD 99: ±1172 cents; 5 ±419, 3 ±149, 1 ±37
        for (pms, cents) in [(7, 1172.0), (5, 419.0), (3, 149.0), (1, 37.0)] {
            let registers = LfoRegisters::new([0, 0, 99, 0], true, Wave::Square, pms);
            let word = pitch_mod(127, 255, &registers, 0, 0);
            let measured = f64::from(word) * 1200.0 / 16384.0;
            assert!((measured - cents).abs() < 1.0, "PMS {pms}: {measured}");
        }
        // AMD 99: the trough below the crest by 42.1, 21.1, 10.5 dB at AMS 3, 2, 1
        let amd = |amd| LfoRegisters::new([0, 0, 0, amd], true, Wave::Square, 0);
        let trough = amp_mod(-128, 255, &amd(99), 0, 0);
        let crest = amp_mod(127, 255, &amd(99), 0, 0);
        assert_eq!(crest, 0);
        for (ams, db) in [(3, 42.1), (2, 21.1), (1, 10.5)] {
            let measured = f64::from(trough << ams) * 6.0206 / 256.0;
            assert!((measured - db).abs() < 0.05, "AMS {ams}: {measured} dB");
        }
        let biased = [-128, 127].map(|lfo| amp_mod(lfo, 255, &amd(99), 255, 255));
        assert_eq!(biased, [255, 255], "a full bias leaves the LFO no depth");
        let (pitch, amp, bias) = sources(
            [254; 4],
            &[Source {
                range: scale99(99),
                pitch: true,
                amp: true,
                bias: true,
            }; 4],
        );
        assert_eq!((pitch, amp, bias), (255, 255, 0), "each sum held at 255");
    }

    #[test]
    fn the_eg_bias_attenuates_at_rest_and_opens_as_its_source_rises() {
        let wheel = |range: i32| {
            [
                Source {
                    range: scale99(range),
                    bias: true,
                    ..Source::default()
                },
                Source::default(),
                Source::default(),
                Source::default(),
            ]
        };
        let still = LfoRegisters::new([0, 0, 0, 0], true, Wave::Triangle, 0);
        let (_, amp, bias) = sources([0; 4], &wheel(99));
        assert_eq!(bias, 255);
        let at_rest = f64::from(amp_mod(0, 255, &still, amp, bias) << 3) * 6.0206 / 256.0;
        assert!((at_rest - 48.0).abs() < 0.05, "{at_rest} dB at AMS 3");
        let (_, _, open) = sources([254, 0, 0, 0], &wheel(99));
        assert_eq!(open, 2, "255 less 253");
        let (pitch, _, _) = sources(
            [254, 0, 0, 0],
            &[
                Source {
                    range: scale99(99),
                    pitch: true,
                    ..Source::default()
                },
                Source::default(),
                Source::default(),
                Source::default(),
            ],
        );
        assert_eq!(pitch, 253);
    }

    #[test]
    fn a_controller_at_full_on_range_99_takes_the_lfo_to_its_panel_figures() {
        let factor = 253;
        let deepest = LfoRegisters::new([0, 0, 0, 0], true, Wave::Triangle, 7);
        let cents = f64::from(pitch_mod(127, 0, &deepest, factor, 0)) * 1200.0 / 16384.0;
        assert!((cents - 1167.4).abs() < 0.05, "{cents} cents at PMS 7");
        let trough = f64::from(amp_mod(-128, 0, &deepest, factor, 0) << 3) * 6.0206 / 256.0;
        assert!((trough - 38.6).abs() < 0.05, "{trough} dB at AMS 3");
    }

    #[test]
    fn the_bend_s_values_per_range_and_step() {
        let msbs = [0, 32, 63, 64, 65, 96, 127];
        let words = |range, step| msbs.map(|msb| pitch_bend(msb, range, step));
        assert_eq!(words(12, 0), [-16384, -8192, 0, 0, 0, 8192, 16383]);
        assert_eq!(words(0, 0), [-1, -1, 0, 0, 0, 0, 0]);
        let cents = |range| words(range, 0).map(|w| (f64::from(w) * 1200.0 / 16384.0).round());
        assert_eq!(cents(2), [-200.0, -99.0, 0.0, 0.0, 0.0, 101.0, 198.0]);
        assert_eq!(cents(7), [-702.0, -348.0, 0.0, 0.0, 0.0, 354.0, 697.0]);
        // STEP: an octave each way in steps of STEP semitones, RANGE ignored
        let semitones = |step| words(5, step).map(|w| (f64::from(w) * 12.0 / 16384.0).round());
        assert_eq!(semitones(1), [-12.0, -6.0, 0.0, 0.0, 0.0, 6.0, 12.0]);
        assert_eq!(semitones(3), [-12.0, -6.0, 0.0, 0.0, 0.0, 6.0, 12.0]);
        assert_eq!(semitones(12), [-12.0, 0.0, 0.0, 0.0, 0.0, 0.0, 12.0]);
    }
}
