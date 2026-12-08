//! Atlante's panel in two rows: Pattern and Notes on top; the operator page below, folding as
//! Astolfo's: the Voice group with the pitch envelope and the algorithm's picture beside it,
//! six operator rows with OP1 on top, each with its envelope and scaling curve, the Function
//! strip. Every control is a step field showing the LCD's text, a switch an on and off button;
//! the header holds the voice's name, POLY MONO and TRANSPOSE.

use super::{Panels, ROLL_HEIGHT, foldable, group, index, param, pattern_group};
use crate::editors::note_roll;
use crate::keys;
use crate::strings::Strings;
use crate::theme;
use crate::widgets::{self, Param};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_module::Steps;
use cleo_modules::atlante_sysex::{lcd_byte, lcd_char};
use cleo_modules::{
    atlante_envelope, atlante_frequency, atlante_graph, atlante_layout, atlante_pitch_envelope,
    atlante_scaling,
};
use egui::{
    Align2, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, TextEdit, TextStyle, Ui, Vec2,
    pos2, vec2,
};

const ROLL_WIDTH: f32 = 600.0;
/// The name's characters.
const NAME: usize = 10;
/// The algorithm picture's cell, operator box and margins: above for the feedback's loop, below
/// for the output's bar.
const CELL: Vec2 = vec2(28.0, 22.0);
const BOX: Vec2 = vec2(18.0, 14.0);
const LOOP_ROOM: f32 = 6.0;
const BAR_ROOM: f32 = 8.0;
/// An envelope's or a scaling curve's drawing; the held key's gap in an envelope.
const DRAWING: Vec2 = vec2(110.0, 30.0);
const HELD_GAP: f32 = 8.0;
/// The drawings' attenuation axis: the hold is 89.9 dB under the full scale, the scaling's
/// largest 95.6 dB.
const FLOOR_DB: f64 = 96.0;
/// The pitch envelope's axis reaches at least this far either side of the key's pitch.
const PITCH_CENTS: f64 = 100.0;

/// The Voice group's lines.
const VOICE: &[&[&str]] = &[
    &["algorithm", "feedback", "osc-key-sync"],
    &[
        "lfo-wave",
        "lfo-speed",
        "lfo-delay",
        "lfo-pmd",
        "lfo-amd",
        "lfo-pms",
        "lfo-key-sync",
    ],
    &[
        "pitch-eg-r1",
        "pitch-eg-r2",
        "pitch-eg-r3",
        "pitch-eg-r4",
        "pitch-eg-l1",
        "pitch-eg-l2",
        "pitch-eg-l3",
        "pitch-eg-l4",
    ],
];

/// An operator row's four groups after its switch, by the field after `op<k>-`.
const OPERATOR: &[&[&str]] = &[
    &["mode", "coarse", "fine", "detune"],
    &["output-level", "key-velocity", "ams"],
    &["r1", "r2", "r3", "r4", "l1", "l2", "l3", "l4"],
    &[
        "breakpoint",
        "left-depth",
        "right-depth",
        "left-curve",
        "right-curve",
        "rate-scaling",
    ],
];

/// The Function strip's lines.
const FUNCTION: &[&[&str]] = &[
    &[
        "master-tune",
        "bend-range",
        "bend-step",
        "portamento-mode",
        "glissando",
        "portamento-time",
    ],
    &[
        "wheel-range",
        "wheel-pitch",
        "wheel-amp",
        "wheel-eg-bias",
        "foot-range",
        "foot-pitch",
        "foot-amp",
        "foot-eg-bias",
    ],
    &[
        "breath-range",
        "breath-pitch",
        "breath-amp",
        "breath-eg-bias",
        "aftertouch-range",
        "aftertouch-pitch",
        "aftertouch-amp",
        "aftertouch-eg-bias",
    ],
];

pub(super) fn panel(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    panels: &mut Panels,
    uid: NodeId,
) -> bool {
    ui.vertical(|ui| {
        let piano_roll = ui
            .horizontal_top(|ui| {
                pattern_group(ui, model, strings, uid);
                let roll = panels.note_rolls.entry(uid).or_default();
                group(ui, &strings.get(keys::GROUP_NOTES), |ui| {
                    let size = vec2(ROLL_WIDTH, ROLL_HEIGHT);
                    note_roll::show(ui, strings, roll, model, uid, size)
                })
            })
            .inner;
        foldable(ui, strings, panels, uid, |ui| {
            ui.vertical(|ui| operator_page(ui, model, strings, uid));
        });
        piano_roll
    })
    .inner
}

