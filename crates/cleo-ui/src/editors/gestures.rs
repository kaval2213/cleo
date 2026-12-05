//! The module panels' note editors' pointer gestures: a press places, takes or erases a note and
//! the drag carries it on, in the pattern the gesture started in, its note sounding while the
//! song is stopped.

use super::playing_step;
use cleo_engine::NodeId;
use cleo_model::Model;
use cleo_model::undo::StepName;
use cleo_modules::{Lane, LineState, Pattern, PatternNote, PatternNotes};
use egui::{Pos2, Rect, Response, Ui};

/// A value bar's grab zone about its top.
pub(crate) const GRAB: f32 = 4.0;

/// A press's gesture, until the release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Gesture {
    /// The note placed last, by its first step and key.
    Add {
        at: (u16, u8),
        velocity: u8,
    },
    /// The pressed note, at its key now.
    Pitch {
        at: (u16, u8),
        velocity: u8,
    },
    Erase,
    /// A link from the pressed note, by its first step and key.
    Link {
        from: (u16, u8),
    },
    /// A note's value bar: its value at the press and the press's height.
    Value {
        at: (u16, u8),
        from: (u8, f32),
    },
    /// The step cells passed set to the pressed cell's new value.
    Paint {
        value: u8,
    },
    /// A drum grid's cells from the pressed one `(step, line)` to the pointer's, along the
    /// row or the column the pointer first left it by, set to the pressed cell's new level.
    Hits {
        from: (u16, usize),
        level: u8,
        along: Option<Along>,
    },
    /// A drum grid's names from the pressed line to the pointer's set to its new state.
    Lines {
        from: usize,
        state: LineState,
    },
    /// A drum grid's step value `index` of the pressed step: its value at the press and the
    /// press's height.
    StepValue {
        step: u16,
        index: usize,
        from: (u8, f32),
    },
    /// A chord, by its start step: its row `index` dragged (Angelica's place in its rows,
    /// Armida's row itself).
    ChordRow {
        start: u16,
        index: usize,
    },
    /// A chord, by its start step: its start dragged, its end fixed.
    ChordStart {
        start: u16,
    },
    /// A chord, by its start step: its end dragged.
    ChordEnd {
        start: u16,
    },
    /// A sample grid's cell, by its step and row: its length dragged by its right edge, its
    /// length at the press and the press's x.
    CellLength {
        at: (usize, usize),
        from: (u8, f32),
    },
    /// A sample grid's cell: its volume dragged by its top edge, its volume at the press and the
    /// press's height.
    CellVolume {
        at: (usize, usize),
        from: (u8, f32),
    },
    /// A sample grid's cell carried by its body, `grab` points right of its left edge, over the
    /// place it would drop on.
    CellMove {
        at: (usize, usize),
        grab: f32,
        to: Option<(usize, usize)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Along {
    Row,
    Column,
}

impl Gesture {
    /// The key and velocity the gesture's note sounds at.
    fn sounding(self) -> Option<(u8, u8)> {
        match self {
            Self::Add { at, velocity } | Self::Pitch { at, velocity } => Some((at.1, velocity)),
            Self::Erase
            | Self::Link { .. }
            | Self::Value { .. }
            | Self::Paint { .. }
            | Self::Hits { .. }
            | Self::Lines { .. }
            | Self::StepValue { .. }
            | Self::ChordRow { .. }
            | Self::ChordStart { .. }
            | Self::ChordEnd { .. }
            | Self::CellLength { .. }
            | Self::CellVolume { .. }
            | Self::CellMove { .. } => None,
        }
    }
}

/// A new note's velocity and, where given, its value in each of the pattern's note lanes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed {
    pub(crate) velocity: u8,
    pub(crate) values: Option<u8>,
}

/// What an editor keeps of its gesture between frames.
#[derive(Debug, Default)]
pub(crate) struct Editing {
    pub(crate) gesture: Option<Gesture>,
    /// The pattern the gesture edits, by its index, as it is now: taken at the press.
    held: Option<(u8, Pattern)>,
    pub(crate) sounding: Option<u8>,
}

