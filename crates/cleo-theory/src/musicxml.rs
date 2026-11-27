//! A `MusicXML` 4.0 writer: parts of notes in ticks as a partwise score.

use crate::{Key, Note, TICKS_PER_QUARTER};
use std::fmt;

const SIXTEENTH: u32 = TICKS_PER_QUARTER / 4;

const VALUES: [(u64, &str, bool); 8] = [
    (1920, "whole", false),
    (1440, "half", true),
    (960, "half", false),
    (720, "quarter", true),
    (480, "quarter", false),
    (360, "eighth", true),
    (240, "eighth", false),
    (120, "16th", false),
];

const MAX_VOICES: usize = 4;

const LETTERS_BY_FIFTHS: [&str; 7] = ["F", "C", "G", "D", "A", "E", "B"];

const HEADER: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" ",
    "\"http://www.musicxml.org/dtds/partwise.dtd\">\n",
    "<score-partwise version=\"4.0\">\n",
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Score {
    pub title: String,
    pub parts: Vec<Part>,
    pub bar_quarters: u32,
    pub tempo: u16,
    pub key: Key,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub notes: Vec<Note>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicXmlError {
    NoParts,
    EmptyBar,
    OffGrid { part: usize, note: Note },
    KeyBelowOctaveZero { part: usize, note: Note },
    TooManyVoices { part: usize, note: Note },
}

impl fmt::Display for MusicXmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoParts => write!(f, "a score needs at least one part"),
            Self::EmptyBar => write!(f, "a bar needs at least one quarter note"),
            Self::OffGrid { part, note } => {
                write!(f, "part {part}: {note:?} is not on the sixteenth grid")
            }
            Self::KeyBelowOctaveZero { part, note } => {
                write!(f, "part {part}: {note:?} is below C0 (key 12)")
            }
            Self::TooManyVoices { part, note } => {
                write!(
                    f,
                    "part {part}: {note:?} would need a fifth voice; a part holds {MAX_VOICES}",
                )
            }
        }
    }
}

impl std::error::Error for MusicXmlError {}

struct Event {
    start: u64,
    length: u64,
    keys: Vec<u8>,
}

struct Piece<'a> {
    start: u64,
    value: (u64, &'static str, bool),
    keys: &'a [u8],
    tie_stop: bool,
    tie_start: bool,
}

type Spelling = [(&'static str, i32); 12];

/// Writes the score as `MusicXML` 4.0 partwise with 480 divisions per quarter note.
///
/// Notes of a part with equal start and length become a chord; overlapping notes go to up
/// to four voices; a note is cut at bar lines and into notatable values joined by ties; gaps
/// are rests. Pitches are spelled by the key; a part sounding below middle C on average gets
/// a bass clef. Velocity is not written.
///
/// # Errors
///
/// A score without parts or with an empty bar, and the first note of a part that is off the
/// sixteenth grid, has length zero, is below C0, or would need a fifth voice.
pub fn write(score: &Score) -> Result<String, MusicXmlError> {
    if score.parts.is_empty() {
        return Err(MusicXmlError::NoParts);
    }
    if score.bar_quarters == 0 {
        return Err(MusicXmlError::EmptyBar);
    }
    let parts = score
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| voices(index, &part.notes))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Document {
        score,
        parts: &parts,
    }
    .to_string())
}

struct Document<'a> {
    score: &'a Score,
    parts: &'a [Vec<Vec<Event>>],
}

