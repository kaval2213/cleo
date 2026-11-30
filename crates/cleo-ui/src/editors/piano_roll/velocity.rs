//! The piano roll's velocity lane: a bar a note, its top dragged to set the selected notes.

use super::{
    Commit, Note, PianoRoll, Scale, Target, changed, draw_lane_name, split, step_name,
    visible_notes,
};
use crate::editors::MIN_WIDTH;
use crate::theme::palette;
use crate::{Strings, keys};
use cleo_engine::{SeqEvent, Sequence};
use cleo_model::undo;
use egui::{Id, Pos2, Rect, Response, Sense, Ui, WidgetInfo, accesskit::Role};
use std::collections::HashSet;

pub(super) const HEIGHT: f32 = 136.0;
/// Notes at one date stand this far apart, so each can be taken.
const SPREAD: f32 = 3.0;
/// A bar's grab zone below its top.
const GRAB: f32 = 4.0;
const MAX: u8 = 127;

/// A drag of a bar's top from its press to its release.
pub(super) struct Dragging {
    target: Target,
    before: Vec<Note>,
    others: Vec<SeqEvent>,
    selected: HashSet<Note>,
    /// The pressed note's velocity and the press's height in the lane.
    from: (u8, f32),
    /// The notes as the drag leaves them so far.
    pub(super) notes: Vec<Note>,
}

impl Dragging {
    /// Every selected note at the pressed one's velocity moved 1 a point up, 1–127.
    fn drag(&mut self, selection: &mut HashSet<Note>, y: f32) {
        let (velocity, from) = self.from;
        let value = (f32::from(velocity) + (from - y).round()).clamp(1.0, f32::from(MAX)) as u8;
        (self.notes, *selection) = changed(&self.before, &self.selected, |note| Note {
            velocity: value,
            ..note
        });
    }

    fn finished(self) -> Option<Commit> {
        let count = (self.before.iter().zip(&self.notes))
            .filter(|(before, after)| before != after)
            .count();
        (count > 0).then(|| Commit {
            target: self.target,
            name: step_name(undo::VELOCITY_NOTES, count),
            before: self.before,
            notes: self.notes,
            others: self.others,
        })
    }
}

/// Each note with its bar in lane points from the content's left, in the notes' order; the
/// notes at one date each `SPREAD` further right.
fn bars(
    notes: impl IntoIterator<Item = Note>,
    scale: Scale,
    height: f32,
) -> impl Iterator<Item = (Note, Rect)> {
    let mut date = None;
    let mut spread = 0.0;
    notes.into_iter().map(move |note| {
        spread = if date == Some(note.tick) {
            spread + SPREAD
        } else {
            0.0
        };
        date = Some(note.tick);
        let left = scale.x(note.tick.into()) + spread;
        let top = height * (1.0 - f32::from(note.velocity) / f32::from(MAX));
        (
            note,
            Rect::from_x_y_ranges(left..=left + MIN_WIDTH, top..=height),
        )
    })
}

/// The note whose bar's top is under a lane point, the last drawn first.
fn taken(notes: &[Note], scale: Scale, height: f32, at: Pos2) -> Option<Note> {
    let bars: Vec<_> = bars(notes.iter().copied(), scale, height).collect();
    (bars.into_iter().rev())
        .find(|(_, bar)| {
            let grab = Rect::from_x_y_ranges(bar.x_range(), bar.top()..=bar.top() + GRAB);
            grab.contains(at)
        })
        .map(|(note, _)| note)
}

/// The lane at `rect` with its name in the key column's `named`, unless hidden (no height),
/// scrolled with the notes: whether pressed on a bar, and the release's step.
pub(super) fn show(
    ui: &Ui,
    strings: &Strings,
    view: &mut PianoRoll,
    (rect, named): (Rect, Rect),
    (target, sequence, scale): (Target, &Sequence, Scale),
) -> (bool, Option<Commit>) {
    if rect.height() <= 0.0 {
        return (false, None);
    }
    let offset = view.offset.x;
    let keep = ui.input(|input| (input.modifiers.command) || (input.modifiers.shift));
    let name = strings.get(keys::PIANO_VELOCITY);
    let response = ui.interact(rect, Id::unique("piano velocity"), Sense::drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Group, true, &name));
    let edited = if view.editing.is_none() {
        lane(ui, &response, offset, view, (target, sequence, scale), keep)
    } else {
        (false, None)
    };
    draw(ui, rect, offset, view, sequence, scale);
    draw_lane_name(ui, named, &name);
    edited
}

