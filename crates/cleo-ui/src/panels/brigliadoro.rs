//! Brigliadoro's panel: Pattern, Lines.

use super::{Panels, drum_machine};
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::Ui;

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    drum_machine(ui, model, strings, panels, uid);
    false
}
