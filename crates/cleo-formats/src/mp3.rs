use cleo_module::{Depth, SampleData, Samples};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::units::Duration;
use symphonia::default::formats::MpaReader;

use crate::sample::{Acid, SampleFile, problem, stream};
use crate::{Format, OnBlock, Problem};

/// The layer III decoder's own delay, which a file without a LAME header does not state.
const DECODER_DELAY: u64 = 529;

/// Decodes a whole MPEG audio file into `f32`, handing `on_block` each block decoded with the
/// share of the bytes read so far; `None` when it breaks.
pub(crate) fn decode(bytes: &[u8], on_block: OnBlock<'_>) -> Result<Option<SampleFile>, Problem> {
    let start = id3v2_len(bytes);
    let mut reader =
        MpaReader::try_new(stream(&bytes[start..]), FormatOptions::default()).map_err(problem)?;
    let Some(CodecParameters::Audio(params)) = reader
        .default_track(TrackType::Audio)
        .and_then(|track| track.codec_params.clone())
    else {
        return Err(Problem::Damaged("no audio track".into()));
    };
    // With a LAME header the reader trims the decoder and encoder delay and the end padding.
    let header_trims = reader.tracks()[0].delay.is_some();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(problem)?;
    let rate = params
        .sample_rate
        .ok_or_else(|| Problem::Damaged("no sample rate".into()))?;
    let channels = params
        .channels
        .as_ref()
        .map_or(0, symphonia::core::audio::Channels::count);
    let mut planes: Vec<Vec<f32>> = vec![Vec::new(); channels];
    let mut block: Vec<Vec<f32>> = vec![Vec::new(); channels];
    let mut read = start;
    let mut first = true;
    while let Some(mut packet) = reader.next_packet().map_err(problem)? {
        if !header_trims {
            // The reader's end trim comes from a length estimated from the bit rate.
            packet.trim_end = Duration::ZERO;
            if first {
                packet.trim_start = Duration::from(DECODER_DELAY);
            }
        }
        first = false;
        let trims = packet.trim_start.get() + packet.trim_end.get();
        let kept = packet.block_dur().get().saturating_sub(trims) as usize;
        match decoder.decode(&packet) {
            Ok(buffer) => buffer.copy_to_vecs_planar(&mut block),
            // A damaged frame plays as silence of its length; the decoder clears its bit
            // reservoir itself and resyncs on the next frame.
            Err(SymphoniaError::DecodeError(_)) => {
                for channel in &mut block {
                    channel.clear();
                    channel.resize(kept, 0.0);
                }
            }
            Err(other) => return Err(problem(other)),
        }
        for (plane, block) in planes.iter_mut().zip(&block) {
            plane.extend_from_slice(block);
        }
        read += packet.data.len();
        if on_block(read as f32 / bytes.len() as f32, &block).is_break() {
            return Ok(None);
        }
    }
    Ok(Some(SampleFile {
        format: Format::Mp3,
        data: SampleData::new(
            f64::from(rate),
            Depth::Float,
            Samples::F32(planes.into_iter().map(Vec::into_boxed_slice).collect()),
        ),
        channels,
        acid: Acid::default(),
        mp3: None,
    }))
}

/// The length of an `ID3v2` tag at the start, 0 without one.
fn id3v2_len(bytes: &[u8]) -> usize {
    let Some(header) = bytes.get(..10).filter(|h| h.starts_with(b"ID3")) else {
        return 0;
    };
    let size = header[6..10]
        .iter()
        .fold(0, |size, &byte| (size << 7) | usize::from(byte & 0x7F));
    let footer = if (header[5] & 0x10) == 0 { 0 } else { 10 };
    (10 + size + footer).min(bytes.len())
}