impl fmt::Display for Document<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { score, parts } = *self;
        write!(out, "{HEADER}")?;
        let bar = u64::from(score.bar_quarters) * u64::from(TICKS_PER_QUARTER);
        let end = parts
            .iter()
            .flatten()
            .filter_map(|events| events.last())
            .map(|event| event.start + event.length)
            .max()
            .unwrap_or(0);
        let total = end.div_ceil(bar).max(1) * bar;
        let fifths = fifths(score.key);
        let spelling = spelling(fifths, score.key.minor);
        writeln!(out, "  <work>")?;
        writeln!(out, "    <work-title>{}</work-title>", escape(&score.title))?;
        writeln!(out, "  </work>")?;
        writeln!(out, "  <part-list>")?;
        for (index, part) in score.parts.iter().enumerate() {
            writeln!(out, "    <score-part id=\"P{}\">", index + 1)?;
            writeln!(out, "      <part-name>{}</part-name>", escape(&part.name))?;
            writeln!(out, "    </score-part>")?;
        }
        writeln!(out, "  </part-list>")?;
        for (index, (part, voices)) in score.parts.iter().zip(parts).enumerate() {
            writeln!(out, "  <part id=\"P{}\">", index + 1)?;
            let pieces: Vec<Vec<Piece>> = voices
                .iter()
                .map(|events| pieces(events, bar, total))
                .collect();
            let mut bars: Vec<_> = pieces
                .iter()
                .map(|pieces| pieces.chunk_by(|a, b| a.start / bar == b.start / bar))
                .collect();
            for measure in 1..=total / bar {
                writeln!(out, "    <measure number=\"{measure}\">")?;
                if measure == 1 {
                    attributes(out, score, fifths, clef(&part.notes))?;
                    if index == 0 {
                        tempo(out, score.tempo)?;
                    }
                }
                for (voice, chunks) in (1..).zip(&mut bars) {
                    let Some(chunk) = chunks.next() else {
                        continue;
                    };
                    if voice > 1 {
                        if chunk.iter().all(|piece| piece.keys.is_empty()) {
                            continue;
                        }
                        writeln!(out, "      <backup><duration>{bar}</duration></backup>")?;
                    }
                    for piece in chunk {
                        notes(out, piece, voice, &spelling)?;
                    }
                }
                writeln!(out, "    </measure>")?;
            }
            writeln!(out, "  </part>")?;
        }
        writeln!(out, "</score-partwise>")
    }
}

fn voices(part: usize, notes: &[Note]) -> Result<Vec<Vec<Event>>, MusicXmlError> {
    let mut sorted = notes.to_vec();
    sorted.sort_by_key(|note| (note.start, note.length, note.key));
    let mut voices: Vec<Vec<Event>> = vec![Vec::new()];
    for note in sorted {
        if (note.start % SIXTEENTH != 0) || (note.length % SIXTEENTH != 0) || (note.length == 0) {
            return Err(MusicXmlError::OffGrid { part, note });
        }
        if note.key < 12 {
            return Err(MusicXmlError::KeyBelowOctaveZero { part, note });
        }
        let start = u64::from(note.start);
        let length = u64::from(note.length);
        if let Some(chord) = voices
            .iter_mut()
            .filter_map(|events| events.last_mut())
            .find(|last| {
                (last.start == start) && (last.length == length) && !last.keys.contains(&note.key)
            })
        {
            chord.keys.push(note.key);
            continue;
        }
        let event = Event {
            start,
            length,
            keys: vec![note.key],
        };
        if let Some(voice) = voices.iter_mut().find(|events| {
            events
                .last()
                .is_none_or(|last| last.start + last.length <= start)
        }) {
            voice.push(event);
        } else if voices.len() < MAX_VOICES {
            voices.push(vec![event]);
        } else {
            return Err(MusicXmlError::TooManyVoices { part, note });
        }
    }
    Ok(voices)
}

fn pieces(events: &[Event], bar: u64, total: u64) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut cursor = 0;
    for event in events {
        split(&mut pieces, cursor, event.start, &[], bar);
        cursor = event.start + event.length;
        split(&mut pieces, event.start, cursor, &event.keys, bar);
    }
    split(&mut pieces, cursor, total, &[], bar);
    pieces
}

fn split<'a>(pieces: &mut Vec<Piece<'a>>, start: u64, end: u64, keys: &'a [u8], bar: u64) {
    let mut time = start;
    while time < end {
        let room = end.min((time / bar + 1) * bar) - time;
        let value = *VALUES
            .iter()
            .find(|(ticks, ..)| *ticks <= room)
            .expect("room is a multiple of a sixteenth");
        pieces.push(Piece {
            start: time,
            value,
            keys,
            tie_stop: (!keys.is_empty()) && (time > start),
            tie_start: (!keys.is_empty()) && (time + value.0 < end),
        });
        time += value.0;
    }
}

fn fifths(key: Key) -> i32 {
    let major_tonic = key.tonic.value() + if key.minor { 3 } else { 0 };
    (i32::from(major_tonic) * 7 + 6) % 12 - 6
}

