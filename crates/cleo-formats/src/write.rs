use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use cleo_module::{Depth, SampleData, Samples};
use flacenc::component::BitRepr;
use flacenc::error::Verify;

use crate::Error;

/// The container an [`AudioWriter`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Wav,
    Aiff,
}

/// Writes planar blocks into a WAV (16 or 24 bits, or 32-bit float) or an AIFF (16 or 24 bits)
/// as they come; [`finish`](Self::finish) fills in the sizes. Integer samples are clipped to ±1.
pub struct AudioWriter<W: Write + Seek> {
    out: Out<W>,
    bits: Option<u8>,
    channels: usize,
}

enum Out<W: Write + Seek> {
    Wav(hound::WavWriter<W>),
    Aiff { out: W, fs: u32, frames: u64 },
}

impl<W: Write + Seek> AudioWriter<W> {
    pub fn new(
        mut out: W,
        container: Container,
        depth: Depth,
        fs: u32,
        channels: usize,
    ) -> io::Result<Self> {
        let bits = match depth {
            Depth::Int(bits @ (16 | 24)) => Some(bits),
            Depth::Float if container == Container::Wav => None,
            other => panic!("{container:?} is not written as {other:?}"),
        };
        let out = match container {
            Container::Wav => {
                let spec = hound::WavSpec {
                    channels: channels as u16,
                    sample_rate: fs,
                    bits_per_sample: bits.map_or(32, u16::from),
                    sample_format: if bits.is_some() {
                        hound::SampleFormat::Int
                    } else {
                        hound::SampleFormat::Float
                    },
                };
                Out::Wav(hound::WavWriter::new(out, spec).map_err(io_error)?)
            }
            Container::Aiff => {
                out.write_all(&aiff_header(channels, bits.unwrap_or(16), fs, 0, 0))?;
                Out::Aiff { out, fs, frames: 0 }
            }
        };
        Ok(Self {
            out,
            bits,
            channels,
        })
    }

    /// Writes one block: a slice per channel, all of one length.
    pub fn write(&mut self, planes: &[&[f32]]) -> io::Result<()> {
        assert_eq!(planes.len(), self.channels, "a plane per channel");
        let frames = planes.first().map_or(0, |plane| plane.len());
        assert!(
            planes.iter().all(|plane| plane.len() == frames),
            "a block's planes have one length",
        );
        self.write_frames(frames, |channel, frame| planes[channel][frame])
    }

    fn write_frames(
        &mut self,
        frames: usize,
        sample: impl Fn(usize, usize) -> f32,
    ) -> io::Result<()> {
        match &mut self.out {
            Out::Wav(wav) => {
                for frame in 0..frames {
                    for channel in 0..self.channels {
                        let x = sample(channel, frame);
                        match self.bits {
                            Some(bits) => wav.write_sample(to_int(x, bits)),
                            None => wav.write_sample(x),
                        }
                        .map_err(io_error)?;
                    }
                }
            }
            Out::Aiff {
                out,
                frames: written,
                ..
            } => {
                let bits = self.bits.expect("an AIFF is written in integers");
                let width = usize::from(bits / 8);
                let mut bytes = Vec::with_capacity(frames * self.channels * width);
                for frame in 0..frames {
                    for channel in 0..self.channels {
                        let be = to_int(sample(channel, frame), bits).to_be_bytes();
                        bytes.extend_from_slice(&be[4 - width..]);
                    }
                }
                out.write_all(&bytes)?;
                *written += frames as u64;
            }
        }
        Ok(())
    }

    pub fn finish(self) -> io::Result<()> {
        match self.out {
            Out::Wav(wav) => wav.finalize().map_err(io_error),
            Out::Aiff {
                mut out,
                fs,
                frames,
            } => {
                let bits = self.bits.expect("an AIFF is written in integers");
                let data = frames * self.channels as u64 * u64::from(bits / 8);
                if data % 2 == 1 {
                    out.write_all(&[0])?;
                }
                // FORM's size, the largest, is the header's 46 bytes, the data and its pad.
                if data + 46 + 1 > u64::from(u32::MAX) {
                    return Err(io::Error::other("an AIFF holds at most 4 GiB"));
                }
                out.seek(SeekFrom::Start(0))?;
                out.write_all(&aiff_header(
                    self.channels,
                    bits,
                    fs,
                    frames as u32,
                    data as u32,
                ))?;
                out.seek(SeekFrom::End(0))?;
                out.flush()
            }
        }
    }
}

/// FORM, COMM and SSND's header, by AIFF 1.3 (Apple, 1989).
fn aiff_header(channels: usize, bits: u8, fs: u32, frames: u32, data: u32) -> Vec<u8> {
    let ssnd = 8 + data;
    let mut h = Vec::with_capacity(54);
    h.extend_from_slice(b"FORM");
    h.extend_from_slice(&(4 + 8 + 18 + 8 + ssnd + (ssnd & 1)).to_be_bytes());
    h.extend_from_slice(b"AIFFCOMM");
    h.extend_from_slice(&18u32.to_be_bytes());
    h.extend_from_slice(&(channels as u16).to_be_bytes());
    h.extend_from_slice(&frames.to_be_bytes());
    h.extend_from_slice(&u16::from(bits).to_be_bytes());
    h.extend_from_slice(&extended(fs));
    h.extend_from_slice(b"SSND");
    h.extend_from_slice(&ssnd.to_be_bytes());
    h.extend_from_slice(&[0; 8]);
    h
}

