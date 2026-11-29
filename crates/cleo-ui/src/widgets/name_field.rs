//! The name field: the track's name, edited in place.

use crate::keys;
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::text::CCursorRange;
use egui::{Key, Label, Response, Sense, TextEdit, Ui};

/// The track's name as wide as the room; a double click, or Enter while it has focus, edits it
/// in place. Enter or a click elsewhere confirms, Escape cancels, and a blank name keeps the
/// previous one.
pub fn name_field(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) -> Response {
    let id = ui.make_persistent_id(("name field", uid));
    let Some(mut text) = ui.data(|data| data.get_temp::<String>(id)) else {
        let name = &model.song().track(uid).name;
        let label = ui.add(Label::new(name).sense(Sense::click()).truncate());
        if (label.double_clicked())
            || (label.has_focus() && ui.input(|input| input.key_pressed(Key::Enter)))
        {
            ui.data_mut(|data| data.insert_temp(id, name.clone()));
            ui.ctx().request_repaint();
        }
        return label;
    };
    let edit_id = id.with("edit");
    let field = TextEdit::singleline(&mut text)
        .id(edit_id)
        .desired_width(ui.available_width());
    let field = ui.add(field);
    let label = strings.get(keys::NAME_FIELD);
    (ui.ctx()).accesskit_node_builder(field.id, |node| node.set_label(label.as_str()));
    if field.lost_focus() {
        let name = text.trim();
        let cancelled = ui.input(|input| input.key_pressed(Key::Escape));
        if (!cancelled) && (!name.is_empty()) && (name != model.song().track(uid).name) {
            model.rename(uid, name);
        }
        ui.data_mut(|data| data.remove::<String>(id));
    } else {
        if !field.has_focus() {
            field.request_focus();
            let mut state = TextEdit::load_state(ui.ctx(), edit_id).unwrap_or_default();
            (state.cursor).set_char_range(Some(CCursorRange::select_all_str(&text)));
            state.store(ui.ctx(), edit_id);
        }
        ui.data_mut(|data| data.insert_temp(id, text));
    }
    field
}
