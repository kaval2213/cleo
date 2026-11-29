use crate::midi;
use crate::strip::{Band, StripControl};
use crate::track::Cues;
use crate::transport::{BARS, Tick};
use cleo_module::Transport;

const SIXTEENTHS: usize = 16;
pub(crate) const STRIP_TOUCH_S: f64 = 0.5;
pub(crate) const PARAM_TOUCH_S: f64 = 0.25;

/// A control's value 0–127 at each sixteenth of the song, bar after bar, 16 a bar whatever its
/// length; `None` keeps the value.
pub type Lane = [Option<u8>; BARS * SIXTEENTHS];

/// What a lane or a touch acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Volume,
    Pan,
    /// By slot; its lane plays only while the slot has an effect.
    Send(usize),
    /// Its lane plays only while the equaliser is on, as the medium frequency's.
    Band(Band),
    MediumFrequency,
    /// A module parameter by index, one its descriptor marks `automated`.
    Param(u16),
}

/// A strip's lanes, by index.
pub(crate) const STRIP_CONTROLS: [Control; 9] = [
    Control::Volume,
    Control::Pan,
    Control::Send(0),
    Control::Send(1),
    Control::Send(2),
    Control::Band(Band::Bass),
    Control::Band(Band::Medium),
    Control::Band(Band::Treble),
    Control::MediumFrequency,
];

/// A strip lane's entry, set at its frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StripChange {
    pub(crate) frame: usize,
    pub(crate) control: Control,
    pub(crate) value: u8,
}

impl StripChange {
    /// `None` for a send, which the send sets, and for a band while the equaliser is off.
    pub(crate) fn strip_control(self, equaliser: bool) -> Option<StripControl> {
        match self.control {
            Control::Volume => Some(StripControl::Volume(self.value)),
            Control::Pan => Some(StripControl::Pan(self.value)),
            Control::Band(band) if equaliser => Some(StripControl::Band(band, self.value)),
            Control::MediumFrequency if equaliser => {
                Some(StripControl::MediumFrequency(self.value))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
struct Slot {
    lane: Option<Box<Lane>>,
    held: bool,
    /// Frames after a release or a learned CC that still skip the lane.
    window_left: usize,
    /// The window is a learned CC's, which records while it lasts.
    by_midi: bool,
}

/// Control lanes and their touches: a held control skips its lane, and a released one or one a
/// learned CC moved for the touch window.
#[derive(Debug)]
pub(crate) struct Lanes {
    slots: Box<[Slot]>,
    window: usize,
}

impl Lanes {
    pub(crate) fn new(count: usize, window_s: f64, fs: f64) -> Self {
        Self {
            slots: (0..count).map(|_| Slot::default()).collect(),
            window: (window_s * fs).round() as usize,
        }
    }

    /// The lane it replaced, or `lane` itself for a control without one.
    pub(crate) fn replace(&mut self, index: usize, lane: Option<Box<Lane>>) -> Option<Box<Lane>> {
        match self.slots.get_mut(index) {
            Some(slot) => std::mem::replace(&mut slot.lane, lane),
            None => lane,
        }
    }

    /// The mouse's, from the next block's first frame.
    pub(crate) fn touch(&mut self, index: usize, held: bool) {
        if let Some(slot) = self.slots.get_mut(index) {
            slot.held = held;
            slot.window_left = self.window;
            slot.by_midi = false;
        }
    }

    /// A learned CC's, from the next block's first frame; refused while the mouse holds the
    /// control.
    pub(crate) fn touch_by_midi(&mut self, index: usize) -> bool {
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        if slot.held {
            return false;
        }
        slot.window_left = self.window;
        slot.by_midi = true;
        true
    }

    /// Whether recording writes the control's value at a sixteenth starting at `frame`: held, or
    /// in a learned CC's window.
    pub(crate) fn records(&self, index: usize, frame: usize) -> bool {
        self.slots
            .get(index)
            .is_some_and(|slot| slot.held || (slot.by_midi && (frame < slot.window_left)))
    }

    pub(crate) fn entry(&self, index: usize, bar: u16, sixteenth: u8) -> Option<u8> {
        let lane = self.slots.get(index)?.lane.as_ref()?;
        lane[usize::from(bar) * SIXTEENTHS + usize::from(sixteenth)]
    }

    /// Each lane's entry at a sixteenth starting at `frame`, by index, unless touched.
    pub(crate) fn entries(
        &self,
        frame: usize,
        bar: u16,
        sixteenth: u8,
    ) -> impl Iterator<Item = (usize, u8)> + '_ {
        let at = usize::from(bar) * SIXTEENTHS + usize::from(sixteenth);
        self.slots
            .iter()
            .enumerate()
            .filter(move |(_, slot)| !slot.held && (frame >= slot.window_left))
            .filter_map(move |(index, slot)| Some((index, slot.lane.as_ref()?[at]?)))
    }

    /// At a block's end.
    pub(crate) fn elapse(&mut self, frames: usize) {
        for slot in &mut self.slots {
            slot.window_left = slot.window_left.saturating_sub(frames);
        }
    }
}

/// The sixteenths starting in a block as frame, bar and sixteenth: after Play or a locate the
/// first at frame 0, though no tick crossed into it; `transport` is at the block's first frame.
pub(crate) fn sixteenths<'a>(
    cues: Cues,
    transport: &Transport,
    ticks: &'a [Tick],
) -> impl Iterator<Item = (usize, u16, u8)> + 'a {
    let start =
        (transport.playing && cues.start).then_some((0, transport.bar, transport.sixteenth));
    let crossings = ticks
        .iter()
        .filter(|tick| tick.tick == 0)
        .map(|tick| (tick.frame, tick.bar, tick.sixteenth));
    start.into_iter().chain(crossings)
}

/// A strip's nine lanes and the changes they make in a block.
pub(crate) struct StripLanes {
    pub(crate) lanes: Lanes,
    /// In frame order; built with room for every sixteenth a block can have.
    pub(crate) changes: Vec<StripChange>,
}

impl StripLanes {
    pub(crate) fn new(fs: f64, max_ticks: usize) -> Self {
        Self {
            lanes: Lanes::new(STRIP_CONTROLS.len(), STRIP_TOUCH_S, fs),
            changes: Vec::with_capacity(STRIP_CONTROLS.len() * (max_ticks + 1) + midi::ROOM),
        }
    }

