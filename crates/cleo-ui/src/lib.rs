//! Cleo's window over the model: its panels, widgets, dialogs and editors, and the string
//! catalogues they read.

mod app;
mod browser;
mod connections;
pub mod dialogs;
pub(crate) mod editors;
mod export;
pub mod file_dialog;
pub mod keys;
mod missing_samples;
mod mixer;
mod panels;
mod rack;
mod sample_properties;
pub mod shortcuts;
mod song_properties;
mod state;
mod strings;
pub mod theme;
pub mod tool_bar;
pub mod widgets;

pub use app::App;
pub use state::{BrowserTab, PanelLayout, PianoZoom, Tab, UiState, WindowLayout, viewport};
pub use strings::Strings;
