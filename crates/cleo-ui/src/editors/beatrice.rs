//! Beatrice's window: her pattern chooser, the chord wheel in fifths, the step column with
//! its octave LEDs.

use crate::keys;
use crate::strings::Strings;
use crate::theme::palette;
use crate::tool_bar::{LAST, key_name};
use crate::widgets::{Chooser, Layout, pattern_chooser};
use cleo_model::{Model, Step};
use egui::{
    Align2, Color32, Context, EventFilter, FontId, Id, Key, Modifiers, Pos2, Rect, Response, Role,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, Window, pos2, vec2,
};
use std::f32::consts::TAU;

/// The wheel's outer radius, where its rings meet, and its middle's.
const OUTER: f32 = 48.0;
const RING: f32 = 32.0;
const MIDDLE: f32 = 16.0;
const GAP: f32 = 8.0;
/// A step's row height, its name's width and its LED's.
const ROW: f32 = 12.0;
const NAME: f32 = 32.0;
const LED: f32 = 14.0;
/// A wheel sector's arc in polygons.
const ARCS: usize = 6;

/// What the window keeps between frames.
#[derive(Default)]
pub(crate) struct BeatriceWindow {
    pub(crate) open: bool,
    selected: usize,
    /// A press set a chord; its release advances the selection.
    set_by_press: bool,
}

/// The floating window over her selected pattern; the step edits are not undo steps.
pub(crate) fn window(
    ctx: &Context,
    model: &mut Model,
    strings: &Strings,
    beatrice: &mut BeatriceWindow,
) {
    let mut open = beatrice.open;
    Window::new(strings.get(keys::BEATRICE))
        .open(&mut open)
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                pattern_chooser(ui, model, strings, Chooser::Beatrice, Layout::Banks);
                // Read after the chooser, so a pattern change shows and is edited at once.
                let transport = model.remote().transport();
                let (playing, position) =
                    (transport.playing(), transport.position().clamp(0.0, LAST));
                let song = &model.song().beatrice;
                let (bar, half) = (position as usize, usize::from(position.fract() >= 0.5));
                let playing = (playing && (song.pattern_at(bar) == song.pattern))
                    .then(|| 2 * (bar % 4) + half);
                let pattern = usize::from(song.pattern);
                let before = song.patterns[pattern];
                let mut steps = before;
                view(ui, strings, beatrice, &mut steps, playing);
                for (index, (step, old)) in steps.into_iter().zip(before).enumerate() {
                    if step != old {
                        model.set_beatrice_step(pattern, index, step);
                    }
                }
            });
        });
    beatrice.open = open;
}

/// The wheel and the steps of one pattern, the `playing` step lit.
pub(crate) fn view(
    ui: &mut Ui,
    strings: &Strings,
    beatrice: &mut BeatriceWindow,
    steps: &mut [Step; 8],
    playing: Option<usize>,
) {
    ui.horizontal(|ui| {
        let (wheel_rect, _) = ui.allocate_exact_size(Vec2::splat(2.0 * OUTER), Sense::hover());
        ui.add_space(GAP);
        let (column_rect, _) = ui.allocate_exact_size(vec2(NAME + LED, 8.0 * ROW), Sense::hover());
        let wheel_id = ui.scope_id().with("beatrice wheel");
        let wheel = ui.interact(wheel_rect, wheel_id, Sense::click());
        let column = ui.interact(
            column_rect,
            ui.scope_id().with("beatrice steps"),
            Sense::click(),
        );
        wheel_input(ui, &wheel, beatrice, steps);
        if column.clicked()
            && let Some(pos) = column.interact_pointer_pos()
        {
            let row = (((pos.y - column_rect.top()) / ROW) as usize).min(7);
            if pos.x < column_rect.left() + NAME {
                beatrice.selected = row;
            } else {
                steps[row].octave = !steps[row].octave;
            }
        }
        if wheel.clicked() || column.clicked() {
            ui.memory_mut(|memory| memory.request_focus(wheel_id));
        }
        if wheel.has_focus() {
            keyboard(ui, wheel_id, beatrice, steps);
        }
        let hovered = (wheel.hover_pos()).and_then(|pos| chord_at(pos - wheel_rect.center()));
        draw_wheel(ui, wheel_rect, steps, beatrice.selected, playing, hovered);
        draw_steps(ui, column_rect, steps, beatrice.selected, playing);
        let step = steps[beatrice.selected];
        let key = if step.octave {
            keys::BEATRICE_STEP_OCTAVE
        } else {
            keys::BEATRICE_STEP
        };
        let args = [
            ("step", (beatrice.selected + 1).into()),
            ("chord", key_name(step).into()),
        ];
        let value = strings.format(key, &args);
        wheel.widget_info(|| WidgetInfo {
            current_text_value: Some(value.clone()),
            ..WidgetInfo::labeled(Role::Group, true, strings.get(keys::BEATRICE_WHEEL))
        });
        let names = steps.map(key_name).join(", ");
        column.widget_info(|| WidgetInfo {
            current_text_value: Some(names.clone()),
            ..WidgetInfo::labeled(Role::List, true, strings.get(keys::BEATRICE_STEPS))
        });
    });
}

