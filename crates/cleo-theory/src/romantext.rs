//! `RomanText`: the text form of a harmonic analysis (`m1 G: I b3 V7`), read into keyed chord
//! events and written back.

use std::collections::{BTreeMap, BTreeSet};

use crate::roman::{self, Chord, RomanError};
use crate::{Key, PitchClass, TICKS_PER_QUARTER};

/// music21's limit on the number of measures (`defaults.maxMeasures`).
pub const MAX_MEASURE: u32 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeSignature {
    numerator: u32,
    denominator: u32,
}

impl TimeSignature {
    pub const COMMON: Self = Self {
        numerator: 4,
        denominator: 4,
    };

    /// `None` unless the numerator is 1 to 99 and the denominator a power of two up to 64.
    #[must_use]
    pub const fn new(numerator: u32, denominator: u32) -> Option<Self> {
        if (numerator >= 1)
            && (numerator <= 99)
            && denominator.is_power_of_two()
            && (denominator <= 64)
        {
            Some(Self {
                numerator,
                denominator,
            })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn numerator(self) -> u32 {
        self.numerator
    }

    #[must_use]
    pub const fn denominator(self) -> u32 {
        self.denominator
    }

    #[must_use]
    pub const fn bar_ticks(self) -> u32 {
        self.numerator * self.unit_ticks()
    }

    /// music21's beat: three units in a compound metre (3/8, 6/8, 9/8, 12/8, 6/4, …), else one.
    #[must_use]
    pub const fn beat_ticks(self) -> u32 {
        let compound =
            self.numerator.is_multiple_of(3) && ((self.numerator > 3) || (self.denominator >= 8));
        if compound {
            3 * self.unit_ticks()
        } else {
            self.unit_ticks()
        }
    }

    const fn unit_ticks(self) -> u32 {
        4 * TICKS_PER_QUARTER / self.denominator
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    /// Empty when the file names none.
    pub title: String,
    pub composer: String,
    /// The measure from which each time signature holds, ascending; 4/4 before the first.
    pub time_signatures: Vec<(u32, TimeSignature)>,
    /// Ascending by measure, then by offset.
    pub events: Vec<Event>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub measure: u32,
    /// Ticks from the start of the measure.
    pub offset: u32,
    pub key: Key,
    /// `None` is no chord (`NC`).
    pub figure: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedChord {
    /// Ticks from the start of the first measure.
    pub start: u32,
    pub key: Key,
    pub chord: Option<Chord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// 1-based.
    pub line: usize,
    /// The skipped token, or the whole line when the line is skipped.
    pub token: String,
    pub reason: SkipReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// A tag other than `Title`, `Composer` and `Time Signature`, or a line that is neither a
    /// tag nor a measure.
    Tag,
    TimeSignature,
    /// A variant reading (`m1var1`).
    Variant,
    /// A measure of a repeat ending (`m15a`).
    RepeatEnding,
    /// Unreadable, above [`MAX_MEASURE`], or not above the previous measure line's.
    MeasureNumber,
    /// A range that does not copy (`m5-8 I`), an unreadable target, ranges of different
    /// lengths, or a target outside the measures read so far.
    Copy,
    /// Repeat signs, phrase boundaries and parentheses.
    Mark,
    OptionalKey,
    KeySignature,
    Key,
    /// Unreadable, outside the bar, not a whole number of ticks, or not after the previous
    /// chord; a chord after an unreadable beat is skipped for the same reason.
    Beat,
    /// A second reading of the previous chord (`C: vi G: ii`); its key still holds afterwards.
    Pivot,
    /// Outside the subset of [`roman::parse`].
    Figure,
}

impl Analysis {
    #[must_use]
    pub fn time_signature_at(&self, measure: u32) -> TimeSignature {
        self.time_signatures
            .iter()
            .rev()
            .find(|&&(from, _)| from <= measure)
            .map_or(TimeSignature::COMMON, |&(_, time_signature)| time_signature)
    }

    /// The events as chords on one time line. Measures without a line count as full bars;
    /// ticks count from measure 1, or from measure 0 when an event is there.
    ///
    /// # Errors
    ///
    /// The first figure outside the subset of [`roman::parse`]; [`parse`] never returns one.
    pub fn chords(&self) -> Result<Vec<TimedChord>, RomanError> {
        let mut measure = self.events.first().map_or(1, |event| event.measure.min(1));
        let mut measure_start: u32 = 0;
        self.events
            .iter()
            .map(|event| {
                while measure < event.measure {
                    measure_start =
                        measure_start.saturating_add(self.time_signature_at(measure).bar_ticks());
                    measure += 1;
                }
                let chord = event
                    .figure
                    .as_deref()
                    .map(|figure| roman::parse(figure, event.key))
                    .transpose()?;
                Ok(TimedChord {
                    start: measure_start.saturating_add(event.offset),
                    key: event.key,
                    chord,
                })
            })
            .collect()
    }
}

/// Reads `RomanText` leniently: whatever is outside the subset is left out and reported.
#[must_use]
pub fn parse(text: &str) -> (Analysis, Vec<Skipped>) {
    let mut reader = Reader {
        analysis: Analysis::default(),
        skipped: Vec::new(),
        measures: BTreeMap::new(),
        key: Key {
            tonic: PitchClass(0),
            minor: false,
        },
        time_signature: TimeSignature::COMMON,
        pending_time_signature: None,
    };
    for (index, line) in text.lines().enumerate() {
        reader.read_line(index + 1, line.trim());
    }
    let mut analysis = reader.analysis;
    analysis.events = reader
        .measures
        .into_values()
        .flatten()
        .map(|slot| slot.event)
        .collect();
    (analysis, reader.skipped)
}

/// One canonical form: copies written out, one measure line per measure with an event or a
/// time signature change, a key only where it changes, `b1` left out.
#[must_use]
pub fn write(analysis: &Analysis) -> String {
    let mut lines: Vec<String> = [("Title", &analysis.title), ("Composer", &analysis.composer)]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(tag, value)| format!("{tag}: {value}"))
        .collect();
    let measures: BTreeSet<u32> = analysis
        .events
        .iter()
        .map(|event| event.measure)
        .chain(analysis.time_signatures.iter().map(|&(measure, _)| measure))
        .collect();
    let mut key = None;
    for measure in measures {
        if let Some((_, time_signature)) = analysis
            .time_signatures
            .iter()
            .find(|&&(from, _)| from == measure)
        {
            lines.push(format!(
                "Time Signature: {}/{}",
                time_signature.numerator, time_signature.denominator,
            ));
        }
        let time_signature = analysis.time_signature_at(measure);
        let mut words = vec![format!("m{measure}")];
        for event in analysis
            .events
            .iter()
            .filter(|event| event.measure == measure)
        {
            if event.offset > 0 {
                words.push(beat_token(event.offset, time_signature));
            }
            if key != Some(event.key) {
                words.push(format!("{}:", key_name(event.key)));
                key = Some(event.key);
            }
            words.push(event.figure.as_deref().unwrap_or("NC").to_owned());
        }
        lines.push(words.join(" "));
    }
    lines.into_iter().map(|line| line + "\n").collect()
}

#[derive(Clone)]
struct Slot {
    event: Event,
    follows_key_change: bool,
    pivot_key: Option<Key>,
}

struct Reader {
    analysis: Analysis,
    skipped: Vec<Skipped>,
    measures: BTreeMap<u32, Vec<Slot>>,
    key: Key,
    time_signature: TimeSignature,
    pending_time_signature: Option<TimeSignature>,
}

struct MeasureRange {
    first: u32,
    last: Option<u32>,
    ending: bool,
}

impl Reader {
    fn skip(&mut self, line: usize, token: &str, reason: SkipReason) {
        self.skipped.push(Skipped {
            line,
            token: token.to_owned(),
            reason,
        });
    }

    fn read_line(&mut self, number: usize, line: &str) {
        if line.is_empty() {
            return;
        }
        if let Some(after_m) = line
            .strip_prefix('m')
            .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        {
            self.read_measure_line(number, line, after_m);
            return;
        }
        let Some((tag, data)) = line.split_once(':') else {
            self.skip(number, line, SkipReason::Tag);
            return;
        };
        let data = data.trim();
        match tag.trim().to_ascii_lowercase().as_str() {
            "title" => data.clone_into(&mut self.analysis.title),
            "composer" => data.clone_into(&mut self.analysis.composer),
            "time signature" | "timesignature" => match time_signature(data) {
                Some(time_signature) => self.pending_time_signature = Some(time_signature),
                None => self.skip(number, line, SkipReason::TimeSignature),
            },
            _ => self.skip(number, line, SkipReason::Tag),
        }
    }

    fn read_measure_line(&mut self, number: usize, line: &str, after_m: &str) {
        let Some((range, rest)) = measure_range(after_m) else {
            self.skip(number, line, SkipReason::MeasureNumber);
            return;
        };
        let rest = rest.trim_start();
        if rest.starts_with("var") {
            self.skip(number, line, SkipReason::Variant);
            return;
        }
        if range.ending {
            self.skip(number, line, SkipReason::RepeatEnding);
            return;
        }
        let last = range.last.unwrap_or(range.first);
        let previous = self.measures.last_key_value().map(|(&measure, _)| measure);
        if (last < range.first)
            || (last > MAX_MEASURE)
            || previous.is_some_and(|previous| range.first <= previous)
        {
            self.skip(number, line, SkipReason::MeasureNumber);
            return;
        }
        if let Some(target) = rest.strip_prefix('=') {
            self.copy(number, line, range.first, last, target);
            return;
        }
        if range.last.is_some() {
            self.skip(number, line, SkipReason::Copy);
            return;
        }
        self.apply_time_signature(range.first);
        let slots = self.read_atoms(number, range.first, rest);
        self.measures.insert(range.first, slots);
    }

    fn apply_time_signature(&mut self, measure: u32) {
        if let Some(time_signature) = self.pending_time_signature.take()
            && (time_signature != self.time_signature)
        {
            self.analysis
                .time_signatures
                .push((measure, time_signature));
            self.time_signature = time_signature;
        }
    }

    /// music21's rule: a copied chord that followed a key change keeps its key and sets the
    /// current one, a chord with a pivot keeps its key and sets the pivot's, every other chord
    /// takes the current key.
    fn copy(&mut self, number: usize, line: &str, first: u32, last: u32, target: &str) {
        let target = target.trim();
        let target = target.strip_prefix('m').unwrap_or(target);
        let read_so_far = self
            .measures
            .first_key_value()
            .zip(self.measures.last_key_value())
            .map(|((&earliest, _), (&latest, _))| earliest..=latest);
        let source = measure_range(target)
            .filter(|(range, rest)| rest.trim().is_empty() && !range.ending)
            .map(|(range, _)| range.first..=range.last.unwrap_or(range.first))
            .filter(|source| {
                (source.end().checked_sub(*source.start()) == Some(last - first))
                    && read_so_far.as_ref().is_some_and(|read| {
                        read.contains(source.start()) && read.contains(source.end())
                    })
            });
        let Some(source) = source else {
            self.skip(number, line, SkipReason::Copy);
            return;
        };
        self.apply_time_signature(first);
        for (destination, from) in (first..=last).zip(source) {
            let mut slots = self.measures.get(&from).cloned().unwrap_or_default();
            for slot in &mut slots {
                slot.event.measure = destination;
                if slot.follows_key_change {
                    self.key = slot.event.key;
                } else if let Some(pivot_key) = slot.pivot_key {
                    self.key = pivot_key;
                } else {
                    slot.event.key = self.key;
                }
            }
            self.measures.insert(destination, slots);
        }
    }

    fn read_atoms(&mut self, number: usize, measure: u32, text: &str) -> Vec<Slot> {
        let mut slots: Vec<Slot> = Vec::new();
        let mut offset = Some(0);
        let mut last_offset: Option<u32> = None;
        let mut pivot_possible = false;
        let mut follows_key_change = false;
        for token in text.split_whitespace() {
            if matches!(token, "||" | "||:" | ":||" | "(" | ")") {
                self.skip(number, token, SkipReason::Mark);
                continue;
            }
            if is_beat(token) {
                offset = beat_offset(token, self.time_signature);
                if offset.is_none() {
                    self.skip(number, token, SkipReason::Beat);
                }
                pivot_possible = false;
                continue;
            }
            if token.starts_with("?(") || token.starts_with("?)") {
                self.skip(number, token, SkipReason::OptionalKey);
                continue;
            }
            if let Some(name) = token.strip_suffix(";:").or_else(|| token.strip_suffix(':')) {
                match key(name) {
                    Some(key) => {
                        self.key = key;
                        follows_key_change = true;
                    }
                    None => self.skip(number, token, SkipReason::Key),
                }
                continue;
            }
            if token.starts_with("KS") {
                self.skip(number, token, SkipReason::KeySignature);
                continue;
            }
            let figure = (!matches!(token, "NC" | "N.C." | "nc")).then_some(token);
            if figure.is_some_and(|figure| roman::parse(figure, self.key).is_err()) {
                self.skip(number, token, SkipReason::Figure);
                continue;
            }
            if figure.is_some() && pivot_possible {
                if let Some(previous) = slots.last_mut() {
                    previous.pivot_key = Some(self.key);
                }
                follows_key_change = false;
                pivot_possible = false;
                self.skip(number, token, SkipReason::Pivot);
                continue;
            }
            let Some(at) = offset.filter(|&at| last_offset.is_none_or(|last| at > last)) else {
                self.skip(number, token, SkipReason::Beat);
                continue;
            };
            last_offset = Some(at);
            pivot_possible = figure.is_some();
            slots.push(Slot {
                event: Event {
                    measure,
                    offset: at,
                    key: self.key,
                    figure: figure.map(str::to_owned),
                },
                follows_key_change: figure.is_some() && std::mem::take(&mut follows_key_change),
                pivot_key: None,
            });
        }
        slots
    }
}

/// `first[letters][-[m]last[letters]]`, the `m` already removed; letters `a`–`h` mark an ending.
fn measure_range(text: &str) -> Option<(MeasureRange, &str)> {
    let (first, rest) = measure_number(text)?;
    let (first_ending, rest) = ending_letters(rest);
    let (last, last_ending, rest) = match rest.strip_prefix('-') {
        Some(rest) => {
            let (last, rest) = measure_number(rest.strip_prefix('m').unwrap_or(rest))?;
            let (ending, rest) = ending_letters(rest);
            (Some(last), ending, rest)
        }
        None => (None, false, rest),
    };
    let range = MeasureRange {
        first,
        last,
        ending: first_ending || last_ending,
    };
    Some((range, rest))
}

fn measure_number(text: &str) -> Option<(u32, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    Some((text[..end].parse().ok()?, &text[end..]))
}

fn ending_letters(text: &str) -> (bool, &str) {
    let rest = text.trim_start_matches(|c: char| ('a'..='h').contains(&c));
    (rest.len() < text.len(), rest)
}

fn time_signature(text: &str) -> Option<TimeSignature> {
    match text {
        "C" => Some(TimeSignature::COMMON),
        "C|" => TimeSignature::new(2, 2),
        _ => {
            let (numerator, denominator) = text.split_once('/')?;
            TimeSignature::new(
                numerator.trim().parse().ok()?,
                denominator.trim().parse().ok()?,
            )
        }
    }
}

/// A letter, upper case for major, then flats `b` or sharps `#`: `Bb`, `f#`, `bb` (B♭ minor).
fn key(name: &str) -> Option<Key> {
    let mut chars = name.chars();
    let letter = chars.next()?;
    let step = match letter.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let accidentals = chars.as_str();
    let count = i32::try_from(accidentals.len()).ok()?;
    let alteration = if accidentals.bytes().all(|byte| byte == b'b') {
        -count
    } else if accidentals.bytes().all(|byte| byte == b'#') {
        count
    } else {
        return None;
    };
    Some(Key {
        tonic: PitchClass(u8::try_from((step + alteration).rem_euclid(12)).ok()?),
        minor: letter.is_ascii_lowercase(),
    })
}

const MAJOR_KEY_NAMES: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];
const MINOR_KEY_NAMES: [&str; 12] = [
    "c", "c#", "d", "eb", "e", "f", "f#", "g", "g#", "a", "bb", "b",
];

fn key_name(key: Key) -> &'static str {
    let names = if key.minor {
        &MINOR_KEY_NAMES
    } else {
        &MAJOR_KEY_NAMES
    };
    names[usize::from(key.tonic.value())]
}

/// `b` and a digit or a dot, as music21's `reBeatAtom`; so `bVII` is a figure.
fn is_beat(token: &str) -> bool {
    token
        .strip_prefix('b')
        .is_some_and(|rest| rest.starts_with(|c: char| c == '.' || ('1'..='9').contains(&c)))
}

/// The fractions music21's `addFloatPrecision` snaps a value to when it is within 0.01.
const SNAPPED: [(u128, u128); 4] = [(1, 3), (2, 3), (1, 6), (5, 6)];

/// `b<beat>[.<fraction>[.<fraction of the fraction's denominator>]]`, music21's
/// `RTBeat.getBeatFloatOrFrac` and `TimeSignature.getOffsetFromBeat`.
fn beat_offset(token: &str, time_signature: TimeSignature) -> Option<u32> {
    let mut parts = token.strip_prefix('b')?.split('.');
    let (beat, rest) = measure_number(parts.next()?)?;
    let mut fraction = (0, 1);
    if let Some(digits) = parts.next() {
        fraction = snapped(decimal(digits)?);
    }
    if let Some(digits) = parts.next() {
        let (numerator, denominator) = decimal(digits)?;
        fraction = reduced((
            fraction.0 * denominator + numerator,
            fraction.1 * denominator,
        ));
        fraction = snapped(fraction);
    }
    let beat_count = time_signature.bar_ticks() / time_signature.beat_ticks();
    if !rest.is_empty() || parts.next().is_some() || (beat == 0) || (beat > beat_count) {
        return None;
    }
    let beat_ticks = u128::from(time_signature.beat_ticks());
    let within_beat = fraction.0 * beat_ticks;
    if within_beat % fraction.1 != 0 {
        return None;
    }
    u32::try_from(u128::from(beat - 1) * beat_ticks + within_beat / fraction.1).ok()
}

fn decimal(digits: &str) -> Option<(u128, u128)> {
    if digits.is_empty() || (digits.len() > 9) || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some((
        digits.parse().ok()?,
        10u128.pow(u32::try_from(digits.len()).ok()?),
    ))
}

fn snapped((numerator, denominator): (u128, u128)) -> (u128, u128) {
    SNAPPED
        .into_iter()
        .find(|&(p, q)| (numerator * q).abs_diff(p * denominator) * 100 <= denominator * q)
        .unwrap_or_else(|| reduced((numerator, denominator)))
}

fn reduced((numerator, denominator): (u128, u128)) -> (u128, u128) {
    let (mut a, mut b) = (numerator, denominator);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    (numerator / a, denominator / a)
}

/// The shortest form that reads back to `offset`: an exact decimal (`b2.25`), a snapped third
/// or sixth (`b1.33`), or one with an exact remainder (`b1.33.25`); else, as music21's writer,
/// the fraction rounded to two places.
fn beat_token(offset: u32, time_signature: TimeSignature) -> String {
    let beat_ticks = time_signature.beat_ticks();
    let beat = offset / beat_ticks + 1;
    let within = offset % beat_ticks;
    if within == 0 {
        return format!("b{beat}");
    }
    let fraction = reduced((u128::from(within), u128::from(beat_ticks)));
    let snapped_forms = [
        ("33", (1, 3)),
        ("67", (2, 3)),
        ("17", (1, 6)),
        ("83", (5, 6)),
    ]
    .into_iter()
    .filter_map(|(digits, (p, q))| {
        let remainder = (fraction.0 * q).checked_sub(p * fraction.1)?;
        if remainder == 0 {
            return Some(format!("b{beat}.{digits}"));
        }
        let remainder = exact_decimal(reduced((remainder, fraction.1)))?;
        Some(format!("b{beat}.{digits}.{remainder}"))
    });
    exact_decimal(fraction)
        .map(|digits| format!("b{beat}.{digits}"))
        .into_iter()
        .chain(snapped_forms)
        .filter(|token| beat_offset(token, time_signature) == Some(offset))
        .min_by_key(String::len)
        .unwrap_or_else(|| {
            let hundredths =
                (u128::from(within) * 100 + u128::from(beat_ticks) / 2) / u128::from(beat_ticks);
            format!("b{beat}.{:02}", hundredths.clamp(1, 99))
        })
}

/// The digits after the point of a fraction below one, when they end.
fn exact_decimal((numerator, denominator): (u128, u128)) -> Option<String> {
    let mut places = 0;
    let mut scaled = numerator;
    while scaled % denominator != 0 {
        if places == 9 {
            return None;
        }
        scaled *= 10;
        places += 1;
    }
    let digits = format!("{:0places$}", scaled / denominator);
    Some(digits.trim_end_matches('0').to_owned())
}
