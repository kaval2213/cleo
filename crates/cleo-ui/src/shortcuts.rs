//! The keyboard's actions: the key map, the routing after the widgets, a held arrow's repeat and
//! the key map editor.

use crate::dialogs::{self, Buttons};
use crate::keys;
use crate::strings::Strings;
use egui::{Context, Event, Grid, Id, Key, KeyboardShortcut, Label, Modifiers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    PlayStop,
    Record,
    ToStart,
    Back,
    Forward,
    Loop,
    MuteBars,
    Static,
    Delete,
    Left,
    Right,
    Up,
    Down,
    New,
    Open,
    Save,
    SaveAs,
    SongProperties,
    Quit,
    Undo,
    Redo,
    SelectAll,
    Settings,
    Help,
    /// Fixed to the system's keys, not in the map.
    Cut,
    Copy,
    Paste,
}

impl Action {
    /// The key map editor's rows.
    pub const MAPPED: [Self; 24] = [
        Self::PlayStop,
        Self::Record,
        Self::ToStart,
        Self::Back,
        Self::Forward,
        Self::Loop,
        Self::MuteBars,
        Self::Static,
        Self::Delete,
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
        Self::New,
        Self::Open,
        Self::Save,
        Self::SaveAs,
        Self::SongProperties,
        Self::Quit,
        Self::Undo,
        Self::Redo,
        Self::SelectAll,
        Self::Settings,
        Self::Help,
    ];

    /// The catalogue key of its name.
    pub fn name(self) -> &'static str {
        match self {
            Self::PlayStop => keys::ACTION_PLAY_STOP,
            Self::Record => keys::ACTION_RECORD,
            Self::ToStart => keys::ACTION_TO_START,
            Self::Back => keys::ACTION_BACK,
            Self::Forward => keys::ACTION_FORWARD,
            Self::Loop => keys::ACTION_LOOP,
            Self::MuteBars => keys::ACTION_MUTE_BARS,
            Self::Static => keys::ACTION_STATIC,
            Self::Delete => keys::ACTION_DELETE,
            Self::Left => keys::ACTION_LEFT,
            Self::Right => keys::ACTION_RIGHT,
            Self::Up => keys::ACTION_UP,
            Self::Down => keys::ACTION_DOWN,
            Self::New => keys::ACTION_NEW,
            Self::Open => keys::ACTION_OPEN,
            Self::Save => keys::ACTION_SAVE,
            Self::SaveAs => keys::ACTION_SAVE_AS,
            Self::SongProperties => keys::ACTION_SONG_PROPERTIES,
            Self::Quit => keys::ACTION_QUIT,
            Self::Undo => keys::ACTION_UNDO,
            Self::Redo => keys::ACTION_REDO,
            Self::SelectAll => keys::ACTION_SELECT_ALL,
            Self::Settings => keys::ACTION_SETTINGS,
            Self::Help => keys::ACTION_HELP,
            Self::Cut => keys::ACTION_CUT,
            Self::Copy => keys::ACTION_COPY,
            Self::Paste => keys::ACTION_PASTE,
        }
    }

    fn repeats(self) -> bool {
        matches!(self, Self::Left | Self::Right | Self::Up | Self::Down)
    }
}

/// A key and its modifiers, Mod being Cmd on macOS and Ctrl elsewhere, so a map moves between
/// systems.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub key: Key,
    #[serde(default)]
    pub command: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
}

impl Shortcut {
    const fn bare(key: Key) -> Self {
        Self {
            key,
            command: false,
            shift: false,
            alt: false,
        }
    }

    const fn command(key: Key) -> Self {
        Self {
            command: true,
            ..Self::bare(key)
        }
    }

    /// `None` with a modifier the map cannot name: Ctrl on macOS.
    pub fn pressed(modifiers: Modifiers, key: Key) -> Option<Self> {
        let extra_ctrl = modifiers.ctrl && (modifiers.mac_cmd || !modifiers.command);
        (!extra_ctrl).then_some(Self {
            key,
            command: modifiers.command,
            shift: modifiers.shift,
            alt: modifiers.alt,
        })
    }

    /// As the system writes it: "Ctrl+Shift+S", "⇧⌘S".
    pub fn text(self, ctx: &Context) -> String {
        let modifiers = Modifiers {
            alt: self.alt,
            shift: self.shift,
            command: self.command,
            ..Modifiers::NONE
        };
        ctx.format_shortcut(&KeyboardShortcut::new(modifiers, self.key))
    }
}

/// The shortcuts of each action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KeyMap(BTreeMap<Action, Vec<Shortcut>>);

