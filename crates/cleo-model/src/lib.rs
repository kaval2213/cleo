//! Cleo's song, the truth the engine and the UI follow, and the rules that edit it.

pub mod clipboard;
mod model;
mod song;
pub mod undo;
mod writing;

pub use model::Model;
pub use writing::write_file;

pub use song::{
    Beatrice, Colour, Info, LearnedControl, Loop, Master, Routing, Song, Step, Track, Transport,
};

use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum Error {
    /// The effect reaches the sending module through its own sends.
    SendLoop,
    /// The file as it was is kept.
    Write { path: PathBuf, source: io::Error },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SendLoop => f.write_str("the send would close a loop"),
            Self::Write { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Write { source, .. } => Some(source),
            Self::SendLoop => None,
        }
    }
}
