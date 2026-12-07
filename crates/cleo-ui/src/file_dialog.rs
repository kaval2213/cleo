//! The file dialogs: the system's, polled each frame so the frame never blocks, or a typed path
//! where the system has none.

use crate::dialogs::{self, Buttons};
use crate::keys;
use crate::state::UiState;
use crate::strings::Strings;
use egui::{Context, Id, TextEdit};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::task::{Poll, Wake, Waker, ready};

/// Raised by the shell's logger on an error record of `rfd`: on Linux without a working XDG
/// portal or `zenity`, `rfd` answers a failure as a cancel and only logs it.
pub static SYSTEM_DIALOG_FAILED: AtomicBool = AtomicBool::new(false);

/// What a dialog is for: its filter and its own last folder.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum FileKind {
    Song,
    Sample,
    Export,
    /// A song sample exported.
    SampleExport,
    Preset,
    /// Atlante's voices.
    SysEx,
    /// The song's picture.
    Picture,
}

impl FileKind {
    /// Lower case, the format's own first.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Song => &["cleo"],
            Self::Sample => &["wav", "wave", "aif", "aiff", "aifc", "mp3", "flac"],
            Self::Export => &["wav", "aif", "mp3"],
            Self::SampleExport => &["wav"],
            Self::Preset => &["cleopreset"],
            Self::SysEx => &["syx"],
            Self::Picture => &["png", "jpg", "jpeg", "gif"],
        }
    }

    fn name_key(self) -> &'static str {
        match self {
            Self::Song => keys::FILES_SONG,
            Self::Preset => keys::FILES_PRESET,
            Self::SysEx => keys::FILES_SYSEX,
            Self::Picture => keys::FILES_PICTURE,
            Self::Sample | Self::Export | Self::SampleExport => keys::FILES_AUDIO,
        }
    }

    /// The first time's folder: Documents for songs and presets, Music for audio, Pictures for
    /// pictures.
    fn first_folder(self) -> Option<PathBuf> {
        match self {
            Self::Song | Self::Preset | Self::SysEx => dirs::document_dir(),
            Self::Sample | Self::Export | Self::SampleExport => dirs::audio_dir(),
            Self::Picture => dirs::picture_dir(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Open,
    Save,
    /// Picks a folder, the kind's start folder its first.
    Folder,
}

/// The folder a dialog of `kind` starts in: its last, else the first time's, else home.
pub fn start_folder(state: &UiState, kind: FileKind) -> Option<PathBuf> {
    (state.folders.get(&kind).cloned())
        .or_else(|| kind.first_folder())
        .or_else(dirs::home_dir)
}

type Chosen = Pin<Box<dyn Future<Output = Option<PathBuf>> + Send>>;

enum Shown {
    System(Chosen),
    /// The path field's text.
    Typed(String),
}

/// One file dialog until it is answered.
pub struct FileDialog {
    kind: FileKind,
    mode: Mode,
    shown: Shown,
}

impl FileDialog {
    /// The system's dialog over `parent`, the main window.
    pub fn new(
        strings: &Strings,
        state: &UiState,
        parent: &eframe::Frame,
        kind: FileKind,
        mode: Mode,
    ) -> Self {
        SYSTEM_DIALOG_FAILED.store(false, Relaxed);
        let mut dialog = rfd::AsyncFileDialog::new().set_parent(parent);
        let extensions = kind.extensions();
        // shortcut: a mixed-case name (`Mix.Wav`) is hidden by Linux's case-sensitive globs,
        // bracket globs (`*.[wW][aA][vV]`) if a user meets one.
        let both_cases: Vec<String> = (extensions.iter())
            .flat_map(|extension| [extension.to_string(), extension.to_uppercase()])
            .collect();
        dialog = dialog
            .add_filter(strings.get(kind.name_key()), &both_cases)
            .add_filter(strings.get(keys::FILES_ALL), &["*"]);
        if let Some(folder) = start_folder(state, kind) {
            dialog = dialog.set_directory(folder);
        }
        let chosen: Chosen = match mode {
            Mode::Open => Box::pin(async move { path(dialog.pick_file().await) }),
            Mode::Save => Box::pin(async move { path(dialog.save_file().await) }),
            Mode::Folder => Box::pin(async move { path(dialog.pick_folder().await) }),
        };
        Self {
            kind,
            mode,
            shown: Shown::System(chosen),
        }
    }

    pub fn purpose(&self) -> (FileKind, Mode) {
        (self.kind, self.mode)
    }

    /// Ready once answered: the chosen file, or `None` when cancelled. A chosen file's folder,
    /// or the chosen folder, becomes the kind's last folder.
    pub fn show(
        &mut self,
        ctx: &Context,
        strings: &Strings,
        state: &mut UiState,
    ) -> Poll<Option<PathBuf>> {
        let chosen = match &mut self.shown {
            Shown::System(chosen) => {
                let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
                let Poll::Ready(chosen) = chosen
                    .as_mut()
                    .poll(&mut std::task::Context::from_waker(&waker))
                else {
                    return Poll::Pending;
                };
                if chosen.is_none() && SYSTEM_DIALOG_FAILED.swap(false, Relaxed) {
                    let folder = start_folder(state, self.kind).unwrap_or_default();
                    let mut text = folder.display().to_string();
                    if !text.is_empty() && !text.ends_with(std::path::MAIN_SEPARATOR) {
                        text.push(std::path::MAIN_SEPARATOR);
                    }
                    self.shown = Shown::Typed(text);
                    return Poll::Pending;
                }
                chosen
            }
            Shown::Typed(text) => ready!(typed(ctx, strings, self.kind, self.mode, text)),
        };
        let folder = match self.mode {
            Mode::Folder => chosen.as_deref(),
            Mode::Open | Mode::Save => chosen.as_deref().and_then(Path::parent),
        };
        if let Some(folder) = folder.filter(|folder| !folder.as_os_str().is_empty()) {
            state.folders.insert(self.kind, folder.to_owned());
        }
        Poll::Ready(chosen)
    }
}

fn path(file: Option<rfd::FileHandle>) -> Option<PathBuf> {
    file.map(|file| file.path().to_owned())
}

/// Repaints when the system's dialog answers.
struct Repaint(Context);

impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint();
    }
}

