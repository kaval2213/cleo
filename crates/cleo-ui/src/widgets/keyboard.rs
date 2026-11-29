//! An on-screen keyboard: white and black keys over whole octaves and a top C. Its keys are
//! numbered from 0, the lowest C, to `12 × octaves`, the top C; the caller maps them to notes.

use crate::theme;
use egui::{
    Color32, EventFilter, Key, Modifiers, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind,
    Ui, Vec2, WidgetInfo,
};
use std::collections::BTreeSet;

/// The most keys a latch holds: the Vocoder's voices.
pub const LATCH_MAX: usize = 8;
/// A black key's share of a white key's width and of the keyboard's height.
const BLACK_WIDTH: f32 = 0.6;
const BLACK_HEIGHT: f32 = 0.6;
/// An octave's white keys by semitone, and the white key each black key sits right of.
const WHITES: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const BLACKS: [(u8, u8); 5] = [(1, 0), (3, 1), (6, 3), (8, 4), (10, 5)];

/// What a click does, over the caller's keys.
pub enum Keys<'a> {
    /// A click toggles the key, a key past `LATCH_MAX` refused.
    Latch(&'a mut BTreeSet<u8>),
    /// A click or the left and right arrows choose the one key.
    Pick(&'a mut u8),
    /// The key under the pressed pointer sounds; the caller plays what `Played` reports.
    Play,
}

/// The keys a `Keys::Play` keyboard pressed and released this pass: moving the held pointer
/// to another key releases one and presses the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Played {
    pub pressed: Option<u8>,
    pub released: Option<u8>,
}

pub fn keyboard(
    ui: &mut Ui,
    label: &str,
    octaves: u8,
    keys: Keys<'_>,
    size: Vec2,
) -> (Response, Played) {
    let sense = match keys {
        Keys::Play => Sense::click_and_drag(),
        _ => Sense::click(),
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let at = |pointer: Option<Pos2>| pointer.and_then(|pointer| key_at(rect, octaves, pointer));
    let top = 12 * octaves;
    let mut played = Played::default();
    let lit: Vec<u8> = match keys {
        Keys::Latch(latched) => {
            if response.clicked()
                && let Some(key) = at(response.interact_pointer_pos())
                && (!latched.remove(&key))
                && (latched.len() < LATCH_MAX)
            {
                latched.insert(key);
            }
            response.widget_info(|| WidgetInfo::labeled(Role::Group, true, label));
            latched.iter().copied().collect()
        }
        Keys::Pick(picked) => {
            if response.clicked()
                && let Some(key) = at(response.interact_pointer_pos())
            {
                *picked = key;
            }
            if response.has_focus() {
                let arrows = EventFilter {
                    horizontal_arrows: true,
                    ..EventFilter::default()
                };
                ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, arrows));
                let consume = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
                if consume(Key::ArrowLeft) {
                    *picked = picked.saturating_sub(1);
                }
                if consume(Key::ArrowRight) {
                    *picked = (*picked + 1).min(top);
                }
            }
            let value = f64::from(*picked);
            response.widget_info(|| WidgetInfo::slider(true, value, label));
            vec![*picked]
        }
        Keys::Play => {
            let id = response.id.with("held");
            let held: Option<u8> = ui.data(|data| data.get_temp(id)).flatten();
            let now = if response.is_pointer_button_down_on() {
                at(response.interact_pointer_pos())
            } else {
                None
            };
            if held != now {
                played = Played {
                    pressed: now,
                    released: held,
                };
            } else if held.is_none() && response.clicked() {
                // Pressed and released within one pass.
                let key = at(response.interact_pointer_pos());
                played = Played {
                    pressed: key,
                    released: key,
                };
            }
            ui.data_mut(|data| data.insert_temp(id, now));
            response.widget_info(|| WidgetInfo::labeled(Role::Group, true, label));
            now.into_iter().collect()
        }
    };
    if ui.is_rect_visible(rect) {
        draw(ui, &response, octaves, &lit);
    }
    (response, played)
}

fn is_black(key: u8) -> bool {
    BLACKS.iter().any(|&(semitone, _)| semitone == key % 12)
}

/// Every key of the range, the black keys first: the order they lie in, top down.
fn top_down(octaves: u8) -> impl DoubleEndedIterator<Item = u8> {
    let (blacks, whites): (Vec<u8>, Vec<u8>) = (0..=12 * octaves).partition(|&key| is_black(key));
    blacks.into_iter().chain(whites)
}

