//! The RIFF WAVE container, walked here so that odd-length chunks without their pad byte, unknown
//! RIFF sizes and truncated data still read; the codings are symphonia's decoders.

use symphonia::core::audio::Channels;
use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_ADPCM_IMA_WAV, CODEC_ID_ADPCM_MS, CODEC_ID_PCM_ALAW, CODEC_ID_PCM_F32LE,
    CODEC_ID_PCM_F64LE, CODEC_ID_PCM_MULAW, CODEC_ID_PCM_S16LE, CODEC_ID_PCM_S24LE,
    CODEC_ID_PCM_S32LE, CODEC_ID_PCM_U8,
};
use symphonia::core::packet::Packet;
use symphonia::core::units::{Duration, Timestamp};

use crate::sample::Acid;
use crate::{Problem, le_u16, le_u32};

// Format tags of mmreg.h.
const PCM: u16 = 0x0001;
const MS_ADPCM: u16 = 0x0002;
const IEEE_FLOAT: u16 = 0x0003;
const ALAW: u16 = 0x0006;
const MULAW: u16 = 0x0007;
const IMA_ADPCM: u16 = 0x0011;
const EXTENSIBLE: u16 = 0xFFFE;

/// About 4096 frames a packet.
const PACKET_FRAMES: usize = 4096;

pub(crate) struct Wav<'a> {
    pub params: AudioCodecParameters,
    /// The `fact` chunk's frame count, for the codings whose last block holds padding.
    pub frames: Option<usize>,
    pub acid: Acid,
    data: &'a [u8],
    block_bytes: usize,
    block_frames: usize,
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Wav<'_>, Problem> {
    if bytes.starts_with(b"RF64") {
        return Err(Problem::Unsupported("RF64".into()));
    }
    if bytes.get(8..12) != Some(b"WAVE") {
        return Err(damaged("no WAVE form"));
    }
    let riff_size = le_u32(bytes, 4).ok_or_else(|| damaged("no RIFF size"))?;
    // Streaming writers and crashed recorders leave the size 0 or all ones.
    let unsized_riff = (riff_size == 0) || (riff_size == u32::MAX);
    let end = if unsized_riff {
        bytes.len()
    } else {
        bytes.len().min(8 + riff_size as usize)
    };
    let mut fmt = None;
    let mut data = None;
    let mut fact = None;
    let mut acid = Acid::default();
    let mut pos = 12;
    while pos + 8 <= end {
        let id = &bytes[pos..pos + 4];
        let len = le_u32(bytes, pos + 4).expect("the loop holds 8 bytes") as usize;
        let start = pos + 8;
        let to_end =
            (id == b"data") && ((len == u32::MAX as usize) || (unsized_riff && (len == 0)));
        let body = &bytes[start..if to_end { end } else { end.min(start + len) }];
        match id {
            b"fmt " => fmt = Some(body),
            b"data" => data = Some(body),
            b"fact" => fact = le_u32(body, 0),
            b"acid" => acid = read_acid(body),
            _ => {}
        }
        if to_end {
            break;
        }
        pos = next_chunk(bytes, start + len);
    }
    let fmt = fmt.ok_or_else(|| damaged("no fmt chunk"))?;
    let data = data.ok_or_else(|| damaged("no data chunk"))?;
    let coding = Coding::read(fmt)?;
    let mut params = AudioCodecParameters::new();
    params
        .for_codec(coding.codec)
        .with_sample_rate(coding.rate)
        .with_channels(Channels::Discrete(coding.channels))
        .with_frames_per_block(coding.block_frames as u64)
        .with_max_frames_per_packet(
            packet_blocks(coding.block_frames) as u64 * coding.block_frames as u64,
        );
    if let Some(bits) = coding.valid_bits {
        params
            .with_bits_per_sample(bits)
            .with_bits_per_coded_sample(bits);
    }
    Ok(Wav {
        params,
        frames: fact.filter(|_| coding.block_frames > 1).map(|f| f as usize),
        acid,
        data,
        block_bytes: coding.block_bytes,
        block_frames: coding.block_frames,
    })
}

impl Wav<'_> {
    /// The data's whole blocks as packets; a partial block at the end is dropped.
    pub fn packets(&self) -> impl Iterator<Item = Packet> + '_ {
        let blocks = packet_blocks(self.block_frames);
        self.data
            .chunks(blocks * self.block_bytes)
            .filter_map(move |chunk| {
                let whole = chunk.len() / self.block_bytes;
                (whole > 0).then(|| {
                    let frames = (whole * self.block_frames) as u64;
                    // The decoders read no timestamps.
                    Packet::new(
                        0,
                        Timestamp::ZERO,
                        Duration::new(frames),
                        &chunk[..whole * self.block_bytes],
                    )
                })
            })
    }
}

