//! Music theory for Cleo: shared note, pitch and key types.

pub mod chordname;
pub mod gm;
pub mod key;
pub mod musicxml;
pub mod pitch_detect;
pub mod realize;
pub mod roman;
pub mod romantext;
pub mod tiny;

mod tables {
    pub mod chord_types;
    pub mod gm;
}

pub const TICKS_PER_QUARTER: u32 = 480;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Note {
    pub start: u32,
    pub length: u32,
    pub key: u8,
    pub velocity: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PitchClass(u8);

impl PitchClass {
    #[must_use]
    pub const fn new(value: u8) -> Option<Self> {
        if value < 12 { Some(Self(value)) } else { None }
    }

    #[must_use]
    pub const fn of_midi_key(key: u8) -> Self {
        Self(key % 12)
    }

    #[must_use]
    pub const fn value(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub tonic: PitchClass,
    pub minor: bool,
}
