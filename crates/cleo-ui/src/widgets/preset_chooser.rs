//! The preset chooser: a button naming the selected preset, its menu the module's factory
//! presets by group, the song's user presets and what can be done with them.

use crate::dialogs::{self, Buttons};
use crate::file_dialog::Mode;
use crate::keys;
use crate::strings::Strings;
use cleo_engine::NodeId;
use cleo_model::{Model, PresetId};
use egui::{Response, TextEdit, Ui};

enum Item {
    Select(PresetId),
    SaveAs,
    Rename(usize),
    Delete(usize),
    File(Mode),
}

/// The name dialog's state: the user preset renamed, `None` for a new one, and the typed name.
#[derive(Clone)]
struct Naming {
    rename: Option<usize>,
    text: String,
}

/// The button and its menu; Save preset file and Load preset file answer the file dialog's
/// mode, which the window opens for the track.
pub fn preset_chooser(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
) -> (Response, Option<Mode>) {
    let id = ui.make_persistent_id(("preset chooser", uid));
    let track = model.song().track(uid);
    let factory = track.module.module_type().presets;
    let user = match track.preset {
        Some(PresetId::User(index)) => Some(index),
        Some(PresetId::Factory(_)) | None => None,
    };
    let name = (track.preset).map_or_else(
        || strings.get(keys::PRESET_NONE),
        |preset| track.preset_of(preset).name,
    );
    let mut chosen = None;
    let menu = ui.menu_button(name, |ui| {
        let factory_items: Vec<_> = (factory.iter().enumerate())
            .map(|(index, preset)| (Some(preset.group), preset.name, PresetId::Factory(index)))
            .collect();
        presets(ui, &factory_items, &mut chosen);
        if !factory.is_empty() {
            ui.separator();
        }
        let user_items: Vec<_> = (track.presets.iter().enumerate())
            .map(|(index, preset)| {
                let id = PresetId::User(index);
                (preset.group.as_deref(), preset.name.as_str(), id)
            })
            .collect();
        presets(ui, &user_items, &mut chosen);
        if !track.presets.is_empty() {
            ui.separator();
        }
        let mut item = |ui: &mut Ui, key, enabled, item| {
            if ui
                .add_enabled(enabled, egui::Button::new(strings.get(key)))
                .clicked()
            {
                chosen = Some(item);
            }
        };
        item(ui, keys::PRESET_SAVE_AS, true, Item::SaveAs);
        if let Some(index) = user {
            item(ui, keys::PRESET_RENAME, true, Item::Rename(index));
            item(ui, keys::PRESET_DELETE, true, Item::Delete(index));
        }
        ui.separator();
        let selected = track.preset.is_some();
        item(ui, keys::PRESET_SAVE_FILE, selected, Item::File(Mode::Save));
        item(ui, keys::PRESET_LOAD_FILE, true, Item::File(Mode::Open));
    });
    let mut file = None;
    let naming = match chosen {
        Some(Item::Select(preset)) => {
            model.select_preset(uid, preset);
            None
        }
        Some(Item::SaveAs) => Some(Naming {
            rename: None,
            text: String::new(),
        }),
        Some(Item::Rename(index)) => Some(Naming {
            rename: Some(index),
            text: model.song().track(uid).presets[index].name.clone(),
        }),
        Some(Item::Delete(index)) => {
            model.delete_preset(uid, index);
            None
        }
        Some(Item::File(mode)) => {
            file = Some(mode);
            None
        }
        None => ui.data(|data| data.get_temp(id)),
    };
    if let Some(naming) = naming {
        ask_name(ui, model, strings, uid, id, naming);
    }
    (menu.response, file)
}

/// The presets in their order, each run of neighbours with a group in a submenu named by it.
fn presets(ui: &mut Ui, items: &[(Option<&str>, &str, PresetId)], chosen: &mut Option<Item>) {
    for run in items.chunk_by(|a, b| a.0 == b.0) {
        let mut buttons = |ui: &mut Ui| {
            for &(_, name, id) in run {
                if ui.button(name).clicked() {
                    *chosen = Some(Item::Select(id));
                }
            }
        };
        match run[0].0 {
            Some(group) => {
                ui.menu_button(group, buttons);
            }
            None => buttons(ui),
        }
    }
}

/// The name dialog over a new or renamed user preset, kept in egui's data while it shows; a
/// blank name's OK keeps it.
fn ask_name(
    ui: &Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    id: egui::Id,
    mut naming: Naming,
) {
    let answer = name_dialog(ui, strings, id, &mut naming.text);
    let name = naming.text.trim();
    let done = match answer {
        Some(true) if name.is_empty() => false,
        Some(true) => {
            match naming.rename {
                None => model.save_user_preset(uid, name),
                Some(index) => model.rename_preset(uid, index, name),
            }
            true
        }
        Some(false) => true,
        None => false,
    };
    if done {
        ui.data_mut(|data| data.remove::<Naming>(id));
    } else {
        ui.data_mut(|data| data.insert_temp(id, naming));
    }
}

/// The preset's name asked: true for OK, false for Cancel, `None` while it shows.
fn name_dialog(ui: &Ui, strings: &Strings, id: egui::Id, text: &mut String) -> Option<bool> {
    let buttons = Buttons {
        affirmative: (strings.get(keys::OK), true),
        others: vec![(strings.get(keys::CANCEL), false)],
        cancel: false,
    };
    dialogs::modal(ui.ctx(), strings, id.with("name"), false, &buttons, |ui| {
        let label = ui.label(strings.get(keys::PRESET_NAME));
        let field = TextEdit::singleline(text).desired_width(f32::INFINITY);
        let field = ui.add(field).labelled_by(label.id);
        if ui.memory(|memory| memory.focused().is_none()) {
            field.request_focus();
        }
    })
}
