//! Atlante's voice rules on the control CPU: TRANSPOSE, POLY's rotation over the 16 voices and
//! MONO's key priority, the sustain pedal, and each voice's portamento and glissando words, as
//! the DX7's v1.8 firmware has them (ajxs's annotated disassembly: `VOICE_ADD_POLY`,
//! `VOICE_REMOVE`, `VOICE_ADD_MONO`, `VOICE_REMOVE_MONO`, `MAIN_PROCESS_SUSTAIN_PEDAL`,
//! `PORTA_PROCESS`).

use crate::atlante_mod::PITCH_EG_RATE;
use crate::atlante_ops::key_word;

pub(crate) const VOICES: usize = 16;
/// Every voice's words at the start and after a mode change.
pub(crate) const WORD_RESET: i32 = 0x2EA8;
/// A semitone, 4096 an octave: the glissando's threshold and step.
const SEMITONE: i32 = 0x154;
/// The portamento's rate at TIME 0: no glide.
const NO_GLIDE: i32 = 0xFF;

/// The key a note plays: TRANSPOSE 0–48 (24 the middle) added, held at 0–127.
pub(crate) fn transposed(note: u8, transpose: i32) -> u8 {
    (i32::from(note) + transpose - 24).clamp(0, 127) as u8
}

/// The portamento's step a voice's update: the pitch EG's rate table at `99 − TIME`.
pub(crate) fn porta_rate(time: i32) -> i32 {
    PITCH_EG_RATE[(99 - time) as usize]
}

/// A 16-bit word's signed value.
fn s16(word: i32) -> i32 {
    i32::from(word as i16)
}

/// One update of a portamento word toward its target: the rate times one more than the
/// distance's quarter octaves (rising: its 256s rounded up first), three times the rate with
/// glissando, held at the target. The distance is a signed 16-bit difference, so a glide of more
/// than 8 octaves lands at once. Returns the word and whether it fell.
pub(crate) fn porta_step(word: i32, target: i32, rate: i32, glissando: bool) -> (i32, bool) {
    let distance = s16(word - target);
    if distance >= 0 {
        let factor = if glissando { 3 } else { (distance >> 10) + 1 };
        let next = (word - rate * factor) & 0xFFFF;
        (next.max(target), true)
    } else {
        let factor = if glissando {
            3
        } else {
            ((-distance + 255) >> 8 >> 2) + 1
        };
        let next = (word + rate * factor) & 0xFFFF;
        (next.min(target), false)
    }
}

/// The glissando's word: a semitone toward the portamento word once that is a semitone away,
/// put back on the key grid (the code's top byte, codes 3 mod 4 skipped, the low byte its two low
/// bits repeated).
pub(crate) fn gliss_step(gliss: i32, word: i32, falling: bool) -> i32 {
    let next = if falling && (s16(gliss - word) >= 0) {
        if s16(gliss - word - SEMITONE) < 0 {
            return gliss;
        }
        gliss - SEMITONE
    } else {
        if s16(word - gliss - SEMITONE) < 0 {
            return gliss;
        }
        gliss + SEMITONE + 1
    };
    let mut code = (next >> 8) & 0xFF;
    if code % 4 == 3 {
        code += 1;
    }
    ((code << 8) | ((code & 3) * 84)) & 0xFFFF
}

/// The voices' notes and words. The settings are read at each key event but `rate` and
/// `glissando`, read at each update.
pub(crate) struct Voices {
    pub(crate) mono: bool,
    /// FOLLOW in POLY, FULL TIME in MONO; else RETAIN or FINGERED.
    pub(crate) follow: bool,
    pub(crate) rate: i32,
    pub(crate) glissando: bool,
    pub(crate) transpose: i32,
    pub(crate) pedals: Pedals,
    /// POLY: each voice's note as played. MONO: the held notes, 0 a free entry (so a note 0 is
    /// lost, as the firmware's).
    keys: [u8; VOICES],
    held: [bool; VOICES],
    sustained: [bool; VOICES],
    /// When each voice was keyed on, counted in key ons: the steal takes the earliest.
    keyed: [u64; VOICES],
    key_ons: u64,
    target: [i32; VOICES],
    porta: [i32; VOICES],
    gliss: [i32; VOICES],
    /// POLY: the voice the rotation tries first.
    next: usize,
    /// POLY: the word of the note played last.
    last: i32,
    legato: Legato,
}

