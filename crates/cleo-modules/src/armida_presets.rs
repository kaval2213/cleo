//! Armida's factory presets, written from her voice's laws: positions 0–1, the knobs 0–127.

use crate::armida::{PARAM_DESCS, PARAMS};
use crate::preset_values;
use cleo_module::FactoryPreset;

// the times `2 + 10^(4 u)` ms
const MS_3: f32 = 0.0;
const MS_10: f32 = 0.2258;
const MS_30: f32 = 0.3618;
const MS_50: f32 = 0.4203;
const MS_100: f32 = 0.4978;
const MS_200: f32 = 0.5742;
const MS_300: f32 = 0.6186;
const MS_500: f32 = 0.6743;
const MS_800: f32 = 0.7255;
const MS_1200: f32 = 0.7696;
const S_2: f32 = 0.8251;
const S_3: f32 = 0.8692;
const S_5: f32 = 0.9247;

// the LFO rates `10^(1.5 u) − 1` Hz
const HZ_0_1: f32 = 0.0276;
const HZ_0_15: f32 = 0.0405;
const HZ_0_2: f32 = 0.0528;
const HZ_0_3: f32 = 0.076;
const HZ_0_4: f32 = 0.0974;
const HZ_0_5: f32 = 0.1174;
const HZ_1: f32 = 0.2007;
const HZ_2: f32 = 0.3181;
const HZ_3: f32 = 0.4014;
const HZ_4: f32 = 0.466;
const HZ_6: f32 = 0.5634;

// the fine tuning's broken line, in cents
const FLAT_12: f32 = 0.4;
const FLAT_6: f32 = 0.43;
const SHARP_6: f32 = 0.57;
const SHARP_12: f32 = 0.6;
const SHARP_23: f32 = 0.65;

// the switches
const HIGH_PASS: f32 = 1.0;
const BAND_PASS: f32 = 2.0;
const BELL: f32 = 3.0;
const NOTCH: f32 = 4.0;
const LADDER: f32 = 5.0;
const LOOP: f32 = 1.0;
const SQUARE: f32 = 3.0;
const LOGISTIC: f32 = 4.0;
const ON: f32 = 1.0;

/// The coarse tuning's position for `semitones`, −24 to +23.
const fn coarse(semitones: i8) -> f32 {
    (semitones as f32 + 24.5) / 48.0
}

/// The knob's position 0–127.
const fn knob(position: u8) -> f32 {
    position as f32 / 127.0
}

/// The noise's position for its level, −100 to 0 dB.
const fn noise_db(db: f32) -> f32 {
    1.0 + db / 100.0
}

/// The bell's gain position for its gain, −30 to +30 dB.
const fn bell_db(db: f32) -> f32 {
    (db + 30.0) / 60.0
}

/// The position whose amount `f(x)` is `amount`, 0 to 1: the inverse of the matrix's broken
/// line through 0.01 at 0.2, 0.125 at 0.4, 0.25 at 0.6 and 1 at 1. The LFO page's axes.
const fn depth(amount: f32) -> f32 {
    if amount <= 0.01 {
        20.0 * amount
    } else if amount <= 0.125 {
        0.2 + 0.2 * (amount - 0.01) / 0.115
    } else if amount <= 0.25 {
        0.4 + 0.2 * (amount - 0.125) / 0.125
    } else {
        0.6 + 0.4 * (amount - 0.25) / 0.75
    }
}

/// A matrix route's position for its amount `f(2u − 1)`, −1 to 1.
const fn amount(amount: f32) -> f32 {
    if amount < 0.0 {
        0.5 - depth(-amount) / 2.0
    } else {
        0.5 + depth(amount) / 2.0
    }
}

