//! Astolfo's factory presets, written from its controls' laws: positions 0–127, the pad 0–1.

use crate::astolfo::{PARAM_DESCS, PARAMS};
use crate::preset_values;
use cleo_module::FactoryPreset;

// the families
const NOISE: f32 = 0.0;
const SINES: f32 = 1.0;
const SAWS: f32 = 2.0;
const SAW_OCTAVES: f32 = 3.0;
const PULSES: f32 = 4.0;
const ORGAN: f32 = 5.0;
const BELLS: f32 = 6.0;
const REGISTRATIONS: f32 = 7.0;
const STRINGS_1: f32 = 8.0;
const STRINGS_2: f32 = 9.0;
const STRINGS_3: f32 = 10.0;
const VOICES_1: f32 = 11.0;
const VOICES_2: f32 = 12.0;
const FM_2: f32 = 14.0;
const FM_3: f32 = 15.0;
const BASS_1: f32 = 17.0;
const BASS_2: f32 = 18.0;

// Coarse's positions
const OCTAVE_DOWN: f32 = 32.0;
const FIFTH_UP: f32 = 83.0;
const OCTAVE_UP: f32 = 96.0;

const ON: f32 = 1.0;
const BAND_PASS: f32 = 1.0;

// the LFOs' waves
const SQUARE: f32 = 1.0;
const FALLING: f32 = 2.0;
const RISING: f32 = 3.0;
const RANDOM: f32 = 4.0;

// LFO 1's destinations; Cutoff is 0
const TO_VOLUME: f32 = 1.0;
const TO_WAVE_X: f32 = 3.0;
const TO_FM: f32 = 4.0;
// LFO 2's; Both pitches is 0
const TO_OSC1_PITCH: f32 = 2.0;
const TO_WAVE_Y: f32 = 3.0;

/// Where every preset starts: both oscillators on the first saw at the note, evenly mixed, the
/// filter open, a plain organ envelope, both LFOs still.
const PLAIN: &[(&str, f32)] = &[
    ("osc1-family", SAWS),
    ("osc1-coarse", 64.0),
    ("osc1-fine", 64.0),
    ("osc2-family", SAWS),
    ("osc2-fm", 0.0),
    ("pad-x", 0.0),
    ("pad-y", 0.0),
    ("balance", 64.0),
    ("cutoff", 127.0),
    ("resonance", 8.0),
    ("mode", 0.0),
    ("amp-decay", 64.0),
    ("amp-release", 40.0),
    ("filter-decay", 64.0),
    ("filter-release", 40.0),
    ("lfo1-rate", 64.0),
    ("lfo1-amount", 0.0),
    ("lfo2-rate", 100.0),
    ("lfo2-amount", 0.0),
    ("lfo2-destination", 0.0),
];