/// A press on a chord sets the selected step's; only its release advances the selection.
fn wheel_input(ui: &Ui, wheel: &Response, beatrice: &mut BeatriceWindow, steps: &mut [Step; 8]) {
    let (pressed, released, pos) = ui.input(|input| {
        (
            input.pointer.primary_pressed(),
            input.pointer.primary_released(),
            input.pointer.interact_pos(),
        )
    });
    // Not `hover_pos`: a press on a window is its own, not the widget's hover, that frame.
    if pressed
        && wheel.contains_pointer()
        && let Some(pos) = pos
        && let Some((sector, minor)) = chord_at(pos - wheel.rect.center())
    {
        let (key, minor) = sector_chord(sector, minor);
        let step = &mut steps[beatrice.selected];
        (step.key, step.minor) = (key, minor);
        beatrice.set_by_press = true;
    }
    if released && beatrice.set_by_press {
        beatrice.selected = (beatrice.selected + 1) % 8;
        beatrice.set_by_press = false;
    }
}

/// Up and down select a step, left and right move its chord a fifth, Enter turns it to its
/// relative major or minor, O its octave.
fn keyboard(ui: &Ui, id: Id, beatrice: &mut BeatriceWindow, steps: &mut [Step; 8]) {
    let arrows = EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..EventFilter::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
    let consume = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    if consume(Key::ArrowUp) {
        beatrice.selected = beatrice.selected.saturating_sub(1);
    }
    if consume(Key::ArrowDown) {
        beatrice.selected = (beatrice.selected + 1).min(7);
    }
    let step = &mut steps[beatrice.selected];
    if consume(Key::ArrowRight) {
        step.key = (step.key + 7) % 12;
    }
    if consume(Key::ArrowLeft) {
        step.key = (step.key + 5) % 12;
    }
    if consume(Key::Enter) {
        let (key, minor) = sector_chord(sector(*step), !step.minor);
        (step.key, step.minor) = (key, minor);
    }
    if consume(Key::O) {
        step.octave = !step.octave;
    }
}

/// The sector and ring (minor) under `offset` from the wheel's centre: the outer ring major,
/// the inner minor.
fn chord_at(offset: Vec2) -> Option<(u8, bool)> {
    let radius = offset.length();
    if (radius < MIDDLE) || (radius > OUTER) {
        return None;
    }
    // Clockwise from the top, a twelfth a sector.
    let turn = offset.x.atan2(-offset.y) / TAU;
    let sector = ((turn * 12.0).round() as i32).rem_euclid(12) as u8;
    Some((sector, radius < RING))
}

/// Sector 0 at the top holds C and Am, each next one a fifth up.
fn sector_chord(sector: u8, minor: bool) -> (u8, bool) {
    let major = sector * 7 % 12;
    if minor {
        ((major + 9) % 12, true)
    } else {
        (major, false)
    }
}

fn sector(step: Step) -> u8 {
    let major = if step.minor {
        (step.key + 3) % 12
    } else {
        step.key
    };
    // 7 is its own inverse modulo 12.
    major * 7 % 12
}

