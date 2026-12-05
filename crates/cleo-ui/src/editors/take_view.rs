//! Memoria's take view: the punch strip over two lanes, left above right, the takes' waveforms
//! in their score's sixteenths, the play cursor, a scroll bar over the song's bars.

use super::drops::Drops;
use super::overviews::{self, Overviews};
use super::scroll_bar::{self, Scroll};
use super::{Zoom, ZoomWheel, draw_cursor, edge_scroll};
use crate::shortcuts::Action;
use crate::theme::palette;
use crate::widgets::{SampleFileDrag, StepsDrag};
use crate::{Strings, keys};
use cleo_engine::{BARS, NodeId};
use cleo_model::clipboard::Owner;
use cleo_model::{Model, Recording};
use cleo_modules::{MemoriaEntry, MemoriaState, ModuleState};
use egui::{
    Align2, Color32, Context, DragAndDrop, FontId, Painter, Rect, Response, Role, Sense, Shape,
    Stroke, Ui, WidgetInfo, pos2, vec2,
};
use std::cmp::Ordering;
use std::ops::Range;
use std::path::{Path, PathBuf};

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
/// A press this near a punch or selection edge drags it.
const EDGE: f32 = 5.0;
/// A drop dragged this near the view's left or right edge scrolls it.
const DROP_EDGE: f32 = 16.0;
/// The punch: on, its first and last bars.
type Punch = (bool, u16, u16);

/// A press's drag until the release; the edge not dragged stays fixed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A punch edge, its start or its end, the other at the bar boundary `fixed`.
    Punch { fixed: u16, start: bool },
    /// A selection edge, the other at the song sixteenth `fixed`.
    Select { fixed: u32 },
    /// The selection carried out of the view.
    Out,
}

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
    drag: Option<Drag>,
    /// A drag past an edge's last scroll time.
    edge: Option<f64>,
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
            drag: None,
            edge: None,
            playing: false,
            armed: false,
        }
    }
}

impl TakeView {
    fn clamp(&mut self) {
        self.first = self.first.clamp(0.0, BARS as f32 - self.bars);
    }

    /// Alt+wheel over `lanes` zooms by a bar a notch, anchored at the pointer.
    fn zoom(&mut self, ui: &Ui, lanes: Rect) {
        if let Some(Zoom::Time(steps)) = self.wheel.take(ui, lanes) {
            let pointer = ui.input(|input| input.pointer.latest_pos());
            let anchor = pointer.map_or(0.0, |pos| pos.x - lanes.left());
            let at = self.first + anchor * self.bars / WIDTH;
            self.bars = (self.bars - steps as f32).clamp(ZOOM.0, ZOOM.1);
            self.first = at - anchor * self.bars / WIDTH;
            self.clamp();
        }
    }

    /// A drag past the lanes' left or right edge scrolls the view, a drop's near the edge,
    /// and stops following.
    fn edge_scroll(&mut self, ui: &Ui, lanes: Rect, dropping: bool) {
        let latest = ui
            .input(|input| input.pointer.latest_pos())
            .map(|pos| pos.x);
        let (edges, dragged) = if dropping {
            (lanes.x_range().shrink(DROP_EDGE), latest)
        } else {
            let edge = matches!(self.drag, Some(Drag::Punch { .. } | Drag::Select { .. }));
            (lanes.x_range(), latest.filter(|_| edge))
        };
        let now = ui.input(|input| input.time);
        let by = edge_scroll(&mut self.edge, dragged, edges, now);
        if self.edge.is_some() {
            ui.ctx().request_repaint();
        }
        if by != 0.0 {
            self.first += by * self.bars / WIDTH;
            self.follow = false;
        }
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
    pub(crate) punch: Punch,
    /// The play cursor in bars.
    pub(crate) position: f32,
    /// A file's steps once it is read, for a drop's preview.
    pub(crate) steps: &'a dyn Fn(&Path) -> Option<u32>,
}

/// What the view asks of its caller.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Asked {
    /// The punch, when a gesture changes it.
    punch: Option<Punch>,
    /// A press on the view, which makes it the clipboard's owner.
    pressed: bool,
    /// The right click menu's item.
    edit: Option<Action>,
    /// The first file of a drop shown over the lanes.
    hovered: Option<PathBuf>,
    /// Files dropped on the lanes, from the song sixteenth.
    dropped: Option<(Vec<PathBuf>, u32)>,
    /// The selection, on the frame a drag starts carrying it out.
    carried: Option<Range<u32>>,
}