pub(crate) struct Pedals {
    pub(crate) sustain: bool,
    /// The portamento switch.
    pub(crate) portamento: bool,
}

/// MONO's held notes counted, the legato's direction, the note sounding, and whether it sounds
/// on under the sustain pedal.
#[derive(Default)]
struct Legato {
    count: usize,
    up: bool,
    sounding: u8,
    sustained: bool,
}

impl Default for Voices {
    fn default() -> Self {
        Self {
            mono: false,
            follow: false,
            rate: NO_GLIDE,
            glissando: false,
            transpose: 24,
            pedals: Pedals {
                sustain: false,
                portamento: true,
            },
            keys: [0; VOICES],
            held: [false; VOICES],
            sustained: [false; VOICES],
            keyed: [0; VOICES],
            key_ons: 0,
            target: [WORD_RESET; VOICES],
            porta: [WORD_RESET; VOICES],
            gliss: [WORD_RESET; VOICES],
            next: 0,
            last: WORD_RESET,
            legato: Legato::default(),
        }
    }
}

impl Voices {
    /// A note on: the voice keyed on and whether it was stolen (every key held), or `None` when
    /// no voice is keyed on (MONO's legato and its ignored keys).
    pub(crate) fn note_on(&mut self, note: u8) -> Option<(usize, bool)> {
        let word = key_word(transposed(note, self.transpose));
        if self.mono {
            return self.mono_on(note, word).then_some((0, false));
        }
        let free = (0..VOICES)
            .map(|offset| (self.next + offset) % VOICES)
            .find(|&v| !self.held[v]);
        // every key held: the firmware drops the note; the voice keyed on first is stolen
        let v = free.unwrap_or_else(|| (0..VOICES).min_by_key(|&v| self.keyed[v]).unwrap());
        if free.is_some() {
            self.next = (v + 1) % VOICES;
        }
        let glide = self.pedals.portamento && (self.rate != NO_GLIDE);
        if glide && self.follow {
            for u in (0..VOICES).filter(|&u| !self.held[u]) {
                self.target[u] = word;
            }
        } else {
            if !glide {
                self.last = word;
            }
            (self.porta[v], self.gliss[v]) = (self.last, self.last);
            (self.target[v], self.last) = (word, word);
        }
        (self.keys[v], self.held[v], self.sustained[v]) = (note, true, false);
        self.key_ons += 1;
        self.keyed[v] = self.key_ons;
        Some((v, free.is_none()))
    }

    /// A note off, calling `off` with each voice keyed off.
    pub(crate) fn note_off(&mut self, note: u8, off: &mut impl FnMut(usize)) {
        if self.mono {
            self.mono_off(note, off);
            return;
        }
        if let Some(v) = (0..VOICES).find(|&v| self.held[v] && (self.keys[v] == note)) {
            self.held[v] = false;
            if self.pedals.sustain {
                self.sustained[v] = true;
            } else {
                off(v);
            }
        }
    }

    /// The sustain pedal down or up; up keys off every sustained voice.
    pub(crate) fn sustain_pedal(&mut self, down: bool, off: &mut impl FnMut(usize)) {
        self.pedals.sustain = down;
        if down {
            return;
        }
        if self.legato.sustained {
            self.legato.sustained = false;
            off(0);
        }
        for (v, sustained) in self.sustained.iter_mut().enumerate() {
            if std::mem::take(sustained) {
                off(v);
            }
        }
    }

    /// Forgets every held and sustained note; the caller releases the voices.
    pub(crate) fn release_all(&mut self) {
        self.held = [false; VOICES];
        self.sustained = [false; VOICES];
        self.keys = [0; VOICES];
        self.legato = Legato::default();
    }

    /// A switch between POLY and MONO: every note forgotten, the words reset.
    pub(crate) fn reset(&mut self, mono: bool) {
        self.release_all();
        self.mono = mono;
        self.target = [WORD_RESET; VOICES];
        self.porta = [WORD_RESET; VOICES];
        self.gliss = [WORD_RESET; VOICES];
        self.last = WORD_RESET;
    }

