//! Ruscello: a sample sequencer of four rows, each cell a song sample read at its pitch and
//! stretched by `Stretch` to its length at the song tempo, or kept at its own duration.

use crate::memoria::stereo;
use crate::{PATTERNS, Pattern, State};
use cleo_dsp::{Search, Smoother, Stretch};
use cleo_module::{
    Block, EventKind, Kind, Module, ModuleType, SampleData, SampleSettings, Samples, Setup,
    Transport,
};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::sync::Arc;

/// A pattern's steps, four bars of sixteenths.
pub const STEPS: usize = 64;
pub const ROWS: usize = 4;
const BARS: u16 = 4;
const SIXTEENTHS: u16 = 16;
const FADE_S: f64 = 0.001;
const GAIN_RAMP_S: f64 = 0.020;

pub(crate) static RUSCELLO: ModuleType = ModuleType {
    id: "ruscello",
    kind: Kind::Instrument,
    inputs: 0,
    params: &[],
    indicators: &[],
    uses_patterns: true,
    follows: true,
    sequences: false,
    presets: &[],
};

/// The edge rule: a value out of range read from a file is clamped where it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// The song sample's id.
    pub sample: u32,
    /// The sixteenths the sample fills, 0 for its own duration.
    pub length: u8,
    /// 0–15, 9 at unity.
    pub volume: u8,
    /// −12 to +12 semitones.
    pub transpose: i8,
}

impl Cell {
    /// A new cell's volume.
    pub const VOLUME: u8 = 15;

    fn gain(self, settings: SampleSettings) -> f32 {
        let volume = f32::from(self.volume.min(15));
        ((volume - 9.0) / 6.0).exp2() * 10_f32.powf(settings.gain_db / 20.0)
    }

    fn transpose(self) -> i8 {
        self.transpose.clamp(-12, 12)
    }
}

/// A cell by its step, then row. Saved as the list of its cells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<Placed>", into = "Vec<Placed>")]
pub struct RuscelloPattern {
    cells: Box<[Option<Cell>]>,
}

impl Default for RuscelloPattern {
    fn default() -> Self {
        Self {
            cells: vec![None; STEPS * ROWS].into(),
        }
    }
}

impl RuscelloPattern {
    pub fn cell(&self, step: usize, row: usize) -> Option<Cell> {
        self.cells[step * ROWS + row]
    }

    pub fn set_cell(&mut self, step: usize, row: usize, cell: Option<Cell>) {
        self.cells[step * ROWS + row] = cell;
    }

    fn samples(&self) -> impl Iterator<Item = u32> + '_ {
        self.cells.iter().flatten().map(|cell| cell.sample)
    }
}

#[derive(Serialize, Deserialize)]
struct Placed {
    step: u8,
    row: u8,
    cell: Cell,
}

/// A cell placed outside the grid is ignored.
impl From<Vec<Placed>> for RuscelloPattern {
    fn from(placed: Vec<Placed>) -> Self {
        let mut pattern = Self::default();
        for Placed { step, row, cell } in placed {
            if (usize::from(step) < STEPS) && (usize::from(row) < ROWS) {
                pattern.set_cell(usize::from(step), usize::from(row), Some(cell));
            }
        }
        pattern
    }
}

