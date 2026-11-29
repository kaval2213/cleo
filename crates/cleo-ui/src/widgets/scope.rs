//! The scope: a real-time view of a tap point as a waveform, a goniometer or a spectrum, with
//! its gain, channels, freeze and a cursor's readout.

use super::curve::{frequency_at, level_share};
use super::overview::connected;
use super::{scaled, signed};
use crate::strings::Strings;
use crate::{keys, theme};
use cleo_engine::{Beat, CHUNK, Chunk, NodeId, Remote, StripId, TapId, TapPoint, TapRings};
use egui::{
    Color32, ComboBox, DragValue, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, vec2,
};
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;
use std::time::Duration;

/// A time per division in ms, in 1–2–5 steps; a sweep is ten.
const DIVISIONS: [f32; 10] = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
const SWEEP_DIVISIONS: usize = 10;
/// The edge trigger arms below its level less this, full scale 1.
const HYSTERESIS: f32 = 0.01;
const GAIN: RangeInclusive<f32> = -24.0..=24.0;
/// The goniometer's dots fade over this many seconds.
const TRAIL: f64 = 0.1;
/// At most this many dots a frame.
const DOTS: usize = 4096;
const WINDOW: usize = 4096;
/// A new spectrum each half window.
const HOP: u64 = WINDOW as u64 / 2;
const SPECTRUM_DB: RangeInclusive<f32> = -90.0..=0.0;
const LOWEST_HZ: f32 = 20.0;
const FRAME: Duration = Duration::from_millis(33);
const MIN_SIZE: Vec2 = vec2(240.0, 140.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    #[default]
    Waveform,
    Xy,
    Spectrum,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    #[default]
    Free,
    /// A rising edge at the level.
    Edge,
    Bar,
    Beat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channels {
    Left,
    Right,
    #[default]
    Both,
    Mid,
    Side,
}

/// What a scope keeps between runs beside its tap point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScopeSettings {
    pub view: View,
    /// Time per division, ms.
    pub division: f32,
    pub trigger: Trigger,
    /// The edge trigger's level, full scale 1.
    pub level: f32,
    /// dB.
    pub gain: f32,
    pub channels: Channels,
}

impl Default for ScopeSettings {
    fn default() -> Self {
        Self {
            view: View::default(),
            division: 1.0,
            trigger: Trigger::default(),
            level: 0.0,
            gain: 0.0,
            channels: Channels::default(),
        }
    }
}

/// An open scope as `UiState` saves it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScopeState {
    #[serde(with = "TapPointDef")]
    pub point: TapPoint,
    #[serde(default)]
    pub settings: ScopeSettings,
    /// Its window's outer rectangle.
    pub rect: Rect,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "TapPoint")]
