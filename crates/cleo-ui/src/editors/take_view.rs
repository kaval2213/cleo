//! Memoria's take view: the punch strip over two lanes, left above right, the takes' waveforms
//! in their score's sixteenths, the play cursor, a scroll bar over the song's bars.

use super::overviews::{self, Overviews};
use super::scroll_bar::{self, Scroll};
use super::{Zoom, ZoomWheel, draw_cursor};
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::{BARS, NodeId};
use cleo_model::{Model, Recording};
use cleo_modules::{MemoriaEntry, MemoriaState, ModuleState};
use egui::{
    Align2, Color32, FontId, Painter, Rect, Role, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2,
};
use std::ops::Range;

const WIDTH: f32 = 384.0;
const STRIP: f32 = 8.0;
const LANE: f32 = 40.0;
const SCROLL_BAR: f32 = 16.0;
/// The bars shown: at first, and the zoom's range.
const SHOWN: f32 = 4.0;
const ZOOM: (f32, f32) = (2.0, 16.0);
const SIXTEENTHS: usize = 16;
/// A punch edge's arrow.
const ARROW: f32 = 5.0;

/// What the panel keeps of a take view between frames.
pub(crate) struct TakeView {
    /// The first bar shown, the scroll.
    first: f32,
    /// The bars shown.
    bars: f32,
    wheel: ZoomWheel,
    /// The view pages after the play cursor.
    follow: bool,
    /// The selected song sixteenths.
    selection: Option<Range<u32>>,
    /// The transport playing and Rec armed when last drawn: either starting starts following.
    playing: bool,
    armed: bool,
}

impl Default for TakeView {
    fn default() -> Self {
        Self {
            first: 0.0,
            bars: SHOWN,
            wheel: ZoomWheel::default(),
            follow: true,
            selection: None,
            playing: false,
            armed: false,
        }
    }
}

impl TakeView {
    fn clamp(&mut self) {
        self.first = self.first.clamp(0.0, BARS as f32 - self.bars);
    }

    /// Starts following when the transport starts or Rec is armed; while following and
    /// playing, a cursor at `position` (in bars) outside the view moves it to the cursor's page.
    fn follow(&mut self, playing: bool, armed: bool, position: f32) {
        if ((playing) && (!self.playing)) || ((armed) && (!self.armed)) {
            self.follow = true;
        }
        (self.playing, self.armed) = (playing, armed);
        let shown = self.first..self.first + self.bars;
        if (self.follow) && (playing) && (!shown.contains(&position)) {
            self.first = (position / self.bars).floor() * self.bars;
            self.clamp();
        }
    }
}

/// What the view draws of one Memoria.
pub(crate) struct Takes<'a> {
    pub(crate) state: &'a MemoriaState,
    pub(crate) overviews: &'a Overviews,
    /// The take under way, drawn over the score.
    pub(crate) recording: Option<&'a Recording>,
    /// On, and its first and last bars.
    pub(crate) punch: (bool, u16, u16),
    /// The play cursor in bars.
    pub(crate) position: f32,
}

/// The take view of Memoria `uid`, following the transport.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut TakeView,
    model: &mut Model,
    overviews: &Overviews,
    uid: NodeId,
) {
    let transport = model.remote().transport();
    let (playing, position) = (transport.playing(), transport.position() as f32);
    let module = &model.song().track(uid).module;
    let ModuleState::Memoria(state) = module else {
        return;
    };
    let params = module.params();
    view.follow(playing, params[MemoriaState::REC] >= 0.5, position);
    let takes = Takes {
        state,
        overviews,
        recording: model.recording(uid),
        punch: (params[3] >= 0.5, params[4] as u16, params[5] as u16),
        position,
    };
    draw(ui, strings, view, &takes);
}

/// Song sixteenth `index`'s part of its take, the take under way over the score, with a border
/// where a take starts and ends.
fn take_part(
    painter: &Painter,
    part: Rect,
    ink: Color32,
    takes: &Takes<'_>,
    entry: Option<MemoriaEntry>,
    index: u32,
) {
    let recorded = (takes.recording).filter(|take| take.sixteenths().contains(&index));
    let (step, steps) = if let Some(take) = recorded {
        overviews::draw_recorded(painter, part, ink, take, index);
        (index - take.start, take.steps)
    } else {
        let Some(entry) = entry else { return };
        let Some(&steps) = takes.state.takes.get(&entry.take) else {
            return;
        };
        if takes.overviews.channels(entry.take) == 1 {
            // A mono take draws both lanes.
            let (left, right) = part.split_top_bottom_at_y(part.center().y);
            for lane in [left, right] {
                (takes.overviews).draw_step(painter, lane, ink, steps, entry);
            }
        } else {
            (takes.overviews).draw_step(painter, part, ink, steps, entry);
        }
        (entry.step, steps)
    };
    let border = Stroke::new(1.0, ink);
    if step == 0 {
        painter.vline(part.left() + 0.5, part.y_range(), border);
    }
    if step + 1 >= steps {
        painter.vline(part.right() - 0.5, part.y_range(), border);
    }
}