const fn sound(values: &[(&str, f32)]) -> [(&'static str, f32); PARAMS] {
    preset_values(&PARAM_DESCS, &[PLAIN, values])
}

const BASS: &str = "Bass";
const LEADS: &str = "Leads";
const KEYS: &str = "Keys";
const PADS: &str = "Pads";
const PLUCKS: &str = "Plucks and bells";
const STRINGS: &str = "Strings and voices";
const MOTION: &str = "Motion";

pub(crate) const PRESETS: &[FactoryPreset] = &[
    FactoryPreset {
        group: BASS,
        name: "Round bass",
        values: &sound(&[
            ("osc1-family", BASS_1),
            ("osc1-coarse", OCTAVE_DOWN),
            ("osc2-family", BASS_1),
            ("pad-x", 0.3),
            ("pad-y", 0.3),
            ("balance", 40.0),
            ("cutoff", 14.0),
            ("resonance", 10.0),
            ("envelope-amount", 30.0),
            ("keyboard", ON),
            ("filter-decay", 50.0),
            ("filter-sustain", 0.0),
            ("amp-decay", 90.0),
            ("amp-sustain", 100.0),
            ("amp-release", 16.0),
        ]),
    },
    FactoryPreset {
        group: BASS,
        name: "Sub octave bass",
        values: &sound(&[
            ("osc1-family", SINES),
            ("osc1-coarse", OCTAVE_DOWN),
            ("balance", 50.0),
            ("cutoff", 20.0),
            ("resonance", 12.0),
            ("envelope-amount", 36.0),
            ("filter-decay", 44.0),
            ("filter-sustain", 10.0),
            ("amp-decay", 80.0),
            ("amp-sustain", 110.0),
            ("amp-release", 14.0),
        ]),
    },
    FactoryPreset {
        group: BASS,
        name: "Hollow pulse bass",
        values: &sound(&[
            ("osc1-family", PULSES),
            ("osc1-coarse", OCTAVE_DOWN),
            ("osc1-fine", 70.0),
            ("osc2-family", PULSES),
            ("pad-y", 0.4),
            ("cutoff", 18.0),
            ("resonance", 40.0),
            ("envelope-amount", 44.0),
            ("filter-decay", 56.0),
            ("filter-sustain", 0.0),
            ("amp-sustain", 120.0),
            ("amp-release", 10.0),
        ]),
    },
    FactoryPreset {
        group: BASS,
        name: "FM bass",
        values: &sound(&[
            ("osc1-family", SINES),
            ("osc2-family", SINES),
            ("osc2-fm", 40.0),
            ("balance", 127.0),
            ("cutoff", 40.0),
            ("amp-decay", 70.0),
            ("amp-sustain", 60.0),
            ("amp-release", 14.0),
        ]),
    },
    FactoryPreset {
        group: BASS,
        name: "Acid sync bass",
        values: &sound(&[
            ("osc1-coarse", FIFTH_UP),
            ("osc1-sync", ON),
            ("balance", 0.0),
            ("cutoff", 10.0),
            ("resonance", 70.0),
            ("envelope-amount", 70.0),
            ("keyboard", ON),
            ("filter-decay", 60.0),
            ("filter-sustain", 0.0),
            ("amp-release", 10.0),
        ]),
    },
    FactoryPreset {
        group: LEADS,
        name: "Sync lead",
        values: &sound(&[
            ("osc1-coarse", OCTAVE_UP),
            ("osc1-sync", ON),
            ("balance", 30.0),
            ("cutoff", 100.0),
            ("lfo2-rate", 70.0),
            ("lfo2-amount", 50.0),
            ("lfo2-destination", TO_OSC1_PITCH),
        ]),
    },
    FactoryPreset {
        group: LEADS,
        name: "Square lead",
        values: &sound(&[
            ("osc1-family", PULSES),
            ("osc1-fine", 70.0),
            ("osc2-family", PULSES),
            ("pad-y", 0.33),
            ("cutoff", 60.0),
            ("resonance", 16.0),
            ("envelope-amount", 30.0),
            ("filter-decay", 70.0),
            ("filter-sustain", 60.0),
            ("amp-attack", 4.0),
            ("amp-release", 36.0),
            ("lfo2-amount", 10.0),
        ]),
    },
    FactoryPreset {
        group: LEADS,
        name: "Soft sine lead",
        values: &sound(&[
            ("osc1-family", SINES),
            ("osc1-fine", 68.0),
            ("osc2-family", SINES),
            ("pad-x", 0.1),
            ("pad-y", 0.4),
            ("amp-attack", 30.0),
            ("amp-decay", 90.0),
            ("amp-sustain", 115.0),
            ("amp-release", 50.0),
            ("lfo2-amount", 10.0),
        ]),
    },
    FactoryPreset {
        group: LEADS,
        name: "Vowel lead",
        values: &sound(&[
            ("osc1-family", VOICES_1),
            ("osc2-family", VOICES_2),
            ("pad-x", 0.2),
            ("pad-y", 0.6),
            ("cutoff", 110.0),
            ("amp-attack", 20.0),
            ("amp-sustain", 120.0),
            ("amp-release", 50.0),
            ("lfo1-rate", 60.0),
            ("lfo1-amount", 64.0),
            ("lfo1-destination", TO_WAVE_X),
            ("lfo2-rate", 98.0),
            ("lfo2-amount", 10.0),
        ]),
    },
    FactoryPreset {
        group: LEADS,
        name: "Screaming FM lead",
        values: &sound(&[
            ("osc2-family", FM_3),
            ("osc2-fm", 60.0),
            ("balance", 110.0),
            ("cutoff", 80.0),
            ("resonance", 30.0),
            ("lfo1-rate", 80.0),
            ("lfo1-amount", 50.0),
            ("lfo1-destination", TO_FM),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Electric piano",
        values: &sound(&[
            ("osc1-family", SINES),
            ("osc2-family", SINES),
            ("osc2-fm", 34.0),
            ("balance", 100.0),
            ("cutoff", 30.0),
            ("envelope-amount", 50.0),
            ("filter-decay", 90.0),
            ("filter-sustain", 30.0),
            ("amp-decay", 104.0),
            ("amp-sustain", 40.0),
            ("amp-release", 50.0),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Drawbar organ",
        values: &sound(&[
            ("osc1-family", ORGAN),
            ("osc2-family", REGISTRATIONS),
            ("pad-x", 0.33),
            ("amp-attack", 2.0),
            ("amp-release", 20.0),
            ("lfo1-rate", 92.0),
            ("lfo1-amount", 8.0),
            ("lfo1-destination", TO_VOLUME),
            ("lfo2-rate", 104.0),
            ("lfo2-amount", 6.0),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Church organ",
        values: &sound(&[
            ("osc1-family", REGISTRATIONS),
            ("osc1-fine", 66.0),
            ("osc2-family", REGISTRATIONS),
            ("pad-x", 1.0),
            ("pad-y", 0.66),
            ("amp-attack", 10.0),
            ("amp-release", 60.0),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Clavinet",
        values: &sound(&[
            ("osc1-family", STRINGS_3),
            ("osc2-family", PULSES),
            ("pad-x", 0.8),
            ("pad-y", 0.9),
            ("cutoff", 30.0),
            ("resonance", 30.0),
            ("envelope-amount", 60.0),
            ("keyboard", ON),
            ("filter-decay", 50.0),
            ("filter-sustain", 0.0),
            ("amp-decay", 80.0),
            ("amp-sustain", 40.0),
            ("amp-release", 10.0),
        ]),
    },
    FactoryPreset {
        group: KEYS,
        name: "Mallets",
        values: &sound(&[
            ("osc1-family", SINES),
            ("osc2-family", SINES),
            ("pad-x", 0.66),
            ("balance", 80.0),
            ("amp-decay", 90.0),
            ("amp-sustain", 0.0),
            ("amp-release", 60.0),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Warm saw pad",
        values: &sound(&[
            ("osc1-fine", 76.0),
            ("cutoff", 36.0),
            ("resonance", 10.0),
            ("envelope-amount", 20.0),
            ("filter-attack", 70.0),
            ("filter-decay", 100.0),
            ("filter-sustain", 60.0),
            ("amp-attack", 66.0),
            ("amp-decay", 100.0),
            ("amp-release", 112.0),
            ("lfo2-rate", 50.0),
            ("lfo2-amount", 8.0),
            ("lfo2-destination", TO_OSC1_PITCH),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Glass pad",
        values: &sound(&[
            ("osc1-family", BELLS),
            ("osc2-family", SINES),
            ("pad-x", 0.2),
            ("pad-y", 0.33),
            ("balance", 70.0),
            ("cutoff", 100.0),
            ("amp-attack", 70.0),
            ("amp-release", 112.0),
            ("lfo2-rate", 40.0),
            ("lfo2-amount", 40.0),
            ("lfo2-destination", TO_WAVE_Y),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Choir pad",
        values: &sound(&[
            ("osc1-family", VOICES_1),
            ("osc1-fine", 72.0),
            ("osc2-family", VOICES_2),
            ("pad-x", 0.5),
            ("pad-y", 0.5),
            ("cutoff", 90.0),
            ("amp-attack", 72.0),
            ("amp-release", 112.0),
            ("lfo1-rate", 30.0),
            ("lfo1-amount", 60.0),
            ("lfo1-destination", TO_WAVE_X),
            ("lfo2-rate", 36.0),
            ("lfo2-amount", 50.0),
            ("lfo2-destination", TO_WAVE_Y),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Slow string sweep",
        values: &sound(&[
            ("osc1-family", STRINGS_1),
            ("osc1-fine", 78.0),
            ("osc2-family", STRINGS_2),
            ("pad-x", 0.3),
            ("pad-y", 0.6),
            ("cutoff", 30.0),
            ("resonance", 20.0),
            ("amp-attack", 70.0),
            ("amp-release", 112.0),
            ("lfo1-rate", 20.0),
            ("lfo1-amount", 30.0),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Dark drone",
        values: &sound(&[
            ("osc1-family", SAW_OCTAVES),
            ("osc1-coarse", OCTAVE_DOWN),
            ("osc2-family", SINES),
            ("balance", 50.0),
            ("cutoff", 12.0),
            ("resonance", 30.0),
            ("amp-attack", 76.0),
            ("amp-release", 116.0),
            ("lfo1-rate", 20.0),
            ("lfo1-amount", 20.0),
        ]),
    },
    FactoryPreset {
        group: PADS,
        name: "Breathing pad",
        values: &sound(&[
            ("osc1-family", SINES),
            ("osc2-family", NOISE),
            ("pad-x", 0.2),
            ("pad-y", 0.9),
            ("balance", 20.0),
            ("cutoff", 40.0),
            ("resonance", 40.0),
            ("mode", BAND_PASS),
            ("amp-attack", 72.0),
            ("amp-release", 112.0),
            ("lfo1-rate", 30.0),
            ("lfo1-amount", 24.0),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Nylon pluck",
        values: &sound(&[
            ("osc1-family", STRINGS_1),
            ("osc2-family", STRINGS_2),
            ("pad-x", 0.1),
            ("pad-y", 0.2),
            ("cutoff", 40.0),
            ("envelope-amount", 40.0),
            ("keyboard", ON),
            ("filter-decay", 80.0),
            ("filter-sustain", 0.0),
            ("amp-decay", 100.0),
            ("amp-sustain", 0.0),
            ("amp-release", 60.0),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Harp",
        values: &sound(&[
            ("osc1-family", STRINGS_2),
            ("osc2-family", SINES),
            ("pad-x", 0.5),
            ("balance", 30.0),
            ("cutoff", 70.0),
            ("amp-decay", 112.0),
            ("amp-sustain", 0.0),
            ("amp-release", 90.0),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Tubular bell",
        values: &sound(&[
            ("osc1-family", BELLS),
            ("osc2-family", BELLS),
            ("pad-x", 0.66),
            ("pad-y", 1.0),
            ("amp-decay", 120.0),
            ("amp-sustain", 0.0),
            ("amp-release", 118.0),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "FM bell",
        values: &sound(&[
            ("osc1-family", SINES),
            // 22 semitones: a modulator about 3.56 times the carrier, so the partials are inharmonic
            ("osc1-coarse", 122.0),
            ("osc2-family", SINES),
            ("osc2-fm", 50.0),
            ("balance", 127.0),
            ("amp-decay", 118.0),
            ("amp-sustain", 0.0),
            ("amp-release", 116.0),
        ]),
    },
    FactoryPreset {
        group: PLUCKS,
        name: "Synth pluck",
        values: &sound(&[
            ("osc1-fine", 74.0),
            ("osc2-family", PULSES),
            ("pad-y", 0.33),
            ("cutoff", 16.0),
            ("resonance", 24.0),
            ("envelope-amount", 64.0),
            ("filter-decay", 56.0),
            ("filter-sustain", 0.0),
            ("amp-decay", 92.0),
            ("amp-sustain", 0.0),
            ("amp-release", 50.0),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "String ensemble",
        values: &sound(&[
            ("osc1-family", STRINGS_1),
            ("osc1-fine", 78.0),
            ("pad-x", 0.6),
            ("balance", 50.0),
            ("cutoff", 50.0),
            ("amp-attack", 50.0),
            ("amp-release", 100.0),
            ("lfo2-rate", 60.0),
            ("lfo2-amount", 10.0),
            ("lfo2-destination", TO_OSC1_PITCH),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "Bowed cello",
        values: &sound(&[
            ("osc1-family", STRINGS_2),
            ("osc2-family", STRINGS_3),
            ("pad-x", 0.8),
            ("pad-y", 0.5),
            ("cutoff", 40.0),
            ("amp-attack", 52.0),
            ("amp-sustain", 120.0),
            ("amp-release", 80.0),
            ("lfo2-rate", 98.0),
            ("lfo2-amount", 10.0),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "Ooh voice",
        values: &sound(&[
            ("osc1-family", VOICES_2),
            ("osc2-family", VOICES_1),
            ("cutoff", 80.0),
            ("amp-attack", 48.0),
            ("amp-release", 90.0),
            ("lfo2-rate", 96.0),
            ("lfo2-amount", 9.0),
        ]),
    },
    FactoryPreset {
        group: STRINGS,
        name: "Whisper",
        values: &sound(&[
            ("osc1-family", VOICES_1),
            ("osc2-family", NOISE),
            ("pad-x", 0.66),
            ("pad-y", 0.85),
            ("balance", 0.0),
            ("cutoff", 50.0),
            ("resonance", 20.0),
            ("mode", BAND_PASS),
            ("amp-attack", 40.0),
            ("amp-release", 90.0),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Random filter steps",
        values: &sound(&[
            ("osc1-fine", 74.0),
            ("osc2-family", SAW_OCTAVES),
            ("pad-y", 0.33),
            ("cutoff", 20.0),
            ("resonance", 60.0),
            ("lfo1-rate", 96.0),
            ("lfo1-amount", 50.0),
            ("lfo1-wave", RANDOM),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Wave scanner",
        values: &sound(&[
            ("osc1-family", STRINGS_3),
            ("osc2-family", FM_2),
            ("cutoff", 90.0),
            ("amp-attack", 20.0),
            ("amp-release", 70.0),
            ("lfo1-rate", 70.0),
            ("lfo1-amount", 90.0),
            ("lfo1-wave", RISING),
            ("lfo1-destination", TO_WAVE_X),
            ("lfo2-rate", 60.0),
            ("lfo2-amount", 70.0),
            ("lfo2-wave", FALLING),
            ("lfo2-destination", TO_WAVE_Y),
        ]),
    },
    FactoryPreset {
        group: MOTION,
        name: "Tremolo organ",
        values: &sound(&[
            ("osc1-family", ORGAN),
            ("osc2-family", BASS_2),
            ("pad-x", 0.66),
            ("pad-y", 0.2),
            ("balance", 40.0),
            ("amp-release", 30.0),
            ("lfo1-rate", 92.0),
            ("lfo1-amount", 70.0),
            ("lfo1-wave", SQUARE),
            ("lfo1-destination", TO_VOLUME),
        ]),
    },
];
