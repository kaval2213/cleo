use std::io::Cursor;

use cleo_module::{Depth, SampleData, Samples};
use symphonia::core::audio::GenericAudioBufferRef;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::packet::Packet;
use symphonia::default::formats::{AiffReader, FlacReader};

use crate::{Format, OnBlock, Problem, be_u32, mp3, wav};

/// A sample file as read: its data (at most two channels) and what the file says about it.
#[derive(Debug)]
pub struct SampleFile {
    /// The format found in the file's content.
    pub format: Format,
    pub data: SampleData,
    /// The file's own channel count; files of more channels play channels 1 and 2.
    pub channels: usize,
    pub acid: Acid,
    /// An MP3's own bytes, which a song including the sample writes as they are: decoding is
    /// lossy.
    pub mp3: Option<Vec<u8>>,
}

/// A WAV's ACID loop info; `None` where the file leaves a field unset.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Acid {
    pub tempo_bpm: Option<f32>,
    pub beats: Option<u32>,
    /// The root note's pitch class, 0 for C.
    pub key: Option<u8>,
}

const I16_SCALE: f32 = 1.0 / 32768.0;

/// The file's data; only an MP3 hands its blocks to `on_block` as it decodes, and `None` is
/// its decode broken off.
pub(crate) fn decode(
    format: Format,
    bytes: &[u8],
    on_block: OnBlock<'_>,
) -> Result<Option<SampleFile>, Problem> {
    let file = match format {
        Format::Wav => {
            let wav = wav::parse(bytes)?;
            let mut packets = wav.packets();
            let mut file = decode_packets(format, &wav.params, wav.frames, || Ok(packets.next()))?;
            file.acid = wav.acid;
            file
        }
        Format::Aiff => {
            let reader =
                AiffReader::try_new(stream(bytes), FormatOptions::default()).map_err(|e| {
                    match problem(e) {
                        Problem::Unsupported(what) => Problem::Unsupported(
                            aifc_compression(bytes)
                                .map_or(what, |c| format!("compression type '{c}'")),
                        ),
                        damaged @ Problem::Damaged(_) => damaged,
                    }
                })?;
            decode_reader(format, reader)?
        }
        Format::Flac => decode_reader(
            format,
            FlacReader::try_new(stream(bytes), FormatOptions::default()).map_err(problem)?,
        )?,
        Format::Mp3 => return mp3::decode(bytes, on_block),
        Format::Midi => return Err(Problem::Unsupported("MIDI, not audio".into())),
    };
    Ok(Some(file))
}

pub(crate) fn stream(bytes: &[u8]) -> MediaSourceStream<'_> {
    MediaSourceStream::new(
        Box::new(Cursor::new(bytes)),
        MediaSourceStreamOptions::default(),
    )
}

pub(crate) fn problem(error: SymphoniaError) -> Problem {
    match error {
        SymphoniaError::Unsupported(what) => Problem::Unsupported(what.into()),
        other => Problem::Damaged(other.to_string()),
    }
}

fn decode_reader(format: Format, mut reader: impl FormatReader) -> Result<SampleFile, Problem> {
    let Some(CodecParameters::Audio(params)) = reader
        .default_track(TrackType::Audio)
        .and_then(|track| track.codec_params.clone())
    else {
        return Err(Problem::Damaged("no audio track".into()));
    };
    decode_packets(format, &params, None, || reader.next_packet())
}

/// Decodes every packet into planar data, keeping 16 bits and fewer as `i16`, and cuts it to
/// `frames` when the container states fewer.
fn decode_packets(
    format: Format,
    params: &AudioCodecParameters,
    frames: Option<usize>,
    mut next_packet: impl FnMut() -> Result<Option<Packet>, SymphoniaError>,
) -> Result<SampleFile, Problem> {
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(problem)?;
    let rate = params
        .sample_rate
        .ok_or_else(|| Problem::Damaged("no sample rate".into()))?;
    let channels = params
        .channels
        .as_ref()
        .map_or(0, symphonia::core::audio::Channels::count);
    let kept = channels.min(2);
    let mut depth = None;
    let mut i16_planes = vec![Vec::new(); kept];
    let mut f32_planes = vec![Vec::new(); kept];
    let mut i16_block: Vec<Vec<i16>> = Vec::new();
    let mut f32_block: Vec<Vec<f32>> = Vec::new();
    while let Some(packet) = next_packet().map_err(problem)? {
        let buffer = decoder.decode(&packet).map_err(problem)?;
        let depth = *depth.get_or_insert_with(|| buffer_depth(&buffer, params));
        if is_i16(depth) {
            buffer.copy_to_vecs_planar(&mut i16_block);
            for (plane, block) in i16_planes.iter_mut().zip(&i16_block) {
                plane.extend_from_slice(block);
            }
        } else {
            buffer.copy_to_vecs_planar(&mut f32_block);
            for (plane, block) in f32_planes.iter_mut().zip(&f32_block) {
                plane.extend_from_slice(block);
            }
        }
    }
    let depth = depth.unwrap_or(Depth::Int(16));
    if let Some(frames) = frames {
        for plane in &mut i16_planes {
            plane.truncate(frames);
        }
        for plane in &mut f32_planes {
            plane.truncate(frames);
        }
    }
    let samples = if is_i16(depth) {
        Samples::I16 {
            channels: i16_planes.into_iter().map(Vec::into_boxed_slice).collect(),
            scale: I16_SCALE,
        }
    } else {
        Samples::F32(f32_planes.into_iter().map(Vec::into_boxed_slice).collect())
    };
    Ok(SampleFile {
        format,
        data: SampleData::new(f64::from(rate), depth, samples),
        channels,
        acid: Acid::default(),
        mp3: None,
    })
}

fn is_i16(depth: Depth) -> bool {
    matches!(depth, Depth::Int(bits) if bits <= 16)
}

/// The decoded width, narrowed to the valid bits the container states.
fn buffer_depth(buffer: &GenericAudioBufferRef<'_>, params: &AudioCodecParameters) -> Depth {
    let width = match buffer {
        GenericAudioBufferRef::U8(_) | GenericAudioBufferRef::S8(_) => 8,
        GenericAudioBufferRef::U16(_) | GenericAudioBufferRef::S16(_) => 16,
        GenericAudioBufferRef::U24(_) | GenericAudioBufferRef::S24(_) => 24,
        GenericAudioBufferRef::U32(_) | GenericAudioBufferRef::S32(_) => 32,
        GenericAudioBufferRef::F32(_) | GenericAudioBufferRef::F64(_) => return Depth::Float,
    };
    Depth::Int(
        params
            .bits_per_sample
            .map_or(width, |bits| bits.clamp(1, width)) as u8,
    )
}

/// The AIFF-C compression type in the COMM chunk, to name it when it is refused.
fn aifc_compression(bytes: &[u8]) -> Option<String> {
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let len = be_u32(bytes, pos + 4)? as usize;
        if &bytes[pos..pos + 4] == b"COMM" {
            let kind = bytes.get(pos + 8 + 18..pos + 8 + 22)?;
            return Some(String::from_utf8_lossy(kind).into_owned());
        }
        pos += 8 + len + (len & 1);
    }
    None
}