/// An IEEE 754 80-bit extended float holding `x`, as COMM stores the rate.
fn extended(x: u32) -> [u8; 10] {
    let mut out = [0; 10];
    if x != 0 {
        let shift = x.leading_zeros();
        out[..2].copy_from_slice(&(16383 + 31 - shift as u16).to_be_bytes());
        out[2..].copy_from_slice(&((u64::from(x) << 32) << shift).to_be_bytes());
    }
    out
}

/// A sample in `[-1, 1)` as an integer of `bits` bits, rounded and clipped; NaN is 0.
fn to_int(x: f32, bits: u8) -> i32 {
    let full = (1i32 << (bits - 1)) as f32;
    (x * full).round().clamp(-full, full - 1.0) as i32
}

fn io_error(error: hound::Error) -> io::Error {
    match error {
        hound::Error::IoError(error) => error,
        other => io::Error::other(other),
    }
}

/// Writes `data` as a WAV of its source's form: integers of up to 16 bits as 16, of up to 24 as
/// 24, else 32-bit float. Exact: every such value fits.
pub fn write_wav<W: Write + Seek>(out: W, data: &SampleData) -> io::Result<()> {
    let depth = match data.depth() {
        Depth::Int(bits) if bits <= 16 => Depth::Int(16),
        Depth::Int(bits) if bits <= 24 => Depth::Int(24),
        _ => Depth::Float,
    };
    let mut writer = AudioWriter::new(
        out,
        Container::Wav,
        depth,
        data.fs().round() as u32,
        data.channel_count(),
    )?;
    match data.samples() {
        Samples::I16 { channels, scale } => {
            writer.write_frames(data.frames(), |c, i| f32::from(channels[c][i]) * scale)
        }
        Samples::F32(channels) => writer.write_frames(data.frames(), |c, i| channels[c][i]),
    }?;
    writer.finish()
}

/// Writes integer `data` of 8 to 24 bits as FLAC at its own depth (fewer bits as 8) and rate.
/// FLAC holds no floats, and flacenc no rate above 96000 Hz: the caller writes those as WAV.
pub fn write_flac<W: Write>(mut out: W, data: &SampleData) -> io::Result<()> {
    let bits = match data.depth() {
        Depth::Int(bits) if bits <= 24 => bits.max(8),
        other => panic!("FLAC holds no {other:?} samples"),
    };
    let full = (1i32 << (bits - 1)) as f32;
    let channels = data.channel_count();
    let mut interleaved = Vec::with_capacity(data.frames() * channels);
    for frame in 0..data.frames() {
        for channel in 0..channels {
            let x = match data.samples() {
                Samples::I16 { channels, scale } => f32::from(channels[channel][frame]) * scale,
                Samples::F32(channels) => channels[channel][frame],
            };
            interleaved.push((x * full).round() as i32);
        }
    }
    // shortcut: the samples are held twice more while encoding (flacenc copies them); upgrade
    // to a streaming `Source` if compressing long samples runs out of memory.
    let source = flacenc::source::MemSource::from_samples(
        &interleaved,
        channels,
        usize::from(bits),
        data.fs().round() as usize,
    );
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .expect("the default encoder settings are valid");
    let mut stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| io::Error::other(e.to_string()))?;
    // flacenc 0.5.1 counts the last, shorter block into STREAMINFO's minimum, which RFC 9639
    // section 8.2 excludes; symphonia then refuses the file and libFLAC cannot seek in it.
    stream
        .stream_info_mut()
        .set_block_sizes(config.block_size, config.block_size)
        .map_err(|e| io::Error::other(e.to_string()))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| io::Error::other(e.to_string()))?;
    out.write_all(sink.as_slice())
}

/// The MP3 encoder to run: `given` (the preferences' path) when it is a file, else `lame` or
/// `ffmpeg` on the PATH, then in Homebrew's folders, which an app started from the Finder does
/// not have on its PATH.
pub fn find_mp3_encoder(given: Option<&Path>) -> Result<PathBuf, Error> {
    if let Some(given) = given.filter(|path| path.is_file()) {
        return Ok(given.to_owned());
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    ["lame", "ffmpeg"]
        .into_iter()
        .find_map(|name| which::which(name).ok())
        .or_else(|| {
            ["lame", "ffmpeg"].into_iter().find_map(|name| {
                which::which_in(name, Some("/opt/homebrew/bin:/usr/local/bin"), &cwd).ok()
            })
        })
        .ok_or(Error::NoMp3Encoder)
}

/// Encodes the finished WAV at `wav` into `mp3` at 320 kbit/s with `encoder` (`ffmpeg` when its
/// name says so, else `lame`'s arguments). A failed run deletes `mp3`.
pub fn encode_mp3(encoder: &Path, wav: &Path, mp3: &Path) -> Result<(), Error> {
    let is_ffmpeg = encoder
        .file_stem()
        .is_some_and(|stem| stem.to_string_lossy().to_lowercase().contains("ffmpeg"));
    let mut command = Command::new(encoder);
    if is_ffmpeg {
        command
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
            .arg(wav)
            .args(["-codec:a", "libmp3lame", "-b:a", "320k", "-f", "mp3"])
            .arg(mp3);
    } else {
        command.args(["--quiet", "-b", "320"]).arg(wav).arg(mp3);
    }
    let failed = |reason: String| {
        let _ = std::fs::remove_file(mp3);
        Error::Encoder {
            program: encoder.to_owned(),
            reason,
        }
    };
    let output = command.output().map_err(|e| failed(e.to_string()))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let last_line = stderr.lines().rev().find(|line| !line.trim().is_empty());
    Err(failed(match last_line {
        Some(line) => format!("{}: {}", output.status, line.trim()),
        None => output.status.to_string(),
    }))
}