    /// One timer tick: voices 0–7 move their words on parity 0, 8–15 on 1.
    pub(crate) fn step(&mut self, parity: usize) {
        for v in 8 * parity..8 * parity + 8 {
            let falling;
            (self.porta[v], falling) =
                porta_step(self.porta[v], self.target[v], self.rate, self.glissando);
            if self.glissando {
                self.gliss[v] = gliss_step(self.gliss[v], self.porta[v], falling);
            }
        }
    }

    /// The voice's sounding key word.
    pub(crate) fn word(&self, v: usize) -> i32 {
        if self.glissando {
            self.gliss[v]
        } else {
            self.porta[v]
        }
    }

    fn no_glide(&mut self, v: usize) {
        (self.porta[v], self.gliss[v]) = (self.target[v], self.target[v]);
    }

    /// MONO's note on, true for a first key (keyed on).
    fn mono_on(&mut self, note: u8, word: i32) -> bool {
        self.legato.sustained = false;
        if self.legato.count == VOICES {
            return false;
        }
        let Some(entry) = self.keys.iter().position(|&key| key == 0) else {
            return false;
        };
        self.keys[entry] = note;
        self.legato.count += 1;
        if self.legato.count == 1 {
            (self.legato.sounding, self.target[0]) = (note, word);
            if (self.rate == NO_GLIDE) || !self.follow || !self.pedals.portamento {
                self.no_glide(0);
            }
            return true;
        }
        if self.legato.count == 2 {
            self.legato.up = note >= self.legato.sounding;
        } else if (self.legato.up && (note < self.legato.sounding))
            || (!self.legato.up && (note >= self.legato.sounding))
        {
            // not further in the legato's direction: held, not heard
            return false;
        }
        (self.legato.sounding, self.target[0]) = (note, word);
        if (self.rate == NO_GLIDE) || (self.follow && !self.pedals.portamento) {
            self.no_glide(0);
        }
        false
    }