/// The lane's press and drag, scrolled with the notes by `offset`: whether pressed on a bar, and the
/// release's step.
fn lane(
    ui: &Ui,
    response: &Response,
    offset: f32,
    view: &mut PianoRoll,
    (target, sequence, scale): (Target, &Sequence, Scale),
    keep: bool,
) -> (bool, Option<Commit>) {
    let rect = response.rect;
    let local = |pos: Pos2| Pos2::new(pos.x - rect.left() + offset, pos.y - rect.top());
    let height = rect.height();
    let mut pressed = false;
    if (ui.input(|input| input.pointer.primary_pressed())) && (response.is_pointer_button_down_on())
    {
        let (before, others) = split(sequence);
        let at = response.interact_pointer_pos().map(local);
        if let Some(note) = at.and_then(|at| taken(&before, scale, height, at)) {
            if !view.selection.contains(&note) {
                if !keep {
                    view.selection.clear();
                }
                view.selection.insert(note);
            }
            pressed = true;
            view.velocity = Some(Dragging {
                target,
                notes: before.clone(),
                before,
                others,
                selected: view.selection.clone(),
                from: (note.velocity, at.map_or(0.0, |at| at.y)),
            });
        }
    }
    let pointer = ui.input(|input| input.pointer.latest_pos());
    if let (Some(dragging), Some(pos)) = (view.velocity.as_mut(), pointer) {
        dragging.drag(&mut view.selection, local(pos).y);
    }
    if ui.input(|input| input.pointer.primary_down()) {
        return (pressed, None);
    }
    (pressed, view.velocity.take().and_then(Dragging::finished))
}

/// The bars of the sequence's visible notes, or of the drag's while one edits it; the selected
/// ones in the selection's colour.
fn draw(ui: &Ui, rect: Rect, offset: f32, view: &PianoRoll, sequence: &Sequence, scale: Scale) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
    let (fill, selected) = (palette(ui).accent, ui.visuals().selection.bg_fill);
    let tick = |x: f32| (x.max(0.0) / scale.zoom.bar * scale.per_bar) as u64;
    let ticks = tick(offset)..tick(offset + rect.width()) + 1;
    let dragging = (view.velocity.as_ref()).filter(|dragging| Some(dragging.target) == view.shown);
    let notes: Vec<Note> = match dragging {
        Some(dragging) => dragging.notes.clone(),
        None => visible_notes(sequence.events(), ticks, 0).collect(),
    };
    for (note, bar) in bars(notes, scale, rect.height()) {
        let fill = if view.selection.contains(&note) {
            selected
        } else {
            fill
        };
        let bar = bar.translate(egui::vec2(rect.left() - offset, rect.top()));
        if bar.intersects(rect) {
            painter.rect_filled(bar, 0.0, fill);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PianoZoom;

    /// 128 points a bar at 4 ticks a quarter: 8 points a tick.
    const SCALE: Scale = Scale {
        zoom: PianoZoom {
            bar: 128.0,
            row: 4.0,
        },
        per_bar: 16.0,
        keys: (0, 127),
    };

    fn note(tick: u32, key: u8, velocity: u8) -> Note {
        Note {
            tick,
            channel: 0,
            key,
            velocity,
            length: 2,
        }
    }

    /// A lane point on the top of `note`'s bar, `spread` bars along its date.
    fn top(note: Note, spread: f32) -> Pos2 {
        let y = HEIGHT * (1.0 - f32::from(note.velocity) / 127.0);
        Pos2::new(SCALE.x(note.tick.into()) + spread * SPREAD + 1.0, y + 1.0)
    }

    #[test]
    fn every_note_at_a_date_is_editable() {
        let notes: Vec<Note> = (0..5).map(|i| note(8, 60 + i, 100)).collect();
        for (spread, held) in notes.iter().enumerate() {
            assert_eq!(
                taken(&notes, SCALE, HEIGHT, top(*held, spread as f32)),
                Some(*held),
                "bar {spread}"
            );
        }
    }

    #[test]
    fn a_drag_sets_every_selected_note_to_the_same_value() {
        let (low, high, other) = (note(0, 60, 40), note(4, 62, 90), note(8, 64, 70));
        let before = vec![low, high, other];
        let mut dragging = Dragging {
            target: Target::Pattern {
                uid: cleo_engine::NodeId(1),
                index: 0,
            },
            notes: before.clone(),
            before,
            others: Vec::new(),
            selected: HashSet::from([low, high]),
            from: (low.velocity, 50.0),
        };
        let mut selection = HashSet::new();
        dragging.drag(&mut selection, 30.0);
        let velocities: Vec<u8> = dragging.notes.iter().map(|note| note.velocity).collect();
        assert_eq!(velocities, [60, 60, 70]);
        assert_eq!(selection.len(), 2, "the selection follows its notes");
        dragging.drag(&mut selection, -500.0);
        assert_eq!(dragging.notes[1].velocity, 127);
        dragging.drag(&mut selection, 500.0);
        assert_eq!(dragging.notes[0].velocity, 1);
        let commit = dragging.finished().expect("two notes changed");
        assert_eq!(commit.name.count, Some(2));
    }
}