fn packet_blocks(block_frames: usize) -> usize {
    (PACKET_FRAMES / block_frames).max(1)
}

/// The chunk after one ending at `end`: RIFF pads odd lengths to even, but some writers leave the
/// pad byte out, so the unpadded offset is taken when only it holds a chunk id.
fn next_chunk(bytes: &[u8], end: usize) -> usize {
    if (end % 2 == 1) && !is_chunk_id(bytes, end + 1) && is_chunk_id(bytes, end) {
        end
    } else {
        end + end % 2
    }
}

fn is_chunk_id(bytes: &[u8], at: usize) -> bool {
    bytes
        .get(at..at + 4)
        .is_some_and(|id| id.iter().all(|b| (0x20..=0x7E).contains(b)))
}

/// ACID's `acid` chunk: flags (bit 2: root note set), root note as a MIDI key, beats, tempo.
fn read_acid(body: &[u8]) -> Acid {
    let flags = le_u32(body, 0).unwrap_or(0);
    let root = le_u16(body, 4).unwrap_or(u16::MAX);
    let beats = le_u32(body, 12).unwrap_or(u32::MAX);
    let tempo = le_u32(body, 20).map_or(-1.0, f32::from_bits);
    Acid {
        tempo_bpm: (tempo > 0.0).then_some(tempo),
        beats: (beats != u32::MAX).then_some(beats),
        key: ((flags & 2 != 0) && (root != u16::MAX)).then_some((root % 12) as u8),
    }
}

struct Coding {
    codec: symphonia::core::codecs::audio::AudioCodecId,
    rate: u32,
    channels: u16,
    valid_bits: Option<u32>,
    block_bytes: usize,
    block_frames: usize,
}

impl Coding {
    fn read(fmt: &[u8]) -> Result<Self, Problem> {
        let field = |at| le_u16(fmt, at).ok_or_else(|| damaged("short fmt chunk"));
        let mut tag = field(0)?;
        let channels = field(2)?;
        let rate = le_u32(fmt, 4).ok_or_else(|| damaged("short fmt chunk"))?;
        let block_align = usize::from(field(12)?);
        let bits = field(14)?;
        let mut valid_bits = bits;
        if tag == EXTENSIBLE {
            valid_bits = field(18)?;
            // The sub-format GUID starts with the format tag it extends.
            tag = field(24)?;
        }
        if channels == 0 {
            return Err(damaged("no channels"));
        }
        if rate == 0 {
            return Err(damaged("sample rate 0"));
        }
        let n = usize::from(channels);
        let container = bits.div_ceil(8) * 8;
        let pcm_codec = match (tag, container) {
            (PCM, 8) => Some(CODEC_ID_PCM_U8),
            (PCM, 16) => Some(CODEC_ID_PCM_S16LE),
            (PCM, 24) => Some(CODEC_ID_PCM_S24LE),
            (PCM, 32) => Some(CODEC_ID_PCM_S32LE),
            (IEEE_FLOAT, 32) => Some(CODEC_ID_PCM_F32LE),
            (IEEE_FLOAT, 64) => Some(CODEC_ID_PCM_F64LE),
            (ALAW, _) => Some(CODEC_ID_PCM_ALAW),
            (MULAW, _) => Some(CODEC_ID_PCM_MULAW),
            _ => None,
        };
        if let Some(codec) = pcm_codec {
            let law = (tag == ALAW) || (tag == MULAW);
            return Ok(Coding {
                codec,
                rate,
                channels,
                valid_bits: (tag == PCM).then(|| u32::from(valid_bits.clamp(1, container))),
                block_bytes: n * if law { 1 } else { usize::from(container / 8) },
                block_frames: 1,
            });
        }
        // Each channel's block header (IMA: predictor and step index; MS: predictor index,
        // delta and two samples) holds 1 or 2 frames; the rest are 4-bit codes.
        let (codec, header_bytes, header_frames) = match tag {
            IMA_ADPCM => (CODEC_ID_ADPCM_IMA_WAV, 4, 1),
            MS_ADPCM => (CODEC_ID_ADPCM_MS, 7, 2),
            PCM | IEEE_FLOAT => {
                return Err(Problem::Unsupported(format!(
                    "{bits}-bit samples of format tag 0x{tag:04X}"
                )));
            }
            _ => return Err(Problem::Unsupported(format!("format tag 0x{tag:04X}"))),
        };
        if block_align <= header_bytes * n {
            return Err(damaged("ADPCM block smaller than its header"));
        }
        Ok(Coding {
            codec,
            rate,
            channels,
            // 16-bit samples, which the decoder returns shifted into `i32`.
            valid_bits: Some(16),
            block_bytes: block_align,
            block_frames: (block_align - header_bytes * n) * 2 / n + header_frames,
        })
    }
}

fn damaged(reason: &str) -> Problem {
    Problem::Damaged(reason.into())
}