/// The view over `takes`: the wheel zooms, the scroll bar scrolls and stops following.
pub(crate) fn draw(ui: &mut Ui, strings: &Strings, view: &mut TakeView, takes: &Takes<'_>) {
    let size = vec2(WIDTH, STRIP + 2.0 * LANE + SCROLL_BAR);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let strip = Rect::from_min_size(rect.min, vec2(WIDTH, STRIP));
    let lanes = Rect::from_min_size(strip.left_bottom(), vec2(WIDTH, 2.0 * LANE));
    let bar = Rect::from_min_size(lanes.left_bottom(), vec2(WIDTH, SCROLL_BAR));
    let label = strings.get(keys::MEMORIA_TAKE_VIEW);
    let response = ui.interact(
        strip.union(lanes),
        ui.scope_id().with("take view"),
        Sense::hover(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, &label));
    if let Some(Zoom::Time(steps)) = view.wheel.take(ui, lanes) {
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let anchor = pointer.map_or(0.0, |pos| pos.x - lanes.left());
        let at = view.first + anchor * view.bars / WIDTH;
        view.bars = (view.bars - steps as f32).clamp(ZOOM.0, ZOOM.1);
        view.first = at - anchor * view.bars / WIDTH;
        view.clamp();
    }
    view.clamp();
    let scroll = Scroll {
        offset: view.first,
        view: view.bars,
        content: BARS as f32,
    };
    let (scrolled, scroll) = scroll_bar::horizontal(ui, bar, &label, scroll);
    view.first = scroll.offset;
    if scrolled.is_pointer_button_down_on() {
        view.follow = false;
    }
    let x = |bar: f32| lanes.left() + (bar - view.first) * WIDTH / view.bars;
    let painter = ui.painter().with_clip_rect(strip.union(lanes));
    let visuals = ui.visuals();
    painter.rect_filled(strip, 0.0, visuals.faint_bg_color);
    painter.rect_filled(lanes, 0.0, visuals.extreme_bg_color);
    let between = visuals.widgets.noninteractive.bg_stroke;
    painter.hline(lanes.x_range(), lanes.center().y, between);
    if let Some(selection) = &view.selection {
        let band = Rect::from_x_y_ranges(
            x(selection.start as f32 / 16.0)..=x(selection.end as f32 / 16.0),
            lanes.y_range(),
        );
        painter.rect_filled(band, 0.0, visuals.selection.bg_fill.gamma_multiply(0.4));
    }
    let shown = view.first.floor() as usize..((view.first + view.bars).ceil() as usize).min(BARS);
    let width = WIDTH / view.bars / SIXTEENTHS as f32;
    let ink = visuals.text_color();
    for bar in shown {
        let left = x(bar as f32);
        let entries = takes.state.score.get(&(bar as u16));
        for sixteenth in 0..SIXTEENTHS {
            let at = left + sixteenth as f32 * width;
            let line = if sixteenth == 0 {
                visuals.widgets.noninteractive.fg_stroke.color
            } else if sixteenth % 2 == 0 {
                visuals.widgets.noninteractive.bg_stroke.color
            } else {
                Color32::TRANSPARENT
            };
            painter.vline(at, lanes.y_range(), Stroke::new(1.0, line));
            let part = Rect::from_x_y_ranges(at..=at + width, lanes.y_range());
            let entry = entries.and_then(|entries| entries[sixteenth]);
            let index = (bar * SIXTEENTHS + sixteenth) as u32;
            take_part(&painter, part, ink, takes, entry, index);
        }
        let number = (bar + 1).to_string();
        let font = FontId::proportional(10.0);
        let at = pos2(left + 2.0, lanes.top() + 1.0);
        painter.text(
            at,
            Align2::LEFT_TOP,
            number,
            font,
            visuals.weak_text_color(),
        );
    }
    punch(ui, &painter, strip, view, takes.punch);
    draw_cursor(ui, strip.union(lanes), x(takes.position));
}