fn operator_page(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let params = model.song().track(uid).module.params();
    let pitch = atlante_pitch_envelope(params);
    let algorithm = params[index(model, uid, "algorithm")] as usize;
    let on = std::array::from_fn(|k| params[index(model, uid, &format!("op{}-on", k + 1))] >= 0.5);
    ui.horizontal_top(|ui| {
        let voice = strings.get(keys::GROUP_VOICE);
        lines(ui, model, strings, uid, &voice, VOICE, |ui| {
            pitch_picture(ui, &pitch);
        });
        let title = strings.format(keys::GROUP_ALGORITHM, &[("number", (algorithm + 1).into())]);
        group(ui, &title, |ui| algorithm_picture(ui, algorithm, on));
    });
    for k in 1..=6 {
        let title = strings.format(keys::GROUP_OPERATOR, &[("number", k.into())]);
        let params = model.song().track(uid).module.params();
        let envelope = atlante_envelope(params, k);
        let scaling = atlante_scaling(params, k);
        let breakpoint = params[index(model, uid, &format!("op{k}-breakpoint"))];
        group(ui, &title, |ui| {
            let on = param(model, uid, &format!("op{k}-on"), &title);
            widgets::switch(ui, model, strings, on);
            for (n, ids) in OPERATOR.iter().enumerate() {
                ui.separator();
                for id in *ids {
                    let id = format!("op{k}-{id}");
                    named_field(ui, model, strings, param(model, uid, &id, &title));
                }
                match n {
                    0 => {
                        ui.monospace(frequency(model, uid, k));
                    }
                    2 => envelope_picture(ui, &envelope),
                    3 => scaling_picture(ui, &scaling, breakpoint as usize + 21),
                    _ => {}
                }
            }
            ui.separator();
            ui.menu_button(strings.get(keys::ATLANTE_COPY), |ui| {
                for to in (1..=6).filter(|&to| to != k) {
                    let item = strings.format(keys::ATLANTE_COPY_TO, &[("number", to.into())]);
                    if ui.button(item).clicked() {
                        model.copy_envelope(uid, k, to);
                    }
                }
            });
        });
    }
    let function = strings.get(keys::GROUP_FUNCTION);
    lines(ui, model, strings, uid, &function, FUNCTION, |_| {});
}

/// A group titled `title` of these lines of controls, `end` after the last.
fn lines(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    title: &str,
    lines: &[&[&str]],
    end: impl FnOnce(&mut Ui),
) {
    group(ui, title, |ui| {
        ui.vertical(|ui| {
            for ids in lines {
                ui.horizontal(|ui| {
                    for id in *ids {
                        named_field(ui, model, strings, param(model, uid, id, title));
                    }
                });
            }
            ui.horizontal(end);
        });
    });
}

