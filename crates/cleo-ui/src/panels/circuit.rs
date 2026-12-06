//! The circuit synthesizers' panel rules: a pot is a knob, a slider on the machine a vertical
//! slider, a switch of up to five positions a row of segments and of more a selector, an on and
//! off button a switch with its LED, a momentary button on only while pressed, the bender a
//! lever back at its centre on release; the tunings the machine does not store are small knobs
//! in the module's header.

use super::{column, group, knob, named, param, slider};
use crate::strings::Strings;
use crate::widgets::{self, Param, Size, count};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_module::Steps;
use egui::{Ui, vec2};

/// A slider's length on the panel.
const SLIDER_LENGTH: f32 = 64.0;
/// The most positions a switch of segments shows; more make a selector.
const SEGMENTS: usize = 5;

/// How a control of the machine's panel is drawn.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Knob,
    Slider,
    /// A switch of segments, a selector or an on and off button, by its steps.
    Switch,
    Momentary,
    Bend,
}

/// A group titled `title` holding the module's parameters of these ids, each drawn by its kind.
pub(super) fn controls(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    title: &str,
    controls: &[(&str, Kind)],
) {
    group(ui, title, |ui| {
        for &(id, kind) in controls {
            control(ui, model, strings, param(model, uid, id, title), kind);
        }
    });
}

fn control(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>, kind: Kind) {
    match kind {
        Kind::Knob => knob(ui, model, strings, param),
        Kind::Slider => slider(ui, model, strings, param, SLIDER_LENGTH),
        Kind::Switch => {
            let desc = widgets::desc_of(model.song(), param.strip, param.control);
            let positions = count(desc).expect("a switch's parameter has steps");
            ui.vertical(|ui| match desc.steps {
                Steps::Labels(_) if positions > SEGMENTS => {
                    named(ui, model, strings, param, widgets::selector);
                }
                Steps::Labels(_) => named(ui, model, strings, param, widgets::switch),
                _ => {
                    widgets::switch(ui, model, strings, param);
                }
            });
        }
        Kind::Momentary => {
            widgets::momentary(ui, model, strings, param);
        }
        Kind::Bend => column(ui, model, strings, param, |ui, model| {
            let size = vec2(widgets::SLIDER_WIDTH, SLIDER_LENGTH);
            widgets::bend(ui, model, strings, param, size);
        }),
    }
}

/// The module's controls a preset leaves out, each a 24-point knob after its name, in the
/// header's right-to-left row.
pub(crate) fn module_controls(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let module = &model.song().track(uid).module;
    let params = module.module_type().params;
    for &id in module.module_controls() {
        let index = (params.iter().position(|desc| desc.id == id))
            .unwrap_or_else(|| panic!("a module control {id}"));
        widgets::knob(
            ui,
            model,
            strings,
            Param::module(uid, index, None),
            Size::Small,
        );
        ui.label(strings.get(params[index].name));
    }
}