impl From<RuscelloPattern> for Vec<Placed> {
    fn from(pattern: RuscelloPattern) -> Self {
        (pattern.cells.iter().enumerate())
            .filter_map(|(index, cell)| {
                Some(Placed {
                    step: (index / ROWS) as u8,
                    row: (index % ROWS) as u8,
                    cell: (*cell)?,
                })
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuscelloState {
    #[serde(with = "crate::patterns")]
    patterns: Vec<RuscelloPattern>,
}

impl Default for RuscelloState {
    fn default() -> Self {
        Self {
            patterns: vec![RuscelloPattern::default(); usize::from(PATTERNS)],
        }
    }
}

impl RuscelloState {
    /// The module's edit that plays the samples `ids` with their data and settings, in that
    /// order, built off the audio thread: a cell naming one of them sounds, a sounding read of
    /// a sample not among them ends.
    pub fn samples_edit(
        ids: &[u32],
        samples: &[Arc<SampleData>],
        settings: &[SampleSettings],
    ) -> Box<dyn Any + Send> {
        Box::new(SlotsEdit(slots(ids, samples, settings)))
    }
}

fn slots(ids: &[u32], samples: &[Arc<SampleData>], settings: &[SampleSettings]) -> Vec<Slot> {
    (ids.iter().enumerate())
        .map(|(index, &id)| Slot {
            id,
            data: samples.get(index).cloned(),
            settings: settings.get(index).copied().unwrap_or_default(),
        })
        .collect()
}

impl State for RuscelloState {
    fn module_type(&self) -> &'static ModuleType {
        &RUSCELLO
    }

    fn params(&self) -> &[f32] {
        &[]
    }

    fn params_mut(&mut self) -> &mut [f32] {
        &mut []
    }

    fn build(&self, setup: &Setup) -> Box<dyn Module> {
        let fs = setup.fs;
        Box::new(Ruscello {
            fs,
            fade_len: (FADE_S * fs).round() as u32,
            slots: slots(&self.sample_ids(), &setup.samples, &setup.settings),
            patterns: self.patterns.clone(),
            playing: 0,
            since: 0,
            chord: None,
            position: None,
            last: None,
            voices: std::array::from_fn(|_| Voice {
                reads: [Reader::new(fs), Reader::new(fs)],
                current: 0,
            }),
        })
    }

    fn pattern(&self, index: u8) -> Option<Pattern> {
        Some(Pattern::Ruscello(self.patterns[usize::from(index)].clone()))
    }

    fn factory_pattern(&self, _index: u8) -> Option<Pattern> {
        Some(Pattern::Ruscello(RuscelloPattern::default()))
    }

    fn set_pattern(&mut self, index: u8, pattern: Pattern) -> Box<dyn Any + Send> {
        let Pattern::Ruscello(pattern) = pattern else {
            unreachable!("ModuleState::set_pattern checks the type")
        };
        self.patterns[usize::from(index)] = pattern.clone();
        Box::new((index, pattern))
    }

    fn sample_ids(&self) -> Vec<u32> {
        let ids: BTreeSet<u32> = self
            .patterns
            .iter()
            .flat_map(RuscelloPattern::samples)
            .collect();
        ids.into_iter().collect()
    }

    fn drop_sample(&mut self, id: u32) -> Option<Box<dyn Any + Send>> {
        let mut used = false;
        for cell in self
            .patterns
            .iter_mut()
            .flat_map(|pattern| pattern.cells.iter_mut())
        {
            if cell.is_some_and(|cell| cell.sample == id) {
                *cell = None;
                used = true;
            }
        }
        used.then(|| Box::new(SampleEdit { id, data: None }) as Box<dyn Any + Send>)
    }

    fn sample_loaded(&self, id: u32, data: Arc<SampleData>) -> Option<Box<dyn Any + Send>> {
        (self.patterns.iter().flat_map(RuscelloPattern::samples))
            .any(|sample| sample == id)
            .then(|| {
                Box::new(SampleEdit {
                    id,
                    data: Some(data),
                }) as Box<dyn Any + Send>
            })
    }

    fn sample_settings(&self, id: u32, settings: SampleSettings) -> Option<Box<dyn Any + Send>> {
        (self.patterns.iter().flat_map(RuscelloPattern::samples))
            .any(|sample| sample == id)
            .then(|| Box::new(SettingsEdit { id, settings }) as Box<dyn Any + Send>)
    }
}

/// A sample's data in, the old data back out in the same box.
struct SampleEdit {
    id: u32,
    data: Option<Arc<SampleData>>,
}

/// A sample's settings in, the old ones back out in the same box.
struct SettingsEdit {
    id: u32,
    settings: SampleSettings,
}

/// The samples the module plays in, the old ones back out in the same box.
struct SlotsEdit(Vec<Slot>);

struct Slot {
    id: u32,
    data: Option<Arc<SampleData>>,
    settings: SampleSettings,
}

/// A cell's read on its row.
struct Read {
    slot: usize,
    /// Where the cell lies: its pattern and step.
    pattern: u8,
    step: u8,
    length: u8,
    transpose: i8,
    /// The unshuffled sixteenth it started at.
    base: f64,
    /// The source frame asked for, and its change a sample.
    target: f64,
    rate: f64,
    /// Samples into the falling 1 ms; the read ends at its end.
    fade: Option<u32>,
}

struct Reader {
    stretch: Stretch,
    gain: Smoother,
    read: Option<Read>,
}

impl Reader {
    fn new(fs: f64) -> Self {
        Self {
            stretch: Stretch::new(fs, Search::Decimated),
            gain: Smoother::new(0.0, GAIN_RAMP_S, fs),
            read: None,
        }
    }

    fn fade_out(&mut self) {
        if let Some(read) = &mut self.read {
            read.fade.get_or_insert(0);
        }
    }

    fn end(&mut self) {
        self.read = None;
        self.stretch.stop();
    }
}

/// A row's voice: its newest read and the one fading out under it.
struct Voice {
    reads: [Reader; 2],
    current: usize,
}

struct Ruscello {
    fs: f64,
    fade_len: u32,
    slots: Vec<Slot>,
    patterns: Vec<RuscelloPattern>,
    playing: u8,
    since: u16,
    /// Beatrice's chord key while the track follows her.
    chord: Option<u8>,
    /// The song position in unshuffled sixteenths while playing.
    position: Option<f64>,
    /// The song sixteenth of the last step.
    last: Option<u32>,
    voices: [Voice; ROWS],
}

/// `x` into −7..4, the nearest shift to a key.
fn fold(x: i32) -> i32 {
    (x + 7).rem_euclid(12) - 7
}

impl Ruscello {
    fn step(&mut self, frame: usize, bar: u16, sixteenth: u8, transport: &Transport) {
        let index = u32::from(bar) * u32::from(SIXTEENTHS) + u32::from(sixteenth);
        if self.last == Some(index) {
            return;
        }
        match self.position {
            None => {
                // After Play the first step comes at frame 0 whatever its tick.
                let into =
                    if (frame == 0) && (transport.bar == bar) && (transport.sixteenth == sixteenth)
                    {
                        ((transport.position - f64::from(bar)) * 16.0 - f64::from(sixteenth))
                            .clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                self.position = Some(f64::from(index) + into);
            }
            // Shuffle moves odd sixteenths only: an even one's step, or a jump, is the
            // unshuffled time too.
            Some(_)
                if sixteenth.is_multiple_of(2)
                    || (self.last.map(|last| last + 1) != Some(index)) =>
            {
                self.position = Some(f64::from(index));
            }
            Some(_) => {}
        }
        self.last = Some(index);
        let step = (self.since % BARS) * SIXTEENTHS + u16::from(sixteenth);
        if usize::from(step) >= STEPS {
            return;
        }
        let position = self.position.expect("set above");
        for row in 0..ROWS {
            let Some(cell) = self.patterns[usize::from(self.playing)].cell(usize::from(step), row)
            else {
                continue;
            };
            let voice = &mut self.voices[row];
            let old = voice.current;
            let new = 1 - old;
            voice.reads[new].end();
            voice.reads[old].fade_out();
            voice.current = new;
            let slot = (self.slots.iter())
                .position(|slot| (slot.id == cell.sample) && slot.data.is_some());
            let Some(slot) = slot else {
                continue;
            };
            let reader = &mut voice.reads[new];
            reader.gain.jump(cell.gain(self.slots[slot].settings));
            reader.read = Some(Read {
                slot,
                pattern: self.playing,
                step: step as u8,
                length: cell.length.min(STEPS as u8),
                transpose: cell.transpose(),
                base: position,
                target: 0.0,
                rate: 0.0,
                fade: None,
            });
        }
    }

    /// A sounding cell still in its place takes its new volume and transpose.
    fn reread_cells(&mut self) {
        for (row, voice) in self.voices.iter_mut().enumerate() {
            for reader in &mut voice.reads {
                let Some(read) = &mut reader.read else {
                    continue;
                };
                let slot = &self.slots[read.slot];
                let cell = self.patterns[usize::from(read.pattern)]
                    .cell(usize::from(read.step), row)
                    .filter(|cell| cell.sample == slot.id);
                if let Some(cell) = cell {
                    read.transpose = cell.transpose();
                    reader.gain.set_target(cell.gain(slot.settings));
                }
            }
        }
    }

    /// One sample of every read, then the position moves on by `speed` sixteenths.
    fn tick(&mut self, speed: f64) -> (f32, f32) {
        let mut out = (0.0, 0.0);
        for voice in &mut self.voices {
            for reader in &mut voice.reads {
                let (left, right) = read_sample(
                    reader,
                    &self.slots,
                    self.fs,
                    self.fade_len,
                    self.position,
                    self.chord,
                    speed,
                );
                out.0 += left;
                out.1 += right;
            }
        }
        if let Some(position) = &mut self.position {
            *position += speed;
        }
        out
    }
}

fn read_sample(
    reader: &mut Reader,
    slots: &[Slot],
    fs: f64,
    fade_len: u32,
    position: Option<f64>,
    chord: Option<u8>,
    speed: f64,
) -> (f32, f32) {
    let Some(read) = &mut reader.read else {
        return (0.0, 0.0);
    };
    let slot = &slots[read.slot];
    let Some(data) = slot.data.as_deref() else {
        reader.end();
        return (0.0, 0.0);
    };
    let frames = data.frames() as f64;
    match (read.length, position) {
        (0, _) => read.rate = data.fs() / fs,
        (length, Some(position)) => {
            read.rate = frames * speed / f64::from(length);
            read.target = frames * (position - read.base) / f64::from(length);
        }
        (_, None) => {}
    }
    let target = read.target;
    read.target += read.rate;
    if (read.fade.is_none()) && (target + f64::from(fade_len) * read.rate >= frames) {
        read.fade = Some(0);
    }
    let follow = match (chord, slot.settings.key) {
        (Some(chord), Some(key)) => fold(i32::from(chord) - i32::from(key)),
        _ => 0,
    };
    let semitones = f64::from(read.transpose) + f64::from(follow);
    let ratio = data.fs() / fs
        * (f64::from(slot.settings.fine_tune_cents) / 1200.0 + semitones / 12.0).exp2();
    let (left, right) = match data.samples() {
        Samples::I16 { channels, scale } => {
            let (left, right) = stereo(channels);
            let (l, r) = (reader.stretch).tick(left, right, data.fs(), target, ratio);
            (l * scale, r * scale)
        }
        Samples::F32(channels) => {
            let (left, right) = stereo(channels);
            (reader.stretch).tick(left, right, data.fs(), target, ratio)
        }
    };
    let fade = match read.fade {
        None => 1.0,
        Some(i) => (0.5 + 0.5 * (PI * f64::from(i) / f64::from(fade_len)).cos()) as f32,
    };
    if let Some(i) = &mut read.fade {
        *i += 1;
        if *i >= fade_len {
            reader.end();
        }
    }
    let gain = fade * reader.gain.tick();
    (gain * left, gain * right)
}

impl Module for Ruscello {
    fn process(&mut self, block: &mut Block<'_>) {
        let transport = block.transport;
        // shortcut: a bar tempo met inside the block moves the position from the next block,
        // up to a block late until the next even step; take the tempo from a step if it is heard.
        let speed = transport.tempo_bpm * 4.0 / 60.0 / self.fs;
        let mut next_event = 0;
        for frame in 0..block.frames() {
            while let Some(&event) = block.events().get(next_event)
                && (event.frame == frame)
            {
                match event.kind {
                    EventKind::Pattern { index, since } => {
                        self.playing = index.min(PATTERNS - 1);
                        self.since = since;
                    }
                    EventKind::Chord(chord) => self.chord = chord.map(|chord| chord.key.min(11)),
                    EventKind::Step { bar, sixteenth, .. } => {
                        self.step(frame, bar, sixteenth, &transport);
                    }
                    EventKind::Stop => self.stop(),
                    _ => {}
                }
                next_event += 1;
            }
            let (left, right) = self.tick(speed);
            block.outputs[0][frame] = left;
            block.outputs[1][frame] = right;
        }
    }

    fn edit(&mut self, mut edit: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
        if let Some(SampleEdit { id, data }) = edit.downcast_mut()
            && let Some(slot) = self.slots.iter_mut().find(|slot| slot.id == *id)
        {
            std::mem::swap(data, &mut slot.data);
        } else if let Some(SettingsEdit { id, settings }) = edit.downcast_mut()
            && let Some(slot) = self.slots.iter_mut().find(|slot| slot.id == *id)
        {
            std::mem::swap(settings, &mut slot.settings);
            self.reread_cells();
        } else if let Some(SlotsEdit(slots)) = edit.downcast_mut() {
            for reader in self.voices.iter_mut().flat_map(|voice| &mut voice.reads) {
                let Some(read) = &mut reader.read else {
                    continue;
                };
                let id = self.slots[read.slot].id;
                match slots.iter().position(|slot| slot.id == id) {
                    Some(slot) => read.slot = slot,
                    None => reader.end(),
                }
            }
            std::mem::swap(slots, &mut self.slots);
        } else if let Some((index, pattern)) = edit.downcast_mut::<(u8, RuscelloPattern)>() {
            std::mem::swap(pattern, &mut self.patterns[usize::from(*index)]);
            self.reread_cells();
        }
        Some(edit)
    }

    /// Every read fades out over 1 ms and frees its voice.
    fn stop(&mut self) {
        for reader in self.voices.iter_mut().flat_map(|voice| &mut voice.reads) {
            reader.fade_out();
        }
        self.position = None;
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModuleState;
    use cleo_dsp::test_util::{
        LEFT_SEED, RATES, RIGHT_SEED, noise, period_frequency, rms_db, silent_from, sine,
    };
    use cleo_dsp::{Interpolator, fixed_point};
    use cleo_module::{Chord, Depth, Event};

    const TEMPO: f64 = 120.0;
    const BLOCK: usize = 256;

    fn sixteenth(fs: f64) -> f64 {
        fs * 60.0 / TEMPO / 4.0
    }

    fn sample(fs: f64, left: Vec<f32>, right: Vec<f32>) -> Arc<SampleData> {
        Arc::new(SampleData::new(
            fs,
            Depth::Float,
            Samples::F32(vec![left.into(), right.into()].into()),
        ))
    }

    fn mono(fs: f64, channel: Vec<f32>) -> Arc<SampleData> {
        Arc::new(SampleData::new(
            fs,
            Depth::Float,
            Samples::F32(vec![channel.into()].into()),
        ))
    }

    fn cell(sample: u32, length: u8, transpose: i8) -> Cell {
        Cell {
            sample,
            length,
            volume: 9,
            transpose,
        }
    }

    /// Pattern 0's cells by `(step, row, cell)`.
    fn state(cells: &[(usize, usize, Cell)]) -> RuscelloState {
        let mut state = RuscelloState::default();
        for &(step, row, cell) in cells {
            state.patterns[0].set_cell(step, row, Some(cell));
        }
        state
    }

    /// Built with each sample its settings, in the state's `sample_ids` order.
    fn build(
        state: &RuscelloState,
        fs: f64,
        samples: Vec<(Arc<SampleData>, SampleSettings)>,
    ) -> Box<dyn Module> {
        let (samples, settings) = samples.into_iter().unzip();
        ModuleState::Ruscello(state.clone()).build(&Setup {
            fs,
            max_block: BLOCK,
            samples,
            settings,
        })
    }

    fn plain(data: Arc<SampleData>) -> (Arc<SampleData>, SampleSettings) {
        (data, SampleSettings::default())
    }

    /// The song from sixteenth `from` with a step at each sixteenth until `stop`, the events
    /// added, Pattern 0 at the first frame.
    struct Play {
        fs: f64,
        len: usize,
        tempo: f64,
        from: usize,
        stop: Option<usize>,
        events: Vec<(usize, EventKind)>,
        steps: bool,
    }

    impl Play {
        fn new(fs: f64, len: usize) -> Self {
            Self {
                fs,
                len,
                tempo: TEMPO,
                from: 0,
                stop: None,
                events: Vec::new(),
                steps: true,
            }
        }

        fn sixteenth(&self) -> f64 {
            self.fs * 60.0 / self.tempo / 4.0
        }

        fn step_frame(&self, index: usize) -> usize {
            ((index - self.from) as f64 * self.sixteenth()).round() as usize
        }

        fn render(&self, module: &mut dyn Module) -> [Vec<f32>; 2] {
            let mut events = vec![(0, EventKind::Pattern { index: 0, since: 0 })];
            for index in self.from.. {
                let frame = self.step_frame(index);
                if (!self.steps)
                    || (frame >= self.len)
                    || self.stop.is_some_and(|stop| frame >= stop)
                {
                    break;
                }
                events.push((frame, step_at(index)));
            }
            events.extend(self.events.iter().copied());
            if let Some(stop) = self.stop {
                events.push((stop, EventKind::Stop));
            }
            events.sort_by_key(|&(frame, _)| frame);
            let mut out = [Vec::with_capacity(self.len), Vec::with_capacity(self.len)];
            for start in (0..self.len).step_by(BLOCK) {
                let end = (start + BLOCK).min(self.len);
                let mut block_events: Vec<Event> = (events.iter())
                    .filter(|(frame, _)| (start..end).contains(frame))
                    .map(|&(frame, kind)| Event {
                        frame: frame - start,
                        kind,
                    })
                    .collect();
                let position = self.from as f64 + start as f64 / self.sixteenth();
                let index = position.floor() as usize;
                let transport = Transport {
                    tempo_bpm: self.tempo,
                    playing: self.stop.is_none_or(|stop| start < stop),
                    bar: (index / 16) as u16,
                    sixteenth: (index % 16) as u8,
                    position: position / 16.0,
                    ..Transport::default()
                };
                let (mut left, mut right) = (vec![0.0; end - start], vec![0.0; end - start]);
                module.process(&mut Block::new(
                    &[],
                    [&mut left, &mut right],
                    transport,
                    &mut block_events,
                    &mut [],
                    &mut [],
                ));
                out[0].extend(left);
                out[1].extend(right);
            }
            out
        }
    }

    fn step_at(index: usize) -> EventKind {
        EventKind::Step {
            bar: (index / 16) as u16,
            sixteenth: (index % 16) as u8,
            sequence: false,
        }
    }

    fn chord(key: u8) -> EventKind {
        EventKind::Chord(Some(Chord {
            key,
            minor: false,
            octave: false,
        }))
    }

    fn peak(signal: &[f32]) -> f32 {
        signal.iter().fold(0.0, |peak, &x| peak.max(x.abs()))
    }

    fn cents(frequency: f64, expected: f64) -> f64 {
        1200.0 * (frequency / expected).log2()
    }

    fn fade_len(fs: f64) -> usize {
        (FADE_S * fs).round() as usize
    }

    #[test]
    fn sample_at_its_own_tempo_reads_itself() {
        for fs in RATES {
            let len = fs as usize;
            let (left, right) = (noise(LEFT_SEED, len, 0.5), noise(RIGHT_SEED, len, 0.5));
            let state = state(&[(0, 0, cell(3, 0, 0))]);
            let mut module = build(
                &state,
                fs,
                vec![plain(sample(fs, left.clone(), right.clone()))],
            );
            let out = Play::new(fs, len - 1000).render(module.as_mut());
            let kernel = Interpolator::shared().kernel(1.0);
            for (channel, source) in [(0, &left), (1, &right)] {
                let (mut error, mut energy) = (0.0, 0.0);
                for (n, &y) in out[channel].iter().enumerate() {
                    let x = kernel.read(source, fixed_point(n as f64));
                    error += f64::from(y - x).powi(2);
                    energy += f64::from(x).powi(2);
                }
                let db = 10.0 * (error / energy).log10();
                assert!(db < -120.0, "{fs} Hz channel {channel}: {db:.1} dB");
            }
        }
    }

    /// The frequency of a 1 kHz sine sample of rate `source_fs` in a cell without a length.
    fn played_frequency(
        fs: f64,
        source_fs: f64,
        settings: SampleSettings,
        transpose: i8,
        events: &[(usize, EventKind)],
    ) -> f64 {
        let tone = sine(1000.0, source_fs, source_fs as usize, 0.5);
        let state = state(&[(0, 0, cell(0, 0, transpose))]);
        let mut module = build(&state, fs, vec![(mono(source_fs, tone), settings)]);
        let mut play = Play::new(fs, (0.6 * fs) as usize);
        play.events.extend_from_slice(events);
        let out = play.render(module.as_mut());
        period_frequency(&out[0][(0.1 * fs) as usize..], fs).expect("a tone")
    }

    #[test]
    fn rate_takes_the_sample_rate_fine_tune_and_transpose() {
        for fs in RATES {
            for source_fs in [22050.0, 44100.0, 48000.0, 96000.0] {
                let frequency = played_frequency(fs, source_fs, SampleSettings::default(), 0, &[]);
                let error = cents(frequency, 1000.0);
                assert!(
                    error.abs() < 1.0,
                    "{source_fs} Hz at {fs} Hz: {error:.3} cents"
                );
            }
        }
        let fs = 48000.0;
        for (fine_tune_cents, transpose) in [(100.0, 0), (-100.0, 0), (0.0, 12), (0.0, -12)] {
            let settings = SampleSettings {
                fine_tune_cents,
                ..SampleSettings::default()
            };
            let frequency = played_frequency(fs, 44100.0, settings, transpose, &[]);
            let expected = f64::from(fine_tune_cents) + 100.0 * f64::from(transpose);
            let error = cents(frequency, 1000.0) - expected;
            assert!(
                error.abs() < 1.0,
                "{fine_tune_cents} cents, {transpose}: {error:.3}"
            );
        }
    }

    #[test]
    fn following_folds_the_chord_against_the_sample_key() {
        let fs = 44100.0;
        // The chord key less the sample's: 5 folds to −7, 4 to +4, −8 to +4.
        for (chord_key, key, shift) in [(5, 0, -7), (4, 0, 4), (0, 8, 4), (2, 2, 0)] {
            let settings = SampleSettings {
                key: Some(key),
                ..SampleSettings::default()
            };
            let frequency = played_frequency(fs, 44100.0, settings, 0, &[(0, chord(chord_key))]);
            let error = cents(frequency, 1000.0) - 100.0 * f64::from(shift);
            assert!(
                error.abs() < 1.0,
                "{chord_key} against {key}: {error:.3} cents"
            );
        }
    }

    #[test]
    fn not_following_keeps_the_sample_key() {
        let fs = 44100.0;
        let in_e = SampleSettings {
            key: Some(4),
            ..SampleSettings::default()
        };
        let frequency = played_frequency(fs, 44100.0, in_e, 0, &[]);
        assert!(cents(frequency, 1000.0).abs() < 1.0, "{frequency} Hz");
        let events = [(0, chord(0)), (100, EventKind::Chord(None))];
        let frequency = played_frequency(fs, 44100.0, in_e, 0, &events);
        assert!(
            cents(frequency, 1000.0).abs() < 1.0,
            "after following: {frequency} Hz"
        );
    }

    #[test]
    fn cell_without_length_keeps_the_sample_duration() {
        let (fs, source_fs, seconds) = (44100.0, 22050.0, 0.5);
        let tone = sine(1000.0, source_fs, (seconds * source_fs) as usize, 0.5);
        let own = rms_db(&sine(1000.0, fs, (0.2 * fs) as usize, 0.5));
        for transpose in [-12, -7, 4, 12] {
            let state = state(&[(0, 0, cell(0, 0, transpose))]);
            let mut module = build(&state, fs, vec![plain(mono(source_fs, tone.clone()))]);
            let out = Play::new(fs, fs as usize).render(module.as_mut());
            let middle = &out[0][(0.1 * fs) as usize..(0.4 * fs) as usize];
            let frequency = period_frequency(middle, fs).unwrap();
            let error = cents(frequency, 1000.0) - 100.0 * f64::from(transpose);
            assert!(error.abs() < 1.0, "{transpose}: {error:.3} cents");
            let level = rms_db(middle) - own;
            assert!(level.abs() < 0.1, "{transpose}: {level:.3} dB");
            let duration = silent_from(&out[0]).unwrap() as f64 / fs;
            assert!(
                (duration - seconds).abs() < 0.040,
                "{transpose}: {duration:.4} s"
            );
        }
    }

    #[test]
    fn cell_with_a_length_stretches_at_its_pitch() {
        let fs = 44100.0;
        let length = 8;
        let song = f64::from(length) * sixteenth(fs);
        let hop = (0.020 * fs).round() as usize;
        for alpha in [0.5, 0.8, 1.25, 2.0] {
            let frames = (alpha * song) as usize;
            for transpose in [0, 7] {
                let tone = sine(1000.0, fs, frames, 0.5);
                let state = state(&[(0, 0, cell(0, length, transpose))]);
                let mut module = build(&state, fs, vec![plain(mono(fs, tone))]);
                let out = Play::new(fs, song as usize).render(module.as_mut());
                let middle = &out[0][(0.1 * song) as usize..(0.8 * song) as usize];
                let frequency = period_frequency(middle, fs).unwrap();
                let error = cents(frequency, 1000.0) - 100.0 * f64::from(transpose);
                assert!(error.abs() < 1.0, "{alpha} {transpose}: {error:.3} cents");

                // A ramp of its frame numbers: just before a grain's end its read is the grain's
                // alone, so the grain's start frame is that read less the grain's read so far.
                let ramp: Vec<f32> = (0..frames).map(|n| n as f32).collect();
                let mut module = build(&state, fs, vec![plain(mono(fs, ramp))]);
                let out = Play::new(fs, song as usize).render(module.as_mut());
                let ratio = (f64::from(transpose) / 12.0).exp2();
                let rate = frames as f64 / song;
                for grain in 1..(0.9 * song) as usize / hop {
                    let start = grain * hop;
                    let read = f64::from(out[0][start + hop - 1]) - ratio * (hop - 1) as f64;
                    let drift_ms = 1000.0 * (read - rate * start as f64) / fs;
                    assert!(drift_ms.abs() <= 10.1, "{alpha} {transpose} grain {grain}");
                }
            }
        }
    }

    #[test]
    fn click_train_keeps_each_click_on_its_step_once() {
        let fs = 44100.0;
        let steps = 16;
        let frames = (f64::from(steps) * sixteenth(fs)) as usize;
        let mut clicks = vec![0.0; frames];
        for step in 0..steps {
            clicks[(f64::from(step) * sixteenth(fs)) as usize + 100] = 1.0;
        }
        let state = state(&[(0, 0, cell(0, steps as u8, 0))]);
        for factor in [0.8, 1.25] {
            let mut module = build(&state, fs, vec![plain(mono(fs, clicks.clone()))]);
            let mut play = Play::new(fs, (15.5 * sixteenth(fs) / factor) as usize);
            play.tempo = TEMPO * factor;
            let out = play.render(module.as_mut());
            let near = |n: usize| {
                (0..16).any(|step| {
                    let click = play.step_frame(step) as f64 + 100.0 / factor;
                    (n as f64 - click).abs() <= 0.010 * fs
                })
            };
            let loudest = peak(&out[0]);
            for step in 0..15 {
                let click = (play.step_frame(step) as f64 + 100.0 / factor) as usize;
                let window = (0.010 * fs) as usize;
                let here = peak(&out[0][click - window.min(click)..click + window]);
                assert!(here > 0.5 * loudest, "{factor}: step {step} has no click");
            }
            for (n, &y) in out[0].iter().enumerate() {
                assert!(
                    near(n) || (y.abs() < 0.1 * loudest),
                    "{factor}: a copy at {n}"
                );
            }
        }
    }

    #[test]
    fn sample_starts_whole_at_its_step() {
        for fs in RATES {
            let state = state(&[(2, 0, cell(0, 0, 0))]);
            let mut module = build(&state, fs, vec![plain(mono(fs, vec![1.0; 4000]))]);
            let play = Play::new(fs, 3 * sixteenth(fs) as usize);
            let out = play.render(module.as_mut());
            let at = play.step_frame(2);
            assert!(
                out[0][..at].iter().all(|&x| x == 0.0),
                "{fs} Hz: silent before"
            );
            let first = Interpolator::shared().kernel(1.0).read(&[1.0_f32; 4000], 0);
            assert_eq!(out[0][at], first, "{fs} Hz");
        }
    }

    #[test]
    fn stopping_voice_fades_its_own_last_ms() {
        for fs in RATES {
            let len = fs as usize;
            let state = state(&[
                (0, 0, cell(0, 0, 0)),
                (4, 0, cell(1, 0, 0)),
                (0, 1, cell(2, 0, 0)),
            ]);
            let samples = vec![
                plain(sample(fs, vec![1.0; len], vec![-1.0; len])),
                plain(mono(fs, vec![0.0; len])),
                plain(mono(fs, vec![0.25; len])),
            ];
            let mut module = build(&state, fs, samples);
            let play = Play::new(fs, 6 * sixteenth(fs) as usize);
            let out = play.render(module.as_mut());
            let (cut, n) = (play.step_frame(4), fade_len(fs));
            let other = Interpolator::shared()
                .kernel(1.0)
                .read(&vec![0.25_f32; len], fixed_point(1000.0));
            for (channel, sign) in [(0, 1.0), (1, -1.0)] {
                let fading: Vec<f32> = out[channel][cut..cut + n]
                    .iter()
                    .map(|&y| sign * (y - other))
                    .collect();
                assert!((fading[0] - 1.0).abs() < 1e-3, "{fs} Hz channel {channel}");
                assert!(
                    fading.windows(2).all(|pair| pair[1] < pair[0]),
                    "{fs} Hz channel {channel}: falls",
                );
                for &y in &out[channel][cut + n..cut + 2 * n] {
                    assert!((y - other).abs() < 1e-6, "{fs} Hz channel {channel}: {y}");
                }
            }
        }
    }

    #[test]
    fn new_cell_on_a_sounding_row_starts_at_its_step_and_cuts_the_old_in_a_ms() {
        for fs in RATES {
            let len = fs as usize;
            let state = state(&[(0, 0, cell(0, 0, 0)), (4, 0, cell(1, 0, 0))]);
            let quiet = vec![
                plain(mono(fs, vec![0.5; len])),
                plain(mono(fs, vec![0.0; len])),
            ];
            let mut module = build(&state, fs, quiet);
            let play = Play::new(fs, 6 * sixteenth(fs) as usize);
            let out = play.render(module.as_mut());
            let (cut, n) = (play.step_frame(4), fade_len(fs));
            assert!(
                out[0][cut + n..].iter().all(|&y| y == 0.0),
                "{fs} Hz: the old is gone"
            );

            let loud = vec![
                plain(mono(fs, vec![0.0; len])),
                plain(mono(fs, vec![1.0; len])),
            ];
            let mut module = build(&state, fs, loud);
            let out = play.render(module.as_mut());
            let first = Interpolator::shared()
                .kernel(1.0)
                .read(&vec![1.0_f32; len], 0);
            assert_eq!(out[0][cut], first, "{fs} Hz: the new starts at its step");
        }
    }

    #[test]
    fn end_and_stop_reach_zero_within_a_ms() {
        for fs in RATES {
            let frames = (0.2 * fs) as usize;
            let state = state(&[(0, 0, cell(0, 0, 0)), (0, 1, cell(1, 0, 0))]);
            let samples = vec![
                plain(mono(fs, vec![0.5; frames])),
                plain(mono(fs, vec![0.5; 4 * frames])),
            ];
            let mut module = build(&state, fs, samples);
            let mut play = Play::new(fs, fs as usize);
            let stop = (0.5 * fs) as usize;
            play.stop = Some(stop);
            let out = play.render(module.as_mut());
            let n = fade_len(fs);
            let ended = &out[0][frames - n..frames];
            assert!(
                ended.iter().all(|&y| (y - 0.5).abs() < 0.5 + 1e-3),
                "{fs} Hz"
            );
            let first_alone = &out[0][frames + 1..frames + 100];
            assert!(
                first_alone.iter().all(|&y| (y - 0.5).abs() < 1e-3),
                "{fs} Hz: ended"
            );
            assert_eq!(silent_from(&out[0]), Some(stop + n), "{fs} Hz: stopped");
        }
    }

    #[test]
    fn read_stops_at_the_sample_end() {
        let (fs, source_fs) = (44100.0, 96000.0);
        let frames = 9600;
        // Stretch 4: the sample's own 0.1 s fills 0.4 s, read at ρ 5.81.
        let length = (0.4 * fs / sixteenth(fs)).round() as u8;
        let settings = SampleSettings {
            fine_tune_cents: 100.0,
            key: Some(8),
            ..SampleSettings::default()
        };
        let state = state(&[(0, 0, cell(0, length, 12))]);
        let mut module = build(
            &state,
            fs,
            vec![(mono(source_fs, vec![0.5; frames]), settings)],
        );
        let mut play = Play::new(fs, fs as usize);
        play.events.push((0, chord(0)));
        let out = play.render(module.as_mut());
        // Where the target reaches the last frame; the grains, read 10 times faster than the
        // target moves, reach it sooner.
        let end = (f64::from(length) * sixteenth(fs)).round() as usize;
        assert!(out[0].iter().all(|y| y.is_finite()));
        let silent = silent_from(&out[0]).unwrap();
        assert!(silent <= end + 1, "silent from {silent}, the end at {end}");
        assert!(peak(&out[0][..1000]) > 0.25, "it sounds");
    }

    #[test]
    fn stop_frees_voices_and_play_starts_at_the_cursor() {
        for fs in RATES {
            let len = fs as usize;
            let state = state(&[(0, 0, cell(0, 0, 0)), (4, 1, cell(1, 0, 0))]);
            let samples = vec![
                plain(mono(fs, vec![1.0; len])),
                plain(mono(fs, vec![0.5; len])),
            ];
            let mut module = build(&state, fs, samples);
            let mut play = Play::new(fs, 2 * sixteenth(fs) as usize);
            let stop = sixteenth(fs) as usize;
            play.stop = Some(stop);
            let out = play.render(module.as_mut());
            assert_eq!(silent_from(&out[0]), Some(stop + fade_len(fs)), "{fs} Hz");

            let mut play = Play::new(fs, 6 * sixteenth(fs) as usize);
            play.from = 2;
            play.events.push((0, EventKind::Play));
            let out = play.render(module.as_mut());
            let at = play.step_frame(4);
            assert!(
                out[0][..at].iter().all(|&y| y == 0.0),
                "{fs} Hz: before the cursor"
            );
            assert!(
                (out[0][at + 100] - 0.5).abs() < 1e-3,
                "{fs} Hz: {}",
                out[0][at + 100]
            );
        }
    }

    #[test]
    fn volume_and_sample_gain_follow_the_formula() {
        let fs = 48000.0;
        for (volume, gain_db) in [
            (15, 0.0),
            (9, 0.0),
            (4, 0.0),
            (0, 0.0),
            (9, -6.0),
            (12, 3.0),
        ] {
            let mut state = state(&[(0, 0, cell(0, 0, 0))]);
            state.patterns[0].set_cell(
                0,
                0,
                Some(Cell {
                    volume,
                    ..cell(0, 0, 0)
                }),
            );
            let settings = SampleSettings {
                gain_db,
                ..SampleSettings::default()
            };
            let mut module = build(&state, fs, vec![(mono(fs, vec![0.5; 4800]), settings)]);
            let out = Play::new(fs, 2000).render(module.as_mut());
            let db = 20.0 * f64::from(out[0][1000] / 0.5).log10();
            let expected =
                20.0 * 2_f64.log10() * f64::from(i32::from(volume) - 9) / 6.0 + f64::from(gain_db);
            assert!(
                (db - expected).abs() < 0.01,
                "{volume} {gain_db}: {db:.4} dB"
            );
        }
    }

    #[test]
    fn pattern_edit_moves_a_sounding_cells_volume_in_20_ms() {
        let fs = 48000.0;
        let state = state(&[(0, 0, cell(0, 0, 0))]);
        let mut module = build(&state, fs, vec![plain(mono(fs, vec![0.5; 48000]))]);
        let play = Play::new(fs, 1000);
        play.render(module.as_mut());
        let mut quieter = state.patterns[0].clone();
        quieter.set_cell(
            0,
            0,
            Some(Cell {
                volume: 3,
                ..cell(0, 0, 0)
            }),
        );
        module.edit(Box::new((0_u8, quieter)));
        let mut later = Play::new(fs, 2000);
        later.steps = false;
        let out = later.render(module.as_mut());
        assert!(out[0][480] < 0.5 && out[0][480] > 0.25, "{}", out[0][480]);
        assert!((out[0][1500] - 0.25).abs() < 1e-3, "{}", out[0][1500]);
    }

    #[test]
    fn samples_edit_keeps_the_sounding_read_and_plays_as_if_built_with_it() {
        let fs = 48000.0;
        let first = sample(
            fs,
            noise(LEFT_SEED, 48000, 0.5),
            noise(RIGHT_SEED, 48000, 0.5),
        );
        let added = mono(fs, sine(440.0, fs, 12000, 0.5));
        let before = state(&[(0, 0, cell(5, 0, 0))]);
        // A smaller id moves the sounding sample to the second slot.
        let after = state(&[(0, 0, cell(5, 0, 0)), (8, 1, cell(2, 0, 0))]);
        let both = vec![Arc::clone(&added), Arc::clone(&first)];
        let whole = Play::new(fs, 20 * 6000);
        let whole = whole.render(&mut *build(
            &after,
            fs,
            both.iter().cloned().map(plain).collect(),
        ));
        let mut module = build(&before, fs, vec![plain(first)]);
        let [mut left, mut right] = Play::new(fs, 4 * 6000).render(&mut *module);
        let settings = [SampleSettings::default(); 2];
        module.edit(RuscelloState::samples_edit(&[2, 5], &both, &settings));
        module.edit(Box::new((0_u8, after.patterns[0].clone())));
        let rest = Play {
            from: 4,
            ..Play::new(fs, 16 * 6000)
        }
        .render(&mut *module);
        left.extend(&rest[0]);
        right.extend(&rest[1]);
        assert!((left == whole[0]) && (right == whole[1]));
        // The first sample has ended by step 8.
        let row = &whole[1][8 * 6000 + 100..9 * 6000];
        assert!(row.iter().any(|&x| x.abs() > 0.4), "the added cell sounds");
    }

    #[test]
    fn silence_and_an_empty_grid_give_exact_zeros() {
        for fs in RATES {
            let mut module = build(&RuscelloState::default(), fs, Vec::new());
            let out = Play::new(fs, fs as usize).render(module.as_mut());
            assert!(out.iter().flatten().all(|&x| x == 0.0), "{fs} Hz");
            let state = state(&[(0, 0, cell(0, 0, 0))]);
            let mut module = build(&state, fs, vec![plain(mono(fs, vec![0.0; 4800]))]);
            let out = Play::new(fs, fs as usize).render(module.as_mut());
            assert!(
                out.iter().flatten().all(|&x| x == 0.0),
                "{fs} Hz: a silent sample"
            );
        }
    }

    #[test]
    fn every_ratio_and_stretch_with_a_cut_at_every_fade_point_stays_bounded() {
        let fs = 44100.0;
        let n = fade_len(fs);
        // ρ from 0.25 to 5.81: the source rate, transpose, fold and fine tune.
        for (source_fs, transpose, key, cents) in [
            (22050.0, -12, None, 0.0),
            (44100.0, 0, None, 0.0),
            (96000.0, 12, Some(8), 100.0),
        ] {
            for stretch in [0.25, 1.0, 4.0] {
                let length = 4_u8;
                let frames =
                    (f64::from(length) * sixteenth(fs) / stretch * source_fs / fs) as usize;
                let settings = SampleSettings {
                    fine_tune_cents: cents,
                    key,
                    ..SampleSettings::default()
                };
                let samples: Vec<_> = (0..4)
                    .map(|seed| {
                        let data = noise(LEFT_SEED ^ seed, frames, 0.5);
                        (mono(source_fs, data), settings)
                    })
                    .collect();
                let bound: f32 = samples
                    .iter()
                    .map(|(data, _)| peak(data_channel(data)))
                    .sum();
                let state = state(&[
                    (0, 0, cell(0, length, transpose)),
                    (1, 0, cell(1, length, transpose)),
                    (2, 0, cell(2, length, transpose)),
                    (2, 1, cell(3, length, transpose)),
                ]);
                for cut in 0..=n {
                    let mut module = build(&state, fs, samples.clone());
                    let mut play = Play::new(fs, 3000);
                    play.steps = false;
                    play.events = vec![
                        (0, chord(0)),
                        (0, step_at(0)),
                        (1000, step_at(1)),
                        (1000 + cut, step_at(2)),
                    ];
                    let out = play.render(module.as_mut());
                    for &y in out.iter().flatten() {
                        assert!(
                            y.is_finite() && (y.abs() <= bound),
                            "{source_fs} {stretch} {cut}"
                        );
                    }
                }
            }
        }
    }

    fn data_channel(data: &SampleData) -> &[f32] {
        match data.samples() {
            Samples::F32(channels) => &channels[0],
            Samples::I16 { .. } => unreachable!("the tests' samples are f32"),
        }
    }

    #[test]
    fn patterns_save_their_cells_and_samples_drop_out() {
        let mut state = state(&[(5, 2, cell(7, 3, -2)), (63, 3, cell(9, 0, 4))]);
        state.patterns[40].set_cell(0, 0, Some(cell(7, 0, 0)));
        let text = ron::to_string(&state).unwrap();
        let read: RuscelloState = ron::from_str(&text).unwrap();
        assert_eq!(read, state);
        assert_eq!(state.sample_ids(), [7, 9]);
        assert!(state.drop_sample(7).is_some());
        assert_eq!(state.sample_ids(), [9]);
        assert!(state.drop_sample(7).is_none());
        let outside: RuscelloPattern = ron::from_str(
            "[(step: 64, row: 0, cell: (sample: 1, length: 0, volume: 9, transpose: 0)), \
             (step: 1, row: 4, cell: (sample: 1, length: 0, volume: 9, transpose: 0))]",
        )
        .unwrap();
        assert_eq!(outside, RuscelloPattern::default());
    }
}
