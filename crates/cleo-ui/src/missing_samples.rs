//! Missing samples: the song's broken samples, each found by a chosen file or a folder search.

use crate::dialogs::{self, Buttons};
use crate::keys;
use crate::strings::Strings;
use cleo_formats::SampleFile;
use cleo_model::{JobId, Missing};
use egui::{Button, Context, Grid, Id};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The dialog's state while it shows.
#[derive(Default)]
pub(crate) struct MissingSamples {
    /// The running search and the folder it walks.
    pub(crate) search: Option<(JobId, PathBuf)>,
    /// Finds whose name differs from the sample's only in case, by sample id, until Use.
    pub(crate) found: BTreeMap<u32, (PathBuf, SampleFile)>,
}

/// What a frame of the dialog asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Select(u32),
    Use(u32),
    Search,
    CancelSearch,
    Close,
}

impl MissingSamples {
    /// The dialog over `rows`, the song's broken samples.
    pub(crate) fn show(&self, ctx: &Context, strings: &Strings, rows: &[Missing]) -> Option<Asked> {
        let mut asked = None;
        let buttons = Buttons {
            affirmative: (strings.get(keys::MISSING_IGNORE), ()),
            others: Vec::new(),
            cancel: (),
        };
        let id = Id::unique("missing samples");
        let closed = dialogs::modal(ctx, strings, id, false, &buttons, |ui| {
            ui.heading(strings.get(keys::MISSING_TITLE));
            if rows.is_empty() {
                ui.label(strings.get(keys::MISSING_NONE));
            }
            let idle = self.search.is_none();
            Grid::new("missing samples").num_columns(2).show(ui, |ui| {
                for row in rows {
                    let tooltip = row.path.as_deref().map_or_else(|| row.name.clone(), shown);
                    ui.label(&row.file_name).on_hover_text(tooltip);
                    ui.horizontal(|ui| {
                        if let Some((path, _)) = self.found.get(&row.id) {
                            let file = path.file_name().unwrap_or_default().to_string_lossy();
                            let args = [("file", file.into_owned().into())];
                            ui.label(strings.format(keys::MISSING_FOUND_AS, &args));
                            if ui.button(strings.get(keys::MISSING_USE)).clicked() {
                                asked = Some(Asked::Use(row.id));
                            }
                        } else {
                            let select = Button::new(strings.get(keys::MISSING_SELECT));
                            if ui.add_enabled(idle, select).clicked() {
                                asked = Some(Asked::Select(row.id));
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            if let Some((_, folder)) = &self.search {
                let args = [("folder", shown(folder).into())];
                ui.label(strings.format(keys::MISSING_SEARCHING, &args));
                if ui.button(strings.get(keys::CANCEL)).clicked() {
                    asked = Some(Asked::CancelSearch);
                }
            } else {
                let search = Button::new(strings.get(keys::MISSING_SEARCH));
                if ui.add_enabled(!rows.is_empty(), search).clicked() {
                    asked = Some(Asked::Search);
                }
            }
        });
        closed.map(|()| Asked::Close).or(asked)
    }
}

/// A path as users know it: without the `\\?\` prefix of Windows' canonical paths.
fn shown(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_prefix_is_not_shown() {
        assert_eq!(
            shown(Path::new(r"\\?\C:\Music\Kick.wav")),
            r"C:\Music\Kick.wav"
        );
        assert_eq!(shown(Path::new(r"\\?\UNC\nas\loops")), r"\\nas\loops");
        assert_eq!(shown(Path::new("/home/me/Kick.wav")), "/home/me/Kick.wav");
    }
}