/// Where every preset but the first starts: two plain saws at the note, evenly mixed, no
/// noise, the filter open, an organ envelope, the modulation envelope flat at 0, every route at
/// its centre (the defaults set these routes off it).
const PLAIN: &[(&str, f32)] = &[
    ("bell-gain", bell_db(0.0)),
    ("osc1-fine", 0.5),
    ("osc1-coarse", coarse(0)),
    ("amp-decay", MS_300),
    ("amp-sustain", 1.0),
    ("mod-attack", MS_3),
    ("mod-decay", MS_300),
    ("mod-sustain", 0.5),
    ("mod-release", MS_300),
    ("mod-start", 0.5),
    ("mod-peak", 0.5),
    ("mod-end", 0.5),
    ("lfo2-rate", HZ_0_5),
    ("lfo1-rate", HZ_4),
    ("lfo2-width", 0.5),
    ("lfo1-width", 0.5),
    ("mod-env-osc2-width", 0.5),
    ("lfo1-osc1-width", 0.5),
    ("lfo1-osc1-level", 0.5),
    ("lfo1-osc1-shape", 0.5),
    ("lfo1-osc2-width", 0.5),
    ("lfo1-osc2-level", 0.5),
    ("lfo2-osc1-pitch", 0.5),
    ("lfo2-osc1-width", 0.5),
    ("lfo2-osc1-level", 0.5),
    ("lfo2-osc1-shape", 0.5),
    ("lfo2-osc2-width", 0.5),
    ("lfo2-osc2-shape", 0.5),
    ("lfo2-cutoff", 0.5),
    ("lfo2-lfo1-rate", 0.5),
    ("mix-balance", 0.5),
    ("mix-noise", 0.0),
    ("osc2-fine", 0.5),
    ("osc2-coarse", coarse(0)),
    ("amp-release", MS_300),
    ("amp-attack", MS_10),
    ("lfo1-cutoff", 0.0),
    ("lfo1-pitch", 0.0),
    ("osc1-shape", 0.0),
    ("osc1-width", 0.0),
    ("osc2-shape", 0.0),
    ("osc2-width", 0.0),
    ("cutoff", knob(127)),
    ("resonance", knob(0)),
];