impl Default for KeyMap {
    fn default() -> Self {
        use Shortcut as S;
        let shift = |shortcut: Shortcut| Shortcut {
            shift: true,
            ..shortcut
        };
        Self(BTreeMap::from([
            (Action::PlayStop, vec![S::bare(Key::Space)]),
            // egui has no key for the original's keypad *.
            (Action::Record, vec![S::bare(Key::R)]),
            (Action::ToStart, vec![S::bare(Key::W)]),
            (Action::Back, vec![S::bare(Key::B)]),
            (Action::Forward, vec![S::bare(Key::F)]),
            (Action::Loop, vec![S::bare(Key::L)]),
            (Action::MuteBars, vec![S::bare(Key::M)]),
            (Action::Static, vec![S::bare(Key::S)]),
            (Action::Delete, vec![S::bare(Key::Delete)]),
            (Action::Left, vec![S::bare(Key::ArrowLeft)]),
            (Action::Right, vec![S::bare(Key::ArrowRight)]),
            (Action::Up, vec![S::bare(Key::ArrowUp)]),
            (Action::Down, vec![S::bare(Key::ArrowDown)]),
            (Action::New, vec![S::command(Key::N)]),
            (Action::Open, vec![S::command(Key::O)]),
            (Action::Save, vec![S::command(Key::S)]),
            (Action::SaveAs, vec![shift(S::command(Key::S))]),
            (Action::SongProperties, vec![S::command(Key::I)]),
            (Action::Quit, vec![S::command(Key::Q)]),
            (Action::Undo, vec![S::command(Key::Z)]),
            (
                Action::Redo,
                vec![S::command(Key::Y), shift(S::command(Key::Z))],
            ),
            (Action::SelectAll, vec![S::command(Key::A)]),
            (Action::Settings, vec![S::command(Key::Comma)]),
            (Action::Help, vec![S::bare(Key::F1)]),
        ]))
    }
}

impl KeyMap {
    pub fn action(&self, shortcut: Shortcut) -> Option<Action> {
        (self.0.iter())
            .find(|(_, shortcuts)| shortcuts.contains(&shortcut))
            .map(|(&action, _)| action)
    }

    pub fn shortcuts(&self, action: Action) -> &[Shortcut] {
        self.0.get(&action).map_or(&[], Vec::as_slice)
    }

    /// Makes `shortcut` the action's only one; `Err` with the action that holds it.
    pub fn set(&mut self, action: Action, shortcut: Shortcut) -> Result<(), Action> {
        match self.action(shortcut) {
            Some(holder) if holder != action => Err(holder),
            _ => {
                self.0.insert(action, vec![shortcut]);
                Ok(())
            }
        }
    }
}

/// A held key's steps: one on the press, then after `DELAY` one every `INTERVAL`, by the clock
/// and not by frames.
#[derive(Clone, Copy)]
pub struct Repeat {
    pressed: Instant,
    /// Since the press's.
    repeats: u32,
}

impl Repeat {
    pub const DELAY: Duration = Duration::from_millis(500);
    pub const INTERVAL: Duration = Duration::from_millis(50);

    /// The press's step is the caller's.
    pub fn new(pressed: Instant) -> Self {
        Self {
            pressed,
            repeats: 0,
        }
    }

    /// The steps due by `now` and not yet taken, and when the next one is due.
    pub fn due(&mut self, now: Instant) -> (u32, Instant) {
        let held = now.saturating_duration_since(self.pressed);
        let due = held.checked_sub(Self::DELAY).map_or(0, |past| {
            1 + (past.as_nanos() / Self::INTERVAL.as_nanos()) as u32
        });
        let steps = due - self.repeats;
        self.repeats = due;
        (steps, self.pressed + Self::DELAY + Self::INTERVAL * due)
    }
}

/// The routing of the keys the widgets left: a bare key acts only with no widget focused (so
/// Space presses a focused button), a Mod shortcut unless a text field has focus; on the press,
/// never on the release or the system's key repeat.
#[derive(Default)]
pub struct Shortcuts {
    held: Option<(Key, Action, Repeat)>,
    shifted: bool,
}

impl Shortcuts {
    /// The last arrow was pressed with Shift, to step further; its repeats too.
    pub fn shifted(&self) -> bool {
        self.shifted
    }