/// The take view of Memoria `uid`, following the transport; whether a press made it the
/// clipboard's owner.
pub(crate) fn show(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut TakeView,
    drops: &mut Drops,
    model: &mut Model,
    overviews: &Overviews,
    uid: NodeId,
) -> bool {
    let transport = model.remote().transport();
    let (playing, position) = (transport.playing(), transport.position() as f32);
    let module = &model.song().track(uid).module;
    let ModuleState::Memoria(state) = module else {
        return false;
    };
    let params = module.params();
    view.follow(playing, params[MemoriaState::REC] >= 0.5, position);
    let tempo = model.song().transport.timeline.tempo;
    let steps = |file: &Path| drops.steps(file, tempo);
    let takes = Takes {
        state,
        overviews,
        recording: model.recording(uid),
        punch: (
            params[MemoriaState::PUNCH] >= 0.5,
            params[MemoriaState::PUNCH + 1] as u16,
            params[MemoriaState::PUNCH + 2] as u16,
        ),
        position,
        steps: &steps,
    };
    let asked = draw(ui, strings, view, &takes);
    if let Some(file) = &asked.hovered {
        drops.hover(file);
    }
    if let Some((files, start)) = asked.dropped {
        drops.drop(uid, start, files);
    }
    if let Some(range) = asked.carried {
        DragAndDrop::set_payload(ui.ctx(), StepsDrag(uid, range));
    }
    if asked.pressed {
        model.set_owner(Some(Owner::Takes(uid)));
    }
    if let Some(action) = asked.edit {
        edit(ui.ctx(), strings, model, view, uid, action);
    }
    if let Some((on, first, last)) = asked.punch {
        let index = MemoriaState::PUNCH;
        model.set_param(uid, index, f32::from(u8::from(on)));
        model.set_param(uid, index + 1, f32::from(first));
        model.set_param(uid, index + 2, f32::from(last));
    }
    asked.pressed
}

/// Copy, Cut, Paste or Delete on Memoria `uid`'s selected steps, nothing without a selection;
/// paste at its start selects the steps pasted, copy and cut give the system clipboard the
/// steps' text.
pub(crate) fn edit(
    ctx: &Context,
    strings: &Strings,
    model: &mut Model,
    view: &mut TakeView,
    uid: NodeId,
    action: Action,
) {
    let Some(selection) = view.selection.clone() else {
        return;
    };
    match action {
        Action::Copy => model.copy_steps(uid, selection),
        Action::Cut => model.cut_steps(uid, selection),
        Action::Paste => {
            if let Some(pasted) = model.paste_steps(uid, selection.start) {
                view.selection = Some(pasted);
            }
            return;
        }
        _ => return model.delete_steps(uid, selection),
    }
    let module = ("module", model.song().track(uid).name.clone().into());
    ctx.copy_text(strings.format(keys::CLIPBOARD_STEPS, &[module]));
}

/// The bars between the bar boundary `fixed` and the one nearest `at`; dragged onto `fixed`,
/// the one bar on the dragged edge's side, the `start`'s before it.
fn punch_to(fixed: u16, start: bool, at: f32) -> (u16, u16) {
    let moving = at.round().clamp(0.0, BARS as f32) as u16;
    let (first, end) = match moving.cmp(&fixed) {
        Ordering::Less => (moving, fixed),
        Ordering::Greater => (fixed, moving),
        Ordering::Equal if start => (fixed - 1, fixed),
        Ordering::Equal => (fixed, fixed + 1),
    };
    (first, end - 1)
}

