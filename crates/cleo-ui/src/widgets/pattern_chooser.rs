//! The pattern chooser: 64 patterns as a letter and two digits under the pattern's name, or 8
//! in a row. A click selects, at once while stopped and from the next bar start while playing;
//! the playing pattern is lit and a queued one blinks with its own name.

use super::led::blink;
use super::{ECHO, FRAME};
use crate::keys;
use crate::strings::Strings;
use cleo_engine::{NodeId, StripId};
use cleo_model::Model;
use cleo_model::clipboard::Owner;
use egui::{Button, Response, RichText, Role, Ui, WidgetInfo};

const NAME_SIZE: f32 = 20.0;
/// The 64 layout's columns: the label's key and placeable, and the patterns a step of the
/// column moves. A click changes the column's part of the queued pattern, else of the playing.
const COLUMNS: [(&str, &str, u8); 3] = [
    (keys::PATTERN_LETTER, "letter", 16),
    (keys::PATTERN_FIRST_DIGIT, "digit", 4),
    (keys::PATTERN_SECOND_DIGIT, "digit", 1),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Letters A–D and two digits 1–4 under the name, Clear and Restore below them.
    Banks,
    /// Eight numbered buttons in a row.
    Row,
}

/// "A11" for pattern 0 to "D44" for 63: the letter is the pattern's 16, the digits its 4 and 1.
pub fn pattern_name(pattern: u8) -> String {
    let letter = char::from(b'A' + pattern / 16);
    format!("{letter}{}{}", pattern / 4 % 4 + 1, pattern % 4 + 1)
}

/// The patterns shown: the playing one, the queued one and whether the queued one is lit now.
struct Shown {
    playing: u8,
    queued: Option<u8>,
    blink: bool,
}

impl Shown {
    fn lit(&self, pattern: u8) -> bool {
        (pattern == self.playing) || (self.blink && (self.queued == Some(pattern)))
    }
}

pub fn pattern_chooser(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    layout: Layout,
) -> Response {
    let id = ui.make_persistent_id(("pattern chooser", uid));
    let shown = shown(ui, model, uid, id);
    let mut selected = None;
    let mut clear = false;
    let mut restore = false;
    let inner = ui.vertical(|ui| {
        let mut responses = Vec::new();
        match layout {
            Layout::Banks => {
                let name = match shown.queued {
                    Some(queued) if shown.blink => queued,
                    _ => shown.playing,
                };
                let name = RichText::new(pattern_name(name))
                    .monospace()
                    .size(NAME_SIZE);
                ui.label(name);
                ui.horizontal(|ui| {
                    let base = shown.queued.unwrap_or(shown.playing);
                    for (key, arg, step) in COLUMNS {
                        let part = |pattern: u8| pattern / step % 4;
                        ui.vertical(|ui| {
                            for i in 0..4 {
                                let text = match arg {
                                    "letter" => char::from(b'A' + i).to_string(),
                                    _ => (i + 1).to_string(),
                                };
                                let label = strings.format(key, &[(arg, text.clone().into())]);
                                let lit = (part(shown.playing) == i)
                                    || (shown.blink && (shown.queued.map(part) == Some(i)));
                                let response = button(ui, &text, &label, lit);
                                if response.clicked() {
                                    selected = Some(base - part(base) * step + i * step);
                                }
                                responses.push(response);
                            }
                        });
                    }
                });
                ui.horizontal(|ui| {
                    let response = ui.button(strings.get(keys::PATTERN_CLEAR));
                    clear = response.clicked();
                    responses.push(response);
                    let response = ui.button(strings.get(keys::PATTERN_RESTORE));
                    restore = response.clicked();
                    responses.push(response);
                });
            }
            Layout::Row => {
                ui.horizontal(|ui| {
                    for pattern in 0..8 {
                        let text = (pattern + 1).to_string();
                        let label = strings
                            .format(keys::PATTERN_NUMBER, &[("number", text.clone().into())]);
                        let response = button(ui, &text, &label, shown.lit(pattern));
                        if response.clicked() {
                            selected = Some(pattern);
                        }
                        responses.push(response);
                    }
                });
            }
        }
        responses
    });
    let responses = inner.inner;
    if responses
        .iter()
        .any(|response| response.clicked() || response.has_focus())
    {
        model.set_owner(Some(Owner::Module(uid)));
    }
    if let Some(pattern) = selected {
        model.select_pattern(uid, pattern);
        let now = ui.input(|input| input.time);
        ui.data_mut(|data| data.insert_temp(id, Some((pattern, now))));
    }
    if clear {
        model.clear_pattern(uid, shown.playing);
    }
    if restore {
        model.reset_pattern(uid, shown.playing);
    }
    let track = model.song().track(uid).name.clone();
    let label = strings.format(keys::PATTERN_CHOOSER, &[("track", track.into())]);
    let response = inner.response;
    response.widget_info(|| WidgetInfo::labeled(Role::Group, true, &label));
    response
}

/// What the engine published, or the pattern just selected until the engine publishes it.
fn shown(ui: &Ui, model: &mut Model, uid: NodeId, id: egui::Id) -> Shown {
    let values = (model.values(StripId::Node(uid))).expect("a track's strip");
    let (mut playing, mut queued) = (values.pattern(), values.queued());
    let now = ui.input(|input| input.time);
    let sent: Option<(u8, f64)> = ui.data(|data| data.get_temp(id)).flatten();
    let published =
        |pattern| (queued == Some(pattern)) || (queued.is_none() && (playing == pattern));
    match sent {
        Some((pattern, at)) if (now - at <= ECHO) && !published(pattern) => {
            ui.ctx().request_repaint_after(FRAME);
            if model.remote().transport().playing() {
                queued = Some(pattern);
            } else {
                (playing, queued) = (pattern, None);
            }
        }
        Some(_) => ui.data_mut(|data| data.remove::<Option<(u8, f64)>>(id)),
        None => {}
    }
    let blink = queued.is_some() && blink(ui);
    Shown {
        playing,
        queued,
        blink,
    }
}

fn button(ui: &mut Ui, text: &str, label: &str, lit: bool) -> Response {
    let response = ui.add(Button::selectable(lit, text));
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, lit, label));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_run_from_a11_to_d44() {
        let names: Vec<_> = [0, 1, 4, 5, 16, 63].map(pattern_name).into();
        assert_eq!(names, ["A11", "A12", "A21", "A22", "B11", "D44"]);
    }
}