/// Algorithm `algorithm`'s (0–31) picture: each operator a numbered box in its cell, the
/// carriers on the bottom row over the output's bar, lines from each modulator down to its
/// targets, the feedback a loop from its source into its target; an operator off dimmed.
pub(crate) fn algorithm_picture(ui: &mut Ui, algorithm: usize, on: [bool; 6]) {
    let size = vec2(6.0 * CELL.x, LOOP_ROOM + 4.0 * CELL.y + BAR_ROOM);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let graph = atlante_graph(algorithm);
    let boxes = atlante_layout(algorithm).map(|(column, row)| {
        let centre = pos2(
            rect.left() + (column as f32 + 0.5) * CELL.x,
            rect.bottom() - BAR_ROOM - (row as f32 + 0.5) * CELL.y,
        );
        Rect::from_center_size(centre, BOX)
    });
    let colour = |k: usize| {
        if on[k] {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        }
    };
    let painter = ui.painter();
    let is_in = |set: u8, k: usize| (set >> k) & 1 == 1;
    for k in 0..6 {
        for j in (0..6).filter(|&j| is_in(graph.modulators[k], j)) {
            let ends = [boxes[j].center_bottom(), boxes[k].center_top()];
            painter.line_segment(ends, Stroke::new(1.0, colour(j)));
        }
    }
    let bar = rect.bottom() - BAR_ROOM / 2.0;
    let carriers: Vec<usize> = (0..6).filter(|&k| is_in(graph.carriers, k)).collect();
    for &k in &carriers {
        let top = boxes[k].center_bottom();
        painter.line_segment([top, pos2(top.x, bar)], Stroke::new(1.0, colour(k)));
    }
    let ends = carriers.iter().map(|&k| boxes[k].center().x);
    let (left, right) = ends.fold((f32::MAX, f32::MIN), |(l, r), x| (l.min(x), r.max(x)));
    let text = ui.visuals().text_color();
    painter.line_segment([pos2(left, bar), pos2(right, bar)], Stroke::new(1.0, text));
    if let Some((sources, target)) = graph.feedback {
        let into = boxes[target - 1];
        for j in (0..6).filter(|&j| is_in(sources, j)) {
            let beside = boxes[j].right().max(into.right()) + LOOP_ROOM / 2.0;
            let above = into.top() - LOOP_ROOM / 2.0;
            let from = boxes[j].right_center();
            let path = vec![
                from,
                pos2(beside, from.y),
                pos2(beside, above),
                pos2(into.center().x, above),
                into.center_top(),
            ];
            painter.add(Shape::line(path, Stroke::new(1.0, colour(j))));
        }
    }
    for (k, operator) in boxes.iter().enumerate() {
        painter.rect_stroke(
            *operator,
            0.0,
            Stroke::new(1.0, colour(k)),
            egui::StrokeKind::Inside,
        );
        let font = FontId::monospace(10.0);
        painter.text(
            operator.center(),
            Align2::CENTER_CENTER,
            k + 1,
            font,
            colour(k),
        );
    }
}

/// An operator's envelope, in dB under the full scale.
fn envelope_picture(ui: &mut Ui, stages: &[Vec<(f64, f64)>; 4]) {
    stage_picture(ui, stages, |db| (db / FLOOR_DB) as f32);
}

/// The pitch envelope in cents, the key's pitch in the middle.
fn pitch_picture(ui: &mut Ui, stages: &[Vec<(f64, f64)>; 4]) {
    let reach = (stages.iter().flatten())
        .map(|&(_, cents)| cents.abs())
        .fold(PITCH_CENTS, f64::max);
    stage_picture(ui, stages, |cents| (0.5 - cents / reach / 2.0) as f32);
}

/// Four stages' points, each stage `log2(1 + t / 1 ms)` wide, a gap for the held key before the
/// last; `down` gives a value's place from the top (0) to the bottom (1). The stage times under it.
fn stage_picture(ui: &mut Ui, stages: &[Vec<(f64, f64)>; 4], down: impl Fn(f64) -> f32) {
    ui.vertical(|ui| {
        let (rect, _) = ui.allocate_exact_size(DRAWING, Sense::hover());
        let times = stages
            .each_ref()
            .map(|points| points.last().map_or(0.0, |&(t, _)| t));
        let width = |t: f64| (1.0 + t * 1000.0).log2() as f32;
        let total: f32 = times.iter().map(|&t| width(t)).sum();
        let scale = if total > 0.0 {
            (rect.width() - HELD_GAP) / total
        } else {
            0.0
        };
        let mut start = rect.left();
        let mut points: Vec<Pos2> = Vec::new();
        for (stage, points_of) in stages.iter().enumerate() {
            if stage == 3 {
                start += HELD_GAP;
            }
            let at = |&(t, value): &(f64, f64)| {
                let y = rect.top() + down(value).clamp(0.0, 1.0) * rect.height();
                pos2(start + scale * width(t), y)
            };
            points.extend(points_of.iter().map(at));
            start += scale * width(times[stage]);
        }
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
        painter.add(Shape::line(
            points,
            Stroke::new(1.5, theme::palette(ui).accent),
        ));
        let text = times.map(seconds).join(" ");
        ui.label(RichText::new(text).small());
    });
}

