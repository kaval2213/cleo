//! Modal dialogs inside the main window: messages, value fields and progress.

use crate::browser::module_name;
use crate::keys;
use crate::strings::Strings;
use crate::theme;
use crate::widgets;
use cleo_model::Error;
use cleo_modules::atlante_sysex::{self, Warning};
use cleo_theory::romantext::{SkipReason, Skipped};
use egui::os::OperatingSystem;
use egui::{
    Align, Align2, Button, Context, FontId, Id, Key, Label, Layout, Modal, Modifiers, ProgressBar,
    Response, Role, Sense, Shape, Stroke, TextEdit, Ui, WidgetInfo, pos2, vec2,
};
use egui_extras::{Column, TableBuilder};
use fluent_bundle::FluentValue;
use std::ops::RangeInclusive;
use std::path::Path;

/// Every dialog's width.
const WIDTH: f32 = 400.0;
const ICON: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Information,
    Question,
    Warning,
    Error,
}

/// A dialog's buttons by their answers.
pub struct Buttons<A> {
    /// The default button, pressed by Enter.
    pub affirmative: (String, A),
    /// In the order they stand beside each other; a destructive one is among them.
    pub others: Vec<(String, A)>,
    /// What closing the dialog without a button answers.
    pub cancel: A,
}

impl Buttons<()> {
    pub fn ok(strings: &Strings) -> Self {
        Self {
            affirmative: (strings.get(keys::OK), ()),
            others: Vec::new(),
            cancel: (),
        }
    }
}

/// A message the window shows until it is dismissed.
#[derive(Debug, PartialEq, Eq)]
pub struct Notice {
    pub kind: Kind,
    pub text: String,
    /// The system's or the reader's reason a file operation failed.
    pub reason: Option<String>,
}

impl Notice {
    pub fn failure(strings: &Strings, error: &Error) -> Self {
        let (text, reason) = failure(strings, error);
        Self {
            kind: Kind::Error,
            text,
            reason,
        }
    }

    pub fn format_failure(strings: &Strings, error: &cleo_formats::Error) -> Self {
        let (text, reason) = format_failure(strings, error);
        Self {
            kind: Kind::Error,
            text,
            reason,
        }
    }

    /// `Some` once it is dismissed.
    pub fn show(&self, ctx: &Context, strings: &Strings) -> Option<()> {
        message(
            ctx,
            strings,
            Id::unique("notice"),
            self.kind,
            &self.text,
            self.reason.as_deref(),
            &Buttons::ok(strings),
        )
    }
}

/// A message of `kind` with its icon; the answer of a pressed button, or `buttons.cancel` when
/// closed by its close button, Escape or a click outside it.
pub fn message<A: Copy>(
    ctx: &Context,
    strings: &Strings,
    id: Id,
    kind: Kind,
    text: &str,
    reason: Option<&str>,
    buttons: &Buttons<A>,
) -> Option<A> {
    modal(ctx, strings, id, true, buttons, |ui| {
        ui.horizontal_top(|ui| {
            icon(ui, strings, kind);
            ui.vertical(|ui| {
                ui.add(Label::new(text).wrap());
                if let Some(reason) = reason {
                    ui.add(Label::new(reason).wrap());
                }
            });
        });
    })
}

/// `content` above `buttons`; the answer of a pressed button, or `buttons.cancel` when closed by
/// its close button, Escape or, if `outside_cancels`, a click outside it.
pub fn modal<A: Copy>(
    ctx: &Context,
    strings: &Strings,
    id: Id,
    outside_cancels: bool,
    buttons: &Buttons<A>,
    content: impl FnOnce(&mut Ui),
) -> Option<A> {
    let shown = Modal::new(id).show(ctx, |ui| {
        ui.set_width(WIDTH);
        let mut answer = None;
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if close_button(ui, strings).clicked() {
                answer = Some(buttons.cancel);
            }
        });
        content(ui);
        ui.add_space(8.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (label, value, default) in ordered(ui.ctx().os(), buttons).into_iter().rev() {
                let mut button = Button::new(label);
                if default {
                    button = button.fill(ui.visuals().selection.bg_fill);
                }
                if ui.add(button).clicked() {
                    answer = Some(value);
                }
            }
        });
        answer
    });
    let top = shown.is_top_modal && !shown.any_popup_open;
    let key = |key| top && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    // A focused button takes Enter itself, before this.
    shown.inner.or_else(|| {
        if key(Key::Escape) || (outside_cancels && shown.backdrop_response.clicked()) {
            Some(buttons.cancel)
        } else if key(Key::Enter) {
            Some(buttons.affirmative.1)
        } else {
            None
        }
    })
}

