//! The editors' own scroll bar: the thumb's place is a linear function of the scroll, so the
//! shown range follows the thumb without jumps, and a range that fits scrolls nothing.

use egui::{Pos2, Rangef, Rect, Response, Role, Sense, Ui, WidgetInfo};
use std::ops::RangeInclusive;

/// A thumb's least length.
const MIN_THUMB: f32 = 12.0;
/// A resizable thumb's ends: the points at its top and bottom that resize it.
const END: f32 = 4.0;

/// A view of `content` units showing `view` of them from `offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scroll {
    pub(crate) offset: f32,
    pub(crate) view: f32,
    pub(crate) content: f32,
}

#[derive(Clone, Copy, Debug)]
enum Grab {
    Thumb,
    Top,
    Bottom,
    /// The track off the thumb, paged once at the press.
    Page,
}

impl Scroll {
    fn end(self) -> f32 {
        (self.content - self.view).max(0.0)
    }

    pub(crate) fn clamped(self) -> Self {
        Self {
            offset: self.offset.clamp(0.0, self.end()),
            ..self
        }
    }

    fn thumb(self, track: Rangef) -> Rangef {
        let shown = if self.content > 0.0 {
            (self.view / self.content).min(1.0)
        } else {
            1.0
        };
        let length = (track.span() * shown).max(MIN_THUMB).min(track.span());
        let room = track.span() - length;
        let top = if self.end() > 0.0 {
            track.min + room * self.offset / self.end()
        } else {
            track.min
        };
        Rangef::new(top, top + length)
    }

    /// The scroll with the thumb moved `by` points from where it is at `self`.
    fn moved(self, track: Rangef, by: f32) -> Self {
        let room = track.span() - self.thumb(track).span();
        let per_point = if room > 0.0 { self.end() / room } else { 0.0 };
        Self {
            offset: self.offset + by * per_point,
            ..self
        }
        .clamped()
    }

    /// The scroll with one end of the thumb dragged `by` points, its view held within `views`;
    /// the other end stays.
    fn resized(self, track: Rangef, by: f32, top: bool, views: &RangeInclusive<f32>) -> Self {
        let units = by * self.content / track.span();
        let wanted = if top {
            self.view - units
        } else {
            self.view + units
        };
        let view = wanted.clamp(*views.start(), *views.end()).min(self.content);
        let offset = if top {
            self.offset + self.view - view
        } else {
            self.offset
        };
        Self {
            offset,
            view,
            ..self
        }
        .clamped()
    }
}

/// A vertical scroll bar over `rect`: the thumb dragged, the track pressed pages a view toward
/// the pointer, and where `views` is given the thumb's ends resize the view within it.
pub(crate) fn vertical(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    scroll: Scroll,
    views: Option<&RangeInclusive<f32>>,
) -> (Response, Scroll) {
    bar(ui, rect, label, scroll, views, true)
}

/// A horizontal scroll bar over `rect`, the start of its track the left: as `vertical`, its
/// thumb not resizable.
pub(crate) fn horizontal(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    scroll: Scroll,
) -> (Response, Scroll) {
    bar(ui, rect, label, scroll, None, false)
}

