//! A selector: egui's combo box showing the value label, its list every step's; a patch-panel
//! input's selector marks its normal and shows a patched input in the accent colour.

use super::{Param, Rules, at_step, count, salt, step_of, value_text};
use crate::keys;
use crate::strings::Strings;
use crate::theme;
use cleo_model::Model;
use cleo_module::{ParamDesc, Steps};
use egui::{ComboBox, Popup, Response, RichText, Ui};

pub fn selector(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) -> Response {
    combo(ui, model, strings, param, None)
}

/// A patch-panel input: position 0 is its normal, any other a patched source; its list leaves out
/// the `hidden` steps and a second "none".
pub fn patch(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    hidden: &[usize],
) -> Response {
    combo(ui, model, strings, param, Some(hidden))
}

fn combo(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    param: Param<'_>,
    hidden: Option<&[usize]>,
) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let desc = rules.desc;
    let positions = count(desc).expect("a selector's parameter has steps");
    let patch = hidden.is_some();
    let text = |step: usize| {
        if patch {
            patch_item(strings, desc, step)
        } else {
            value_text(strings, desc, at_step(desc, step as f32, positions))
        }
    };
    let selected = step_of(desc, rules.value, positions);
    let mut shown_text = RichText::new(text(selected));
    if patch && (selected != 0) {
        shown_text = shown_text.color(theme::palette(ui).accent);
    }
    // The same salt as the rules' id, so both are the combo box's button.
    let shown = ComboBox::from_id_salt(salt(param))
        .selected_text(shown_text)
        .show_ui(ui, |ui| {
            (0..positions)
                .filter(|&step| hidden.is_none_or(|hidden| listed(desc, hidden, step)))
                .filter(|&step| ui.selectable_label(step == selected, text(step)).clicked())
                .last()
        });
    if rules.learning && shown.response.clicked() {
        // The learn popup opens instead of the list.
        Popup::close_all(ui.ctx());
    } else if let Some(Some(step)) = shown.inner {
        rules.edit(model, at_step(desc, step as f32, positions));
    }
    rules.operate(ui, model, &shown.response, None);
    rules.finish(ui, model, shown.response)
}

/// Whether a patch-panel input lists the step: not a hidden one, nor "none" past an unnormalled
/// input's first.
pub(crate) fn listed(desc: &ParamDesc, hidden: &[usize], step: usize) -> bool {
    let Steps::Labels(labels) = desc.steps else {
        panic!("a patch input's parameter has labels");
    };
    let second_none =
        (step > 0) && (labels[0] == keys::PATCH_NONE) && (labels[step] == keys::PATCH_NONE);
    (!hidden.contains(&step)) && (!second_none)
}

/// A patch-panel input's item: its label, the normal's marked "(normal)" unless it is "none".
pub(crate) fn patch_item(strings: &Strings, desc: &ParamDesc, step: usize) -> String {
    let Steps::Labels(labels) = desc.steps else {
        panic!("a patch input's parameter has labels");
    };
    let label = strings.get(labels[step]);
    if (step == 0) && (labels[0] != keys::PATCH_NONE) {
        strings.format(keys::PATCH_NORMAL, &[("label", label.into())])
    } else {
        label
    }
}
