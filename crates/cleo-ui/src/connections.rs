//! Connections: the driver outputs each strip plays to, the driver inputs each module takes,
//! and the driver inputs' gains with their meters.

use crate::keys;
use crate::strings::Strings;
use crate::widgets::{self, Axis, METER_RANGE, meter};
use cleo_engine::{NodeId, StripId};
use cleo_model::Model;
use cleo_module::{ParamDesc, Steps, Unit};
use egui::{ComboBox, Grid, PopupCloseBehavior, Role, Slider, Ui, WidgetInfo};
use std::fmt::Debug;
use std::hash::Hash;

/// The gain's text: −40 to +6 dB on the slider, below it silence.
const GAIN: ParamDesc = ParamDesc {
    id: "input-gain",
    name: keys::CONNECTIONS_GAIN,
    min: -40.0,
    max: 6.0,
    default: 0.0,
    steps: Steps::Continuous,
    unit: Some(Unit::Db),
    smoothing_ms: None,
    shown: None,
    automated: false,
};
/// Linear gain at the slider's ends past silence.
const LOWEST: f64 = 0.01;
const HIGHEST: f64 = 1.995_262_3;
const METER_LENGTH: f32 = 120.0;

/// The dialog's body: a row a strip, then a row a driver input. Every value is read from the
/// song each frame and written only when the user changes it.
pub(crate) fn show(ui: &mut Ui, strings: &Strings, model: &mut Model) {
    let setup = model.setup();
    let mut strips = vec![(StripId::Master, strings.get(keys::MASTER), false)];
    strips.extend(model.song().tracks.iter().map(|track| {
        let takes_inputs = track.module.module_type().inputs > 0;
        (StripId::Node(track.uid), track.name.clone(), takes_inputs)
    }));
    let headings = [
        keys::CONNECTIONS_OUTPUT_LEFT,
        keys::CONNECTIONS_OUTPUT_RIGHT,
        keys::CONNECTIONS_INPUT_LEFT,
        keys::CONNECTIONS_INPUT_RIGHT,
    ]
    .map(|key| strings.get(key));
    let grid = Grid::new("connections").num_columns(5).striped(true);
    grid.show(ui, |ui| {
        ui.label("");
        for heading in &headings {
            ui.strong(heading);
        }
        ui.end_row();
        for (strip, name, takes_inputs) in strips {
            ui.label(&name);
            let [left, right, input_left, input_right] = headings
                .each_ref()
                .map(|heading| format!("{name} · {heading}"));
            for (channel, name) in [left, right].iter().enumerate() {
                output(ui, strings, model, (strip, channel), name);
            }
            if let StripId::Node(uid) = strip {
                for (channel, name) in [input_left, input_right].iter().enumerate() {
                    ui.add_enabled_ui(takes_inputs, |ui| {
                        input(ui, strings, model, (uid, channel), name);
                    });
                }
            }
            ui.end_row();
        }
    });
    ui.add_space(8.0);
    if setup.driver_inputs > 0 {
        ui.strong(strings.get(keys::CONNECTIONS_GAIN));
    }
    Grid::new("input gains").num_columns(2).show(ui, |ui| {
        for driver in 0..setup.driver_inputs {
            let routing = &model.song().routing;
            let mut gain = f64::from(routing.input_gains.get(&driver).copied().unwrap_or(1.0));
            let args = [("channel", (driver + 1).into())];
            let slider = Slider::new(&mut gain, 0.0..=HIGHEST)
                .logarithmic(true)
                .smallest_positive(LOWEST)
                .text(strings.format(keys::CONNECTIONS_INPUT, &args))
                .custom_formatter(|gain, _| {
                    widgets::value_text(strings, &GAIN, 20.0 * gain.log10() as f32)
                })
                .custom_parser(|text| {
                    let db = widgets::parse_number(text, Some(Unit::Db))?;
                    Some(10f64.powf(db / 20.0))
                });
            if ui.add(slider).changed() {
                model.set_input_gain(driver, gain as f32);
            }
            let peak = model.remote().input_peak(driver);
            meter(ui, &[peak], METER_RANGE, Axis::Horizontal, METER_LENGTH);
            ui.end_row();
        }
    });
}

/// The driver inputs of one module's two channels: its panel's input selector.
pub(crate) fn module_inputs(ui: &mut Ui, strings: &Strings, model: &mut Model, uid: NodeId) {
    let track = model.song().track(uid).name.clone();
    Grid::new(("module inputs", uid))
        .num_columns(2)
        .show(ui, |ui| {
            let headings = [keys::CONNECTIONS_INPUT_LEFT, keys::CONNECTIONS_INPUT_RIGHT];
            for (channel, heading) in headings.iter().map(|key| strings.get(key)).enumerate() {
                ui.label(&heading);
                input(
                    ui,
                    strings,
                    model,
                    (uid, channel),
                    &format!("{track} · {heading}"),
                );
                ui.end_row();
            }
        });
}

/// The driver outputs a strip's channel plays to; a click plugs it there, or unplugs it.
fn output(ui: &mut Ui, strings: &Strings, model: &mut Model, source: (StripId, usize), name: &str) {
    let plugged: Vec<usize> = (model.song().routing.outputs.iter())
        .filter(|&(_, &plays)| plays == source)
        .map(|(&driver, _)| driver)
        .collect();
    let (count, id) = (model.setup().driver_outputs, ("output", source));
    if let Some(driver) = channels(ui, strings, id, name, count, &plugged) {
        model.set_output(driver, (!plugged.contains(&driver)).then_some(source));
    }
}

/// The driver inputs mixed into a module's input channel; a click adds or removes one. None
/// while the module takes no inputs.
fn input(
    ui: &mut Ui,
    strings: &Strings,
    model: &mut Model,
    (uid, channel): (NodeId, usize),
    name: &str,
) {
    let mut plugged = model.song().track(uid).inputs[channel].clone();
    let count = if ui.is_enabled() {
        model.setup().driver_inputs
    } else {
        0
    };
    let id = ("input", uid, channel);
    if let Some(driver) = channels(ui, strings, id, name, count, &plugged) {
        match plugged.iter().position(|&plug| plug == driver) {
            Some(i) => _ = plugged.remove(i),
            None => plugged.push(driver),
        }
        plugged.sort_unstable();
        model.set_inputs(uid, channel, plugged);
    }
}

/// A channel list named `name` for screen readers: the plugged driver channels checked, 1 the
/// first; the one clicked.
fn channels(
    ui: &mut Ui,
    strings: &Strings,
    id: impl Hash + Debug,
    name: &str,
    count: usize,
    plugged: &[usize],
) -> Option<usize> {
    let text = if plugged.is_empty() {
        strings.get(keys::CONNECTIONS_NONE)
    } else {
        let names: Vec<String> = plugged
            .iter()
            .map(|driver| (driver + 1).to_string())
            .collect();
        names.join(", ")
    };
    let mut clicked = None;
    ComboBox::from_id_salt(id)
        .selected_text(text)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            for driver in 0..count {
                let name = (driver + 1).to_string();
                if ui
                    .selectable_label(plugged.contains(&driver), name)
                    .clicked()
                {
                    clicked = Some(driver);
                }
            }
        })
        .response
        .widget_info(|| WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), name));
    clicked
}