/// A stage's time in two or three digits.
fn seconds(t: f64) -> String {
    match t {
        ..0.01 => format!("{:.1}ms", t * 1000.0),
        ..1.0 => format!("{:.0}ms", t * 1000.0),
        ..10.0 => format!("{t:.2}s"),
        ..100.0 => format!("{t:.1}s"),
        _ => format!("{t:.0}s"),
    }
}

/// An operator's level over the MIDI keys 0–127 in dB under the full scale, the breakpoint's
/// key marked.
fn scaling_picture(ui: &mut Ui, scaling: &[f64; 128], breakpoint: usize) {
    let (rect, _) = ui.allocate_exact_size(DRAWING, Sense::hover());
    let x = |key: usize| rect.left() + rect.width() * key as f32 / 128.0;
    let y = |db: f64| rect.top() + rect.height() * (db / FLOOR_DB).min(1.0) as f32;
    let points = (scaling.iter().enumerate())
        .flat_map(|(key, &db)| [pos2(x(key), y(db)), pos2(x(key + 1), y(db))])
        .collect();
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    let mark = x(breakpoint) + rect.width() / 256.0;
    let weak = Stroke::new(1.0, ui.visuals().weak_text_color());
    painter.vline(mark, rect.y_range(), weak);
    painter.add(Shape::line(
        points,
        Stroke::new(1.5, theme::palette(ui).accent),
    ));
}

/// The control's name, without its operator, then its field, or its switch for two unlabelled
/// steps.
fn named_field(ui: &mut Ui, model: &mut Model, strings: &Strings, param: Param<'_>) {
    let desc = widgets::desc_of(model.song(), param.strip, param.control);
    let name = strings.get(desc.name);
    let short = name.split_once(' ').filter(|(op, _)| op.starts_with("OP"));
    ui.label(short.map_or(name.as_str(), |(_, rest)| rest));
    if matches!(desc.steps, Steps::Count(2)) {
        widgets::switch(ui, model, strings, param);
    } else {
        widgets::field(ui, model, strings, param);
    }
}

/// Operator `k`'s frequency: RATIO's multiple or FIXED's Hz to four digits.
fn frequency(model: &Model, uid: NodeId, k: usize) -> String {
    let params = model.song().track(uid).module.params();
    let value = |field: &str| params[index(model, uid, &format!("op{k}-{field}"))] as u8;
    let shown = atlante_frequency(value("mode") == 1, value("coarse"), value("fine"));
    if value("mode") == 0 {
        return format!("×{shown:.2}");
    }
    let decimals = 3usize.saturating_sub(shown.log10().floor() as usize);
    format!("{shown:.decimals$} Hz")
}

/// The header's part of the page, right to left: TRANSPOSE, POLY MONO and NAME.
pub(crate) fn header(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    for id in ["transpose", "poly-mono"] {
        let param = Param::module(uid, index(model, uid, id), None);
        let desc = widgets::desc_of(model.song(), param.strip, param.control);
        if id == "poly-mono" {
            widgets::switch(ui, model, strings, param);
        } else {
            widgets::field(ui, model, strings, param);
        }
        ui.label(strings.get(desc.name));
    }
    name(ui, model, strings, uid);
}