    fn mono_off(&mut self, note: u8, off: &mut impl FnMut(usize)) {
        let Some(entry) = self.keys.iter().position(|&key| key == note) else {
            return;
        };
        self.keys[entry] = 0;
        if self.legato.count == 0 {
            return;
        }
        self.legato.count -= 1;
        if self.legato.count == 0 {
            if self.pedals.sustain {
                self.legato.sustained = true;
            } else {
                off(0);
            }
            return;
        }
        let held = self.keys.iter().copied().filter(|&key| key != 0);
        // none when a note 0 was counted
        let Some(sounding) = (if self.legato.up {
            held.max()
        } else {
            held.min()
        }) else {
            return;
        };
        self.legato.sounding = sounding;
        self.target[0] = key_word(transposed(sounding, self.transpose));
        if (self.rate == NO_GLIDE) || (self.follow && !self.pedals.portamento) {
            self.no_glide(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_events::atlante_vectors;

    /// The timer's rate, 384.4 Hz.
    const TICK_HZ: f64 = 65536.0 / 11.0 / 15.5;

    fn poly(time: i32) -> Voices {
        Voices {
            rate: porta_rate(time),
            ..Voices::default()
        }
    }

    fn mono(follow: bool, time: i32, switch: bool) -> Voices {
        Voices {
            mono: true,
            follow,
            rate: porta_rate(time),
            pedals: Pedals {
                sustain: false,
                portamento: switch,
            },
            ..Voices::default()
        }
    }

    fn off(voices: &mut Voices, note: u8) -> Vec<usize> {
        let mut offs = Vec::new();
        voices.note_off(note, &mut |v| offs.push(v));
        offs
    }

    fn steps(voices: &mut Voices, ticks: usize) {
        for tick in 0..ticks {
            voices.step(tick & 1);
        }
    }

    #[test]
    fn poly_rotates_over_the_keys_not_held_and_the_17th_held_note_steals_the_first() {
        let mut voices = poly(0);
        let taken: Vec<_> = (0..17).map(|i| voices.note_on(60 + i).unwrap()).collect();
        let expected: Vec<_> = (0..16).map(|v| (v, false)).chain([(0, true)]).collect();
        assert_eq!(taken, expected);
        assert_eq!(off(&mut voices, 65), [5]);
        assert_eq!(
            voices.note_on(80),
            Some((5, false)),
            "the only voice not held"
        );
        let mut voices = poly(0);
        for note in [60, 62, 64] {
            voices.note_on(note);
            off(&mut voices, note);
        }
        assert_eq!(
            voices.note_on(65),
            Some((3, false)),
            "after the last assigned"
        );
    }

    #[test]
    fn a_note_off_releases_the_first_voice_holding_its_key() {
        let mut voices = poly(0);
        voices.note_on(60);
        voices.note_on(60);
        assert_eq!(off(&mut voices, 60), [0]);
        assert_eq!(off(&mut voices, 60), [1]);
        assert_eq!(off(&mut voices, 60), [] as [usize; 0]);
    }

    #[test]
    fn the_pedal_keeps_released_voices_sounding_until_it_goes_up() {
        let mut voices = poly(0);
        voices.sustain_pedal(true, &mut |_| unreachable!());
        voices.note_on(60);
        assert_eq!(off(&mut voices, 60), [] as [usize; 0]);
        for note in 61..76 {
            voices.note_on(note);
        }
        assert_eq!(
            voices.note_on(76),
            Some((0, false)),
            "a sustained voice is free"
        );
        off(&mut voices, 61);
        let mut offs = Vec::new();
        voices.sustain_pedal(false, &mut |v| offs.push(v));
        assert_eq!(offs, [1], "taken, voice 0 is no longer sustained");
        let mut voices = mono(false, 0, true);
        voices.sustain_pedal(true, &mut |_| unreachable!());
        voices.note_on(60);
        assert_eq!(off(&mut voices, 60), [] as [usize; 0]);
        assert_eq!(
            voices.note_on(62),
            Some((0, false)),
            "a first key meanwhile"
        );
        assert_eq!(off(&mut voices, 62), [] as [usize; 0]);
        let mut offs = Vec::new();
        voices.sustain_pedal(false, &mut |v| offs.push(v));
        assert_eq!(offs, [0]);
    }

    #[test]
    fn mono_sounds_further_in_the_legato_s_direction_and_never_keys_on_again() {
        let mut voices = mono(false, 0, true);
        assert_eq!(voices.note_on(48), Some((0, false)));
        assert_eq!(voices.note_on(55), None);
        assert_eq!(voices.note_on(52), None);
        assert_eq!(
            voices.legato.sounding, 55,
            "up: a key below is held silently"
        );
        off(&mut voices, 55);
        assert_eq!(voices.legato.sounding, 52, "up: the highest held key");
        assert_eq!(voices.word(0), key_word(52));
        let mut voices = mono(false, 0, true);
        for note in [60, 55, 58] {
            voices.note_on(note);
        }
        assert_eq!(voices.legato.sounding, 55);
        off(&mut voices, 55);
        assert_eq!(voices.legato.sounding, 58, "down: the lowest held key");
        assert_eq!(off(&mut voices, 58), [] as [usize; 0]);
        assert_eq!(off(&mut voices, 60), [0], "the last key keys off");
    }

    #[test]
    fn fingered_glides_on_legato_only_and_full_time_glides_into_detached_notes() {
        let mut voices = mono(false, 50, false);
        voices.note_on(48);
        voices.note_on(60);
        assert_eq!(
            (voices.porta[0], voices.target[0]),
            (key_word(48), key_word(60))
        );
        off(&mut voices, 60);
        off(&mut voices, 48);
        voices.note_on(55);
        assert_eq!(voices.porta[0], key_word(55), "FINGERED, a first key");
        let mut voices = mono(true, 50, true);
        voices.note_on(48);
        steps(&mut voices, 2000);
        off(&mut voices, 48);
        voices.note_on(60);
        assert_eq!(voices.porta[0], key_word(48), "FULL TIME, a first key");
        let mut voices = mono(true, 50, false);
        voices.note_on(48);
        voices.note_on(60);
        assert_eq!(voices.porta[0], key_word(60), "FULL TIME, switch off");
    }

    #[test]
    fn follow_glides_the_voices_not_held_and_retain_the_new_one_from_the_last_note() {
        let mut voices = Voices {
            follow: true,
            ..poly(50)
        };
        voices.note_on(48);
        voices.note_on(52);
        off(&mut voices, 52);
        voices.note_on(55);
        assert_eq!(voices.target[0], key_word(48), "held: keeps its pitch");
        assert_eq!(voices.target[1], key_word(55), "released: follows");
        assert_eq!(voices.target[2], key_word(55));
        let mut voices = poly(50);
        voices.note_on(48);
        voices.note_on(60);
        assert_eq!(
            (voices.porta[1], voices.target[1]),
            (key_word(48), key_word(60))
        );
        assert_eq!(
            voices.target[0],
            key_word(48),
            "the others keep their pitch"
        );
        let mut voices = Voices {
            pedals: Pedals {
                sustain: false,
                portamento: false,
            },
            ..poly(50)
        };
        voices.note_on(48);
        voices.note_on(60);
        assert_eq!(voices.porta[1], key_word(60), "switch off: no glide");
    }

    /// Ticks from a key on at `from` (the last note) to `to`'s word sounding, POLY RETAIN.
    fn glide_ticks(time: i32, from: u8, to: u8, glissando: bool) -> usize {
        let mut voices = Voices {
            glissando,
            ..poly(time)
        };
        voices.note_on(from);
        off(&mut voices, from);
        let (v, _) = voices.note_on(to).unwrap();
        let mut ticks = 0;
        while voices.word(v) != key_word(to) {
            voices.step(ticks & 1);
            ticks += 1;
        }
        ticks
    }

    #[test]
    fn the_glides_take_the_design_s_times_within_one_update() {
        // TIME: +1, +12, −12, +24, −24 semitones and glissando +12, in ms
        let table = [
            (1, [7.8_f64, 33.8, 39.0, 44.2, 49.4, 59.8]),
            (20, [18.2, 85.9, 96.3, 112.0, 122.0, 65.0]),
            (40, [33.8, 174.0, 195.0, 232.0, 252.0, 127.0]),
            (60, [70.2, 382.0, 419.0, 507.0, 554.0, 273.0]),
            (80, [164.0, 908.0, 1000.0, 1200.0, 1310.0, 648.0]),
            (99, [1790.0, 10000.0, 11100.0, 13300.0, 14500.0, 7110.0]),
        ];
        let glides = [(60, 61), (60, 72), (72, 60), (48, 72), (72, 48)];
        let update = 2000.0 / TICK_HZ;
        for (time, ms) in table {
            let measured = (glides.iter().map(|&(a, b)| glide_ticks(time, a, b, false)))
                .chain([glide_ticks(time, 60, 72, true)]);
            for (ticks, ms) in measured.zip(ms) {
                let got = ticks as f64 * 1000.0 / TICK_HZ;
                // the table's three figures
                let printed = 0.5 * 10f64.powf(ms.log10().floor() - 2.0);
                assert!(
                    (got - ms).abs() <= update.max(printed),
                    "TIME {time}: {got} ms against {ms}"
                );
            }
        }
        assert_eq!(glide_ticks(0, 60, 72, false), 0, "TIME 0");
    }

    #[test]
    fn porta_step_and_gliss_step_take_each_branch_as_the_model() {
        let (c3, c5) = (key_word(48), key_word(72));
        assert_eq!(porta_step(c3, c5, 20, false), (16220, false), "rising");
        assert_eq!(porta_step(c5, c3, 20, false), (24052, true), "falling");
        assert_eq!(porta_step(c3, c5, 20, true), (16100, false), "glissando");
        assert_eq!(
            porta_step(0x100, 0xF000, 20, false),
            (0xF000, true),
            "the wrap"
        );
        let c4 = key_word(60);
        assert_eq!(
            porta_step(c4 - 5, c4, 20, false),
            (c4, false),
            "held, rising"
        );
        assert_eq!(
            porta_step(c4 + 5, c4, 20, false),
            (c4, true),
            "held, falling"
        );
        assert_eq!(gliss_step(c4, c4 + SEMITONE, false), key_word(61));
        assert_eq!(gliss_step(c4, c4 - SEMITONE, true), key_word(59));
        assert_eq!(
            gliss_step(c4, c4 + SEMITONE - 1, false),
            c4,
            "under a semitone"
        );
        assert_eq!(
            gliss_step(key_word(62), key_word(62) + 0x200, false),
            key_word(63)
        );
    }

    #[test]
    fn glissando_lands_on_every_key_24_to_108_from_an_octave_around_through_keys() {
        let grid: Vec<i32> = (0..=127).map(key_word).collect();
        for to in 24..=108 {
            for from in to - 12..=to + 12 {
                for time in [1, 50, 99] {
                    let mut voices = Voices {
                        glissando: true,
                        ..poly(time)
                    };
                    voices.note_on(from);
                    off(&mut voices, from);
                    let (v, _) = voices.note_on(to).unwrap();
                    let mut tick = 0;
                    while voices.word(v) != key_word(to) {
                        voices.step(tick & 1);
                        tick += 1;
                        assert!(grid.contains(&voices.word(v)), "{from} to {to}");
                        assert!(tick < 100_000, "{from} to {to} at TIME {time}");
                    }
                }
            }
        }
    }

    #[test]
    fn transpose_is_held_at_0_and_127() {
        assert_eq!(transposed(10, 0), 0);
        assert_eq!(transposed(120, 48), 127);
        assert_eq!(transposed(60, 24), 60);
    }

    #[test]
    fn a_mode_change_forgets_every_note_and_resets_the_words() {
        let mut voices = poly(50);
        voices.note_on(48);
        voices.note_on(72);
        steps(&mut voices, 10);
        voices.reset(true);
        assert!(voices.mono);
        assert_eq!(voices.word(1), WORD_RESET);
        assert_eq!(voices.target, [WORD_RESET; VOICES]);
        assert_eq!(voices.note_on(60), Some((0, false)), "MONO's first key");
        voices.reset(false);
        assert_eq!(voices.note_on(60), Some((2, false)), "nothing held");
    }

    fn numbers(line: &str) -> Vec<i32> {
        line.split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect()
    }

    /// A voices vectors' case: its settings and actions, its key ons and offs and the 16 words
    /// after each tick.
    fn voices_case(name: &str) {
        let text = atlante_vectors(name);
        let mut lines = text
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(numbers);
        let mut line = || lines.next().unwrap();
        let [mono, follow, time, glissando, transpose, switch] = line()[..] else {
            panic!("{name}: the settings")
        };
        let mut voices = Voices {
            mono: mono == 1,
            follow: follow == 1,
            rate: porta_rate(time),
            glissando: glissando == 1,
            transpose,
            pedals: Pedals {
                sustain: false,
                portamento: switch == 1,
            },
            ..Voices::default()
        };
        let ticks = line()[0];
        let count = line()[0];
        let actions: Vec<_> = (0..count).map(|_| line()).collect();
        let count = line()[0];
        // (tick, kind, voice) and the note of a key on
        let expected: Vec<_> = (0..count)
            .map(|_| match line()[..] {
                [tick, 1, v, note] => (tick, 1, v as usize, note),
                [tick, 0, v, _] => (tick, 0, v as usize, 0),
                _ => panic!("{name}: an event"),
            })
            .collect();
        let mut events = Vec::new();
        let mut actions = actions.iter().peekable();
        let mut tick = 0;
        for run in lines {
            for _ in 0..run[VOICES] {
                while let Some(action) = actions.next_if(|action| action[0] == tick) {
                    let mut off = |v: usize| events.push((tick, 0, v, 0));
                    let note = action[2] as u8;
                    match action[1] {
                        0 => voices.note_off(note, &mut off),
                        1 => {
                            let on = voices.note_on(note);
                            events.extend(on.map(|(v, _)| (tick, 1, v, action[2])));
                        }
                        _ => voices.sustain_pedal(note == 1, &mut off),
                    }
                }
                voices.step((tick & 1) as usize);
                let words: Vec<i32> = (0..VOICES).map(|v| voices.word(v)).collect();
                assert_eq!(words[..], run[..VOICES], "{name}, tick {tick}");
                tick += 1;
            }
        }
        assert_eq!(tick, ticks, "{name}");
        assert_eq!(events, expected, "{name}");
    }

    #[test]
    fn the_words_equal_the_model_s_vectors() {
        let cases = [
            "voices-poly-retain",
            "voices-poly-follow-sustain",
            "voices-glissando",
            "voices-mono-fingered",
            "voices-mono-full-time-sustain",
            "voices-mono-priority",
            "voices-steal-and-sustain",
            "voices-transpose-and-wrap",
            "voices-transpose-top",
        ];
        for name in cases {
            voices_case(name);
        }
    }
}
