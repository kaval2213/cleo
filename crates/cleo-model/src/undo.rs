use cleo_engine::NodeId;
use cleo_modules::Pattern;

/// The catalogue keys of the model's own steps.
pub const CLEAR_PATTERN: &str = "undo-clear-pattern";
pub const RESET_PATTERN: &str = "undo-reset-pattern";
pub const CLEAR_ALL_PATTERNS: &str = "undo-clear-all-patterns";

/// A change of the song that undo can apply; applying one gives its inverse.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Patterns written by index into a pattern module.
    Patterns {
        uid: NodeId,
        patterns: Vec<(u8, Pattern)>,
    },
}

/// One finished gesture: its catalogue key and the edit that takes it back or forth.
pub(crate) struct Step {
    pub(crate) name: &'static str,
    pub(crate) edit: Edit,
}

/// Newest last in both lists.
#[derive(Default)]
pub(crate) struct History {
    pub(crate) undo: Vec<Step>,
    pub(crate) redo: Vec<Step>,
}

impl History {
    /// A new step: the redo list goes.
    pub(crate) fn push(&mut self, name: &'static str, undo: Edit) {
        self.undo.push(Step { name, edit: undo });
        self.redo.clear();
    }

    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub(crate) fn undo_name(&self) -> Option<&'static str> {
        self.undo.last().map(|step| step.name)
    }

    pub(crate) fn redo_name(&self) -> Option<&'static str> {
        self.redo.last().map(|step| step.name)
    }
}