/// The voice's name, typed: a character the LCD lacks becomes a space, more than ten are cut.
fn name(ui: &mut Ui, model: &mut Model, strings: &Strings, uid: NodeId) {
    let first = index(model, uid, "name-1");
    let params = model.song().track(uid).module.params();
    let mut text: String = (params[first..first + NAME].iter())
        .map(|&byte| lcd_char(byte as u8))
        .collect();
    let font = TextStyle::Monospace.resolve(ui.style());
    let width = (ui.painter())
        .layout_no_wrap("W".repeat(NAME), font, ui.visuals().text_color())
        .size()
        .x;
    let field = TextEdit::singleline(&mut text)
        .char_limit(NAME)
        .font(TextStyle::Monospace)
        .desired_width(width);
    let field = ui.add(field);
    let track = &model.song().track(uid).name;
    let label = format!("{track} · {}", strings.get(keys::ATLANTE_NAME));
    (ui.ctx()).accesskit_node_builder(field.id, |node| node.set_label(label.as_str()));
    if field.changed() {
        let bytes = (text.chars().map(lcd_byte)).chain(std::iter::repeat(b' '));
        for (at, byte) in (first..first + NAME).zip(bytes) {
            model.set_param(uid, at, f32::from(byte));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::circuit::tests::{TRACK, harness, index, param};
    use crate::Strings;
    use crate::app::tests::process;
    use crate::widgets::value_text;
    use cleo_modules::MODULE_TYPES;
    use egui::{Key, Modifiers, Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// Types `text` into the field labelled `label` through Enter value.
    fn enter(harness: &mut Harness<'static, crate::App>, label: &str, text: &str) {
        harness.get_by_role_and_label(Role::Slider, label).focus();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        harness
            .get_by_role_and_label(Role::TextInput, label)
            .type_text(text);
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
    }

    #[test]
    fn a_typed_value_takes_the_lcd_s_text_or_the_integer_clamped() {
        let mut engine = None;
        let mut harness = harness(&mut engine, "atlante");
        for (label, id, typed, value) in [
            ("OP1 · OP1 R1", "op1-r1", "150", 99.0),
            ("OP1 · OP1 R1", "op1-r1", "40", 40.0),
            ("OP3 · OP3 BREAK POINT", "op3-breakpoint", "C9", 99.0),
            ("OP3 · OP3 BREAK POINT", "op3-breakpoint", "c#3", 40.0),
            ("OP3 · OP3 BREAK POINT", "op3-breakpoint", "A−1", 0.0),
            ("OP2 · OP2 LEFT CURVE", "op2-left-curve", "+exp", 2.0),
            ("OP2 · OP2 DETUNE", "op2-detune", "-7", 0.0),
            ("Voice · ALGORITHM", "algorithm", "32", 31.0),
            ("Voice · LFO WAVE", "lfo-wave", "s/hold", 5.0),
            ("TRANSPOSE", "transpose", "C2", 12.0),
        ] {
            enter(&mut harness, &format!("{TRACK} · {label}"), typed);
            // The engine publishes the value, which the field shows from then on.
            process(&mut engine);
            assert_eq!(
                param(&mut harness, "atlante", id),
                value,
                "{typed} into {id}"
            );
        }
    }

    #[test]
    fn keys_show_in_yamaha_s_octaves() {
        let strings = Strings::english();
        let atlante = MODULE_TYPES.iter().find(|t| t.id == "atlante").unwrap();
        let text = |id: &str, value: f32| {
            value_text(&strings, &atlante.params[index("atlante", id)], value)
        };
        assert_eq!(text("op1-breakpoint", 0.0), "A−1");
        assert_eq!(text("op1-breakpoint", 39.0), "C3");
        assert_eq!(text("op1-breakpoint", 99.0), "C8");
        assert_eq!(text("transpose", 0.0), "C1");
        assert_eq!(text("transpose", 48.0), "C5");
    }

    #[test]
    fn voice_init_and_a_row_s_copy_are_named_undo_steps() {
        let mut engine = None;
        let mut harness = harness(&mut engine, "atlante");
        harness.get_by_label("VOICE INIT").click();
        harness.run();
        let label = |harness: &mut Harness<'static, crate::App>| {
            crate::tool_bar::undo_label(&Strings::english(), harness.state_mut().model_mut())
        };
        assert_eq!(label(&mut harness), "Undo Atlante: VOICE INIT");
        harness.get_all_by_label("copy").nth(1).unwrap().focus();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        harness
            .get_by_label("Copy envelope and scaling to OP 5")
            .click();
        harness.run();
        assert_eq!(
            label(&mut harness),
            "Undo Atlante: copy OP2 envelope to OP5"
        );
    }

    #[test]
    fn a_typed_name_keeps_the_lcd_s_characters_and_ten_of_them() {
        let mut engine = None;
        let mut harness = harness(&mut engine, "atlante");
        let label = format!("{TRACK} · NAME");
        harness
            .get_by_role_and_label(Role::TextInput, &label)
            .focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness
            .get_by_role_and_label(Role::TextInput, &label)
            .type_text("Ünï¥→ PIANO 12");
        harness.run();
        let name: Vec<u8> = (1..=10)
            .map(|n| param(&mut harness, "atlante", &format!("name-{n}")) as u8)
            .collect();
        assert_eq!(name, b" n \x5C\x7E PIAN");
    }
}