/// The pattern a frame shows and edits, and the step playing in it.
pub(crate) struct Shown {
    pub(crate) index: u8,
    before: Pattern,
    pub(crate) pattern: Pattern,
    pub(crate) step: Option<u16>,
    playing: bool,
}

impl Editing {
    /// The pattern the gesture holds, else `uid`'s current one; `None` where it has none.
    pub(crate) fn begin(&mut self, model: &mut Model, uid: NodeId) -> Option<Shown> {
        let transport = model.remote().transport();
        let (position, playing) = (transport.position(), transport.playing());
        let track = model.song().track(uid);
        let current =
            || (track.module.pattern(track.pattern)).map(|pattern| (track.pattern, pattern));
        let (index, pattern) = self.held.take().or_else(current)?;
        let step = (playing_step(track, index, position))
            .filter(|_| playing)
            .and_then(|step| u16::try_from(step).ok());
        Some(Shown {
            index,
            before: pattern.clone(),
            pattern,
            step,
            playing,
        })
    }

    /// Writes the pattern through the model when the frame changed it, sounds the gesture's
    /// note and holds the pattern until the gesture ends.
    pub(crate) fn end(&mut self, model: &mut Model, uid: NodeId, shown: Shown) {
        if shown.pattern != shown.before {
            model.set_pattern(uid, shown.index, shown.pattern.clone());
        }
        self.sound(model, uid, shown.playing);
        if self.gesture.is_some() {
            self.held = Some((shown.index, shown.pattern));
        }
    }

    /// Holds the pattern until the gesture ends, then writes what it changed since the press
    /// as one undo step.
    pub(crate) fn end_step(
        &mut self,
        model: &mut Model,
        uid: NodeId,
        shown: Shown,
        name: StepName,
    ) {
        if self.gesture.is_some() {
            self.held = Some((shown.index, shown.pattern));
            return;
        }
        let module = &model.song().track(uid).module;
        if module.pattern(shown.index).as_ref() != Some(&shown.pattern) {
            model.edit_pattern(uid, shown.index, name, shown.pattern);
        }
    }

    /// Sounds the gesture's note while stopped, ending the one sounding before when it differs.
    fn sound(&mut self, model: &mut Model, uid: NodeId, playing: bool) {
        let wanted = (self.gesture)
            .and_then(Gesture::sounding)
            .filter(|_| !playing);
        if wanted.map(|(key, _)| key) == self.sounding {
            return;
        }
        if let Some(key) = self.sounding.take() {
            model.release_note(uid, key);
        }
        if let Some((key, velocity)) = wanted {
            model.play_note(uid, key, velocity);
            self.sounding = Some(key);
        }
    }
}

/// A pointer press on an editor's notes.
pub(crate) enum Press {
    /// Shift+click: the pattern asked for in the piano roll.
    PianoRoll,
    At {
        pos: Pos2,
        secondary: bool,
    },
}

/// This frame's press on `response`, which takes the focus.
pub(crate) fn pressed(ui: &Ui, response: &Response) -> Option<Press> {
    let (primary, secondary, shift) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.primary_pressed(),
            pointer.secondary_pressed(),
            input.modifiers.shift,
        )
    });
    if ((!primary) && (!secondary)) || (!response.is_pointer_button_down_on()) {
        return None;
    }
    let pos = response.interact_pointer_pos()?;
    if (primary) && (shift) {
        return Some(Press::PianoRoll);
    }
    response.request_focus();
    Some(Press::At { pos, secondary })
}

/// A right press erases; a press on a note takes its pitch; on an empty cell it places a note.
pub(crate) fn press(
    notes: &mut dyn PatternNotes,
    at: (u16, u8),
    secondary: bool,
    placed: Placed,
) -> Gesture {
    if secondary {
        return Gesture::Erase;
    }
    if let Some(note) = note_at(notes, at) {
        Gesture::Pitch {
            at: (note.step, note.key),
            velocity: note.velocity,
        }
    } else {
        place(notes, at, placed);
        Gesture::Add {
            at,
            velocity: placed.velocity,
        }
    }
}

