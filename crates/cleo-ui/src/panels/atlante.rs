//! Atlante's panel in two rows: Pattern and Notes on top; the operator page below, folding as
//! Astolfo's: the Voice group, six operator rows with OP1 on top, the Function strip. Every
//! control is a step field showing the LCD's text, a switch an on and off button; the header
//! holds the voice's name, POLY MONO and TRANSPOSE.

use super::{Panels, ROLL_HEIGHT, foldable, group, index, param, pattern_group};
use crate::editors::note_roll;
use crate::keys;
use crate::strings::Strings;
use crate::widgets::{self, Param};
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_module::Steps;
use cleo_modules::atlante_frequency;
use cleo_modules::atlante_sysex::{lcd_byte, lcd_char};
use egui::{TextEdit, TextStyle, Ui, vec2};

const ROLL_WIDTH: f32 = 600.0;
/// The name's characters.
const NAME: usize = 10;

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
    lines(
        ui,
        model,
        strings,
        uid,
        &strings.get(keys::GROUP_VOICE),
        VOICE,
    );
    for k in 1..=6 {
        let title = strings.format(keys::GROUP_OPERATOR, &[("number", k.into())]);
        group(ui, &title, |ui| {
            let on = param(model, uid, &format!("op{k}-on"), &title);
            widgets::switch(ui, model, strings, on);
            for (n, ids) in OPERATOR.iter().enumerate() {
                ui.separator();
                for id in *ids {
                    let id = format!("op{k}-{id}");
                    named_field(ui, model, strings, param(model, uid, &id, &title));
                }
                if n == 0 {
                    ui.monospace(frequency(model, uid, k));
                }
            }
        });
    }
    lines(
        ui,
        model,
        strings,
        uid,
        &strings.get(keys::GROUP_FUNCTION),
        FUNCTION,
    );
}

/// A group titled `title` of these lines of controls.
fn lines(
    ui: &mut Ui,
    model: &mut Model,
    strings: &Strings,
    uid: NodeId,
    title: &str,
    lines: &[&[&str]],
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
        });
    });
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