/// Key `key`'s rectangle in a keyboard of `octaves` over `rect`.
fn key_rect(rect: Rect, octaves: u8, key: u8) -> Rect {
    let white = rect.width() / f32::from(7 * octaves + 1);
    let octave = f32::from(key / 12) * 7.0;
    let semitone = key % 12;
    if let Some(&(_, left)) = BLACKS.iter().find(|&&(black, _)| black == semitone) {
        let centre = rect.left() + (octave + f32::from(left) + 1.0) * white;
        let half = white * BLACK_WIDTH / 2.0;
        Rect::from_x_y_ranges(
            centre - half..=centre + half,
            rect.top()..=rect.top() + rect.height() * BLACK_HEIGHT,
        )
    } else {
        let index = (WHITES.iter().position(|&w| w == semitone)).expect("a white key") as f32;
        let left = rect.left() + (octave + index) * white;
        Rect::from_x_y_ranges(left..=left + white, rect.y_range())
    }
}

/// The key under `pointer`, none outside every key.
pub(super) fn key_at(rect: Rect, octaves: u8, pointer: Pos2) -> Option<u8> {
    top_down(octaves).find(|&key| key_rect(rect, octaves, key).contains(pointer))
}

fn draw(ui: &Ui, response: &Response, octaves: u8, lit: &[u8]) {
    let rect = response.rect;
    let painter = ui.painter();
    let accent = theme::palette(ui).accent;
    let edge = Stroke::new(1.0, Color32::from_gray(60));
    for key in top_down(octaves).rev() {
        let fill = match (lit.contains(&key), is_black(key)) {
            (true, _) => accent,
            (false, true) => Color32::from_gray(20),
            (false, false) => Color32::WHITE,
        };
        painter.rect(
            key_rect(rect, octaves, key),
            1.0,
            fill,
            edge,
            StrokeKind::Inside,
        );
    }
    if response.has_focus() {
        let focus = ui.visuals().selection.stroke;
        painter.rect_stroke(rect.expand(2.0), 2.0, focus, StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    const LABEL: &str = "Chord";
    const OCTAVES: u8 = 2;
    const TOP: u8 = 12 * OCTAVES;
    const SIZE: Vec2 = vec2(300.0, 60.0);

    #[derive(Default)]
    struct Bench {
        latched: BTreeSet<u8>,
        picked: u8,
        played: Vec<Played>,
    }

    fn harness(show: fn(&mut Ui, &mut Bench)) -> Harness<'static, Bench> {
        let mut harness = Harness::builder()
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(show, Bench::default());
        harness.run();
        harness
    }

    fn rect(harness: &Harness<'_, Bench>) -> Rect {
        harness.get_by_label(LABEL).rect()
    }

    fn button(harness: &mut Harness<'_, Bench>, pos: Pos2, pressed: bool) {
        harness.hover_at(pos);
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.run();
    }

    fn click(harness: &mut Harness<'_, Bench>, pos: Pos2) {
        button(harness, pos, true);
        button(harness, pos, false);
    }

    #[test]
    fn keyboard_hit_test_takes_the_key_under_the_pointer() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), SIZE);
        let white = SIZE.x / f32::from(7 * OCTAVES + 1);
        let below_blacks = rect.top() + SIZE.y * BLACK_HEIGHT + 1.0;
        let mut x = rect.left().floor() - 1.0;
        while x <= rect.right() + 1.0 {
            let lower = key_at(rect, OCTAVES, pos2(x, below_blacks));
            let column = ((x - rect.left()) / white).floor();
            let expected = ((0.0..=f32::from(7 * OCTAVES)).contains(&column)).then(|| {
                let column = column as u8;
                12 * (column / 7) + WHITES[usize::from(column % 7)]
            });
            // A column on a boundary takes either of its two keys.
            if (x - rect.left()) % white != 0.0 {
                assert_eq!(lower, expected, "below the black keys at {x}");
            }
            let upper = key_at(rect, OCTAVES, pos2(x, rect.top() + 1.0));
            if let Some(key) = upper {
                assert!(key <= TOP, "{key} at {x}");
                assert!(key_rect(rect, OCTAVES, key).contains(pos2(x, rect.top() + 1.0)));
            }
            x += 1.0;
        }
        // The original's E and B case: their top right is theirs, not the next octave's.
        for (key, name) in [(16, "the upper E"), (23, "the upper B"), (TOP, "the top C")] {
            let corner = key_rect(rect, OCTAVES, key).right_top() + vec2(-1.0, 1.0);
            assert_eq!(
                key_at(rect, OCTAVES, corner),
                Some(key),
                "{name}'s top right"
            );
        }
        for key in [1, 13, 22] {
            let centre = key_rect(rect, OCTAVES, key).center();
            assert_eq!(
                key_at(rect, OCTAVES, centre),
                Some(key),
                "the black key {key}"
            );
        }
        let outside = [
            rect.right_top() + vec2(1.0, 1.0),
            rect.left_top() - vec2(1.0, 0.0),
            rect.center_bottom() + vec2(0.0, 1.0),
        ];
        for pointer in outside {
            assert_eq!(key_at(rect, OCTAVES, pointer), None, "{pointer:?}");
        }
    }

    #[test]
    fn no_key_outside_the_range_is_latched() {
        let mut harness = harness(|ui, bench| {
            ui.horizontal(|ui| {
                let keys = Keys::Latch(&mut bench.latched);
                keyboard(ui, LABEL, OCTAVES, keys, SIZE);
                ui.add_space(50.0);
            });
        });
        let rect = rect(&harness);
        click(&mut harness, rect.right_top() + vec2(-1.0, 1.0));
        assert_eq!(harness.state().latched, BTreeSet::from([TOP]), "the top C");
        click(&mut harness, rect.right_center() + vec2(5.0, 0.0));
        assert_eq!(
            harness.state().latched,
            BTreeSet::from([TOP]),
            "right of the keys"
        );
        click(&mut harness, rect.right_top() + vec2(-1.0, 1.0));
        assert!(harness.state().latched.is_empty(), "a click toggles");
        let white = rect.width() / f32::from(7 * OCTAVES + 1);
        for column in 0..=LATCH_MAX {
            let x = rect.left() + (column as f32 + 0.5) * white;
            click(&mut harness, pos2(x, rect.bottom() - 2.0));
        }
        let latched = &harness.state().latched;
        assert_eq!(latched.len(), LATCH_MAX, "a ninth key refused");
        assert!(
            !latched.contains(&14),
            "the ninth white key, D, not latched"
        );
    }

    #[test]
    fn pick_mode_never_sets_a_note_outside_the_range() {
        let mut harness = harness(|ui, bench| {
            keyboard(ui, LABEL, OCTAVES, Keys::Pick(&mut bench.picked), SIZE);
        });
        let rect = rect(&harness);
        click(&mut harness, rect.right_top() + vec2(-1.0, 1.0));
        assert_eq!(harness.state().picked, TOP, "the top C's top right");
        harness.get_by_label(LABEL).focus();
        harness.run();
        harness.key_press(Key::ArrowRight);
        harness.run();
        assert_eq!(harness.state().picked, TOP, "no key past the top C");
        click(&mut harness, rect.left_bottom() + vec2(1.0, -1.0));
        assert_eq!(harness.state().picked, 0, "the lowest C");
        for key in [
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowRight,
            Key::ArrowLeft,
        ] {
            harness.key_press(key);
            harness.run();
        }
        assert_eq!(harness.state().picked, 1, "none below 0, then up one");
    }

    #[test]
    fn play_reports_the_key_pressed_and_released() {
        let mut harness = harness(|ui, bench| {
            let (_, played) = keyboard(ui, LABEL, OCTAVES, Keys::Play, SIZE);
            if played != Played::default() {
                bench.played.push(played);
            }
        });
        let rect = rect(&harness);
        let low = rect.left_bottom() + vec2(1.0, -1.0);
        let high = rect.right_bottom() + vec2(-1.0, -1.0);
        button(&mut harness, low, true);
        harness.hover_at(high);
        harness.run();
        button(&mut harness, high, false);
        let pressed = |key| Played {
            pressed: Some(key),
            released: None,
        };
        let moved = Played {
            pressed: Some(TOP),
            released: Some(0),
        };
        let released = Played {
            pressed: None,
            released: Some(TOP),
        };
        assert_eq!(harness.state().played, [pressed(0), moved, released]);
    }
}
