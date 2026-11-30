use crate::file_dialog::FileKind;
use crate::shortcuts::KeyMap;
use crate::widgets::ScopeState;
use egui::{Pos2, ThemePreference, Vec2, ViewportBuilder, vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const MIN_WINDOW: Vec2 = vec2(960.0, 600.0);

/// What the window keeps between runs; the shell loads and saves it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub window: WindowLayout,
    /// Sizes are widths.
    pub browser: PanelLayout,
    pub browser_tab: BrowserTab,
    pub rack: PanelLayout,
    /// Its size is the height.
    pub bottom: PanelLayout,
    pub tab: Tab,
    /// The user's, over the system's scale.
    pub zoom: f32,
    pub theme: ThemePreference,
    pub keys: KeyMap,
    /// Each file dialog's last folder.
    pub folders: BTreeMap<FileKind, PathBuf>,
    pub scopes: Vec<ScopeState>,
    /// View > Equaliser rows: every mixer strip's equaliser.
    pub equaliser_rows: bool,
    /// The track view's cell width over 10 points.
    pub track_zoom: u8,
    /// The track view's row height in points.
    pub row_height: f32,
    /// The piano roll's zoom on a MIDI sequence, a pattern of keys and one of drum lines.
    pub piano_sequence: PianoZoom,
    pub piano_pattern: PianoZoom,
    pub piano_lines: PianoZoom,
    /// Its zoom on a lane, whose rows are not used.
    pub piano_lane: PianoZoom,
    /// The piano roll's velocity lane shown.
    pub piano_velocity: bool,
    /// The browser's sample folders, in the order added.
    pub favourites: Vec<PathBuf>,
    /// The last author, e-mail and website confirmed in Song properties, for a new song's
    /// empty fields.
    pub last_author: String,
    pub last_email: String,
    pub last_website: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowLayout {
    pub inner_size: Vec2,
    /// `None` where the system places the window (Wayland, the first run).
    pub position: Option<Pos2>,
    pub maximised: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelLayout {
    pub shown: bool,
    pub size: f32,
}

/// A piano roll's bar width and row height in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PianoZoom {
    pub bar: f32,
    pub row: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Mixer,
    PianoRoll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrowserTab {
    #[default]
    Modules,
    Samples,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            window: WindowLayout::default(),
            browser: PanelLayout::sized(220.0),
            browser_tab: BrowserTab::default(),
            rack: PanelLayout::sized(380.0),
            bottom: PanelLayout::sized(260.0),
            tab: Tab::default(),
            zoom: 1.0,
            theme: ThemePreference::System,
            keys: KeyMap::default(),
            folders: BTreeMap::new(),
            scopes: Vec::new(),
            equaliser_rows: true,
            track_zoom: 2,
            row_height: 15.0,
            piano_sequence: PianoZoom {
                bar: 128.0,
                row: 4.0,
            },
            piano_pattern: PianoZoom {
                bar: 512.0,
                row: 8.0,
            },
            piano_lines: PianoZoom {
                bar: 512.0,
                row: 16.0,
            },
            piano_lane: PianoZoom {
                bar: 64.0,
                row: 4.0,
            },
            piano_velocity: true,
            favourites: Vec::new(),
            last_author: String::new(),
            last_email: String::new(),
            last_website: String::new(),
        }
    }
}

impl Default for WindowLayout {
    fn default() -> Self {
        Self {
            inner_size: vec2(1280.0, 800.0),
            position: None,
            maximised: false,
        }
    }
}

impl Default for PanelLayout {
    fn default() -> Self {
        Self::sized(200.0)
    }
}

impl PanelLayout {
    fn sized(size: f32) -> Self {
        Self { shown: true, size }
    }
}

/// The main window as the state left it, for eframe's options.
pub fn viewport(state: &UiState) -> ViewportBuilder {
    let window = &state.window;
    let builder = ViewportBuilder::default()
        .with_inner_size(window.inner_size.max(MIN_WINDOW))
        .with_min_inner_size(MIN_WINDOW)
        .with_maximized(window.maximised);
    match window.position {
        Some(position) => builder.with_position(position),
        None => builder,
    }
}