/// The path dialog, ready once answered; a folder is no answer but to a folder's dialog, and
/// only a folder is one there.
fn typed(
    ctx: &Context,
    strings: &Strings,
    kind: FileKind,
    mode: Mode,
    text: &mut String,
) -> Poll<Option<PathBuf>> {
    let affirmative = match mode {
        Mode::Open | Mode::Folder => keys::FILES_OPEN,
        Mode::Save => keys::FILES_SAVE,
    };
    let buttons = Buttons {
        affirmative: (strings.get(affirmative), true),
        others: vec![(strings.get(keys::CANCEL), false)],
        cancel: false,
    };
    let patterns: Vec<String> = (kind.extensions().iter())
        .map(|extension| format!("*.{extension}"))
        .collect();
    let filter = format!("{} ({})", strings.get(kind.name_key()), patterns.join(" "));
    let id = Id::unique("typed path");
    let confirmed = dialogs::modal(ctx, strings, id, false, &buttons, |ui| {
        let label = ui.label(strings.get(keys::FILES_PATH));
        let field = TextEdit::singleline(text).desired_width(f32::INFINITY);
        let field = ui.add(field).labelled_by(label.id);
        if ui.memory(|memory| memory.focused().is_none()) {
            field.request_focus();
        }
        if mode != Mode::Folder {
            ui.label(filter);
        }
    });
    let Some(confirmed) = confirmed else {
        return Poll::Pending;
    };
    let path = PathBuf::from(text.trim());
    if !confirmed {
        Poll::Ready(None)
    } else if path.as_os_str().is_empty() || (path.is_dir() != (mode == Mode::Folder)) {
        Poll::Pending
    } else {
        Poll::Ready(Some(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Key;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn each_dialog_starts_in_its_last_folder() {
        let home = dirs::home_dir();
        let mut state = UiState::default();
        assert_eq!(
            start_folder(&state, FileKind::Song),
            dirs::document_dir().or(home.clone()),
        );
        for kind in [FileKind::Sample, FileKind::Export] {
            assert_eq!(
                start_folder(&state, kind),
                dirs::audio_dir().or(home.clone())
            );
        }

        let folders = [
            (FileKind::Song, "songs"),
            (FileKind::Export, "export"),
            (FileKind::Sample, "samples"),
        ];
        for (kind, folder) in folders {
            let mut dialog = FileDialog {
                kind,
                mode: Mode::Save,
                shown: Shown::System(Box::pin(std::future::ready(Some(
                    Path::new(folder).join("mix"),
                )))),
            };
            let ctx = Context::default();
            let chosen = dialog.show(&ctx, &Strings::english(), &mut state);
            assert_eq!(chosen, Poll::Ready(Some(Path::new(folder).join("mix"))));
        }
        for (kind, folder) in folders {
            assert_eq!(
                start_folder(&state, kind),
                Some(PathBuf::from(folder)),
                "{kind:?}"
            );
        }
    }

    /// A dialog whose system dialog has failed, and its answer.
    fn failed(kind: FileKind, mode: Mode) -> Harness<'static, (FileDialog, Poll<Option<PathBuf>>)> {
        let dialog = FileDialog {
            kind,
            mode,
            shown: Shown::System(Box::pin(std::future::ready(None))),
        };
        SYSTEM_DIALOG_FAILED.store(true, Relaxed);
        let strings = Strings::english();
        let mut state = UiState::default();
        state.folders.insert(kind, PathBuf::from("songs"));
        Harness::new_ui_state(
            move |ui, (dialog, answer): &mut (FileDialog, Poll<Option<PathBuf>>)| {
                if answer.is_pending() {
                    *answer = dialog.show(ui.ctx(), &strings, &mut state);
                }
            },
            (dialog, Poll::Pending),
        )
    }

    #[test]
    fn typed_path_dialog_opens_when_the_system_dialog_fails() {
        let mut harness = failed(FileKind::Song, Mode::Save);
        harness.run();
        assert!(!SYSTEM_DIALOG_FAILED.load(Relaxed), "the flag taken");
        let field = harness.get_by_label("Path");
        let start = ["songs", std::path::MAIN_SEPARATOR_STR].concat();
        assert_eq!(field.value().as_deref(), Some(start.as_str()));
        assert!(harness.query_by_label("Cleo song (*.cleo)").is_some());
        harness.get_by_label("Path").type_text("mix");
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert_eq!(
            harness.state().1,
            Poll::Ready(Some(Path::new("songs").join("mix")))
        );

        let mut harness = failed(FileKind::Sample, Mode::Open);
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(harness.state().1, Poll::Ready(None), "Escape cancels");
    }
}