/// The modal progress of a job that has done the share `done` of its work; true when it is
/// cancelled by Cancel, its close button or Escape, which only a job that `can_stop` offers.
pub fn progress(
    ctx: &Context,
    strings: &Strings,
    id: Id,
    text: &str,
    done: f32,
    can_stop: bool,
) -> bool {
    let shown = Modal::new(id).show(ctx, |ui| {
        ui.set_width(WIDTH);
        let mut cancel = false;
        if can_stop {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                cancel = close_button(ui, strings).clicked();
            });
        }
        ui.add(Label::new(text).wrap());
        ui.add(ProgressBar::new(done).show_percentage());
        if can_stop {
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                cancel |= ui.button(strings.get(keys::CANCEL)).clicked();
            });
        }
        cancel
    });
    let escape = || ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    shown.inner || (can_stop && shown.is_top_modal && escape())
}

/// `label` and a number field that takes a typed value on Enter or when it loses focus (read
/// as Enter value reads it): a non-number restores `value`, a number out of `range` is clamped. True when `value` changed.
pub fn value_field(ui: &mut Ui, label: &str, value: &mut f64, range: RangeInclusive<f64>) -> bool {
    let parse = |text: &str| widgets::parse_number(text, None);
    let Some(typed) = typed_field(ui, label, value.to_string(), 80.0, parse) else {
        return false;
    };
    let typed = typed.clamp(*range.start(), *range.end());
    let changed = typed.total_cmp(value).is_ne();
    *value = typed;
    changed
}

/// `label` and a field showing `shown`, keeping the typed text while it has focus; the typed
/// text parsed when it loses focus (Enter included), `None` when it does not parse, which
/// restores `shown`.
pub(crate) fn typed_field<T>(
    ui: &mut Ui,
    label: &str,
    shown: String,
    width: f32,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Option<T> {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        let id = ui.make_persistent_id(label.id);
        let typed = ui.data(|data| data.get_temp::<String>(id));
        let mut text = typed.unwrap_or(shown);
        let field = TextEdit::singleline(&mut text).id(id).desired_width(width);
        let response = ui.add(field).labelled_by(label.id);
        if response.has_focus() {
            ui.data_mut(|data| data.insert_temp(id, text));
            return None;
        }
        // Kept through the frame that loses focus: egui may run that frame's pass twice.
        if !response.lost_focus() {
            ui.data_mut(|data| data.remove::<String>(id));
            return None;
        }
        parse(&text)
    })
    .inner
}

/// `(label, answer, default)` from left to right: the affirmative first on Windows, last
/// elsewhere (GNOME's order on Linux).
fn ordered<A: Copy>(os: OperatingSystem, buttons: &Buttons<A>) -> Vec<(&str, A, bool)> {
    let (label, answer) = &buttons.affirmative;
    let affirmative = (label.as_str(), *answer, true);
    let others = (buttons.others.iter()).map(|(label, answer)| (label.as_str(), *answer, false));
    if os == OperatingSystem::Windows {
        std::iter::once(affirmative).chain(others).collect()
    } else {
        others.chain(std::iter::once(affirmative)).collect()
    }
}

fn close_button(ui: &mut Ui, strings: &Strings) -> Response {
    let label = strings.get(keys::CLOSE);
    let response = ui.add(Button::new("×").frame(false)).on_hover_text(&label);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    response
}

fn icon(ui: &mut Ui, strings: &Strings, kind: Kind) {
    let (rect, response) = ui.allocate_exact_size(vec2(ICON, ICON), Sense::hover());
    let palette = theme::palette(ui);
    let (colour, glyph, key) = match kind {
        Kind::Information => (palette.accent, "i", keys::INFORMATION),
        Kind::Question => (palette.accent, "?", keys::QUESTION),
        Kind::Warning => (palette.warning, "!", keys::WARNING),
        Kind::Error => (palette.error, "!", keys::ERROR),
    };
    let stroke = Stroke::new(2.0, colour);
    let painter = ui.painter();
    let mut centre = rect.center();
    if kind == Kind::Warning {
        let corners = vec![
            pos2(rect.center().x, rect.top() + 1.0),
            pos2(rect.right() - 1.0, rect.bottom() - 2.0),
            pos2(rect.left() + 1.0, rect.bottom() - 2.0),
        ];
        painter.add(Shape::closed_line(corners, stroke));
        centre.y += 3.0;
    } else {
        painter.circle_stroke(centre, ICON / 2.0 - 1.0, stroke);
    }
    let font = FontId::proportional(16.0);
    painter.text(centre, Align2::CENTER_CENTER, glyph, font, colour);
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, strings.get(key)));
}

