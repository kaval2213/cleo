use crate::Beatrice;
use crate::clipboard::Bars;
use cleo_engine::{BARS, NodeId, Sequence};
use cleo_modules::{LineState, MemoriaEntry, Pattern};
use std::collections::BTreeMap;

/// The catalogue keys of the model's own steps.
pub const CLEAR_PATTERN: &str = "undo-clear-pattern";
pub const RESET_PATTERN: &str = "undo-reset-pattern";
pub const CLEAR_ALL_PATTERNS: &str = "undo-clear-all-patterns";
pub const CUT: &str = "undo-cut";
pub const PASTE: &str = "undo-paste";
pub const DELETE_BARS: &str = "undo-delete-bars";
/// Memoria's take view's Delete.
pub const DELETE_STEPS: &str = "undo-delete-steps";
/// Samples dropped on Memoria's take view, named with their `$count`.
pub const DROP_SAMPLES: &str = "undo-drop-samples";
pub const IMPORT_KEY: &str = "undo-import-key";
pub const IMPORT_ROMANTEXT: &str = "undo-import-romantext";
/// Named with its `$key`.
pub const USE_KEY: &str = "undo-use-key";
pub const STATIC: &str = "undo-static";
pub const PLACE_PROGRESSION: &str = "undo-place-progression";
/// The piano roll's, named with their `$count` of notes.
pub const DRAW_NOTES: &str = "undo-draw-notes";
pub const MOVE_NOTES: &str = "undo-move-notes";
pub const RESIZE_NOTES: &str = "undo-resize-notes";
pub const VELOCITY_NOTES: &str = "undo-velocity-notes";
pub const DELETE_NOTES: &str = "undo-delete-notes";
/// The drum grid's, named with its `$line`.
pub const DRAW_HITS: &str = "undo-draw-hits";
pub const LINE_STATES: &str = "undo-line-states";
/// Ruscello's grid's.
pub const MOVE_CELL: &str = "undo-move-cell";
pub const COPY_CELL: &str = "undo-copy-cell";
pub const CELL_LENGTH: &str = "undo-cell-length";
pub const CELL_VOLUME: &str = "undo-cell-volume";
pub const REMOVE_CELL: &str = "undo-remove-cell";
/// Samples dropped on Ruscello's grid, named with their `$count`.
pub const ADD_SAMPLES: &str = "undo-add-samples";
/// A sample loaded on Fortuna's deck.
pub const LOAD_LEFT_DECK: &str = "undo-load-left-deck";
pub const LOAD_RIGHT_DECK: &str = "undo-load-right-deck";
/// Atlante's whole-voice actions: a preset's load named with its `$preset`, the copy with its
/// `$from` and `$to` operators.
pub const ATLANTE_LOAD: &str = "undo-atlante-load";
pub const ATLANTE_VOICE_INIT: &str = "undo-atlante-voice-init";
pub const ATLANTE_COPY_ENVELOPE: &str = "undo-atlante-copy-envelope";

/// An undo step's name: its catalogue key, the pattern the key's `$pattern` names, the
/// items its `$count` counts, the drum line its `$line` names (a catalogue key), the key its
/// `$key` names, the preset its `$preset` names and the operators its `$from` and `$to` name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepName {
    pub key: &'static str,
    pub pattern: Option<u8>,
    pub count: Option<usize>,
    pub line: Option<&'static str>,
    pub chord: Option<crate::Step>,
    pub preset: Option<String>,
    pub operators: Option<(usize, usize)>,
}

/// A change of the song that undo can apply; applying one gives its inverse.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Patterns written by index into a pattern module.
    Patterns {
        uid: NodeId,
        patterns: Vec<(u8, Pattern)>,
    },
    /// Beatrice's patterns and score whole.
    Beatrice(Box<Beatrice>),
    /// Beatrice whole and the song's bar lengths.
    Harmony {
        beatrice: Box<Beatrice>,
        bar_lengths: Box<[u8; BARS]>,
    },
    /// Bars of the track view's rows, written where they were taken.
    Bars(Box<Bars>),
    /// A drum machine's line states whole.
    Lines { uid: NodeId, states: Vec<LineState> },
    /// A track's sequences whole.
    Sequences {
        uid: NodeId,
        sequences: Vec<Sequence>,
    },
    /// Memoria's entries from the song sixteenth `start`, and the steps of each take they
    /// name.
    Steps {
        uid: NodeId,
        start: u32,
        entries: Vec<Option<MemoriaEntry>>,
        takes: BTreeMap<u32, u32>,
    },
    /// Fortuna's deck's song sample, or none.
    Deck {
        uid: NodeId,
        deck: usize,
        sample: Option<u32>,
    },
    /// A module's values written by index with its preset load (`ModuleState::preset_load`).
    Load {
        uid: NodeId,
        values: Vec<(usize, f32)>,
    },
    /// Edits applied in order.
    Several(Vec<Edit>),
}

/// One finished gesture: its catalogue key and the edit that takes it back or forth.
pub(crate) struct Step {
    /// Never reused, so the saved place is told apart from a step made after undoing it.
    pub(crate) id: u64,
    pub(crate) name: StepName,
    pub(crate) edit: Edit,
}

/// Newest last in both lists.
#[derive(Default)]
pub(crate) struct History {
    pub(crate) undo: Vec<Step>,
    pub(crate) redo: Vec<Step>,
    next_id: u64,
}

impl History {
    /// A new step: the redo list goes.
    pub(crate) fn push(&mut self, name: StepName, undo: Edit) {
        self.undo.push(Step {
            id: self.next_id,
            name,
            edit: undo,
        });
        self.next_id += 1;
        self.redo.clear();
    }

    /// The newest done step's id, `None` before the first.
    pub(crate) fn place(&self) -> Option<u64> {
        self.undo.last().map(|step| step.id)
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub(crate) fn undo_name(&self) -> Option<&StepName> {
        self.undo.last().map(|step| &step.name)
    }

    pub(crate) fn redo_name(&self) -> Option<&StepName> {
        self.redo.last().map(|step| &step.name)
    }
}