/// The sixteenths between two, none when they meet.
fn ordered(a: u32, b: u32) -> Option<Range<u32>> {
    (a != b).then(|| a.min(b)..a.max(b))
}

/// The presses on the strip set the punch, on the lanes the selection; a drag carries the
/// pressed edge, or from inside the selection the selection out of the view. The punch asked,
/// when it changes, and the selection on the frame it is carried out.
fn gestures(
    ui: &Ui,
    response: &Response,
    view: &mut TakeView,
    lanes: Rect,
    punch: Punch,
) -> (Option<Punch>, Option<Range<u32>>) {
    let at = |x: f32| view.first + (x - lanes.left()) * view.bars / WIDTH;
    let x = |bar: f32| lanes.left() + (bar - view.first) * WIDTH / view.bars;
    let sixteenth = |x: f32| {
        (at(x) * 16.0)
            .round()
            .clamp(0.0, (BARS * SIXTEENTHS) as f32) as u32
    };
    let (pressed, down, dragging, shift, pointer) = ui.input(|input| {
        (
            input.pointer.primary_pressed(),
            input.pointer.primary_down(),
            input.pointer.is_decidedly_dragging(),
            input.modifiers.shift,
            input.pointer.latest_pos(),
        )
    });
    let (on, first, last) = (punch.0, punch.1.min(punch.2), punch.1.max(punch.2));
    let mut asked = None;
    if let (true, true, Some(pos)) = (
        pressed,
        response.is_pointer_button_down_on(),
        response.interact_pointer_pos(),
    ) {
        let near = |edge: f32| (x(edge) - pos.x).abs() <= EDGE;
        if pos.y < lanes.top() {
            let bar = at(pos.x);
            let clicked = bar.clamp(0.0, BARS as f32 - 1.0) as u16;
            let (start, end) = (f32::from(first), f32::from(last) + 1.0);
            asked = Some(if shift {
                if (bar - start).abs() < (bar - end).abs() {
                    (true, clicked, last)
                } else {
                    (true, first, clicked)
                }
            } else if near(start) {
                view.drag = Some(Drag::Punch {
                    fixed: last + 1,
                    start: true,
                });
                (true, first, last)
            } else if near(end) {
                view.drag = Some(Drag::Punch {
                    fixed: first,
                    start: false,
                });
                (true, first, last)
            } else if (start..end).contains(&bar) {
                (!on, first, last)
            } else {
                (true, clicked, clicked)
            });
        } else {
            let pressed = sixteenth(pos.x);
            let edge = |sixteenth: u32| near(sixteenth as f32 / 16.0);
            let fixed = match view.selection.clone() {
                Some(selection) if shift => {
                    let fixed =
                        if pressed.abs_diff(selection.start) < pressed.abs_diff(selection.end) {
                            selection.end
                        } else {
                            selection.start
                        };
                    view.selection = ordered(fixed, pressed);
                    fixed
                }
                Some(selection) if edge(selection.start) => selection.end,
                Some(selection) if edge(selection.end) => selection.start,
                Some(selection)
                    if (selection.start as f32..selection.end as f32)
                        .contains(&(at(pos.x) * 16.0)) =>
                {
                    view.drag = Some(Drag::Out);
                    return (None, None);
                }
                _ => {
                    view.selection = None;
                    pressed
                }
            };
            view.drag = Some(Drag::Select { fixed });
        }
    }
    let carried = (view.drag == Some(Drag::Out)) && (response.drag_started());
    let carried = view.selection.clone().filter(|_| carried);
    if let (Some(drag), true, Some(pos)) = (view.drag, dragging, pointer) {
        match drag {
            Drag::Punch { fixed, start } => {
                let (first, last) = punch_to(fixed, start, at(pos.x));
                asked = Some((true, first, last));
            }
            Drag::Select { fixed } => view.selection = ordered(fixed, sixteenth(pos.x)),
            Drag::Out => {}
        }
    }
    if !down {
        view.drag = None;
    }
    (asked.filter(|&asked| asked != punch), carried)
}

