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
    CLOSE = "dialog-close",
    OK = "dialog-ok",
    CANCEL = "dialog-cancel",
    INFORMATION = "kind-information",
    QUESTION = "kind-question",
    WARNING = "kind-warning",
    ERROR = "kind-error",
    UNTITLED = "song-untitled",
    SAVE_FIRST = "save-first",
    SAVE = "save-first-save",
    DONT_SAVE = "save-first-dont-save",
    UNKNOWN_MODULES = "unknown-modules",
    OPEN_WITHOUT = "unknown-modules-open",
    FILES_SONG = "files-song",
    FILES_AUDIO = "files-audio",
    FILES_ALL = "files-all",
    FILES_PATH = "files-path",
    FILES_OPEN = "files-open",
    FILES_SAVE = "files-save",
    ERROR_SEND_LOOP = "error-send-loop",
    ERROR_WRITE = "error-write",
    ERROR_READ = "error-read",
    ERROR_NOT_A_SONG = "error-not-a-song",
    ERROR_NOT_A_PRESET = "error-not-a-preset",
    ERROR_OTHER_MODULE = "error-other-module",
    ERROR_NEWER_VERSION = "error-newer-version",
    ERROR_DAMAGED_SONG = "error-damaged-song",
    ERROR_NO_NOTES = "error-no-notes",
    ERROR_FIFTH_VOICE = "error-fifth-voice",
    ERROR_BELOW_C0 = "error-below-c0",
    ERROR_NO_FREE_PATTERN = "error-no-free-pattern",
    ERROR_FILE = "error-file",
    ERROR_UNKNOWN_FORMAT = "error-unknown-format",
    ERROR_DAMAGED_FILE = "error-damaged-file",
    ERROR_UNSUPPORTED = "error-unsupported",
    ERROR_NO_MP3_ENCODER = "error-no-mp3-encoder",
    ERROR_MP3_ENCODER = "error-mp3-encoder",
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
