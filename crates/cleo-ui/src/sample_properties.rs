//! Sample properties: a song sample's name and settings, each the file's until set.

use crate::dialogs::{self, Buttons};
use crate::keys;
use crate::strings::Strings;
use crate::widgets;
use cleo_model::{Model, Settings};
use cleo_module::Depth;
use egui::{Button, ComboBox, Context, Grid, Id, Ui};

/// What a frame of the dialog asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Listen,
    Stop,
    Close,
}

/// The dialog over the song's sample `id`, each change applied at once; `listening` while its
/// Listen plays.
pub(crate) fn show(
    ctx: &Context,
    strings: &Strings,
    model: &mut Model,
    id: u32,
    listening: bool,
) -> Option<Asked> {
    let sample = &model.song().samples[&id];
    let (mut name, mut own, file) = (sample.name.clone(), sample.settings, sample.file_settings);
    let data = &sample.data;
    let mut asked = None;
    let dialog = Id::unique("sample properties");
    let closed = dialogs::modal(ctx, strings, dialog, false, &Buttons::ok(strings), |ui| {
        ui.heading(strings.get(keys::SAMPLE_PROPERTIES_TITLE));
        let label = strings.get(keys::SAMPLE_NAME);
        let named = |text: &str| Some(text.trim().to_owned()).filter(|name| !name.is_empty());
        if let Some(typed) = dialogs::typed_field(ui, &label, name.clone(), 160.0, named) {
            name = typed;
        }
        Grid::new("sample settings").num_columns(2).show(ui, |ui| {
            let number = |ui: &mut Ui, key, value: &mut Option<f32>, file: Option<f32>| {
                let shown = value.or(file).map_or_default(number_text);
                let parse = |text: &str| widgets::parse_number(text, None);
                if let Some(typed) = dialogs::typed_field(ui, &strings.get(key), shown, 80.0, parse)
                {
                    *value = Some(typed as f32);
                }
                reset(ui, strings, value);
                ui.end_row();
            };
            number(ui, keys::SAMPLE_TEMPO, &mut own.tempo_bpm, file.tempo_bpm);
            number(ui, keys::SAMPLE_STEPS, &mut own.steps, file.steps);
            number(
                ui,
                keys::SAMPLE_FINE_TUNE,
                &mut own.fine_tune_cents,
                file.fine_tune_cents,
            );
            number(ui, keys::SAMPLE_GAIN, &mut own.gain_db, file.gain_db);
            let switch = |ui: &mut Ui, key, off: &mut Option<bool>, file: Option<bool>| {
                let mut on = !off.or(file).unwrap_or(false);
                if ui.checkbox(&mut on, strings.get(key)).changed() {
                    *off = Some(!on);
                }
                reset(ui, strings, off);
                ui.end_row();
            };
            switch(
                ui,
                keys::SAMPLE_STRETCH,
                &mut own.stretch_off,
                file.stretch_off,
            );
            switch(
                ui,
                keys::SAMPLE_PITCH_SHIFT,
                &mut own.pitch_shift_off,
                file.pitch_shift_off,
            );
            let shifting = !own
                .pitch_shift_off
                .or(file.pitch_shift_off)
                .unwrap_or(false);
            ui.add_enabled_ui(shifting, |ui| key(ui, strings, &mut own, file));
            reset(ui, strings, &mut own.key);
            ui.end_row();
        });
        ui.separator();
        Grid::new("sample data").num_columns(2).show(ui, |ui| {
            let fs = format!("{}", data.fs());
            let depth = match data.depth() {
                Depth::Int(bits) => strings.format(keys::SAMPLE_BITS, &[("bits", bits.into())]),
                Depth::Float => strings.get(keys::SAMPLE_FLOAT),
            };
            let seconds = format!("{:.3}", data.frames() as f64 / data.fs());
            let rows = [
                (
                    keys::SAMPLE_RATE,
                    strings.format(keys::SAMPLE_HZ, &[("hz", fs.into())]),
                ),
                (keys::SAMPLE_DEPTH, depth),
                (keys::SAMPLE_CHANNELS, data.channel_count().to_string()),
                (
                    keys::SAMPLE_DURATION,
                    strings.format(keys::SAMPLE_SECONDS, &[("seconds", seconds.into())]),
                ),
            ];
            for (label, value) in rows {
                ui.label(strings.get(label));
                ui.label(value);
                ui.end_row();
            }
        });
        let (key, chosen) = if listening {
            (keys::BROWSER_STOP, Asked::Stop)
        } else {
            (keys::BROWSER_LISTEN, Asked::Listen)
        };
        if ui.button(strings.get(key)).clicked() {
            asked = Some(chosen);
        }
    });
    let sample = &model.song().samples[&id];
    if (name != sample.name) || (own != sample.settings) {
        model.set_sample(id, &name, own);
    }
    closed.map(|()| Asked::Close).or(asked)
}

/// The key, None only while the file has none either: the song cannot keep a "no key" over the
/// file's.
fn key(ui: &mut Ui, strings: &Strings, own: &mut Settings, file: Settings) {
    let label = strings.get(keys::SAMPLE_KEY);
    let name = |key: Option<u8>| {
        key.map_or_else(
            || strings.get(keys::SAMPLE_KEY_NONE),
            |key| dialogs::pitch_name(key).to_owned(),
        )
    };
    let shown = own.key.or(file.key);
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ComboBox::from_id_salt("sample key")
            .selected_text(name(shown))
            .show_ui(ui, |ui| {
                if file.key.is_none() {
                    ui.selectable_value(&mut own.key, None, name(None));
                }
                for key in 0..12 {
                    if ui
                        .selectable_label(shown == Some(key), name(Some(key)))
                        .clicked()
                    {
                        own.key = Some(key);
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
}

/// Reset to the file's value, enabled while the song sets its own.
fn reset<T>(ui: &mut Ui, strings: &Strings, value: &mut Option<T>) {
    let button = Button::new(strings.get(keys::SAMPLE_RESET));
    let response = ui.add_enabled(value.is_some(), button);
    if response.clicked() {
        *value = None;
    }
    response.on_hover_text(strings.get(keys::SAMPLE_RESET_TOOLTIP));
}

/// At most two decimals, none when whole.
fn number_text(value: f32) -> String {
    format!("{}", (value * 100.0).round() / 100.0)
}
