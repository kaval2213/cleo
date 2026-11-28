mod midi;
mod mp3;
mod sample;
mod wav;
mod write;

use std::fmt;
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

pub use midi::{MidiFile, MidiTrack, Timed, read_midi};
pub use sample::{Acid, SampleFile};
pub use write::{AudioWriter, Container, encode_mp3, find_mp3_encoder, write_flac, write_wav};

/// A file format found from a file's first bytes, never from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav,
    Aiff,
    Mp3,
    Flac,
    Midi,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Format::Wav => "WAV",
            Format::Aiff => "AIFF",
            Format::Mp3 => "MP3",
            Format::Flac => "FLAC",
            Format::Midi => "MIDI",
        })
    }
}

/// The format of a file starting with `head`; 12 bytes are enough.
pub fn sniff(head: &[u8]) -> Option<Format> {
    let magic = head.get(..4)?;
    match magic {
        b"RIFF" | b"RF64" => Some(Format::Wav),
        b"FORM" if matches!(head.get(8..12), Some(b"AIFF" | b"AIFC")) => Some(Format::Aiff),
        b"fLaC" => Some(Format::Flac),
        b"MThd" => Some(Format::Midi),
        _ if magic.starts_with(b"ID3") => Some(Format::Mp3),
        // An MPEG audio frame sync (11 bits) with layer III.
        [0xFF, b, ..] if (b & 0xE0 == 0xE0) && (b & 0x06 == 0x02) => Some(Format::Mp3),
        _ => None,
    }
}

#[derive(Debug)]
pub enum Error {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    /// Not a format the reader knows from its content.
    UnknownFormat {
        path: PathBuf,
    },
    Damaged {
        path: PathBuf,
        format: Format,
        reason: String,
    },
    /// A known container holding a coding the reader does not decode.
    Unsupported {
        path: PathBuf,
        format: Format,
        coding: String,
    },
    /// No `lame` or `ffmpeg` found, nor one at the path set.
    NoMp3Encoder,
    /// The MP3 encoder did not start or failed.
    Encoder {
        program: PathBuf,
        reason: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::UnknownFormat { path } => {
                write!(
                    f,
                    "{}: not a sample file this version reads",
                    path.display()
                )
            }
            Error::Damaged {
                path,
                format,
                reason,
            } => write!(f, "{}: damaged {format} file: {reason}", path.display()),
            Error::Unsupported {
                path,
                format,
                coding,
            } => write!(
                f,
                "{}: {format} file in unsupported {coding}",
                path.display()
            ),
            Error::NoMp3Encoder => {
                f.write_str("no MP3 encoder: install lame or ffmpeg, or set the path to one")
            }
            Error::Encoder { program, reason } => {
                write!(f, "{} failed: {reason}", program.display())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// What went wrong inside a file, before the reader names the file.
#[derive(Debug, PartialEq)]
enum Problem {
    Damaged(String),
    Unsupported(String),
}

/// Called with the share of the file read so far and the block just decoded, a `Vec` per
/// channel; `Break` stops the decode.
pub type OnBlock<'a> = &'a mut dyn FnMut(f32, &[Vec<f32>]) -> ControlFlow<()>;

/// Reads a WAV, AIFF, FLAC or MP3 file whole into memory.
pub fn read_sample(path: &Path) -> Result<SampleFile, Error> {
    let file = read_sample_by_blocks(path, &mut |_, _| ControlFlow::Continue(()))?;
    Ok(file.expect("only `on_block` stops a decode"))
}

/// [`read_sample`], an MP3 handing `on_block` each block as it decodes; `None` when `on_block`
/// stopped it. Other formats decode in one go and hand no block.
pub fn read_sample_by_blocks(
    path: &Path,
    on_block: OnBlock<'_>,
) -> Result<Option<SampleFile>, Error> {
    // shortcut: the file's bytes are held while it decodes (twice a 16-bit file's size at the
    // peak); upgrade to a streaming read if loading long samples runs out of memory.
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    decode_bytes(path, bytes, on_block)
}

/// [`read_sample`] of a file held in memory, such as a song's entry; `path` names it in the
/// errors.
pub fn read_sample_bytes(path: &Path, bytes: Vec<u8>) -> Result<SampleFile, Error> {
    let file = decode_bytes(path, bytes, &mut |_, _| ControlFlow::Continue(()))?;
    Ok(file.expect("only `on_block` stops a decode"))
}

fn decode_bytes(
    path: &Path,
    bytes: Vec<u8>,
    on_block: OnBlock<'_>,
) -> Result<Option<SampleFile>, Error> {
    let format = sniff(&bytes).ok_or_else(|| Error::UnknownFormat {
        path: path.to_owned(),
    })?;
    let file = sample::decode(format, &bytes, on_block).map_err(|problem| match problem {
        Problem::Damaged(reason) => Error::Damaged {
            path: path.to_owned(),
            format,
            reason,
        },
        Problem::Unsupported(coding) => Error::Unsupported {
            path: path.to_owned(),
            format,
            coding,
        },
    })?;
    Ok(file.map(|mut file| {
        if format == Format::Mp3 {
            file.mp3 = Some(bytes);
        }
        file
    }))
}

fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
