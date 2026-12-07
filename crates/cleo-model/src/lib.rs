//! Cleo's song, the truth the engine and the UI follow, and the rules that edit it.

mod archive;
pub mod clipboard;
mod export;
mod file;
mod files;
mod midi_import;
mod model;
mod musicxml;
mod overview;
mod preset;
mod progression;
mod resources;
mod romantext;
mod samples;
mod song;
mod song_worker;
mod take_writer;
mod tempo;
pub mod undo;
mod worker;
mod writing;

pub use archive::{open_song, save_song};
pub use export::{AudioFormat, Export, ExportJob, Exported, Rendered};
pub use files::{Answer, Event, FilePreferences, Files, Request};
pub use midi_import::{DRUM_BANK, DRUM_CHANNEL, ImportedKey, ImportedTrack, MidiImport};
pub use model::{Model, Recording, Static};
pub use musicxml::MusicXmlJob;
pub use overview::{BLOCK, Overview};
pub use preset::{open_preset, save_preset};
pub use progression::Placement;
pub use resources::load as load_takes;
pub use romantext::RomanTextImport;
pub use samples::{
    Broken, Imported, Location, Missing, ReadAhead, Sample, SaveMode, Settings, memoria_steps,
};
pub use song_worker::{SaveJob, Saved, SongDone, SongJob, SongWorker};
pub use worker::{Done, Job, JobId, SampleWorker};
pub use writing::write_file;

pub use song::{
    Beatrice, Colour, Info, LearnedControl, Loop, Master, Preset, PresetId, Routing, Song, Step,
    Track, Transport,
};

use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum Error {
    /// The effect reaches the sending module through its own sends.
    SendLoop,
    /// The file as it was is kept.
    Write {
        path: PathBuf,
        source: io::Error,
    },
    Read {
        path: PathBuf,
        source: io::Error,
    },
    NotASong {
        path: PathBuf,
    },
    NotAPreset {
        path: PathBuf,
    },
    /// A preset of the module `found` opened for the module `expected`.
    OtherModule {
        path: PathBuf,
        found: String,
        expected: String,
    },
    /// Written by a newer Cleo: `found` is past the newest version this one reads.
    NewerVersion {
        path: PathBuf,
        found: u32,
        supported: u32,
    },
    /// Not RON, or a value of the wrong type.
    Damaged {
        path: PathBuf,
        reason: String,
    },
    /// A sample or MIDI file's.
    Format(cleo_formats::Error),
    /// A `MusicXML` export of a song without notes.
    NoNotes,
    /// A `MusicXML` export's note that would need a fifth voice in its track's part.
    FifthVoice {
        track: String,
        bar: u16,
        key: u8,
    },
    /// A `MusicXML` export's note below C0 (key 12), which `MusicXML` cannot write.
    BelowC0 {
        track: String,
        bar: u16,
        key: u8,
    },
    /// A `RomanText` import's or a placed progression's group of 4 bars from `bar` has no
    /// pattern: every one is in Beatrice's score and none holds its steps.
    NoFreePattern {
        bar: u16,
    },
    /// Atlante's import of a file without a voice it could read, with what it read differently.
    NoVoice {
        path: PathBuf,
        warnings: Vec<cleo_modules::atlante_sysex::Warning>,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SendLoop => f.write_str("the send would close a loop"),
            Self::Write { path, source } | Self::Read { path, source } => {
                write!(f, "{}: {source}", path.display())
            }
            Self::NotASong { path } => write!(f, "{}: not a Cleo song", path.display()),
            Self::NotAPreset { path } => write!(f, "{}: not a Cleo preset", path.display()),
            Self::OtherModule {
                path,
                found,
                expected,
            } => write!(
                f,
                "{}: a preset of {found}, not of {expected}",
                path.display(),
            ),
            Self::NewerVersion {
                path,
                found,
                supported,
            } => write!(
                f,
                "{}: a file of version {found}, newer than this Cleo reads ({supported})",
                path.display(),
            ),
            Self::Damaged { path, reason } => write!(f, "{}: damaged: {reason}", path.display()),
            Self::Format(error) => error.fmt(f),
            Self::NoNotes => f.write_str("the song has no notes to export"),
            Self::FifthVoice { track, bar, key } => write!(
                f,
                "{track}: the note {key} in bar {bar} would need a fifth voice",
            ),
            Self::BelowC0 { track, bar, key } => {
                write!(f, "{track}: the note {key} in bar {bar} is below C0")
            }
            Self::NoFreePattern { bar } => {
                write!(f, "no free Beatrice pattern for the 4 bars from bar {bar}")
            }
            Self::NoVoice { path, warnings } => {
                write!(f, "{}: no voice read: {warnings:?}", path.display())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Write { source, .. } | Self::Read { source, .. } => Some(source),
            Self::Format(error) => error.source(),
            Self::SendLoop
            | Self::NotASong { .. }
            | Self::NotAPreset { .. }
            | Self::OtherModule { .. }
            | Self::NewerVersion { .. }
            | Self::Damaged { .. }
            | Self::NoNotes
            | Self::FifthVoice { .. }
            | Self::BelowC0 { .. }
            | Self::NoFreePattern { .. }
            | Self::NoVoice { .. } => None,
        }
    }
}