const fn sound(values: &[(&str, f32)]) -> [(&'static str, f32); PARAMS] {
    preset_values(&PARAM_DESCS, &[PLAIN, values])
}

const PADS: &str = "Pads";
const STRINGS: &str = "Strings and brass";
const KEYS: &str = "Keys";
const PLUCKS: &str = "Plucks and stabs";
const MOTION: &str = "Motion";
const TEXTURES: &str = "Textures";

pub(crate) const PRESETS: &[FactoryPreset] = &[
    // Armida's defaults.
    FactoryPreset {
        group: PADS,
        name: "Drifting pulse pad",
        values: &preset_values(&PARAM_DESCS, &[]),
    },
    FactoryPreset {
        group: PADS,
        name: "Warm saw pad",
        values: &sound(&[
            ("osc1-fine", FLAT_6),
            ("osc2-fine", SHARP_12),
            ("amp-attack", MS_800),
            ("amp-release", S_2),
            ("cutoff", knob(70)),
            ("resonance", knob(10)),
            ("lfo2-rate", HZ_0_2),
            ("lfo2-cutoff", amount(0.1)),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Glass pad",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 0.6),
            ("osc2-coarse", coarse(12)),
            ("osc2-fine", SHARP_6),
            ("mix-balance", 0.6),
            ("filter-mode", HIGH_PASS),
            ("cutoff", knob(45)),
            ("amp-attack", MS_1200),
            ("amp-release", S_3),
            ("lfo1-rate", HZ_0_3),
            ("lfo1-osc1-width", amount(0.3)),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Airy fifths pad",
        values: &sound(&[
            ("osc2-coarse", coarse(7)),
            ("osc2-fine", SHARP_6),
            ("mix-noise", noise_db(-28.0)),
            ("cutoff", knob(90)),
            ("resonance", knob(20)),
            ("amp-attack", S_2),
            ("amp-release", S_3),
            ("lfo2-rate", HZ_0_1),
            ("lfo2-cutoff", amount(0.15)),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Slow opening pad",
        values: &sound(&[
            ("osc2-fine", SHARP_12),
            ("filter-mode", LADDER),
            ("cutoff", knob(40)),
            ("resonance", knob(70)),
            ("mod-attack", S_3),
            ("mod-peak", 1.0),
            ("mod-decay", S_5),
            ("mod-sustain", 0.75),
            ("mod-release", S_3),
            ("mod-env-cutoff", amount(0.4)),
            ("amp-attack", MS_1200),
            ("amp-release", S_3),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Hollow square pad",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 1.0),
            ("osc2-shape", 1.0),
            ("osc2-width", 1.0),
            ("osc2-coarse", coarse(7)),
            ("cutoff", knob(75)),
            ("resonance", knob(30)),
            ("lfo1-rate", HZ_2),
            ("lfo1-osc1-width", amount(-0.25)),
            ("lfo1-osc2-width", amount(0.25)),
            ("amp-attack", MS_500),
            ("amp-release", S_2),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "String ensemble",
        values: &sound(&[
            ("osc1-fine", FLAT_12),
            ("osc2-fine", SHARP_12),
            ("cutoff", knob(88)),
            ("resonance", knob(5)),
            ("lfo1-rate", HZ_6),
            ("lfo1-pitch", depth(0.004)),
            ("amp-attack", MS_300),
            ("amp-release", MS_800),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "Slow strings",
        values: &sound(&[
            ("osc1-fine", FLAT_12),
            ("osc2-fine", SHARP_12),
            ("cutoff", knob(80)),
            ("resonance", knob(5)),
            ("lfo1-rate", HZ_6),
            ("lfo1-pitch", depth(0.003)),
            ("lfo2-rate", HZ_0_3),
            ("lfo2-osc2-pitch", amount(0.003)),
            ("amp-attack", MS_1200),
            ("amp-release", S_2),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "Brass section",
        values: &sound(&[
            ("osc2-fine", SHARP_6),
            ("cutoff", knob(62)),
            ("resonance", knob(12)),
            ("mod-attack", MS_100),
            ("mod-peak", 1.0),
            ("mod-decay", MS_500),
            ("mod-sustain", 0.75),
            ("mod-env-cutoff", amount(0.3)),
            ("velocity-cutoff", amount(0.1)),
            ("amp-attack", MS_50),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "Soft horns",
        values: &sound(&[
            ("osc1-shape", 0.4),
            ("osc1-width", 0.7),
            ("key-tracking", ON),
            ("cutoff", knob(45)),
            ("resonance", knob(10)),
            ("mod-attack", MS_200),
            ("mod-peak", 0.8),
            ("mod-decay", MS_800),
            ("mod-sustain", 0.6),
            ("mod-env-cutoff", amount(0.25)),
            ("amp-attack", MS_100),
            ("amp-release", MS_500),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "Vowel choir",
        values: &sound(&[
            ("osc2-fine", SHARP_6),
            ("filter-mode", BELL),
            ("bell-gain", bell_db(12.0)),
            ("cutoff", knob(64)),
            ("resonance", knob(25)),
            ("mix-noise", noise_db(-35.0)),
            ("lfo1-rate", HZ_6),
            ("lfo1-pitch", depth(0.004)),
            ("lfo2-rate", HZ_0_2),
            ("lfo2-cutoff", amount(0.06)),
            ("amp-attack", MS_300),
            ("amp-release", MS_1200),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Electric piano",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 1.0),
            ("osc2-shape", 1.0),
            ("osc2-width", 1.0),
            ("osc2-coarse", coarse(12)),
            ("mix-balance", 0.75),
            ("key-tracking", ON),
            ("cutoff", knob(55)),
            ("mod-peak", 0.85),
            ("mod-decay", MS_800),
            ("mod-env-cutoff", amount(0.4)),
            ("lfo1-osc1-level", amount(0.1)),
            ("amp-attack", MS_3),
            ("amp-decay", S_2),
            ("amp-sustain", 0.0),
            ("amp-release", MS_500),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Square organ",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 1.0),
            ("osc2-shape", 1.0),
            ("osc2-width", 1.0),
            ("osc2-coarse", coarse(12)),
            ("mix-balance", 0.6),
            ("cutoff", knob(100)),
            ("lfo1-rate", HZ_6),
            ("lfo1-osc1-level", amount(0.03)),
            ("lfo1-osc2-level", amount(-0.05)),
            ("lfo1-pitch", depth(0.0015)),
            ("amp-release", MS_50),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Reed organ",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 0.24),
            ("osc2-coarse", coarse(-12)),
            ("mix-balance", 0.6),
            ("cutoff", knob(92)),
            ("amp-attack", MS_30),
            ("amp-release", MS_100),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Clavinet chords",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 0.16),
            ("osc2-shape", 1.0),
            ("osc2-width", 0.16),
            ("osc2-fine", SHARP_6),
            ("key-tracking", ON),
            ("cutoff", knob(70)),
            ("resonance", knob(30)),
            ("mod-peak", 1.0),
            ("mod-decay", MS_200),
            ("mod-env-cutoff", amount(0.35)),
            ("velocity-cutoff", amount(0.15)),
            ("amp-attack", MS_3),
            ("amp-decay", MS_800),
            ("amp-sustain", 0.0),
            ("amp-release", MS_100),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Bright harpsichord",
        values: &sound(&[
            ("osc2-shape", 1.0),
            ("osc2-width", 0.3),
            ("osc2-coarse", coarse(12)),
            ("filter-mode", HIGH_PASS),
            ("cutoff", knob(40)),
            ("resonance", knob(10)),
            ("amp-attack", MS_3),
            ("amp-decay", MS_1200),
            ("amp-sustain", 0.0),
            ("amp-release", MS_200),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Saw stab",
        values: &sound(&[
            ("osc2-fine", SHARP_12),
            ("cutoff", knob(60)),
            ("resonance", knob(40)),
            ("mod-peak", 1.0),
            ("mod-decay", MS_200),
            ("mod-env-cutoff", amount(0.45)),
            ("amp-attack", MS_3),
            ("amp-sustain", 0.0),
            ("amp-release", MS_100),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Square stab",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 1.0),
            ("osc2-shape", 1.0),
            ("osc2-width", 1.0),
            ("osc2-coarse", coarse(12)),
            ("cutoff", knob(85)),
            ("resonance", knob(25)),
            ("amp-attack", MS_3),
            ("amp-decay", MS_500),
            ("amp-sustain", 0.2),
            ("amp-release", MS_200),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Ladder pluck",
        values: &sound(&[
            ("filter-mode", LADDER),
            ("key-tracking", ON),
            ("cutoff", knob(35)),
            ("resonance", knob(50)),
            ("mod-peak", 1.0),
            ("mod-decay", MS_100),
            ("mod-env-cutoff", amount(0.5)),
            ("amp-attack", MS_3),
            ("amp-decay", MS_500),
            ("amp-sustain", 0.0),
            ("amp-release", MS_200),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Glass bells",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 1.0),
            ("osc2-coarse", coarse(19)),
            ("osc2-fine", SHARP_23),
            ("mix-balance", 0.45),
            ("filter-mode", HIGH_PASS),
            ("cutoff", knob(50)),
            ("mod-peak", 1.0),
            ("mod-decay", MS_500),
            ("mod-env-osc2-level", amount(0.3)),
            ("amp-attack", MS_3),
            ("amp-decay", S_3),
            ("amp-sustain", 0.0),
            ("amp-release", S_2),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Sync pluck",
        values: &sound(&[
            ("sync", ON),
            ("osc2-coarse", coarse(12)),
            ("mix-balance", 0.0),
            ("cutoff", knob(95)),
            ("resonance", knob(10)),
            ("mod-peak", 1.0),
            ("mod-decay", MS_300),
            ("mod-env-osc2-pitch", amount(0.5)),
            ("amp-attack", MS_3),
            ("amp-decay", MS_800),
            ("amp-sustain", 0.0),
            ("amp-release", MS_200),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Muted pluck",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 0.4),
            ("key-tracking", ON),
            ("cutoff", knob(30)),
            ("resonance", knob(20)),
            ("mod-peak", 1.0),
            ("mod-decay", MS_50),
            ("mod-env-cutoff", amount(0.4)),
            ("amp-attack", MS_3),
            ("amp-sustain", 0.0),
            ("amp-release", MS_50),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Gated saw chords",
        values: &sound(&[
            ("osc2-fine", SHARP_12),
            ("cutoff", knob(85)),
            ("tempo-sync", ON),
            ("lfo1-shape", SQUARE),
            ("lfo1-rate", HZ_4),
            ("lfo1-width", 1.0),
            ("lfo1-osc1-level", amount(0.6)),
            ("lfo1-osc2-level", amount(0.6)),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Pulsing swells",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 0.6),
            ("osc2-fine", SHARP_6),
            ("cutoff", knob(75)),
            ("amp-mode", LOOP),
            ("amp-attack", MS_300),
            ("amp-decay", MS_300),
            ("amp-sustain", 0.5),
            ("amp-release", MS_500),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Wobbling ladder",
        values: &sound(&[
            ("osc2-fine", SHARP_12),
            ("filter-mode", LADDER),
            ("cutoff", knob(60)),
            ("resonance", knob(60)),
            ("tempo-sync", ON),
            ("lfo1-rate", HZ_3),
            ("lfo1-cutoff", depth(0.4)),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Random filter steps",
        values: &sound(&[
            ("osc1-shape", 0.5),
            ("osc1-width", 0.5),
            ("cutoff", knob(60)),
            ("resonance", knob(45)),
            ("lfo2-shape", LOGISTIC),
            ("lfo2-rate", HZ_4),
            ("lfo2-width", 1.0),
            ("lfo2-cutoff", amount(0.35)),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Four-step filter figure",
        values: &sound(&[
            ("osc2-fine", SHARP_6),
            ("cutoff", knob(55)),
            ("resonance", knob(55)),
            ("lfo2-shape", LOGISTIC),
            ("lfo2-rate", HZ_1),
            ("lfo2-width", 0.5),
            ("lfo2-cutoff", amount(0.4)),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Sync sweep",
        values: &sound(&[
            ("sync", ON),
            ("osc2-coarse", coarse(12)),
            ("mix-balance", 0.0),
            ("cutoff", knob(100)),
            ("lfo1-rate", HZ_0_5),
            ("lfo1-pitch", depth(0.5)),
            ("amp-attack", MS_30),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Shimmering pulses",
        values: &sound(&[
            ("osc1-shape", 1.0),
            ("osc1-width", 0.5),
            ("osc2-shape", 1.0),
            ("osc2-width", 0.5),
            ("osc2-fine", SHARP_6),
            ("cutoff", knob(85)),
            ("lfo1-rate", HZ_6),
            ("lfo1-osc1-width", amount(0.3)),
            ("lfo1-osc2-width", amount(-0.3)),
            ("lfo2-rate", HZ_0_3),
            ("lfo2-lfo1-rate", amount(0.3)),
            ("amp-attack", MS_500),
            ("amp-release", MS_1200),
        ]),
    },
    FactoryPreset {
        group: TEXTURES,
        name: "Wind",
        values: &sound(&[
            ("mix-noise", noise_db(0.0)),
            ("velocity-levels", amount(-1.0)),
            ("filter-mode", BAND_PASS),
            ("cutoff", knob(70)),
            ("resonance", knob(60)),
            ("lfo2-rate", HZ_0_15),
            ("lfo2-cutoff", amount(0.35)),
            ("lfo1-shape", LOGISTIC),
            ("lfo1-rate", HZ_1),
            ("lfo1-width", 1.0),
            ("lfo1-cutoff", depth(0.1)),
            ("amp-attack", MS_800),
            ("amp-release", S_2),
        ]),
    },
    FactoryPreset {
        group: TEXTURES,
        name: "Sweeping notch",
        values: &sound(&[
            ("osc2-fine", SHARP_12),
            ("filter-mode", NOTCH),
            ("cutoff", knob(75)),
            ("resonance", knob(10)),
            ("lfo1-rate", HZ_0_4),
            ("lfo1-cutoff", depth(0.35)),
            ("amp-attack", MS_200),
            ("amp-release", MS_800),
        ]),
    },
    FactoryPreset {
        group: TEXTURES,
        name: "Resonant drone",
        values: &sound(&[
            ("osc2-coarse", coarse(-12)),
            ("osc2-fine", SHARP_6),
            ("mix-noise", noise_db(-40.0)),
            ("filter-mode", LADDER),
            ("cutoff", knob(50)),
            ("resonance", knob(100)),
            ("lfo2-rate", HZ_0_1),
            ("lfo2-cutoff", amount(0.3)),
            ("amp-attack", S_2),
            ("amp-release", S_5),
        ]),
    },
];