/// A failure's text and its reason.
fn failure(strings: &Strings, error: &Error) -> (String, Option<String>) {
    let path = |path: &Path| ("path", FluentValue::from(path.display().to_string()));
    let text = |key, args: &[(&str, FluentValue<'_>)]| strings.format(key, args);
    match error {
        Error::SendLoop => (strings.get(keys::ERROR_SEND_LOOP), None),
        Error::Write { path: file, source } => (
            text(keys::ERROR_WRITE, &[path(file)]),
            Some(source.to_string()),
        ),
        Error::Read { path: file, source } => (
            text(keys::ERROR_READ, &[path(file)]),
            Some(source.to_string()),
        ),
        Error::NotASong { path: file } => (text(keys::ERROR_NOT_A_SONG, &[path(file)]), None),
        Error::NotAPreset { path: file } => (text(keys::ERROR_NOT_A_PRESET, &[path(file)]), None),
        Error::OtherModule {
            path: file,
            found,
            expected,
        } => (
            text(
                keys::ERROR_OTHER_MODULE,
                &[
                    path(file),
                    ("found", module_name(strings, found).into()),
                    ("expected", module_name(strings, expected).into()),
                ],
            ),
            None,
        ),
        Error::NewerVersion {
            path: file,
            found,
            supported,
        } => (
            text(
                keys::ERROR_NEWER_VERSION,
                &[
                    path(file),
                    ("found", found.to_string().into()),
                    ("supported", supported.to_string().into()),
                ],
            ),
            None,
        ),
        Error::Damaged { path: file, reason } => (
            text(keys::ERROR_DAMAGED_SONG, &[path(file)]),
            Some(reason.clone()),
        ),
        Error::Format(error) => format_failure(strings, error),
        Error::NoNotes => (strings.get(keys::ERROR_NO_NOTES), None),
        Error::FifthVoice { track, bar, key } => (
            text(
                keys::ERROR_FIFTH_VOICE,
                &[
                    ("track", track.as_str().into()),
                    ("bar", bar_name(*bar).into()),
                    ("note", note_name(*key).into()),
                ],
            ),
            None,
        ),
        Error::BelowC0 { track, bar, key } => (
            text(
                keys::ERROR_BELOW_C0,
                &[
                    ("track", track.as_str().into()),
                    ("bar", bar_name(*bar).into()),
                    ("note", note_name(*key).into()),
                ],
            ),
            None,
        ),
        Error::NoFreePattern { bar } => (
            text(
                keys::ERROR_NO_FREE_PATTERN,
                &[("bar", bar_name(*bar).into())],
            ),
            None,
        ),
        Error::NoVoice {
            path: file,
            warnings,
        } => (
            text(keys::ERROR_NO_VOICE, &[path(file)]),
            Some(sysex_warnings(strings, warnings)),
        ),
    }
}

/// Atlante's import's warnings, a line each.
pub(crate) fn sysex_warnings(strings: &Strings, warnings: &[Warning]) -> String {
    let lines: Vec<String> = (warnings.iter())
        .map(|warning| {
            let (key, args): (_, Vec<(&str, FluentValue<'_>)>) = match warning {
                Warning::BareData { bytes } => {
                    (keys::SYSEX_BARE_DATA, vec![("bytes", bytes.into())])
                }
                Warning::Skipped { message } => {
                    (keys::SYSEX_SKIPPED, vec![("message", message.into())])
                }
                Warning::TrailingBytes { message, bytes } => (
                    keys::SYSEX_TRAILING_BYTES,
                    vec![("message", message.into()), ("bytes", bytes.into())],
                ),
                Warning::Truncated {
                    message,
                    bytes,
                    size,
                    voices,
                } => (
                    keys::SYSEX_TRUNCATED,
                    vec![
                        ("message", message.into()),
                        ("bytes", bytes.into()),
                        ("size", size.into()),
                        ("voices", voices.into()),
                    ],
                ),
                Warning::NoChecksum { message } => {
                    (keys::SYSEX_NO_CHECKSUM, vec![("message", message.into())])
                }
                Warning::Checksum {
                    message,
                    found,
                    expected,
                } => (
                    keys::SYSEX_CHECKSUM,
                    vec![
                        ("message", message.into()),
                        ("found", found.into()),
                        ("expected", expected.into()),
                    ],
                ),
                Warning::Clamped {
                    message,
                    voice,
                    index,
                    value,
                    range,
                } => {
                    let parameter = atlante_sysex::control(*index).map_or_else(
                        || {
                            let character = index - atlante_sysex::CONTROLS + 1;
                            strings
                                .format(keys::SYSEX_NAME_CHARACTER, &[("index", character.into())])
                        },
                        |desc| strings.get(desc.name),
                    );
                    let set = (*value).clamp(*range.start(), *range.end());
                    (
                        keys::SYSEX_CLAMPED,
                        vec![
                            ("message", message.into()),
                            ("voice", voice.into()),
                            ("parameter", parameter.into()),
                            ("value", value.into()),
                            ("low", range.start().into()),
                            ("high", range.end().into()),
                            ("set", set.into()),
                        ],
                    )
                }
            };
            strings.format(key, &args)
        })
        .collect();
    lines.join("\n")
}

fn format_failure(strings: &Strings, error: &cleo_formats::Error) -> (String, Option<String>) {
    use cleo_formats::Error;
    let path = |path: &Path| ("path", FluentValue::from(path.display().to_string()));
    let text = |key, args: &[(&str, FluentValue<'_>)]| strings.format(key, args);
    match error {
        Error::Io { path: file, source } => (
            text(keys::ERROR_FILE, &[path(file)]),
            Some(source.to_string()),
        ),
        Error::UnknownFormat { path: file } => {
            (text(keys::ERROR_UNKNOWN_FORMAT, &[path(file)]), None)
        }
        Error::Damaged {
            path: file,
            format,
            reason,
        } => (
            text(
                keys::ERROR_DAMAGED_FILE,
                &[path(file), ("format", format.to_string().into())],
            ),
            Some(reason.clone()),
        ),
        Error::Unsupported {
            path: file,
            format,
            coding,
        } => (
            text(
                keys::ERROR_UNSUPPORTED,
                &[
                    path(file),
                    ("format", format.to_string().into()),
                    ("coding", coding.as_str().into()),
                ],
            ),
            None,
        ),
        Error::NoMp3Encoder => (strings.get(keys::ERROR_NO_MP3_ENCODER), None),
        Error::Encoder { program, reason } => (
            text(
                keys::ERROR_MP3_ENCODER,
                &[("program", program.display().to_string().into())],
            ),
            Some(reason.clone()),
        ),
    }
}

/// What the Skipped dialog asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SkippedAnswer {
    Close,
    Copy,
}

/// The information message after a `RomanText` import of `bars` bars that left out
/// `skipped`, listed in a table in its order.
pub(crate) fn skipped(
    ctx: &Context,
    strings: &Strings,
    bars: u16,
    skipped: &[Skipped],
) -> Option<SkippedAnswer> {
    let buttons = Buttons {
        affirmative: (strings.get(keys::OK), SkippedAnswer::Close),
        others: vec![(strings.get(keys::SKIPPED_COPY), SkippedAnswer::Copy)],
        cancel: SkippedAnswer::Close,
    };
    let args = [("bars", bars.into()), ("skipped", skipped.len().into())];
    let text = strings.format(keys::SKIPPED, &args);
    modal(ctx, strings, Id::unique("skipped"), true, &buttons, |ui| {
        ui.horizontal_top(|ui| {
            icon(ui, strings, Kind::Information);
            ui.add(Label::new(text).wrap());
        });
        TableBuilder::new(ui)
            .striped(true)
            .max_scroll_height(240.0)
            .column(Column::auto())
            .column(Column::remainder().clip(true))
            .column(Column::auto())
            .header(20.0, |mut row| {
                for key in [
                    keys::SKIPPED_LINE,
                    keys::SKIPPED_TOKEN,
                    keys::SKIPPED_REASON,
                ] {
                    row.col(|ui| {
                        ui.strong(strings.get(key));
                    });
                }
            })
            .body(|mut body| {
                for part in skipped {
                    body.row(18.0, |mut row| {
                        row.col(|ui| {
                            ui.label(part.line.to_string());
                        });
                        row.col(|ui| {
                            ui.add(Label::new(&part.token).truncate());
                        });
                        row.col(|ui| {
                            ui.label(skip_reason(strings, part.reason));
                        });
                    });
                }
            });
    })
}

/// Copy's text: a line each, "line 12: `||:`: repeat mark".
pub(crate) fn skipped_text(strings: &Strings, skipped: &[Skipped]) -> String {
    let line = |part: &Skipped| {
        let args = [
            ("line", part.line.into()),
            ("token", part.token.as_str().into()),
            ("reason", skip_reason(strings, part.reason).into()),
        ];
        strings.format(keys::SKIPPED_COPIED, &args)
    };
    skipped.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn skip_reason(strings: &Strings, reason: SkipReason) -> String {
    strings.get(match reason {
        SkipReason::Tag => keys::SKIP_TAG,
        SkipReason::TimeSignature => keys::SKIP_TIME_SIGNATURE,
        SkipReason::Variant => keys::SKIP_VARIANT,
        SkipReason::RepeatEnding => keys::SKIP_REPEAT_ENDING,
        SkipReason::MeasureNumber => keys::SKIP_MEASURE_NUMBER,
        SkipReason::Copy => keys::SKIP_COPY,
        SkipReason::Mark => keys::SKIP_MARK,
        SkipReason::OptionalKey => keys::SKIP_OPTIONAL_KEY,
        SkipReason::KeySignature => keys::SKIP_KEY_SIGNATURE,
        SkipReason::Key => keys::SKIP_KEY,
        SkipReason::Beat => keys::SKIP_BEAT,
        SkipReason::Pivot => keys::SKIP_PIVOT,
        SkipReason::Figure => keys::SKIP_FIGURE,
    })
}

/// A bar counted from 0 as the sequencer shows it, `group:bar` from `1:1`.
pub(crate) fn bar_name(bar: u16) -> String {
    format!("{}:{}", bar / 4 + 1, bar % 4 + 1)
}

/// A MIDI key's name, key 60 `C4`.
pub(crate) fn note_name(key: u8) -> String {
    format!("{}{}", pitch_name(key), i32::from(key / 12) - 1)
}

/// A key's pitch class, key 0 and 60 `C`.
pub(crate) fn pitch_name(key: u8) -> &'static str {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    NAMES[usize::from(key % 12)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Reply {
        Save,
        DontSave,
        Cancel,
    }

    fn save_buttons() -> Buttons<Reply> {
        Buttons {
            affirmative: ("Save".to_owned(), Reply::Save),
            others: vec![
                ("Don't save".to_owned(), Reply::DontSave),
                ("Cancel".to_owned(), Reply::Cancel),
            ],
            cancel: Reply::Cancel,
        }
    }

    /// A harness showing a question of `kind` with the save buttons, and its answer.
    fn question(kind: Kind) -> Harness<'static, Option<Reply>> {
        let strings = Strings::english();
        let buttons = save_buttons();
        Harness::new_ui_state(
            move |ui, answer: &mut Option<Reply>| {
                let id = Id::unique("question");
                if let Some(reply) = message(ui.ctx(), &strings, id, kind, "Save?", None, &buttons)
                {
                    *answer = Some(reply);
                }
            },
            None,
        )
    }

    #[test]
    fn escape_cancels_every_dialog_kind() {
        for kind in [
            Kind::Information,
            Kind::Question,
            Kind::Warning,
            Kind::Error,
        ] {
            let mut harness = question(kind);
            harness.run();
            harness.key_press(Key::Escape);
            harness.run();
            assert_eq!(*harness.state(), Some(Reply::Cancel), "{kind:?}");
        }

        let strings = Strings::english();
        let buttons = save_buttons();
        let mut harness = Harness::new_ui_state(
            move |ui, answer: &mut Option<Reply>| {
                let id = Id::unique("fields");
                if let Some(reply) = modal(ui.ctx(), &strings, id, false, &buttons, |ui| {
                    ui.label("Tempo");
                }) {
                    *answer = Some(reply);
                }
            },
            None,
        );
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert_eq!(*harness.state(), Some(Reply::Cancel), "a dialog of fields");

        let strings = Strings::english();
        let mut harness = Harness::new_ui_state(
            move |ui, cancelled: &mut bool| {
                *cancelled |= progress(
                    ui.ctx(),
                    &strings,
                    Id::unique("progress"),
                    "Export",
                    0.5,
                    true,
                );
            },
            false,
        );
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert!(*harness.state(), "a progress");
    }

    #[test]
    fn close_button_and_a_click_outside_a_message_cancel() {
        let mut harness = question(Kind::Question);
        harness.run();
        harness.get_by_label("Close").click();
        harness.run();
        assert_eq!(*harness.state(), Some(Reply::Cancel), "the close button");

        let mut harness = question(Kind::Question);
        harness.run();
        harness.hover_at(pos2(2.0, 2.0));
        harness.drag_at(pos2(2.0, 2.0));
        harness.drop_at(pos2(2.0, 2.0));
        harness.run();
        assert_eq!(*harness.state(), Some(Reply::Cancel), "a click outside");
    }

    #[test]
    fn message_kinds_have_their_icons() {
        for (kind, label) in [
            (Kind::Information, "Information"),
            (Kind::Question, "Question"),
            (Kind::Warning, "Warning"),
            (Kind::Error, "Error"),
        ] {
            let mut harness = question(kind);
            harness.run();
            let icon = harness.get_by_label(label);
            assert_eq!(icon.accesskit_node().role(), Role::Image, "{kind:?}");
        }
    }

    #[test]
    fn buttons_follow_the_platform_order() {
        for (os, order) in [
            (OperatingSystem::Windows, ["Save", "Don't save", "Cancel"]),
            (OperatingSystem::Mac, ["Don't save", "Cancel", "Save"]),
            (OperatingSystem::Nix, ["Don't save", "Cancel", "Save"]),
        ] {
            let mut harness = question(Kind::Question);
            harness.ctx.set_os(os);
            harness.run();
            let left = |label| harness.get_by_label(label).rect().left();
            let lefts = order.map(left);
            assert!(lefts.is_sorted(), "{os:?}: {order:?} at {lefts:?}");
            harness.key_press(Key::Enter);
            harness.run();
            assert_eq!(*harness.state(), Some(Reply::Save), "{os:?}: Enter saves");
        }
    }

    #[test]
    fn progress_shows_the_work_done() {
        let strings = Strings::english();
        let done = std::rc::Rc::new(Cell::new(0.25));
        let shown = std::rc::Rc::clone(&done);
        let mut harness = Harness::new_ui(move |ui| {
            progress(
                ui.ctx(),
                &strings,
                Id::unique("progress"),
                "Export",
                shown.get(),
                true,
            );
        });
        for share in [0.25, 0.5] {
            done.set(share);
            harness.run();
            let bar = || harness.get_by_role(Role::ProgressIndicator);
            let value = bar().accesskit_node().numeric_value();
            assert_eq!(value, Some(f64::from(share) * 100.0));
            let output = &harness.output().viewport_output[&egui::ViewportId::ROOT];
            assert_eq!(
                output.repaint_delay,
                std::time::Duration::MAX,
                "no motion at {share}"
            );
        }
    }

    #[test]
    fn non_number_restores_the_value_field() {
        let mut harness = Harness::new_ui_state(
            |ui, value: &mut f64| {
                value_field(ui, "Tempo", value, 10.0..=400.0);
                ui.add(Button::new("Elsewhere"));
            },
            120.0,
        );
        for (typed, value) in [
            ("abc", 120.0),
            ("500", 400.0),
            ("5", 10.0),
            (" 99,5 ", 99.5),
        ] {
            let field = harness.get_by_role(Role::TextInput);
            field.focus();
            harness.run();
            harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
            harness.get_by_role(Role::TextInput).type_text(typed);
            harness.run();
            harness.key_press(Key::Enter);
            harness.run();
            assert_eq!(*harness.state(), value, "{typed:?} and Enter");
            let shown = harness.get_by_role(Role::TextInput).value();
            assert_eq!(shown.as_deref(), Some(value.to_string().as_str()));
        }

        harness.get_by_role(Role::TextInput).focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.get_by_role(Role::TextInput).type_text("200");
        harness.run();
        harness.get_by_label("Elsewhere").click();
        harness.run();
        assert_eq!(*harness.state(), 200.0, "focus loss confirms");
    }

    #[test]
    fn names_follow_the_sequencer_and_the_key_column() {
        assert_eq!(bar_name(0), "1:1");
        assert_eq!(bar_name(5), "2:2");
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(12), "C0");
        assert_eq!(note_name(0), "C-1");
        assert_eq!(note_name(127), "G9");
    }
}
