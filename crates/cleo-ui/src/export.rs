//! Export audio and Export stems: the range in bars, the format, depth and rate, the stems'
//! tracks.

use crate::dialogs::{self, Buttons, bar_name};
use crate::keys;
use crate::strings::Strings;
use crate::tool_bar::parse_position;
use cleo_engine::{RENDER_RATES, StripId};
use cleo_model::{AudioFormat, Model};
use egui::{ComboBox, Context, Id, Ui};
use std::path::PathBuf;

/// The dialog's choices while it shows, and until the file dialog answers.
pub(crate) struct ExportDialog {
    /// The stems' tracks, `None` for the song's file.
    stems: Option<Vec<StripId>>,
    /// Whole bars, the end not included, as the loop's.
    pub(crate) start: u16,
    pub(crate) end: u16,
    format: Format,
    depth: u8,
    pub(crate) fs: u32,
    /// The encoder found when the dialog opened; MP3 is offered only with one.
    mp3: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Wav,
    Aiff,
    Mp3,
}

impl ExportDialog {
    /// Over the loop's bars at the device's rate.
    pub(crate) fn new(model: &Model, stems: Option<Vec<StripId>>, mp3: Option<PathBuf>) -> Self {
        let looping = model.song().transport.looping;
        Self {
            stems,
            start: looping.start,
            end: looping.end,
            format: Format::Wav,
            depth: 16,
            fs: device_rate(model),
            mp3,
        }
    }

    /// The song file's format.
    pub(crate) fn format(&self) -> AudioFormat {
        match self.format {
            Format::Wav => AudioFormat::Wav(self.depth),
            Format::Aiff => AudioFormat::Aiff(self.depth),
            Format::Mp3 => AudioFormat::Mp3 {
                encoder: self.mp3.clone().expect("MP3 is offered with an encoder"),
            },
        }
    }

    /// The checked stems in the song's order, the master last, each with its sample's name;
    /// `None` for the song's file.
    pub(crate) fn stems(&self, model: &Model, strings: &Strings) -> Option<Vec<(StripId, String)>> {
        let checked = self.stems.as_ref()?;
        let strips = strips(model, strings);
        Some(
            strips
                .filter(|(strip, _)| checked.contains(strip))
                .collect(),
        )
    }

    /// True on Export, false when closed; Export with no stem checked does nothing.
    pub(crate) fn show(&mut self, ctx: &Context, strings: &Strings, model: &Model) -> Option<bool> {
        let title = match self.stems {
            None => keys::EXPORT_AUDIO_TITLE,
            Some(_) => keys::EXPORT_STEMS_TITLE,
        };
        let buttons = Buttons {
            affirmative: (strings.get(keys::EXPORT), true),
            others: vec![(strings.get(keys::CANCEL), false)],
            cancel: false,
        };
        let id = Id::unique("export");
        let answer = dialogs::modal(ctx, strings, id, false, &buttons, |ui| {
            ui.heading(strings.get(title));
            self.range(ui, strings, model);
            if self.stems.is_none() {
                self.file_format(ui, strings);
            }
            let device = device_rate(model);
            let rates =
                std::iter::once(device).chain(RENDER_RATES.into_iter().filter(|&fs| fs != device));
            let rates: Vec<(u32, String)> = (rates.enumerate())
                .map(|(at, fs)| {
                    let key = if at == 0 {
                        keys::EXPORT_RATE_DEVICE
                    } else {
                        keys::EXPORT_HZ
                    };
                    (fs, strings.format(key, &[("rate", fs.into())]))
                })
                .collect();
            choice(
                ui,
                &strings.get(keys::EXPORT_RATE),
                &mut self.fs,
                &rates,
                true,
            );
            if let Some(checked) = &mut self.stems {
                ui.label(strings.get(keys::EXPORT_TRACKS));
                for (strip, name) in strips(model, strings) {
                    let mut on = checked.contains(&strip);
                    if ui.checkbox(&mut on, name).changed() {
                        if on {
                            checked.push(strip);
                        } else {
                            checked.retain(|&other| other != strip);
                        }
                    }
                }
            }
        });
        let nothing_checked = self.stems.as_ref().is_some_and(Vec::is_empty);
        answer.filter(|&export| !(export && nothing_checked))
    }

    /// Start and End as bars or times; the start stays before the end.
    fn range(&mut self, ui: &mut Ui, strings: &Strings, model: &Model) {
        let timeline = &model.song().transport.timeline;
        let start = dialogs::typed_field(
            ui,
            &strings.get(keys::EXPORT_START),
            bar_name(self.start),
            64.0,
            |text| parse_position(text, timeline).map(|position| position.floor() as u16),
        );
        if let Some(start) = start {
            self.start = start.min(self.end - 1);
        }
        let end = dialogs::typed_field(
            ui,
            &strings.get(keys::EXPORT_END),
            bar_name(self.end),
            64.0,
            // The last sixteenth of the last bar rounds up to the end of every bar.
            |text| parse_position(text, timeline).map(|position| position.ceil() as u16),
        );
        if let Some(end) = end {
            self.end = end.max(self.start + 1);
        }
    }

    /// The format, MP3 when an encoder was found, and the depth of WAV and AIFF.
    fn file_format(&mut self, ui: &mut Ui, strings: &Strings) {
        let mut formats = vec![
            (Format::Wav, "WAV".to_owned()),
            (Format::Aiff, "AIFF".to_owned()),
        ];
        if self.mp3.is_some() {
            formats.push((Format::Mp3, "MP3".to_owned()));
        }
        choice(
            ui,
            &strings.get(keys::EXPORT_FORMAT),
            &mut self.format,
            &formats,
            true,
        );
        let depths = [16, 24].map(|bits| {
            (
                bits,
                strings.format(keys::EXPORT_BITS, &[("bits", bits.into())]),
            )
        });
        let lossless = self.format != Format::Mp3;
        choice(
            ui,
            &strings.get(keys::EXPORT_DEPTH),
            &mut self.depth,
            &depths,
            lossless,
        );
    }
}

/// Every track in the song's order, then the master, by its sample's name.
fn strips<'a>(model: &'a Model, strings: &Strings) -> impl Iterator<Item = (StripId, String)> + 'a {
    let tracks = model.song().tracks.iter();
    let tracks = tracks.map(|track| (StripId::Node(track.uid), track.name.clone()));
    tracks.chain([(StripId::Master, strings.get(keys::MASTER))])
}

fn device_rate(model: &Model) -> u32 {
    model.setup().fs.round() as u32
}

/// `label` and a list of `options` setting `value`.
fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[(T, String)],
    enabled: bool,
) {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        let selected = (options.iter())
            .find(|(option, _)| option == value)
            .map_or("", |(_, name)| name.as_str());
        ui.add_enabled_ui(enabled, |ui| {
            ComboBox::from_id_salt(label.id)
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (option, name) in options {
                        ui.selectable_value(value, *option, name);
                    }
                })
                .response
                .labelled_by(label.id);
        });
    });
}