enum TapPointDef {
    Pre(#[serde(with = "StripIdDef")] StripId),
    Post(#[serde(with = "StripIdDef")] StripId),
    Input(#[serde(with = "NodeIdDef")] NodeId),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "StripId")]
enum StripIdDef {
    Master,
    Node(#[serde(with = "NodeIdDef")] NodeId),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "NodeId")]
struct NodeIdDef(u32);

/// A scope over its tap, open while it lives; close the tap by `Command::CloseTap(tap())`.
pub struct Scope {
    pub settings: ScopeSettings,
    point: TapPoint,
    tap: TapId,
    rings: TapRings,
    signal: Signal,
    spectrum: Spectrum,
    frozen: bool,
}

impl Scope {
    /// `None` while the engine has every tap it can open.
    pub fn open(remote: &mut Remote, point: TapPoint, settings: ScopeSettings) -> Option<Self> {
        let fs = remote.fs();
        let (tap, rings) = remote.open_tap(point)?;
        Some(Self {
            settings,
            point,
            tap,
            rings,
            signal: Signal::new(fs),
            spectrum: Spectrum::new(),
            frozen: false,
        })
    }

    pub fn point(&self) -> TapPoint {
        self.point
    }

    pub fn tap(&self) -> TapId {
        self.tap
    }

    /// Takes what the tap pushed and draws, `controls` above the display; fills the room left.
    pub fn show(&mut self, ui: &mut Ui, strings: &Strings, controls: bool) -> Response {
        while let Ok(chunk) = self.rings.chunks.pop() {
            if !self.frozen {
                self.signal.push(&chunk);
            }
        }
        while let Ok(beat) = self.rings.beats.pop() {
            if !self.frozen {
                self.signal.beats.push_back(beat);
            }
        }
        self.signal.forget_old_beats();
        if !self.frozen {
            ui.ctx().request_repaint_after(FRAME);
        }
        if controls {
            self.controls(ui, strings);
        }
        let size = ui.available_size().max(MIN_SIZE);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
        let colours = [theme::palette(ui).accent, theme::palette(ui).bars[1]];
        let grid = Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
        let gain = 10f32.powf(self.settings.gain / 20.0);
        let traces = traces(self.settings.channels);
        let cursor = response.hover_pos();
        let readout = match self.settings.view {
            View::Waveform => {
                let sweep = sweep_frames(self.settings.division, self.signal.fs);
                for division in 1..SWEEP_DIVISIONS {
                    let x = rect.left() + rect.width() * division as f32 / SWEEP_DIVISIONS as f32;
                    painter.vline(x, rect.y_range(), grid);
                }
                painter.hline(rect.x_range(), rect.center().y, grid);
                let start = sweep_start(&self.signal, &self.settings, sweep);
                for (trace, colour) in traces.iter().zip(colours) {
                    self.waveform(&painter, rect, *trace, start..start + sweep, gain, colour);
                }
                cursor.map(|at| {
                    let ms = f64::from((at.x - rect.left()) / rect.width()) * sweep as f64 * 1000.0
                        / self.signal.fs;
                    let value = (rect.center().y - at.y) / (rect.height() / 2.0) / gain;
                    format!(
                        "{} · {}",
                        scaled(ms as f32, "ms", "s"),
                        db_text(value.abs())
                    )
                })
            }
            View::Xy => {
                painter.line_segment([rect.left_bottom(), rect.right_top()], grid);
                painter.line_segment([rect.left_top(), rect.right_bottom()], grid);
                self.goniometer(&painter, rect, gain, colours[0]);
                None
            }
            View::Spectrum => {
                let nyquist = (self.signal.fs / 2.0) as f32;
                let hz = LOWEST_HZ..=nyquist;
                for decade in [100.0, 1000.0, 10000.0] {
                    let x = rect.left() + rect.width() * log_share(&hz, decade);
                    painter.vline(x, rect.y_range(), grid);
                }
                self.spectrum.update(&self.signal, traces);
                for (levels, colour) in self.spectrum.levels.iter().zip(colours) {
                    let points = spectrum_points(levels, &hz, self.signal.fs, rect, gain);
                    painter.add(Shape::line(points, Stroke::new(1.0, colour)));
                }
                cursor.map(|at| {
                    let share = (at.x - rect.left()) / rect.width();
                    let level = SPECTRUM_DB.start()
                        + (rect.bottom() - at.y) / rect.height()
                            * (SPECTRUM_DB.end() - SPECTRUM_DB.start());
                    let level = level - self.settings.gain;
                    let frequency = scaled(frequency_at(&hz, share), "Hz", "kHz");
                    format!("{frequency} · {} dB", signed(level, 1))
                })
            }
        };
        if let (Some(at), Some(text)) = (cursor, readout) {
            painter.vline(at.x, rect.y_range(), grid);
            painter.hline(rect.x_range(), at.y, grid);
            painter.text(
                rect.left_top() + vec2(4.0, 2.0),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::monospace(12.0),
                ui.visuals().text_color(),
            );
        }
        response
    }

    pub fn state(&self, rect: Rect) -> ScopeState {
        ScopeState {
            point: self.point,
            settings: self.settings.clone(),
            rect,
        }
    }

    fn controls(&mut self, ui: &mut Ui, strings: &Strings) {
        let settings = &mut self.settings;
        ui.horizontal_wrapped(|ui| {
            let views = [
                (View::Waveform, keys::SCOPE_WAVEFORM),
                (View::Xy, keys::SCOPE_XY),
                (View::Spectrum, keys::SCOPE_SPECTRUM),
            ];
            choose(ui, strings, keys::SCOPE_VIEW, &mut settings.view, &views);
            if settings.view == View::Waveform {
                ComboBox::new(keys::SCOPE_DIVISION, strings.get(keys::SCOPE_DIVISION))
                    .selected_text(scaled(settings.division, "ms", "s"))
                    .show_ui(ui, |ui| {
                        for division in DIVISIONS {
                            let text = scaled(division, "ms", "s");
                            ui.selectable_value(&mut settings.division, division, text);
                        }
                    });
                let triggers = [
                    (Trigger::Free, keys::SCOPE_FREE),
                    (Trigger::Edge, keys::SCOPE_EDGE),
                    (Trigger::Bar, keys::SCOPE_BAR),
                    (Trigger::Beat, keys::SCOPE_BEAT),
                ];
                choose(
                    ui,
                    strings,
                    keys::SCOPE_TRIGGER,
                    &mut settings.trigger,
                    &triggers,
                );
                if settings.trigger == Trigger::Edge {
                    ui.label(strings.get(keys::SCOPE_LEVEL));
                    ui.add(
                        DragValue::new(&mut settings.level)
                            .range(-1.0..=1.0)
                            .speed(0.01),
                    );
                }
            }
            let channels = [
                (Channels::Left, keys::SCOPE_LEFT),
                (Channels::Right, keys::SCOPE_RIGHT),
                (Channels::Both, keys::SCOPE_BOTH),
                (Channels::Mid, keys::SCOPE_MID),
                (Channels::Side, keys::SCOPE_SIDE),
            ];
            if settings.view != View::Xy {
                choose(
                    ui,
                    strings,
                    keys::SCOPE_CHANNELS,
                    &mut settings.channels,
                    &channels,
                );
            }
            ui.label(strings.get(keys::SCOPE_GAIN));
            ui.add(
                DragValue::new(&mut settings.gain)
                    .range(GAIN)
                    .speed(0.1)
                    .suffix(" dB"),
            );
            ui.toggle_value(&mut self.frozen, strings.get(keys::SCOPE_FREEZE));
        });
    }

    /// Per pixel column the minimum and maximum of the sweep's frames under it.
    fn waveform(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        trace: Trace,
        sweep: Range<u64>,
        gain: f32,
        colour: Color32,
    ) {
        let (start, sweep) = (sweep.start, sweep.end - sweep.start);
        let columns = rect.width().round().max(1.0) as u64;
        let y =
            |value: f32| rect.center().y - (value * gain).clamp(-1.0, 1.0) * rect.height() / 2.0;
        let stroke = Stroke::new(1.0, colour);
        let mut previous = None;
        for column in 0..columns {
            let from = start + column * sweep / columns;
            let to = (start + (column + 1) * sweep / columns).max(from + 1);
            let span = (from..to)
                .map(|frame| trace.value(self.signal.at(frame)))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), x| {
                    (min.min(x), max.max(x))
                });
            let (min, max) = connected(previous, span);
            previous = Some(span);
            let x = rect.left() + column as f32 + 0.5;
            let (top, bottom) = (y(max), y(min).max(y(max) + 1.0));
            painter.line_segment([Pos2::new(x, top), Pos2::new(x, bottom)], stroke);
        }
    }

    /// M up and S across, L alone on the upper left diagonal; the newest dots the most opaque.
    fn goniometer(&self, painter: &egui::Painter, rect: Rect, gain: f32, colour: Color32) {
        let trail = (TRAIL * self.signal.fs) as u64;
        let first = self
            .signal
            .end
            .saturating_sub(trail)
            .max(self.signal.first());
        let count = self.signal.end - first;
        let step = (count as usize / DOTS).max(1);
        let half = rect.width().min(rect.height()) / 2.0;
        for frame in (first..self.signal.end).step_by(step) {
            let [left, right] = self.signal.at(frame);
            let (mid, side) = (f32::midpoint(left, right), (right - left) / 2.0);
            let at = rect.center()
                + vec2(side * gain, -mid * gain).clamp(Vec2::splat(-1.0), Vec2::splat(1.0)) * half;
            let age = (self.signal.end - frame) as f32 / count.max(1) as f32;
            painter.circle_filled(at, 1.0, colour.gamma_multiply(1.0 - age));
        }
    }
}

/// The signal a scope shows: one value of a frame's two channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trace {
    Left,
    Right,
    Mid,
    Side,
}

impl Trace {
    fn value(self, [left, right]: [f32; 2]) -> f32 {
        match self {
            Trace::Left => left,
            Trace::Right => right,
            Trace::Mid => f32::midpoint(left, right),
            Trace::Side => (left - right) / 2.0,
        }
    }
}

/// The traces drawn, the first the one that triggers.
fn traces(channels: Channels) -> &'static [Trace] {
    match channels {
        Channels::Left => &[Trace::Left],
        Channels::Right => &[Trace::Right],
        Channels::Both => &[Trace::Left, Trace::Right],
        Channels::Mid => &[Trace::Mid],
        Channels::Side => &[Trace::Side],
    }
}

fn choose<T: Copy + PartialEq>(
    ui: &mut Ui,
    strings: &Strings,
    label: &str,
    value: &mut T,
    choices: &[(T, &str)],
) {
    let shown = choices.iter().find(|(choice, _)| choice == value);
    ComboBox::new(label, strings.get(label))
        .selected_text(shown.map_or_default(|(_, key)| strings.get(key)))
        .show_ui(ui, |ui| {
            for &(choice, key) in choices {
                ui.selectable_value(value, choice, strings.get(key));
            }
        });
}

fn db_text(value: f32) -> String {
    let db = 20.0 * value.log10();
    if db <= *SPECTRUM_DB.start() {
        "−∞ dB".to_owned()
    } else {
        format!("{} dB", signed(db, 1))
    }
}

fn sweep_frames(division: f32, fs: f64) -> u64 {
    let division = division.clamp(DIVISIONS[0], DIVISIONS[DIVISIONS.len() - 1]);
    ((f64::from(division) * SWEEP_DIVISIONS as f64 / 1000.0 * fs).round() as u64).max(2)
}

fn log_share(hz: &RangeInclusive<f32>, frequency: f32) -> f32 {
    (frequency / hz.start()).ln() / (hz.end() / hz.start()).ln()
}

/// The last two longest sweeps: the trigger's search and the sweep it starts.
struct Signal {
    fs: f64,
    frames: Vec<[f32; 2]>,
    /// One past the newest frame.
    end: u64,
    /// Oldest first.
    beats: VecDeque<Beat>,
}

impl Signal {
    fn new(fs: f64) -> Self {
        let longest = sweep_frames(DIVISIONS[DIVISIONS.len() - 1], fs);
        Self {
            fs,
            frames: vec![[0.0; 2]; 2 * longest as usize],
            end: 0,
            beats: VecDeque::new(),
        }
    }

    /// A gap before the chunk (chunks the full ring dropped) is silence.
    fn push(&mut self, chunk: &Chunk) {
        let len = self.frames.len() as u64;
        let gap = chunk.frame.saturating_sub(self.end).min(len);
        for frame in chunk.frame - gap..chunk.frame {
            self.frames[(frame % len) as usize] = [0.0; 2];
        }
        for i in 0..CHUNK {
            let frame = chunk.frame + i as u64;
            self.frames[(frame % len) as usize] = [chunk.channels[0][i], chunk.channels[1][i]];
        }
        self.end = chunk.frame + CHUNK as u64;
    }

    fn first(&self) -> u64 {
        self.end.saturating_sub(self.frames.len() as u64)
    }

    /// Silence outside what it holds.
    fn at(&self, frame: u64) -> [f32; 2] {
        if (self.first()..self.end).contains(&frame) {
            self.frames[(frame % self.frames.len() as u64) as usize]
        } else {
            [0.0; 2]
        }
    }

    fn forget_old_beats(&mut self) {
        let first = self.first();
        while self.beats.front().is_some_and(|beat| beat.frame < first) {
            self.beats.pop_front();
        }
    }
}

/// The sweep's first frame: the latest trigger that leaves a whole sweep after it, if one came
/// in the sweep's time before that; else the newest sweep, free.
fn sweep_start(signal: &Signal, settings: &ScopeSettings, sweep: u64) -> u64 {
    let latest = signal.end.saturating_sub(sweep);
    let earliest = signal.end.saturating_sub(2 * sweep).max(signal.first());
    let beat = |bars_only: bool| {
        (signal.beats.iter().rev())
            .filter(|beat| !bars_only || beat.beat == 0)
            .map(|beat| beat.frame)
            .find(|&frame| frame <= latest)
            .filter(|&frame| frame >= earliest)
    };
    let found = match settings.trigger {
        Trigger::Free => None,
        Trigger::Edge => {
            let trace = traces(settings.channels)[0];
            rising_edge(signal, trace, settings.level, earliest..=latest)
        }
        Trigger::Bar => beat(true),
        Trigger::Beat => beat(false),
    };
    found.unwrap_or(latest)
}

/// The latest frame in `frames` at or above `level` whose previous frame is below it, the
/// signal having been below `level − HYSTERESIS` since it was last at or above `level`.
fn rising_edge(
    signal: &Signal,
    trace: Trace,
    level: f32,
    frames: RangeInclusive<u64>,
) -> Option<u64> {
    let x = |frame| trace.value(signal.at(frame));
    let armed = level - HYSTERESIS;
    let first = signal.first();
    let mut t = *frames.end();
    while t > (*frames.start()).max(first) {
        if (x(t) >= level) && (x(t - 1) < level) {
            let mut k = t - 1;
            loop {
                let value = x(k);
                if value < armed {
                    return Some(t);
                }
                if (value >= level) || (k == first) {
                    break;
                }
                k -= 1;
            }
            t = k;
        } else {
            t -= 1;
        }
    }
    None
}

/// The spectrum of the newest window, per trace, dBFS a bin, a sine at full scale 0 dB.
struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    levels: Vec<Vec<f32>>,
    /// The frame the newest window ended at.
    end: u64,
}

impl Spectrum {
    fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
        // Periodic Hann.
        let window = (0..WINDOW)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos())
            .collect();
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            window,
            levels: Vec::new(),
            end: 0,
        }
    }

    fn update(&mut self, signal: &Signal, traces: &[Trace]) {
        let changed = self.levels.len() != traces.len();
        if !changed && (signal.end < self.end + HOP) {
            return;
        }
        self.end = signal.end;
        let start = signal.end.saturating_sub(WINDOW as u64);
        let norm = 2.0 / self.window.iter().sum::<f32>();
        self.levels = traces
            .iter()
            .map(|trace| {
                for (i, (input, w)) in self.input.iter_mut().zip(&self.window).enumerate() {
                    *input = trace.value(signal.at(start + i as u64)) * w;
                }
                (self.fft)
                    .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
                    .expect("buffers of the plan's lengths");
                (self.output.iter())
                    .map(|bin| 20.0 * (bin.norm() * norm).log10())
                    .collect()
            })
            .collect();
    }
}

