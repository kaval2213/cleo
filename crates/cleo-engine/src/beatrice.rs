use crate::record::Recorded;
use crate::strip::StripValues;
use crate::track::{Cues, Patterns};
use crate::transport::Playhead;
use cleo_module::{Chord, Transport};
use std::sync::Arc;

/// Her patterns' steps; a step is half a bar, so a pattern spans 4 bars.
pub type ChordPatterns = [[Chord; 8]; 64];

/// The chord sequencer: her pattern score and selection, and at each step the chord for the
/// tracks that follow her.
pub(crate) struct Beatrice {
    pub(crate) patterns: Box<ChordPatterns>,
    pub(crate) player: Patterns,
    /// The block's chords at their frames, with room for every step a block can have.
    pub(crate) chords: Vec<(usize, Chord)>,
    pub(crate) values: Arc<StripValues>,
}

impl Beatrice {
    pub(crate) fn new(max_ticks: usize) -> Self {
        Self {
            patterns: Box::new([[Chord::default(); 8]; 64]),
            player: Patterns::new(),
            chords: Vec::with_capacity(max_ticks + 1),
            values: Arc::new(StripValues::new(&[], 0)),
        }
    }

    /// The block's chords and, while recording, her pattern entries: a step at sixteenths 0 and 8
    /// of each bar, and at Play or a locate the current half's at frame 0, so a follower started
    /// within a half plays in its key.
    pub(crate) fn fill(
        &mut self,
        cues: Cues,
        transport: &Transport,
        playhead: &Playhead,
        mut record: impl FnMut(Recorded),
    ) {
        self.chords.clear();
        if !transport.playing {
            return;
        }
        let mut bar_start = |player: &mut Patterns, bar: u16, selected: bool| {
            if transport.recording && player.records(bar, selected) {
                let pattern = player.playing();
                record(Recorded::Beatrice { bar, pattern });
            }
        };
        if cues.start {
            self.player.start(transport.bar);
            if transport.sixteenth == 0 {
                bar_start(&mut self.player, transport.bar, false);
            }
            self.push_chord(0, transport.bar, transport.sixteenth);
        }
        let steps =
            (playhead.ticks().iter()).filter(|tick| (tick.tick == 0) && (tick.sixteenth % 8 == 0));
        for tick in steps {
            if tick.sixteenth == 0 {
                let selected = self.player.bar_start(tick.bar);
                bar_start(&mut self.player, tick.bar, selected);
            }
            self.push_chord(tick.frame, tick.bar, tick.sixteenth);
        }
        // Her pattern has no event: what plays is her chords.
        self.player.take_announce();
    }

    /// The playing pattern's step `2 (bar mod 4) + half`.
    fn push_chord(&mut self, frame: usize, bar: u16, sixteenth: u8) {
        let step = 2 * usize::from(bar % 4) + usize::from(sixteenth / 8);
        let chord = self.patterns[usize::from(self.player.playing())][step];
        self.chords.push((frame, chord));
    }

    pub(crate) fn publish(&self) {
        let (pattern, queued) = self.player.state();
        self.values.publish_pattern(pattern, queued);
    }
}