/// The files of a drag over `lanes`, the system's or a browser entry's, and the song sixteenth
/// under the pointer; whether they were dropped on this frame.
fn dragged_files(ui: &Ui, view: &TakeView, lanes: Rect) -> Option<(Vec<PathBuf>, u32, bool)> {
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let pos = pointer.filter(|pos| lanes.contains(*pos))?;
    let bar = view.first + (pos.x - lanes.left()) * view.bars / WIDTH;
    let index = ((bar * 16.0) as u32).min((BARS * SIXTEENTHS) as u32 - 1);
    let (hovered, dropped, released) = ui.input(|input| {
        let hovered = input.raw.hovered_files.iter();
        let dropped = input.raw.dropped_files.iter();
        (
            hovered
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>(),
            dropped
                .map(|file| file.path().to_owned())
                .collect::<Vec<_>>(),
            input.pointer.any_released(),
        )
    });
    if !dropped.is_empty() {
        return Some((dropped, index, true));
    }
    let ctx = ui.ctx();
    if let Some(entry) = DragAndDrop::payload::<SampleFileDrag>(ctx) {
        if released {
            DragAndDrop::clear_payload(ctx);
        }
        return Some((vec![entry.0.clone()], index, released));
    }
    (!hovered.is_empty()).then_some((hovered, index, false))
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

/// The view over `takes`: the wheel zooms, the scroll bar and a drag past an edge scroll and
/// stop following, the presses set the punch and the selection, the right click opens Copy,
/// Cut, Paste and Delete.
pub(crate) fn draw(
    ui: &mut Ui,
    strings: &Strings,
    view: &mut TakeView,
    takes: &Takes<'_>,
) -> Asked {
    let size = vec2(WIDTH, STRIP + 2.0 * LANE + SCROLL_BAR);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let strip = Rect::from_min_size(rect.min, vec2(WIDTH, STRIP));
    let lanes = Rect::from_min_size(strip.left_bottom(), vec2(WIDTH, 2.0 * LANE));
    let bar = Rect::from_min_size(lanes.left_bottom(), vec2(WIDTH, SCROLL_BAR));
    let label = strings.get(keys::MEMORIA_TAKE_VIEW);
    let response = ui.interact(
        strip.union(lanes),
        ui.scope_id().with("take view"),
        Sense::click_and_drag(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, &label));
    view.zoom(ui, lanes);
    let files = dragged_files(ui, view, lanes);
    view.edge_scroll(ui, lanes, files.is_some());
    view.clamp();
    let (punch_asked, carried) = gestures(ui, &response, view, lanes, takes.punch);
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
    punch(
        ui,
        &painter,
        strip,
        view,
        punch_asked.unwrap_or(takes.punch),
    );
    let mut asked = Asked {
        punch: punch_asked,
        pressed: (response.contains_pointer()) && (ui.input(|input| input.pointer.any_pressed())),
        edit: menu(&response, strings),
        carried,
        ..Asked::default()
    };
    (asked.hovered, asked.dropped) = drop_files(ui, &painter, lanes, view, takes, files);
    draw_cursor(ui, strip.union(lanes), x(takes.position));
    asked
}

/// A drag's files over `lanes`: the preview over the steps the first will fill, and that
/// file; or the files dropped, from their song sixteenth.
fn drop_files(
    ui: &Ui,
    painter: &Painter,
    lanes: Rect,
    view: &TakeView,
    takes: &Takes<'_>,
    files: Option<(Vec<PathBuf>, u32, bool)>,
) -> (Option<PathBuf>, Option<(Vec<PathBuf>, u32)>) {
    let x =
        |sixteenth: u32| lanes.left() + (sixteenth as f32 / 16.0 - view.first) * WIDTH / view.bars;
    match files {
        Some((files, start, true)) => (None, Some((files, start))),
        Some((files, start, false)) => {
            let steps = (takes.steps)(&files[0]).unwrap_or(1);
            let end = (start + steps).min((BARS * SIXTEENTHS) as u32);
            let band = Rect::from_x_y_ranges(x(start)..=x(end), lanes.y_range());
            painter.rect_filled(band, 0.0, preview_colour(ui));
            (files.into_iter().next(), None)
        }
        None => (None, None),
    }
}

/// The right click's Copy, Cut, Paste and Delete; the item chosen.
fn menu(response: &Response, strings: &Strings) -> Option<Action> {
    let mut chosen = None;
    response.context_menu(|ui| {
        for action in [Action::Copy, Action::Cut, Action::Paste, Action::Delete] {
            if ui.button(strings.get(action.name())).clicked() {
                chosen = Some(action);
            }
        }
    });
    chosen
}

/// A drop's preview over the steps its first sample fills.
fn preview_colour(ui: &Ui) -> Color32 {
    palette(ui).accent.gamma_multiply(0.25)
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
fn punch(ui: &Ui, painter: &Painter, strip: Rect, view: &TakeView, (on, first, last): Punch) {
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
    use egui::{Event, Modifiers, PointerButton, Pos2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    struct Bench {
        view: TakeView,
        state: MemoriaState,
        overviews: Overviews,
        punch: Punch,
        /// The menu's item chosen last.
        edit: Option<Action>,
        /// Every file's steps, for a drop's preview.
        steps: Option<u32>,
        hovered: Option<PathBuf>,
        dropped: Option<(Vec<PathBuf>, u32)>,
    }

    fn harness(punch: Punch) -> Harness<'static, Bench> {
        let bench = Bench {
            view: TakeView::default(),
            state: MemoriaState::default(),
            overviews: Overviews::default(),
            punch,
            edit: None,
            steps: None,
            hovered: None,
            dropped: None,
        };
        let strings = Strings::english();
        let mut harness = Harness::builder().with_step_dt(1.0 / 60.0).build_ui_state(
            move |ui, bench: &mut Bench| {
                let takes = Takes {
                    state: &bench.state,
                    overviews: &bench.overviews,
                    recording: None,
                    punch: bench.punch,
                    position: 0.0,
                    steps: &|_| bench.steps,
                };
                let asked = draw(ui, &strings, &mut bench.view, &takes);
                bench.hovered = asked.hovered;
                bench.dropped = bench.dropped.take().or(asked.dropped);
                if let Some(punch) = asked.punch {
                    bench.punch = punch;
                }
                bench.edit = bench.edit.or(asked.edit);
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

    /// The screen place of bar `bar` of the view as it is now, on the strip or the lanes.
    fn at(harness: &Harness<'_, Bench>, bar: f32, strip: bool) -> Pos2 {
        let rect = harness
            .get_by_role_and_label(Role::Canvas, "Take view")
            .rect();
        let view = &harness.state().view;
        let x = rect.left() + (bar - view.first) * WIDTH / view.bars;
        let y = if strip { STRIP / 2.0 } else { STRIP + LANE };
        pos2(x, rect.top() + y)
    }

    fn button(harness: &mut Harness<'_, Bench>, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        harness.hover_at(pos);
        let event = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        harness.event_modifiers(event, modifiers);
        harness.run();
    }

    /// A click at bar `bar` on the strip or the lanes.
    fn click(harness: &mut Harness<'_, Bench>, bar: f32, strip: bool, modifiers: Modifiers) {
        let pos = at(harness, bar, strip);
        button(harness, pos, true, modifiers);
        button(harness, pos, false, modifiers);
    }

    /// Presses at `from`, moves to `to` and holds there for `frames`, then releases.
    fn drag(harness: &mut Harness<'_, Bench>, from: Pos2, to: Pos2, frames: usize) {
        button(harness, from, true, Modifiers::NONE);
        harness.hover_at(from + vec2(10.0, 0.0));
        harness.run();
        harness.hover_at(to);
        harness.run_steps(frames);
        button(harness, to, false, Modifiers::NONE);
    }

    fn selection(harness: &Harness<'_, Bench>) -> Option<Range<u32>> {
        harness.state().view.selection.clone()
    }

    #[test]
    fn shift_click_extends_from_the_nearer_edge() {
        let mut harness = harness((false, 2, 2));
        click(&mut harness, 0.5, true, Modifiers::SHIFT);
        assert_eq!(harness.state().punch, (true, 0, 2), "left of the punch");
        click(&mut harness, 3.5, true, Modifiers::SHIFT);
        assert_eq!(harness.state().punch, (true, 0, 3), "right of it");
        click(&mut harness, 1.2, true, Modifiers::SHIFT);
        assert_eq!(
            harness.state().punch,
            (true, 1, 3),
            "inside, nearer the start"
        );
        click(&mut harness, 2.6, true, Modifiers::SHIFT);
        assert_eq!(
            harness.state().punch,
            (true, 1, 2),
            "inside, nearer the end"
        );
        let (from, to) = (at(&harness, 1.0, false), at(&harness, 2.0, false));
        drag(&mut harness, from, to, 1);
        assert_eq!(selection(&harness), Some(16..32));
        click(&mut harness, 0.5, false, Modifiers::SHIFT);
        assert_eq!(selection(&harness), Some(8..32), "left of the selection");
        click(&mut harness, 2.5, false, Modifiers::SHIFT);
        assert_eq!(selection(&harness), Some(8..40), "right of it");
        click(&mut harness, 2.0, false, Modifiers::SHIFT);
        assert_eq!(selection(&harness), Some(8..32), "inside, nearer the end");
        click(&mut harness, 1.0, false, Modifiers::SHIFT);
        assert_eq!(
            selection(&harness),
            Some(16..32),
            "inside, nearer the start"
        );
    }

    #[test]
    fn punch_clicks_toggle_inside_and_set_one_bar_elsewhere() {
        let mut harness = harness((false, 1, 2));
        click(&mut harness, 2.5, true, Modifiers::NONE);
        assert_eq!(harness.state().punch, (true, 1, 2), "inside turns it on");
        click(&mut harness, 1.5, true, Modifiers::NONE);
        assert_eq!(harness.state().punch, (false, 1, 2), "and off");
        click(&mut harness, 3.5, true, Modifiers::NONE);
        assert_eq!(harness.state().punch, (true, 3, 3), "elsewhere one bar, on");
    }

    #[test]
    fn punch_edge_dragged_onto_the_other_leaves_one_bar() {
        let mut harness = harness((false, 1, 2));
        let (end, start) = (at(&harness, 3.0, true), at(&harness, 1.0, true));
        drag(&mut harness, end, start, 1);
        assert_eq!(
            harness.state().punch,
            (true, 1, 1),
            "the end onto the start"
        );
        let (start, end) = (at(&harness, 1.0, true), at(&harness, 2.0, true));
        drag(&mut harness, start, end, 1);
        assert_eq!(
            harness.state().punch,
            (true, 1, 1),
            "the start onto the end"
        );
        let (start, past) = (at(&harness, 1.0, true), at(&harness, 3.0, true));
        drag(&mut harness, start, past, 1);
        assert_eq!(
            harness.state().punch,
            (true, 2, 2),
            "the start past the end"
        );
        assert_eq!(punch_to(1, true, -1.0), (0, 0), "the song's first bar");
        assert_eq!(
            punch_to(399, false, 401.0),
            (399, 399),
            "the song's last bar"
        );
    }

    /// The bar under the screen's `x` in the view as it is now.
    fn bar_under(harness: &Harness<'_, Bench>, x: f32) -> f32 {
        let view = &harness.state().view;
        let left = harness
            .get_by_role_and_label(Role::Canvas, "Take view")
            .rect()
            .left();
        view.first + (x - left) * view.bars / WIDTH
    }

    /// Presses at `from` and holds the pointer 20 points past the view's right edge for half a
    /// second, then releases; the bar under the pointer.
    fn hold_past_the_right_edge(harness: &mut Harness<'_, Bench>, from: Pos2) -> f32 {
        let rect = harness
            .get_by_role_and_label(Role::Canvas, "Take view")
            .rect();
        let past = pos2(rect.right() + 20.0, from.y);
        button(harness, from, true, Modifiers::NONE);
        harness.hover_at(past);
        harness.run_steps(30);
        button(harness, past, false, Modifiers::NONE);
        bar_under(harness, past.x)
    }

    #[test]
    fn dragged_edge_follows_the_scroll() {
        let mut harness = harness((false, 1, 2));
        let (from, to) = (at(&harness, 1.0, false), at(&harness, 2.0, false));
        drag(&mut harness, from, to, 1);
        let from = at(&harness, 2.0, false);
        let pointed = hold_past_the_right_edge(&mut harness, from);
        assert!(harness.state().view.first > 0.0, "the view scrolled");
        let end = (pointed * 16.0).round() as u32;
        assert_eq!(selection(&harness), Some(16..end), "the selection's end");
        harness.state_mut().view.first = 0.0;
        harness.run();
        let from = at(&harness, 3.0, true);
        let pointed = hold_past_the_right_edge(&mut harness, from);
        let last = pointed.round() as u16 - 1;
        assert_eq!(harness.state().punch, (true, 1, last), "the punch's end");
    }

    /// The drop preview's band: its left and right.
    fn preview(harness: &Harness<'_, Bench>) -> Option<(f32, f32)> {
        let fill = crate::theme::DARK.accent.gamma_multiply(0.25);
        (harness.output().shapes.iter()).find_map(|clipped| match &clipped.shape {
            Shape::Rect(rect) if rect.fill == fill => Some((rect.rect.left(), rect.rect.right())),
            _ => None,
        })
    }

    #[test]
    fn drop_preview_spans_the_sample_and_clears() {
        let mut harness = harness((false, 0, 0));
        let file = PathBuf::from("loop.wav");
        DragAndDrop::set_payload(&harness.ctx, SampleFileDrag(file.clone()));
        let over = at(&harness, 1.1, false);
        harness.hover_at(over);
        harness.run();
        let (left, right) = preview(&harness).expect("a preview while unread");
        assert_eq!(
            left,
            at(&harness, 17.0 / 16.0, false).x,
            "at the sixteenth under the pointer"
        );
        assert_eq!(right - left, 6.0, "one sixteenth until the file is read");
        assert_eq!(harness.state().hovered, Some(file.clone()));
        harness.state_mut().steps = Some(8);
        harness.run();
        let (left, right) = preview(&harness).expect("a preview");
        assert_eq!(right - left, 8.0 * 6.0, "the sample's steps");

        let rect = harness
            .get_by_role_and_label(Role::Canvas, "Take view")
            .rect();
        harness.hover_at(rect.left_top() - vec2(0.0, 20.0));
        harness.run();
        assert_eq!(preview(&harness), None, "the pointer left");
        assert_eq!(harness.state().hovered, None);

        harness.hover_at(over);
        harness.run();
        assert!(preview(&harness).is_some(), "back over the lanes");
        button(&mut harness, over, false, Modifiers::NONE);
        assert_eq!(harness.state().dropped, Some((vec![file], 17)));
        harness.run();
        assert_eq!(preview(&harness), None, "dropped");
    }

    #[test]
    fn right_click_opens_the_edit_menu() {
        let mut harness = harness((false, 0, 0));
        let pos = at(&harness, 1.0, false);
        harness.hover_at(pos);
        for pressed in [true, false] {
            harness.event(Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        harness.run();
        for item in ["Copy", "Paste", "Delete"] {
            harness.get_by_role_and_label(Role::Button, item);
        }
        harness.get_by_role_and_label(Role::Button, "Cut").click();
        harness.run();
        assert_eq!(harness.state().edit, Some(Action::Cut));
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