/// Per pixel column the loudest bin under it.
fn spectrum_points(
    levels: &[f32],
    hz: &RangeInclusive<f32>,
    fs: f64,
    rect: Rect,
    gain: f32,
) -> Vec<Pos2> {
    let columns = rect.width().round().max(1.0) as usize;
    let bin_of = |frequency: f32| (f64::from(frequency) * WINDOW as f64 / fs) as usize;
    let gain = 20.0 * gain.log10();
    (0..columns)
        .filter_map(|column| {
            let from = bin_of(frequency_at(hz, column as f32 / columns as f32));
            let to = bin_of(frequency_at(hz, (column + 1) as f32 / columns as f32)).max(from + 1);
            let level = levels
                .get(from..to.min(levels.len()))?
                .iter()
                .copied()
                .reduce(f32::max)?;
            let y = level_share(&SPECTRUM_DB, level + gain);
            let x = rect.left() + (column as f32 + 0.5);
            Some(Pos2::new(x, rect.bottom() - y * rect.height()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48000.0;

    /// A sine of `hz` at `amplitude` on both channels, a chunk at a time from frame `first`.
    fn sine(hz: f64, amplitude: f32, first: u64, chunks: usize) -> impl Iterator<Item = Chunk> {
        (0..chunks).map(move |n| {
            let frame = first + (n * CHUNK) as u64;
            let mut channels = [[0.0; CHUNK]; 2];
            for i in 0..CHUNK {
                let t = (frame + i as u64) as f64 / FS;
                let x = amplitude * (std::f64::consts::TAU * hz * t).sin() as f32;
                channels[0][i] = x;
                channels[1][i] = x;
            }
            Chunk { frame, channels }
        })
    }

    #[test]
    fn edge_trigger_starts_each_sweep_at_the_same_phase() {
        let mut signal = Signal::new(FS);
        let settings = ScopeSettings {
            trigger: Trigger::Edge,
            level: 0.25,
            ..ScopeSettings::default()
        };
        let sweep = sweep_frames(settings.division, FS);
        let hz = 440.0;
        let mut phases = Vec::new();
        for chunk in sine(hz, 0.8, 1_000_000, 400) {
            signal.push(&chunk);
            if signal.end > 1_000_000 + 2 * sweep {
                let start = sweep_start(&signal, &settings, sweep);
                assert!(start + sweep <= signal.end, "a whole sweep after it");
                phases.push((start as f64 * hz / FS).fract());
            }
        }
        let crossing = (0.25f64 / 0.8).asin() / std::f64::consts::TAU;
        let sample = hz / FS;
        for phase in phases {
            assert!(
                (crossing..crossing + sample).contains(&phase),
                "{phase} within a sample after the crossing at {crossing}",
            );
        }
    }

    #[test]
    fn edge_trigger_runs_free_without_an_edge_and_respects_the_hysteresis() {
        let mut signal = Signal::new(FS);
        let settings = ScopeSettings {
            trigger: Trigger::Edge,
            level: 0.5,
            ..ScopeSettings::default()
        };
        let sweep = sweep_frames(settings.division, FS);
        // Wiggles of ±0.004 about the level never arm it.
        let mut chunk = Chunk {
            frame: 0,
            channels: [[0.0; CHUNK]; 2],
        };
        for n in 0..100u64 {
            chunk.frame = n * CHUNK as u64;
            for (i, x) in chunk.channels[0].iter_mut().enumerate() {
                *x = 0.5 + if i % 2 == 0 { 0.004 } else { -0.004 };
            }
            signal.push(&chunk);
        }
        assert_eq!(
            sweep_start(&signal, &settings, sweep),
            signal.end - sweep,
            "free"
        );
    }

    #[test]
    fn bar_trigger_takes_the_latest_bar_start() {
        let mut signal = Signal::new(FS);
        for chunk in sine(100.0, 0.5, 0, 100) {
            signal.push(&chunk);
        }
        let sweep = 480;
        let at = |frame, beat| Beat {
            frame,
            bar: 0,
            beat,
        };
        signal
            .beats
            .extend([at(5000, 0), at(5300, 1), at(5500, 0), at(5600, 1)]);
        let bars = ScopeSettings {
            trigger: Trigger::Bar,
            ..ScopeSettings::default()
        };
        let beats = ScopeSettings {
            trigger: Trigger::Beat,
            ..bars.clone()
        };
        assert_eq!(signal.end, 6400);
        assert_eq!(sweep_start(&signal, &bars, sweep), 5500);
        assert_eq!(sweep_start(&signal, &beats, sweep), 5600);
        signal.beats.retain(|beat| beat.frame < 5440);
        assert_eq!(
            sweep_start(&signal, &bars, sweep),
            6400 - 480,
            "none in a sweep's time"
        );
    }

    #[test]
    fn a_gap_in_the_chunks_is_silence() {
        let mut signal = Signal::new(FS);
        let mut chunks = sine(1000.0, 0.5, 0, 4);
        signal.push(&chunks.next().unwrap());
        signal.push(&chunks.nth(2).unwrap());
        assert_eq!(signal.end, 4 * CHUNK as u64);
        assert!((CHUNK..3 * CHUNK).all(|frame| signal.at(frame as u64).iter().all(|&x| x == 0.0)));
        assert!(signal.at(3 * CHUNK as u64 + 1)[0].abs() > 0.01);
    }

    #[test]
    fn spectrum_of_a_sine_peaks_in_its_bin() {
        let mut signal = Signal::new(FS);
        for chunk in sine(1000.0, 0.5, 0, 100) {
            signal.push(&chunk);
        }
        let mut spectrum = Spectrum::new();
        spectrum.update(&signal, &[Trace::Mid]);
        let levels = &spectrum.levels[0];
        let peak = (0..levels.len())
            .max_by(|&a, &b| levels[a].total_cmp(&levels[b]))
            .unwrap();
        assert_eq!(peak, (1000.0 * WINDOW as f64 / FS).round() as usize);
        // Half scale is −6 dB, less the window's scalloping a third of a bin off.
        assert!((-7.5..=-5.5).contains(&levels[peak]), "{}", levels[peak]);
    }

    #[test]
    fn saved_scope_reads_back() {
        let state = ScopeState {
            point: TapPoint::Pre(StripId::Node(NodeId(7))),
            settings: ScopeSettings {
                view: View::Spectrum,
                ..ScopeSettings::default()
            },
            rect: Rect::from_min_size(Pos2::new(10.0, 20.0), vec2(300.0, 200.0)),
        };
        let text = ron::to_string(&state).unwrap();
        assert_eq!(ron::from_str::<ScopeState>(&text).unwrap(), state);
    }
}
