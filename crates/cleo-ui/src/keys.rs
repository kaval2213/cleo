//! The string catalogues' keys of the UI's own strings.

use cleo_model::undo;

macro_rules! keys {
    ($($name:ident = $key:literal,)*) => {
        $(pub const $name: &str = $key;)*

        /// Every key above.
        pub const ALL: &[&str] = &[$($name,)*];
    };
}

keys! {
    BROWSER = "panel-browser",
    RACK = "panel-rack",
    TRACKS = "panel-tracks",
    MIXER = "tab-mixer",
    PIANO_ROLL = "tab-piano-roll",
}

/// The names of the model's undo steps.
pub const UNDO: &[&str] = &[
    undo::CLEAR_PATTERN,
    undo::RESET_PATTERN,
    undo::CLEAR_ALL_PATTERNS,
    undo::CUT,
    undo::PASTE,
    undo::IMPORT_KEY,
    undo::IMPORT_ROMANTEXT,
];
