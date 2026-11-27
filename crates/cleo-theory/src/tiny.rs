//! A subset of music21's `TinyNotation`: one melodic line as a string of tokens.

use crate::{Note, TICKS_PER_QUARTER};
use std::fmt;

pub const VELOCITY: u8 = 64;

const WHOLE: u32 = 4 * TICKS_PER_QUARTER;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TinyError {
    UnknownToken(String),
    DurationNotInTicks(String),
    KeyOutOfRange(String),
    TieToDifferentNote(String),
    UnbalancedTuplet(String),
    TooLong(String),
}

impl fmt::Display for TinyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, token) = match self {
            Self::UnknownToken(token) => ("unknown token", token),
            Self::DurationNotInTicks(token) => ("duration is not a whole number of ticks", token),
            Self::KeyOutOfRange(token) => ("pitch outside MIDI keys 0-127", token),
            Self::TieToDifferentNote(token) => ("tie into a different note or a rest", token),
            Self::UnbalancedTuplet(token) => ("unbalanced trip{ }", token),
            Self::TooLong(token) => ("the line exceeds u32 ticks", token),
        };
        write!(f, "{what}: {token:?}")
    }
}

impl std::error::Error for TinyError {}

/// Parses one part of `TinyNotation` into notes, ties merged, with velocity [`VELOCITY`].
///
/// # Errors
///
/// Any token outside the subset, or a construct the subset cannot represent, is an error
/// naming the token.
pub fn parse(text: &str) -> Result<Vec<Note>, TinyError> {
    let mut parser = Parser::default();
    for token in text.split_whitespace() {
        parser.token(token)?;
    }
    match parser.triplet_opened_by {
        Some(token) => Err(TinyError::UnbalancedTuplet(token.to_owned())),
        None => Ok(parser.notes),
    }
}

struct Parser<'a> {
    time: u32,
    untupled_length: u32,
    triplet_opened_by: Option<&'a str>,
    tie_pending: bool,
    notes: Vec<Note>,
}

impl Default for Parser<'_> {
    fn default() -> Self {
        Self {
            time: 0,
            untupled_length: TICKS_PER_QUARTER,
            triplet_opened_by: None,
            tie_pending: false,
            notes: Vec::new(),
        }
    }
}

impl<'a> Parser<'a> {
    fn token(&mut self, token: &'a str) -> Result<(), TinyError> {
        let unknown = || TinyError::UnknownToken(token.to_owned());
        let mut body = token;
        if let Some(rest) = body.strip_prefix("trip{") {
            if self.triplet_opened_by.is_some() {
                return Err(TinyError::UnbalancedTuplet(token.to_owned()));
            }
            self.triplet_opened_by = Some(token);
            body = rest;
        }
        let closes = body.ends_with('}');
        body = body.strip_suffix('}').unwrap_or(body);
        let tie = body.ends_with('~');
        body = body.strip_suffix('~').unwrap_or(body);

        if is_time_signature(body) {
            if tie {
                return Err(unknown());
            }
        } else if let Some(duration) = body.strip_prefix('r') {
            if tie {
                return Err(unknown());
            }
            if self.tie_pending {
                return Err(TinyError::TieToDifferentNote(token.to_owned()));
            }
            let length = self.length(duration, token)?;
            self.advance(length, token)?;
        } else {
            let (key, duration) = pitch(body).ok_or_else(unknown)?;
            let key = u8::try_from(key)
                .ok()
                .filter(|key| *key < 128)
                .ok_or_else(|| TinyError::KeyOutOfRange(token.to_owned()))?;
            let length = self.length(duration, token)?;
            let start = self.time;
            self.advance(length, token)?;
            if self.tie_pending {
                match self.notes.last_mut() {
                    Some(last) if last.key == key => last.length = self.time - last.start,
                    _ => return Err(TinyError::TieToDifferentNote(token.to_owned())),
                }
            } else {
                self.notes.push(Note {
                    start,
                    length,
                    key,
                    velocity: VELOCITY,
                });
            }
            self.tie_pending = tie;
        }

        if closes {
            if self.triplet_opened_by.is_none() {
                return Err(TinyError::UnbalancedTuplet(token.to_owned()));
            }
            self.triplet_opened_by = None;
        }
        Ok(())
    }

    fn length(&mut self, duration: &str, token: &str) -> Result<u32, TinyError> {
        if !duration.is_empty() {
            self.untupled_length = untupled_length(duration, token)?;
        }
        if self.triplet_opened_by.is_none() {
            return Ok(self.untupled_length);
        }
        if !(self.untupled_length * 2).is_multiple_of(3) {
            return Err(TinyError::DurationNotInTicks(token.to_owned()));
        }
        Ok(self.untupled_length * 2 / 3)
    }

    fn advance(&mut self, length: u32, token: &str) -> Result<(), TinyError> {
        self.time = self
            .time
            .checked_add(length)
            .ok_or_else(|| TinyError::TooLong(token.to_owned()))?;
        Ok(())
    }
}

fn is_time_signature(body: &str) -> bool {
    let all_digits = |part: &str| (!part.is_empty()) && part.bytes().all(|b| b.is_ascii_digit());
    body.split_once('/')
        .is_some_and(|(beats, unit)| all_digits(beats) && all_digits(unit))
}

fn untupled_length(duration: &str, token: &str) -> Result<u32, TinyError> {
    let digits_end = duration
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(duration.len());
    let (number, dots) = duration.split_at(digits_end);
    let divisor = match number {
        "1" => 1,
        "2" => 2,
        "4" => 4,
        "8" => 8,
        "16" => 16,
        "32" => 32,
        _ => return Err(TinyError::UnknownToken(token.to_owned())),
    };
    if !dots.bytes().all(|b| b == b'.') {
        return Err(TinyError::UnknownToken(token.to_owned()));
    }
    let mut length = WHOLE / divisor;
    let mut added = length;
    for _ in 0..dots.len() {
        if !added.is_multiple_of(2) {
            return Err(TinyError::DurationNotInTicks(token.to_owned()));
        }
        added /= 2;
        length += added;
    }
    Ok(length)
}

fn pitch(body: &str) -> Option<(i64, &str)> {
    let letter = body.chars().next()?;
    let semitone = match letter.to_ascii_lowercase() {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let (octave, alter, rest) = if letter.is_ascii_uppercase() {
        let (letters, rest) = leading(body, letter);
        let (alter, rest) = accidental(rest);
        (4 - letters, alter, rest)
    } else {
        let (marks, rest) = leading(&body[1..], '\'');
        let (alter, rest) = accidental(rest);
        (4 + marks, alter, rest)
    };
    Some((12 * (octave + 1) + semitone + alter, rest))
}

fn accidental(text: &str) -> (i64, &str) {
    if let Some(rest) = text.strip_prefix('n') {
        return (0, rest);
    }
    let (sharps, rest) = leading(text, '#');
    if sharps > 0 {
        return (sharps, rest);
    }
    let (flats, rest) = leading(text, '-');
    (-flats, rest)
}

fn leading(text: &str, mark: char) -> (i64, &str) {
    let rest = text.trim_start_matches(mark);
    let count = i64::try_from(text.len() - rest.len()).unwrap_or(i64::MAX / 24);
    (count, rest)
}
