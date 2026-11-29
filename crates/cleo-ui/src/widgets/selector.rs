//! A selector: egui's combo box showing the value label, its list every step's.

use super::{Param, Rules, at_step, count, salt, step_of, value_text};
use crate::strings::Strings;
use cleo_model::Model;
use egui::{ComboBox, Popup, Response, Ui};

pub fn selector(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) -> Response {
    let mut rules = Rules::new(ui, model, strings, param);
    let desc = rules.desc;
    let positions = count(desc).expect("a selector's parameter has steps");
    let text = |step: usize| value_text(strings, desc, at_step(desc, step as f32, positions));
    let selected = step_of(desc, rules.value, positions);
    // The same salt as the rules' id, so both are the combo box's button.
    let shown = ComboBox::from_id_salt(salt(param))
        .selected_text(text(selected))
        .show_ui(ui, |ui| {
            (0..positions)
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