/// The gesture with the pointer over the cell `(step, key)`.
pub(crate) fn drag(
    gesture: &mut Gesture,
    notes: &mut dyn PatternNotes,
    (step, key): (u16, u8),
    placed: Placed,
) {
    match gesture {
        Gesture::Add { at, .. } if key != at.1 => {
            if note_at(notes, (step, key)).is_none() {
                place(notes, (step, key), placed);
                *at = (step, key);
            }
        }
        Gesture::Add { at, .. } if notes.lengths() => {
            notes.resize(*at, step.saturating_sub(at.0) + 1);
        }
        Gesture::Pitch { at, .. }
            if (key != at.1)
                && (!(notes.notes().iter()).any(|note| (note.step, note.key) == (at.0, key))) =>
        {
            notes.move_note(*at, (at.0, key));
            at.1 = key;
        }
        Gesture::Erase => {
            if let Some(note) = note_at(notes, (step, key)) {
                delete(notes, note);
            }
        }
        Gesture::Add { .. }
        | Gesture::Pitch { .. }
        | Gesture::Link { .. }
        | Gesture::Value { .. }
        | Gesture::Paint { .. }
        | Gesture::Hits { .. }
        | Gesture::Lines { .. }
        | Gesture::StepValue { .. }
        | Gesture::ChordRow { .. }
        | Gesture::ChordStart { .. }
        | Gesture::ChordEnd { .. }
        | Gesture::CellLength { .. }
        | Gesture::CellVolume { .. }
        | Gesture::CellMove { .. } => {}
    }
}

fn place(notes: &mut dyn PatternNotes, (step, key): (u16, u8), placed: Placed) {
    notes.add(PatternNote {
        step,
        key,
        length: 1,
        velocity: placed.velocity,
        flags: 0,
    });
    if let Some(value) = placed.values {
        for (index, lane) in notes.lanes().iter().enumerate() {
            if !lane.steps {
                notes.set_value((step, key), index, value);
            }
        }
    }
}

/// Deletes the note; the note sliding from it then plays with its attack.
pub(crate) fn delete(notes: &mut dyn PatternNotes, note: PatternNote) {
    let next = next_step(notes, note.step);
    notes.delete((note.step, note.key));
    for after in notes.notes() {
        if (Some(after.step) == next) && ((after.flags & PatternNote::SLIDE) != 0) {
            notes.set_slide((after.step, after.key), false);
        }
    }
}

/// The first step after `step` where a note starts.
pub(crate) fn next_step(notes: &dyn PatternNotes, step: u16) -> Option<u16> {
    (notes.notes().into_iter())
        .map(|note| note.step)
        .find(|&start| start > step)
}

/// The note covering the cell, the last drawn where several do.
pub(crate) fn note_at(notes: &dyn PatternNotes, (step, key): (u16, u8)) -> Option<PatternNote> {
    (notes.notes().into_iter().rev()).find(|note| {
        (note.key == key) && ((note.step..note.step + note.length.max(1)).contains(&step))
    })
}

/// A press within `GRAB` of a value bar's top takes its note's value, the last drawn where
/// several are.
pub(crate) fn grab_value(
    notes: &dyn PatternNotes,
    lane: usize,
    bars: &[(PatternNote, Rect)],
    pos: Pos2,
) -> Option<Gesture> {
    (bars.iter().rev())
        .find(|(_, bar)| {
            let grab = bar.top() - GRAB..=bar.top() + GRAB;
            (bar.x_range().contains(pos.x)) && (grab.contains(&pos.y))
        })
        .map(|(note, _)| Gesture::Value {
            at: (note.step, note.key),
            from: (notes.value((note.step, note.key), lane), pos.y),
        })
}

/// A value gesture with the pointer at the height `y`, `speed` units a point upwards.
pub(crate) fn drag_value(
    gesture: Gesture,
    notes: &mut dyn PatternNotes,
    (index, lane): (usize, &Lane),
    y: f32,
    speed: f32,
) {
    if let Gesture::Value {
        at,
        from: (value, from),
    } = gesture
    {
        let (low, high) = (*lane.range.start(), *lane.range.end());
        let moved = f32::from(value) + (from - y) * speed;
        let value = moved.round().clamp(f32::from(low), f32::from(high)) as u8;
        notes.set_value(at, index, value);
    }
}
