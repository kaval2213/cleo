//! Cleo's song, the truth the engine and the UI follow, and the rules that edit it.

pub mod clipboard;
mod model;
mod song;
pub mod undo;

pub use model::Model;

pub use song::{
    Beatrice, Colour, Info, LearnedControl, Loop, Master, Routing, Song, Step, Track, Transport,
};

use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The effect reaches the sending module through its own sends.
    SendLoop,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SendLoop => f.write_str("the send would close a loop"),
        }
    }
}

impl std::error::Error for Error {}