/// The punch's colour: the accent on, dimmed off.
fn punch_colour(ui: &Ui, on: bool) -> Color32 {
    let accent = palette(ui).accent;
    if on {
        accent
    } else {
        accent.gamma_multiply(0.35)
    }
}

/// The punch's bars as a band in the strip with an arrow at each edge; off-screen, an arrow at
/// the view's edge towards it.
fn punch(
    ui: &Ui,
    painter: &Painter,
    strip: Rect,
    view: &TakeView,
    (on, first, last): (bool, u16, u16),
) {
    let colour = punch_colour(ui, on);
    let x = |bar: f32| strip.left() + (bar - view.first) * WIDTH / view.bars;
    let (start, end) = (
        x(f32::from(first.min(last))),
        x(f32::from(first.max(last)) + 1.0),
    );
    let arrow = |tip: f32, towards: f32| {
        let back = tip - towards * ARROW;
        let points = vec![
            pos2(tip, strip.center().y),
            pos2(back, strip.top()),
            pos2(back, strip.bottom()),
        ];
        painter.add(Shape::convex_polygon(points, colour, Stroke::NONE));
    };
    if end <= strip.left() {
        arrow(strip.left(), -1.0);
    } else if start >= strip.right() {
        arrow(strip.right(), 1.0);
    } else {
        let band = Rect::from_x_y_ranges(start..=end, strip.y_range()).shrink2(vec2(0.0, 2.0));
        painter.rect_filled(band, 0.0, colour);
        arrow(start + ARROW, 1.0);
        arrow(end - ARROW, -1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;

    struct Bench {
        view: TakeView,
        state: MemoriaState,
        overviews: Overviews,
        punch: (bool, u16, u16),
    }

    fn harness(punch: (bool, u16, u16)) -> Harness<'static, Bench> {
        let bench = Bench {
            view: TakeView::default(),
            state: MemoriaState::default(),
            overviews: Overviews::default(),
            punch,
        };
        let strings = Strings::english();
        let mut harness = Harness::builder().build_ui_state(
            move |ui, bench: &mut Bench| {
                let takes = Takes {
                    state: &bench.state,
                    overviews: &bench.overviews,
                    recording: None,
                    punch: bench.punch,
                    position: 0.0,
                };
                draw(ui, &strings, &mut bench.view, &takes);
            },
            bench,
        );
        harness.run();
        harness
    }

    /// The colours of the filled rectangles drawn in the strip, the punch's band.
    fn strip_fills(harness: &Harness<'_, Bench>) -> Vec<Color32> {
        (harness.output().shapes.iter())
            .filter_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) if rect.rect.height() == STRIP - 4.0 => Some(rect.fill),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn new_memoria_has_no_selection() {
        let harness = harness((false, 0, 0));
        assert_eq!(harness.state().view.selection, None);
        let selected = egui::Visuals::dark().selection.bg_fill.gamma_multiply(0.4);
        let band = (harness.output().shapes.iter())
            .any(|clipped| matches!(&clipped.shape, Shape::Rect(rect) if rect.fill == selected));
        assert!(!band, "no selection band drawn");
    }

    #[test]
    fn inactive_punch_is_dimmed() {
        let accent = crate::theme::DARK.accent;
        let on = strip_fills(&harness((true, 1, 2)));
        assert_eq!(on, [accent]);
        let off = strip_fills(&harness((false, 1, 2)));
        assert_eq!(off.len(), 1, "the band drawn while off");
        assert_ne!(off[0], accent);
        assert_ne!(off[0], Color32::TRANSPARENT);
    }

    #[test]
    fn follow_jumps_to_a_cursor_that_leaves_the_view() {
        let mut view = TakeView::default();
        view.follow(true, false, 3.9);
        assert_eq!(view.first, 0.0, "still on the page");
        view.follow(true, false, 4.0);
        assert_eq!(view.first, 4.0, "the cursor's page");
        view.follow(true, false, 398.5);
        assert_eq!(view.first, BARS as f32 - SHOWN, "the last page");
        view.follow = false;
        view.follow(true, false, 1.0);
        assert_eq!(
            view.first,
            BARS as f32 - SHOWN,
            "a user scroll stopped following"
        );
        view.follow(false, false, 1.0);
        view.follow(true, false, 1.0);
        assert_eq!(view.first, 0.0, "Play starts following");
        view.follow = false;
        view.follow(true, true, 9.0);
        assert_eq!(view.first, 8.0, "arming Rec starts following");
        view.follow(false, true, 30.0);
        assert_eq!(view.first, 8.0, "stopped, the view stays");
    }
}
