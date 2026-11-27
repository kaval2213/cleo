//! General MIDI names: percussion keys, and programs with their instrument class named in six
//! languages.

pub use crate::tables::gm::{PERCUSSION, PROGRAMS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    French,
    German,
    Italian,
    Russian,
    Spanish,
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct InstrumentClass {
    /// music21's class name, such as `ElectricPiano`.
    pub class: &'static str,
    /// Indexed by [`Language`]; `None` where music21 has no name in that language.
    pub names: [Option<&'static str>; 6],
}

impl InstrumentClass {
    #[must_use]
    pub const fn name(&self, language: Language) -> Option<&'static str> {
        self.names[language as usize]
    }
}

/// The General MIDI Level 1 or 2 name of a percussion key (channel 10), such as
/// `Acoustic Snare` for 38. `None` outside keys 27–87.
#[must_use]
pub fn percussion_name(key: u8) -> Option<&'static str> {
    PERCUSSION
        .binary_search_by_key(&key, |&(entry, _)| entry)
        .ok()
        .map(|index| PERCUSSION[index].1)
}

/// The instrument class of a program, counted from 0. `None` above 127.
#[must_use]
pub fn program_class(program: u8) -> Option<&'static InstrumentClass> {
    PROGRAMS.get(usize::from(program)).copied()
}
