//! Memoria's panel: Record, then Takes.

use super::{Panels, group, indicator, param};
use crate::editors::overviews::Overviews;
use crate::editors::take_view;
use crate::strings::Strings;
use crate::widgets::{self, Lit};
use crate::{connections, keys};
use cleo_engine::NodeId;
use cleo_model::Model;
use egui::{Popup, PopupCloseBehavior, Ui};

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    overviews: &Overviews,
    uid: NodeId,
) -> bool {
    let title = strings.get(keys::GROUP_RECORD);
    group(ui, &title, |ui| {
        let lit = match indicator(model, uid, "recording") {
            1.0 => Lit::Blinking,
            2.0 => Lit::On,
            _ => Lit::Off,
        };
        let rec = param(model, uid, "rec", &title);
        widgets::switch_lit(ui, model, strings, rec, Some(lit));
        for id in ["thru", "mode"] {
            widgets::switch(ui, model, strings, param(model, uid, id, &title));
        }
        let input = ui.button(strings.get(keys::MEMORIA_INPUT));
        Popup::from_toggle_button_response(&input)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| connections::module_inputs(ui, strings, model, uid));
    });
    group(ui, &strings.get(keys::GROUP_TAKES), |ui| {
        let view = panels.take_views.entry(uid).or_default();
        take_view::show(ui, strings, view, model, overviews, uid);
    });
    false
}