    pub(crate) fn index(control: Control) -> Option<usize> {
        STRIP_CONTROLS.iter().position(|&strip| strip == control)
    }

    /// The block's changes: `transport` is at its first frame, `ticks` start within it. The
    /// windows elapse after recording reads them.
    pub(crate) fn fill(&mut self, cues: Cues, transport: &Transport, ticks: &[Tick]) {
        self.changes.clear();
        for (frame, bar, sixteenth) in sixteenths(cues, transport, ticks) {
            for (index, value) in self.lanes.entries(frame, bar, sixteenth) {
                debug_assert!(
                    self.changes.len() < self.changes.capacity(),
                    "a block's lane changes fit the strip's buffer",
                );
                self.changes.push(StripChange {
                    frame,
                    control: STRIP_CONTROLS[index],
                    value,
                });
            }
        }
    }

    /// A learned CC's value at `frame`, after the block's lane changes, replacing those of the
    /// control after it; nothing while the mouse holds the control. Whether it moved it.
    pub(crate) fn move_by_midi(&mut self, frame: usize, control: Control, value: u8) -> bool {
        let Some(index) = Self::index(control) else {
            return false;
        };
        if !self.lanes.touch_by_midi(index) {
            return false;
        }
        self.changes
            .retain(|change| (change.control != control) || (change.frame <= frame));
        debug_assert!(
            self.changes.len() < self.changes.capacity(),
            "a block's learned CCs fit the strip's buffer",
        );
        let at = self.changes.partition_point(|change| change.frame <= frame);
        self.changes.insert(
            at,
            StripChange {
                frame,
                control,
                value,
            },
        );
        true
    }
}
