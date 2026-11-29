use crate::keys;
use crate::state::{PanelLayout, Tab, UiState};
use crate::strings::Strings;
use cleo_model::Model;
use egui::{CentralPanel, Context, Panel, Response, Role, Ui, WidgetInfo};
use std::time::Duration;

/// Meters move and the transport runs at this frame time.
const FRAME: Duration = Duration::from_millis(33);
/// −90 dBFS: a master peak above it keeps the meters repainting.
const SILENT: f32 = 3.1622776e-5;

/// The window over the model: the song is the truth, the window draws it.
pub struct App {
    model: Model,
    state: UiState,
    strings: Strings,
}

impl App {
    pub fn new(ctx: &Context, model: Model, state: UiState) -> Self {
        ctx.set_theme(state.theme);
        ctx.set_zoom_factor(state.zoom);
        Self {
            model,
            state,
            strings: Strings::english(),
        }
    }

    pub fn state(&self) -> &UiState {
        &self.state
    }

    /// The View menu's items show and hide the panels here.
    pub fn state_mut(&mut self) -> &mut UiState {
        &mut self.state
    }
}

impl eframe::App for App {
    /// Runs while the window is hidden too, as long as a repaint is asked.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // shortcut: the learned controller it returns is dropped until the learn popup takes it.
        self.model.drain_recorded();
        let remote = self.model.remote();
        remote.flush();
        let transport = remote.transport();
        let sounding = (remote.master().peaks().iter()).any(|&peak| peak > SILENT);
        if transport.playing() || transport.recording() || sounding {
            ctx.request_repaint_after(FRAME);
        }
        ctx.input(|input| {
            let viewport = input.viewport();
            let window = &mut self.state.window;
            window.maximised = viewport.maximized.unwrap_or(window.maximised);
            if !window.maximised {
                if let Some(rect) = viewport.inner_rect {
                    window.inner_size = rect.size();
                }
                if let Some(rect) = viewport.outer_rect {
                    window.position = Some(rect.min);
                }
            }
        });
        self.state.zoom = ctx.zoom_factor();
        self.state.theme = ctx.options(|options| options.theme_preference);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let strings = &self.strings;
        let state = &mut self.state;
        // First, so it spans the side panels too.
        if state.bottom.shown {
            let shown = Panel::bottom("bottom")
                .resizable(true)
                .default_size(state.bottom.size)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut state.tab, Tab::Mixer, strings.get(keys::MIXER));
                        ui.selectable_value(
                            &mut state.tab,
                            Tab::PianoRoll,
                            strings.get(keys::PIANO_ROLL),
                        );
                    });
                    ui.take_available_space();
                });
            state.bottom.size = shown.response.rect.height();
        }
        side(ui, Panel::left("browser"), &mut state.browser, || {
            strings.get(keys::BROWSER)
        });
        side(ui, Panel::right("rack"), &mut state.rack, || {
            strings.get(keys::RACK)
        });
        let tracks = CentralPanel::default().show(ui, |_| {});
        name(&tracks.response, &strings.get(keys::TRACKS));
    }
}

fn side(ui: &mut Ui, panel: Panel, layout: &mut PanelLayout, label: impl FnOnce() -> String) {
    if !layout.shown {
        return;
    }
    let shown = panel
        .resizable(true)
        .default_size(layout.size)
        // A panel shrinks to its contents.
        .show(ui, Ui::take_available_space);
    layout.size = shown.response.rect.width();
    name(&shown.response, &label());
}

/// A screen reader's name of a panel.
fn name(panel: &Response, label: &str) {
    panel.widget_info(|| WidgetInfo::labeled(Role::Pane, true, label));
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_engine::{Engine, EngineSetup};
    use cleo_model::Song;
    use cleo_modules::ModuleState;
    use egui::ViewportId;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn model() -> (Model, Engine) {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        let setup = EngineSetup {
            fs: 48000.0,
            max_block: 256,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        };
        Model::new(song, setup)
    }

    /// The engine is kept, not driven.
    fn harness(engine: &mut Option<Engine>, state: UiState) -> Harness<'static, App> {
        let (model, built) = model();
        *engine = Some(built);
        Harness::builder()
            .with_size(crate::state::MIN_WINDOW)
            .build_eframe(|cc| App::new(&cc.egui_ctx, model, state))
    }

    fn layout<'s>(state: &'s mut UiState, label: &str) -> &'s mut PanelLayout {
        match label {
            "Browser" => &mut state.browser,
            "Rack" => &mut state.rack,
            _ => &mut state.bottom,
        }
    }

    #[test]
    fn each_panel_hides_and_shows() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        for label in ["Browser", "Rack", "Mixer"] {
            assert!(harness.query_by_label(label).is_some(), "{label} shown");
            let size = layout(harness.state_mut().state_mut(), label).size;
            layout(harness.state_mut().state_mut(), label).shown = false;
            harness.run();
            assert!(harness.query_by_label(label).is_none(), "{label} hidden");
            layout(harness.state_mut().state_mut(), label).shown = true;
            harness.run();
            assert!(
                harness.query_by_label(label).is_some(),
                "{label} shown again"
            );
            assert_eq!(
                layout(harness.state_mut().state_mut(), label).size,
                size,
                "{label}'s size"
            );
        }
    }

    #[test]
    fn saved_panel_size_is_restored() {
        let mut engine = None;
        let mut state = UiState::default();
        state.browser.size = 300.0;
        let mut harness = harness(&mut engine, state);
        harness.run();
        assert_eq!(harness.state().state().browser.size, 300.0);
    }

    #[test]
    fn idle_window_asks_no_repaint() {
        let mut engine = None;
        let mut harness = harness(&mut engine, UiState::default());
        harness.run();
        let output = &harness.output().viewport_output[&ViewportId::ROOT];
        assert_eq!(output.repaint_delay, Duration::MAX);
    }
}