fn spelling(fifths: i32, minor: bool) -> Spelling {
    let chromatic = if fifths > 0 { -1..=10 } else { -6..=5 };
    let raised_seventh = minor.then_some(fifths + 8);
    let mut spelling = [("C", 0); 12];
    for position in chromatic
        .chain(fifths - 1..=fifths + 5)
        .chain(raised_seventh)
    {
        let pitch_class = (position * 7).rem_euclid(12).unsigned_abs() as usize;
        let letter = (position + 1).rem_euclid(7).unsigned_abs() as usize;
        spelling[pitch_class] = (LETTERS_BY_FIFTHS[letter], (position + 1).div_euclid(7));
    }
    spelling
}

fn clef(notes: &[Note]) -> &'static str {
    let sum: u64 = notes.iter().map(|note| u64::from(note.key)).sum();
    if sum < 60 * notes.len() as u64 {
        "<sign>F</sign><line>4</line>"
    } else {
        "<sign>G</sign><line>2</line>"
    }
}

fn attributes(out: &mut fmt::Formatter<'_>, score: &Score, fifths: i32, clef: &str) -> fmt::Result {
    let mode = if score.key.minor { "minor" } else { "major" };
    writeln!(out, "      <attributes>")?;
    writeln!(out, "        <divisions>{TICKS_PER_QUARTER}</divisions>")?;
    writeln!(
        out,
        "        <key><fifths>{fifths}</fifths><mode>{mode}</mode></key>"
    )?;
    writeln!(
        out,
        "        <time><beats>{}</beats><beat-type>4</beat-type></time>",
        score.bar_quarters,
    )?;
    writeln!(out, "        <clef>{clef}</clef>")?;
    writeln!(out, "      </attributes>")
}

fn tempo(out: &mut fmt::Formatter<'_>, bpm: u16) -> fmt::Result {
    writeln!(out, "      <direction placement=\"above\">")?;
    writeln!(out, "        <direction-type>")?;
    writeln!(
        out,
        "          <metronome><beat-unit>quarter</beat-unit><per-minute>{bpm}</per-minute></metronome>",
    )?;
    writeln!(out, "        </direction-type>")?;
    writeln!(out, "        <sound tempo=\"{bpm}\"/>")?;
    writeln!(out, "      </direction>")
}

fn notes(
    out: &mut fmt::Formatter<'_>,
    piece: &Piece,
    voice: u8,
    spelling: &Spelling,
) -> fmt::Result {
    let (ticks, value, dotted) = piece.value;
    let ties: Vec<&str> = [(piece.tie_stop, "stop"), (piece.tie_start, "start")]
        .into_iter()
        .filter_map(|(on, kind)| on.then_some(kind))
        .collect();
    let pitches: Vec<Option<u8>> = if piece.keys.is_empty() {
        vec![None]
    } else {
        piece.keys.iter().copied().map(Some).collect()
    };
    for (index, key) in pitches.into_iter().enumerate() {
        writeln!(out, "      <note>")?;
        if index > 0 {
            writeln!(out, "        <chord/>")?;
        }
        match key {
            None => writeln!(out, "        <rest/>")?,
            Some(key) => {
                let (step, alter) = spelling[usize::from(key % 12)];
                write!(out, "        <pitch><step>{step}</step>")?;
                if alter != 0 {
                    write!(out, "<alter>{alter}</alter>")?;
                }
                let octave = (i32::from(key) - alter).div_euclid(12) - 1;
                writeln!(out, "<octave>{octave}</octave></pitch>")?;
            }
        }
        writeln!(out, "        <duration>{ticks}</duration>")?;
        for kind in &ties {
            writeln!(out, "        <tie type=\"{kind}\"/>")?;
        }
        writeln!(out, "        <voice>{voice}</voice>")?;
        writeln!(out, "        <type>{value}</type>")?;
        if dotted {
            writeln!(out, "        <dot/>")?;
        }
        if !ties.is_empty() {
            write!(out, "        <notations>")?;
            for kind in &ties {
                write!(out, "<tied type=\"{kind}\"/>")?;
            }
            writeln!(out, "</notations>")?;
        }
        writeln!(out, "      </note>")?;
    }
    Ok(())
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\t' | '\n' | '\r' => escaped.push(c),
            _ if c.is_control() => {}
            _ => escaped.push(c),
        }
    }
    escaped
}