fn bar(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    scroll: Scroll,
    views: Option<&RangeInclusive<f32>>,
    vertical: bool,
) -> (Response, Scroll) {
    let id = ui.scope_id().with(("scroll bar", label));
    let response = ui.interact(rect, id, Sense::drag());
    response.widget_info(|| WidgetInfo::labeled(Role::ScrollBar, true, label));
    let along = |pos: Pos2| if vertical { pos.y } else { pos.x };
    let track = if vertical {
        rect.y_range()
    } else {
        rect.x_range()
    };
    let scroll = scroll.clamped();
    let pressed = (response.is_pointer_button_down_on())
        .then(|| ui.input(|input| input.pointer.press_origin().zip(input.pointer.latest_pos())))
        .flatten();
    let scroll = if let Some((origin, pointer)) = pressed {
        let held = ui.data(|data| data.get_temp::<(Grab, Scroll)>(id));
        let (grab, at_press) = held.unwrap_or_else(|| press(scroll, track, along(origin), views));
        ui.data_mut(|data| data.insert_temp(id, (grab, at_press)));
        let by = along(pointer) - along(origin);
        match (grab, views) {
            (Grab::Top, Some(views)) => at_press.resized(track, by, true, views),
            (Grab::Bottom, Some(views)) => at_press.resized(track, by, false, views),
            (Grab::Thumb, _) => at_press.moved(track, by),
            _ => at_press,
        }
    } else {
        ui.data_mut(|data| data.remove::<(Grab, Scroll)>(id));
        scroll
    };
    let visuals = ui.visuals();
    let thumb = if vertical {
        Rect::from_x_y_ranges(rect.x_range(), scroll.thumb(track))
    } else {
        Rect::from_x_y_ranges(scroll.thumb(track), rect.y_range())
    }
    .shrink(1.0);
    let fill = if response.is_pointer_button_down_on() {
        visuals.widgets.active.bg_fill
    } else if response.hovered() {
        visuals.widgets.hovered.bg_fill
    } else {
        visuals.widgets.inactive.bg_fill
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, visuals.extreme_bg_color);
    painter.rect_filled(thumb, 2.0, fill);
    (response, scroll)
}

/// What a press at `at` along the track grabs, and the scroll it starts from: a press off the thumb pages.
fn press(
    scroll: Scroll,
    track: Rangef,
    at: f32,
    views: Option<&RangeInclusive<f32>>,
) -> (Grab, Scroll) {
    let thumb = scroll.thumb(track);
    let page = |by: f32| Scroll {
        offset: scroll.offset + by,
        ..scroll
    };
    match at {
        at if at < thumb.min => (Grab::Page, page(-scroll.view).clamped()),
        at if at > thumb.max => (Grab::Page, page(scroll.view).clamped()),
        at if (views.is_some()) && (at < thumb.min + END) => (Grab::Top, scroll),
        at if (views.is_some()) && (at > thumb.max - END) => (Grab::Bottom, scroll),
        _ => (Grab::Thumb, scroll),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_range_moves_monotonically_with_the_thumb() {
        let track = Rangef::new(10.0, 274.0);
        for content in [37.0, 97.0 * 4.0] {
            for view in [12.0, 17.0, 24.0, 33.3] {
                let start = Scroll {
                    offset: 0.0,
                    view,
                    content,
                };
                let mut last = 0.0;
                let mut by = -20.0;
                while by <= track.span() + 20.0 {
                    let offset = start.moved(track, by).offset;
                    assert!(offset >= last, "{view} of {content}: {offset} after {last}");
                    last = offset;
                    by += 0.5;
                }
                assert_eq!(last, content - view, "{view} of {content} reaches the end");
                // From the end back up, the same way down.
                let end = Scroll {
                    offset: content - view,
                    ..start
                };
                assert_eq!(end.moved(track, -track.span()).offset, 0.0);
            }
        }
        let fits = Scroll {
            offset: 0.0,
            view: 24.0,
            content: 20.0,
        };
        for by in [-50.0, 3.0, 50.0] {
            assert_eq!(
                fits.moved(track, by),
                fits,
                "a range that fits scrolls nothing"
            );
        }
    }

    #[test]
    fn an_end_resizes_the_view_and_the_other_end_stays() {
        let track = Rangef::new(0.0, 370.0);
        let scroll = Scroll {
            offset: 10.0,
            view: 20.0,
            content: 37.0,
        };
        let views = 12.0..=24.0;
        let grown = scroll.resized(track, 30.0, false, &views);
        assert_eq!((grown.offset, grown.view), (10.0, 23.0));
        let shrunk = scroll.resized(track, 30.0, true, &views);
        assert_eq!((shrunk.offset, shrunk.view), (13.0, 17.0));
        assert_eq!(scroll.resized(track, -500.0, false, &views).view, 12.0);
    }
}