    /// This frame's actions; called after every widget is drawn.
    pub fn take(&mut self, ctx: &Context, map: &KeyMap) -> Vec<Action> {
        let focused = ctx.memory(|memory| memory.focused().is_some());
        let typing = ctx.text_edit_focused();
        let now = Instant::now();
        let mut actions = Vec::new();
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    // egui-winit's, from Mod+X, C, V and Windows' Shift+Delete, Ctrl+Insert,
                    // Shift+Insert.
                    Event::Cut if !typing => actions.push(Action::Cut),
                    Event::Copy if !typing => actions.push(Action::Copy),
                    Event::Paste(_) if !typing => actions.push(Action::Paste),
                    &Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } => {
                        let Some(shortcut) = Shortcut::pressed(modifiers, key) else {
                            continue;
                        };
                        let free = if shortcut.command { !typing } else { !focused };
                        // Shift+arrows step further: the arrow's action, which reads Shift.
                        let action = map.action(shortcut).or_else(|| {
                            let unshifted = Shortcut {
                                shift: false,
                                ..shortcut
                            };
                            (shortcut.shift.then(|| map.action(unshifted)).flatten())
                                .filter(|action| action.repeats())
                        });
                        if let (true, Some(action)) = (free, action) {
                            actions.push(action);
                            if action.repeats() {
                                self.shifted = shortcut.shift;
                                self.held = Some((key, action, Repeat::new(now)));
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some((key, _, _)) = self.held
                && (focused || !input.key_down(key))
            {
                self.held = None;
            }
        });
        if let Some((_, action, repeat)) = &mut self.held {
            let (steps, next) = repeat.due(now);
            actions.extend((0..steps).map(|_| *action));
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
        actions
    }
}

/// The key map editor (the shell's Settings opens it): click a row, press the new key; a key
/// another action holds is refused, naming it. Edits apply at once.
#[derive(Default)]
pub struct KeyMapEditor {
    waiting: Option<Action>,
    /// The last refused key and the action holding it.
    refused: Option<(Shortcut, Action)>,
}

impl KeyMapEditor {
    /// True once closed.
    pub fn show(&mut self, ctx: &Context, strings: &Strings, map: &mut KeyMap) -> bool {
        let id = Id::unique("key map");
        let closed = dialogs::modal(ctx, strings, id, false, &Buttons::ok(strings), |ui| {
            if let Some(action) = self.waiting {
                self.take_key(ui.ctx(), map, action);
            }
            ui.heading(strings.get(keys::KEY_MAP));
            Grid::new("key map rows").num_columns(2).show(ui, |ui| {
                for action in Action::MAPPED {
                    ui.label(strings.get(action.name()));
                    let text = if self.waiting == Some(action) {
                        strings.get(keys::KEY_MAP_PRESS)
                    } else {
                        let shortcuts = map.shortcuts(action).iter();
                        let texts: Vec<_> = shortcuts.map(|shortcut| shortcut.text(ctx)).collect();
                        texts.join(", ")
                    };
                    if ui.button(text).clicked() {
                        self.waiting = Some(action);
                        self.refused = None;
                    }
                    ui.end_row();
                }
            });
            if let Some((shortcut, holder)) = self.refused {
                let text = strings.format(
                    keys::KEY_MAP_TAKEN,
                    &[
                        ("key", shortcut.text(ctx).into()),
                        ("action", strings.get(holder.name()).into()),
                    ],
                );
                ui.add(Label::new(text).wrap());
            }
            if ui.button(strings.get(keys::KEY_MAP_RESET)).clicked() {
                *map = KeyMap::default();
                self.waiting = None;
                self.refused = None;
            }
        });
        closed.is_some()
    }