fn draw_wheel(
    ui: &Ui,
    rect: Rect,
    steps: &[Step; 8],
    selected: usize,
    playing: Option<usize>,
    hovered: Option<(u8, bool)>,
) {
    let painter = ui.painter_at(rect);
    let visuals = &ui.visuals().widgets;
    let palette = palette(ui);
    let centre = rect.center();
    let chord = |step: Step| (sector(step), step.minor);
    let marked = chord(steps[selected]);
    let lit = playing.map(|step| chord(steps[step]));
    let font = FontId::proportional(9.0);
    for sector in 0..12 {
        for minor in [false, true] {
            let (key, _) = sector_chord(sector, minor);
            let here = Some((sector, minor));
            let fill = if lit == here {
                palette.led_on
            } else if Some(marked) == here {
                palette.selection
            } else if hovered == here {
                visuals.hovered.bg_fill
            } else {
                visuals.inactive.bg_fill
            };
            let (inner, outer) = if minor { (MIDDLE, RING) } else { (RING, OUTER) };
            let middle = f32::from(sector) / 12.0;
            let point = |turn: f32, radius: f32| {
                let angle = turn * TAU;
                centre + radius * vec2(angle.sin(), -angle.cos())
            };
            for arc in 0..ARCS {
                let from = middle + (arc as f32 / ARCS as f32 - 0.5) / 12.0;
                let to = from + 1.0 / (12.0 * ARCS as f32);
                let quad = vec![
                    point(from, inner),
                    point(from, outer),
                    point(to, outer),
                    point(to, inner),
                ];
                painter.add(Shape::convex_polygon(quad, fill, Stroke::NONE));
            }
            let stroke = Stroke::new(1.0, visuals.noninteractive.bg_stroke.color);
            let edge = middle - 0.5 / 12.0;
            painter.line_segment([point(edge, inner), point(edge, outer)], stroke);
            let name = key_name(Step {
                key,
                minor,
                octave: false,
            });
            let text = text_colour(fill);
            painter.text(
                point(middle, f32::midpoint(inner, outer)),
                Align2::CENTER_CENTER,
                name,
                font.clone(),
                text,
            );
        }
    }
    let stroke = Stroke::new(1.0, visuals.noninteractive.bg_stroke.color);
    for radius in [MIDDLE, RING, OUTER] {
        painter.circle_stroke(centre, radius, stroke);
    }
    if let Some((sector, minor)) = hovered {
        let (key, minor) = sector_chord(sector, minor);
        let name = key_name(Step {
            key,
            minor,
            octave: false,
        });
        let colour = ui.visuals().strong_text_color();
        painter.text(
            centre,
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.0),
            colour,
        );
    }
}

fn draw_steps(ui: &Ui, rect: Rect, steps: &[Step; 8], selected: usize, playing: Option<usize>) {
    let painter = ui.painter_at(rect);
    let palette = palette(ui);
    let visuals = ui.visuals();
    for (index, step) in steps.iter().enumerate() {
        let top = rect.top() + index as f32 * ROW;
        let name = Rect::from_min_size(pos2(rect.left(), top), vec2(NAME, ROW));
        let fill = if playing == Some(index) {
            palette.led_on
        } else {
            visuals.widgets.inactive.bg_fill
        };
        painter.rect_filled(name.shrink(0.5), 0.0, fill);
        if index == selected {
            painter.rect_stroke(
                name.shrink(0.5),
                0.0,
                Stroke::new(1.0, palette.selection),
                StrokeKind::Inside,
            );
        }
        let text = text_colour(fill);
        painter.text(
            name.center(),
            Align2::CENTER_CENTER,
            key_name(*step),
            FontId::proportional(9.0),
            text,
        );
        let led: Pos2 = pos2(rect.left() + NAME + LED / 2.0, top + ROW / 2.0);
        let colour = if step.octave {
            palette.led_on
        } else {
            palette.led_off
        };
        painter.circle_filled(led, 4.0, colour);
    }
}

