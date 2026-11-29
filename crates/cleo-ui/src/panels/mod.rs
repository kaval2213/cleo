//! Each module type's panel, the rack's body below its header.

use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::Ui;

/// The module's panel by its type's id; a type without one draws nothing.
pub(crate) fn panel(_ui: &mut Ui, _model: &mut Model, _strings: &Strings, _uid: NodeId) {
    // shortcut: no module type has a panel yet; the first one adds the match on the type's id.
}