    /// The first key pressed, taken before the dialog's own keys; Escape stops waiting.
    fn take_key(&mut self, ctx: &Context, map: &mut KeyMap, action: Action) {
        let pressed = ctx.input_mut(|input| {
            let index = input.events.iter().position(|event| {
                matches!(
                    event,
                    Event::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })?;
            match input.events.remove(index) {
                Event::Key { key, modifiers, .. } => Some((key, modifiers)),
                _ => None,
            }
        });
        let Some((key, modifiers)) = pressed else {
            return;
        };
        self.waiting = None;
        if key == Key::Escape {
            return;
        }
        if let Some(shortcut) = Shortcut::pressed(modifiers, key)
            && let Err(holder) = map.set(action, shortcut)
        {
            self.refused = Some((shortcut, holder));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::TextEdit;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    #[derive(Default)]
    struct Window {
        shortcuts: Shortcuts,
        map: KeyMap,
        text: String,
        pressed: u32,
        actions: Vec<Action>,
    }

    /// A text field and a button, then the routing, as the app runs it.
    fn window() -> Harness<'static, Window> {
        Harness::new_ui_state(
            |ui, window: &mut Window| {
                let label = ui.label("Name");
                let field = TextEdit::singleline(&mut window.text).id(Id::unique("field"));
                ui.add(field).labelled_by(label.id);
                if ui.button("Press").clicked() {
                    window.pressed += 1;
                }
                let actions = window.shortcuts.take(ui.ctx(), &window.map);
                window.actions.extend(actions);
            },
            Window::default(),
        )
    }

    fn focus(harness: &mut Harness<'_, Window>, label: &str) {
        harness.get_by_label(label).focus();
        harness.run();
    }

    fn type_key(harness: &Harness<'_, Window>, key: Key, text: &str) {
        harness.key_press(key);
        harness.event(Event::Text(text.to_owned()));
    }

    fn field<'h>(harness: &'h Harness<'_, Window>) -> egui_kittest::Node<'h> {
        harness.get_by_role(egui::accesskit::Role::TextInput)
    }

    #[test]
    fn c_x_v_without_mod_do_nothing() {
        let mut harness = window();
        harness.run();
        for key in [Key::C, Key::X, Key::V] {
            harness.key_press(key);
        }
        harness.run();
        assert_eq!(harness.state().actions, []);
        for event in [Event::Copy, Event::Cut, Event::Paste("x".to_owned())] {
            harness.event(event);
        }
        harness.run();
        assert_eq!(
            harness.state().actions,
            [Action::Copy, Action::Cut, Action::Paste],
            "Mod+C, X, V with nothing focused"
        );

        harness.state_mut().actions.clear();
        harness.state_mut().text = "abc".to_owned();
        field(&harness).focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.event(Event::Cut);
        harness.run();
        assert_eq!(harness.state().text, "", "Mod+X cuts the field's text");
        harness.event(Event::Paste("xyz".to_owned()));
        harness.run();
        assert_eq!(harness.state().text, "xyz", "Mod+V pastes into it");
        assert!(
            harness.state().actions.is_empty(),
            "the clipboard untouched"
        );
    }

    #[test]
    fn delete_and_arrows_go_to_the_focused_widget_first() {
        let mut harness = window();
        harness.state_mut().text = "abc".to_owned();
        harness.run();
        field(&harness).focus();
        harness.run();
        harness.key_press(Key::ArrowLeft);
        harness.key_press(Key::Delete);
        harness.run();
        assert_eq!(harness.state().text, "ab", "the caret moved, then Delete");
        assert_eq!(harness.state().actions, [], "the field took them");

        focus(&mut harness, "Press");
        harness.key_press(Key::Delete);
        harness.key_press(Key::ArrowUp);
        harness.run();
        assert_eq!(harness.state().actions, [], "a focused button");

        harness.key_press(Key::Escape);
        harness.run();
        harness.key_press(Key::Delete);
        harness.key_press(Key::ArrowUp);
        harness.run();
        assert_eq!(harness.state().actions, [Action::Delete, Action::Up]);
    }

    #[test]
    fn space_plays_only_with_nothing_focused() {
        let mut harness = window();
        harness.run();
        harness.key_press(Key::Space);
        harness.run();
        assert_eq!(harness.state().actions, [Action::PlayStop]);

        harness.state_mut().actions.clear();
        focus(&mut harness, "Press");
        harness.key_press(Key::Space);
        harness.run();
        assert_eq!(harness.state().pressed, 1, "the button is pressed");
        assert_eq!(harness.state().actions, []);

        field(&harness).focus();
        harness.run();
        for (key, text) in [
            (Key::B, "b"),
            (Key::F, "f"),
            (Key::W, "w"),
            (Key::L, "l"),
            (Key::R, "r"),
            (Key::Space, " "),
        ] {
            type_key(&harness, key, text);
        }
        harness.run();
        assert_eq!(harness.state().text, "bfwlr ");
        assert_eq!(harness.state().actions, []);
    }

    #[test]
    fn focused_text_field_takes_m_s_and_mod_a() {
        let mut harness = window();
        harness.run();
        field(&harness).focus();
        harness.run();
        type_key(&harness, Key::M, "m");
        type_key(&harness, Key::S, "s");
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.event(Event::Text("x".to_owned()));
        harness.run();
        assert_eq!(harness.state().text, "x", "Mod+A selected the text");
        assert_eq!(harness.state().actions, []);

        harness.key_press(Key::Escape);
        harness.run();
        harness.key_press(Key::M);
        harness.key_press(Key::S);
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.run();
        assert_eq!(
            harness.state().actions,
            [Action::MuteBars, Action::Static, Action::SelectAll]
        );
    }

    #[test]
    fn shortcut_acts_on_the_press_only() {
        let mut harness = window();
        harness.run();
        harness.key_down(Key::L);
        harness.run();
        harness.event(Event::Key {
            key: Key::L,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        });
        harness.run();
        harness.key_up(Key::L);
        harness.run();
        assert_eq!(harness.state().actions, [Action::Loop]);
    }

    #[test]
    fn held_arrow_repeats_by_the_clock() {
        let ms = Duration::from_millis;
        let pressed = Instant::now();
        // One poll a millisecond and one poll at the end give the same steps.
        let mut every = Repeat::new(pressed);
        let polled: u32 = (0..=1000).map(|t| every.due(pressed + ms(t)).0).sum();
        assert_eq!(Repeat::new(pressed).due(pressed + ms(1000)).0, polled);
        let mut repeat = Repeat::new(pressed);
        assert_eq!(repeat.due(pressed + ms(499)), (0, pressed + ms(500)));
        assert_eq!(repeat.due(pressed + ms(500)), (1, pressed + ms(550)));
        assert_eq!(repeat.due(pressed + ms(549)), (0, pressed + ms(550)));
        assert_eq!(repeat.due(pressed + ms(550)), (1, pressed + ms(600)));
        assert_eq!(repeat.due(pressed + ms(1000)), (9, pressed + ms(1050)));
    }

    #[test]
    fn held_arrow_steps_on_its_press_and_stops_on_its_release() {
        let mut harness = window();
        harness.run();
        harness.key_down(Key::ArrowRight);
        harness.run();
        assert_eq!(harness.state().actions, [Action::Right], "one step at once");
        let output = &harness.output().viewport_output[&egui::ViewportId::ROOT];
        assert!(
            output.repaint_delay <= Repeat::DELAY,
            "woken for the repeat"
        );
        harness.key_up(Key::ArrowRight);
        harness.run();
        assert!(harness.state().shortcuts.held.is_none());
    }

    fn editor() -> Harness<'static, (KeyMapEditor, KeyMap, bool)> {
        let strings = Strings::english();
        Harness::new_ui_state(
            move |ui, (editor, map, closed): &mut (KeyMapEditor, KeyMap, bool)| {
                *closed |= editor.show(ui.ctx(), &strings, map);
            },
            (KeyMapEditor::default(), KeyMap::default(), false),
        )
    }

    #[test]
    fn key_map_editor_refuses_a_taken_key_naming_its_action() {
        let mut harness = editor();
        harness.run();
        harness.get_by_label("Ctrl+Z").click();
        harness.run();
        harness.key_press(Key::Space);
        harness.run();
        assert!(
            harness
                .query_by_label("Space is taken by Play or stop.")
                .is_some()
        );
        let map = &harness.state().1;
        assert_eq!(map, &KeyMap::default(), "nothing changed");

        harness.get_by_label("Ctrl+Z").click();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::U);
        harness.run();
        let map = &harness.state().1;
        assert_eq!(map.shortcuts(Action::Undo), [Shortcut::command(Key::U)]);
        assert!(!harness.state().2, "the editor stays open");

        harness.get_by_label("Ctrl+U").click();
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().2, "Escape stops the wait only");
        harness.get_by_label("Reset").click();
        harness.run();
        assert_eq!(harness.state().1, KeyMap::default());
        harness.key_press(Key::Escape);
        harness.run();
        assert!(harness.state().2, "then Escape closes");
    }

    #[test]
    fn map_saved_on_one_system_reads_on_another() {
        let mut map = KeyMap::default();
        map.set(Action::Undo, Shortcut::command(Key::U)).unwrap();
        let saved = ron::to_string(&map).unwrap();
        assert!(
            !saved.contains("ctrl") && !saved.contains("mac_cmd"),
            "{saved}"
        );
        let read: KeyMap = ron::from_str(&saved).unwrap();
        assert_eq!(read, map);
        let windows = Modifiers::CTRL | Modifiers::COMMAND;
        let macos = Modifiers::MAC_CMD | Modifiers::COMMAND;
        for modifiers in [windows, macos] {
            let pressed = Shortcut::pressed(modifiers, Key::U).unwrap();
            assert_eq!(read.action(pressed), Some(Action::Undo), "{modifiers:?}");
        }
        assert_eq!(
            Shortcut::pressed(Modifiers::CTRL, Key::U),
            None,
            "macOS' Ctrl is no Mod"
        );
    }
}