/// Text that reads on `fill`.
fn text_colour(fill: Color32) -> Color32 {
    let sum = u32::from(fill.r()) + u32::from(fill.g()) + u32::from(fill.b());
    if sum > 3 * 128 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct Bench {
        beatrice: BeatriceWindow,
        strings: Strings,
        steps: [Step; 8],
    }

    fn harness(steps: [Step; 8]) -> Harness<'static, Bench> {
        let bench = Bench {
            beatrice: BeatriceWindow::default(),
            strings: Strings::english(),
            steps,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, bench: &mut Bench| {
                let Bench {
                    beatrice,
                    strings,
                    steps,
                } = bench;
                view(ui, strings, beatrice, steps, None);
            },
            bench,
        );
        harness.run();
        harness
    }

    fn click<S>(harness: &mut Harness<'_, S>, pos: Pos2) {
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            harness.run();
        }
    }

    fn press<S>(harness: &mut Harness<'_, S>, key: Key) {
        harness.key_press(key);
        harness.run();
    }

    fn wheel<S>(harness: &Harness<'_, S>) -> Rect {
        harness
            .get_by_role_and_label(Role::Group, "Chord wheel")
            .rect()
    }

    /// The middle of `sector`'s ring.
    fn chord<S>(harness: &Harness<'_, S>, sector: u8, minor: bool) -> Pos2 {
        let radius = if minor { MIDDLE + RING } else { RING + OUTER } / 2.0;
        let angle = f32::from(sector) / 12.0 * TAU;
        wheel(harness).center() + radius * vec2(angle.sin(), -angle.cos())
    }

    fn step_name<S>(harness: &Harness<'_, S>, index: usize) -> Pos2 {
        let steps = harness.get_by_role_and_label(Role::List, "Steps").rect();
        pos2(
            steps.left() + NAME / 2.0,
            steps.top() + (index as f32 + 0.5) * ROW,
        )
    }

    fn marked<S>(harness: &Harness<'_, S>) -> String {
        let wheel = harness.get_by_role_and_label(Role::Group, "Chord wheel");
        wheel.value().unwrap_or_default()
    }

    const G: Step = Step {
        key: 7,
        minor: false,
        octave: false,
    };

    #[test]
    fn wheel_marks_the_selected_steps_chord() {
        let mut steps = [Step::default(); 8];
        steps[2] = G;
        let mut harness = harness(steps);
        assert_eq!(marked(&harness), "Step 1: C");
        let pos = step_name(&harness, 2);
        click(&mut harness, pos);
        assert_eq!(marked(&harness), "Step 3: G");
    }

    #[test]
    fn missed_press_does_not_advance_the_step() {
        let mut harness = harness([Step::default(); 8]);
        let pos = wheel(&harness).center();
        click(&mut harness, pos);
        assert_eq!(marked(&harness), "Step 1: C");
        assert_eq!(harness.state().steps, [Step::default(); 8]);
    }

    #[test]
    fn a_chord_press_sets_the_step_and_advances() {
        let mut harness = harness([Step::default(); 8]);
        let pos = chord(&harness, 1, false);
        click(&mut harness, pos);
        let pos = chord(&harness, 1, true);
        click(&mut harness, pos);
        let em = Step {
            key: 4,
            minor: true,
            octave: false,
        };
        assert_eq!(harness.state().steps[..3], [G, em, Step::default()]);
        assert_eq!(marked(&harness), "Step 3: C");
    }

    #[test]
    fn keys_move_the_chord_a_fifth_and_toggle_minor_and_octave() {
        let mut harness = harness([Step::default(); 8]);
        let pos = wheel(&harness).center();
        click(&mut harness, pos);
        press(&mut harness, Key::ArrowRight);
        assert_eq!(marked(&harness), "Step 1: G");
        press(&mut harness, Key::Enter);
        assert_eq!(marked(&harness), "Step 1: Em", "its relative minor");
        press(&mut harness, Key::O);
        assert_eq!(marked(&harness), "Step 1: Em, octave up");
        press(&mut harness, Key::ArrowLeft);
        press(&mut harness, Key::Enter);
        assert_eq!(marked(&harness), "Step 1: C, octave up");
        press(&mut harness, Key::ArrowDown);
        assert_eq!(marked(&harness), "Step 2: C");
        press(&mut harness, Key::ArrowUp);
        press(&mut harness, Key::ArrowUp);
        assert_eq!(marked(&harness), "Step 1: C, octave up");
    }

    #[test]
    fn a_led_click_toggles_its_steps_octave() {
        let mut harness = harness([Step::default(); 8]);
        let led = step_name(&harness, 4) + vec2(NAME / 2.0 + LED / 2.0, 0.0);
        click(&mut harness, led);
        assert!(harness.state().steps[4].octave);
        assert_eq!(marked(&harness), "Step 1: C", "the selection stays");
    }
}
