use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use cleo_formats::{Acid, Error, Format, SampleFile, read_sample, read_sample_by_blocks, sniff};
use cleo_module::{Depth, Samples};

/// Writes `bytes` to a file of its own in the temp folder, reads it and deletes it.
fn read(name: &str, bytes: &[u8]) -> Result<SampleFile, Error> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cleo-formats-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path: PathBuf = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    let file = read_sample(&path);
    std::fs::remove_dir_all(&dir).unwrap();
    file
}

fn channel(file: &SampleFile, index: usize) -> Vec<f32> {
    match file.data.samples() {
        Samples::I16 { channels, scale } => channels[index]
            .iter()
            .map(|&x| f32::from(x) * scale)
            .collect(),
        Samples::F32(channels) => channels[index].to_vec(),
    }
}

fn assert_close(actual: &[f32], expected: &[f32], tolerance: f32) {
    assert_eq!(actual.len(), expected.len(), "frame count");
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert!((a - e).abs() <= tolerance, "frame {i}: {a} against {e}");
    }
}

fn chunk(id: [u8; 4], body: &[u8], pad: bool) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    if pad && (body.len() % 2 == 1) {
        out.push(0);
    }
    out
}

fn riff(riff_size: Option<u32>, chunks: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = chunks.concat();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&riff_size.unwrap_or(4 + body.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(&body);
    out
}

struct Fmt {
    tag: u16,
    channels: u16,
    rate: u32,
    block_align: u16,
    bits: u16,
    /// cbSize and what follows it, for ADPCM.
    extra: Vec<u8>,
}

impl Fmt {
    fn pcm(tag: u16, channels: u16, bits: u16) -> Self {
        Fmt {
            tag,
            channels,
            rate: 44100,
            block_align: channels * bits / 8,
            bits,
            extra: Vec::new(),
        }
    }

    fn adpcm(tag: u16, block_align: u16) -> Self {
        let extra = if tag == 0x0011 {
            [2u16, 505].iter().flat_map(|v| v.to_le_bytes()).collect()
        } else {
            let coefficients: [(i16, i16); 7] = [
                (256, 0),
                (512, -256),
                (0, 0),
                (192, 64),
                (240, 0),
                (460, -208),
                (392, -232),
            ];
            let mut extra = [32u16, 500, 7]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>();
            for (a, b) in coefficients {
                extra.extend_from_slice(&a.to_le_bytes());
                extra.extend_from_slice(&b.to_le_bytes());
            }
            extra
        };
        Fmt {
            tag,
            channels: 1,
            rate: 22050,
            block_align,
            bits: 4,
            extra,
        }
    }

    fn header(&self, tag: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&self.channels.to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&(self.rate * u32::from(self.block_align)).to_le_bytes());
        out.extend_from_slice(&self.block_align.to_le_bytes());
        out.extend_from_slice(&self.bits.to_le_bytes());
        out
    }

    fn plain(&self) -> Vec<u8> {
        let mut out = self.header(self.tag);
        out.extend_from_slice(&self.extra);
        out
    }

    /// `WAVE_FORMAT_EXTENSIBLE` with the tag in the sub-format GUID.
    fn extensible(&self) -> Vec<u8> {
        let mut out = self.header(0xFFFE);
        out.extend_from_slice(&22u16.to_le_bytes());
        out.extend_from_slice(&self.bits.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&self.tag.to_le_bytes());
        out.extend_from_slice(&[
            0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
        ]);
        out
    }
}

fn wav(fmt: &[u8], data: &[u8]) -> Vec<u8> {
    riff(
        None,
        &[chunk(*b"fmt ", fmt, true), chunk(*b"data", data, true)],
    )
}

/// One coding: its fmt, its data bytes and the values they decode to.
struct Case {
    name: &'static str,
    fmt: Fmt,
    data: Vec<u8>,
    expected: Vec<f32>,
    depth: Depth,
    tolerance: f32,
}

fn cases() -> Vec<Case> {
    let values = [0.0f32, 0.5, -0.5, 0.25, -1.0];
    let ints = |bits: u32| -> Vec<u8> {
        values
            .iter()
            .flat_map(|&v| {
                let x = (f64::from(v) * f64::from(1u32 << (bits - 1))) as i64;
                let x = x.clamp(-(1 << (bits - 1)), (1 << (bits - 1)) - 1);
                if bits == 8 {
                    vec![(x + 128) as u8]
                } else {
                    x.to_le_bytes()[..bits as usize / 8].to_vec()
                }
            })
            .collect()
    };
    vec![
        Case {
            name: "pcm8",
            fmt: Fmt::pcm(1, 1, 8),
            data: ints(8),
            expected: values.to_vec(),
            depth: Depth::Int(8),
            tolerance: 0.0,
        },
        Case {
            name: "pcm16",
            fmt: Fmt::pcm(1, 1, 16),
            data: ints(16),
            expected: values.to_vec(),
            depth: Depth::Int(16),
            tolerance: 0.0,
        },
        Case {
            name: "pcm24",
            fmt: Fmt::pcm(1, 1, 24),
            data: ints(24),
            expected: values.to_vec(),
            depth: Depth::Int(24),
            tolerance: 0.0,
        },
        Case {
            name: "pcm32",
            fmt: Fmt::pcm(1, 1, 32),
            data: ints(32),
            expected: values.to_vec(),
            depth: Depth::Int(32),
            tolerance: 0.0,
        },
        Case {
            name: "float32",
            fmt: Fmt::pcm(3, 1, 32),
            data: values.iter().flat_map(|v| v.to_le_bytes()).collect(),
            expected: values.to_vec(),
            depth: Depth::Float,
            tolerance: 0.0,
        },
        Case {
            name: "float64",
            fmt: Fmt::pcm(3, 1, 64),
            data: values
                .iter()
                .flat_map(|&v| f64::from(v).to_le_bytes())
                .collect(),
            expected: values.to_vec(),
            depth: Depth::Float,
            tolerance: 0.0,
        },
    ]
}

fn coded_cases() -> Vec<Case> {
    // Pairs of G.711 codes and their values (ITU-T G.711 tables 1 and 2), as 16-bit fractions.
    let ulaw = [(0xFFu8, 0i16), (0x80, 32124), (0x00, -32124), (0xEF, 132)];
    let alaw = [(0xD5u8, 8i16), (0x55, -8), (0xAA, 32256), (0x2A, -32256)];
    let law_values =
        |pairs: &[(u8, i16)]| pairs.iter().map(|&(_, v)| f32::from(v) / 32768.0).collect();
    let law_codes = |pairs: &[(u8, i16)]| pairs.iter().map(|&(c, _)| c).collect();
    // ADPCM blocks of one channel whose codes are all 0, so every frame keeps the header's 1000:
    // IMA's 4 header bytes and 252 code bytes give 505 frames, MS's 7 and 249 give 500.
    let mut ima = 1000i16.to_le_bytes().to_vec();
    ima.extend_from_slice(&[0, 0]);
    ima.resize(256, 0);
    let mut ms = vec![0u8];
    ms.extend_from_slice(&16i16.to_le_bytes());
    ms.extend_from_slice(&1000i16.to_le_bytes());
    ms.extend_from_slice(&1000i16.to_le_bytes());
    ms.resize(256, 0);
    vec![
        Case {
            name: "mulaw",
            fmt: Fmt::pcm(7, 1, 8),
            data: law_codes(&ulaw),
            expected: law_values(&ulaw),
            depth: Depth::Int(16),
            tolerance: 0.0,
        },
        Case {
            name: "alaw",
            fmt: Fmt::pcm(6, 1, 8),
            data: law_codes(&alaw),
            expected: law_values(&alaw),
            depth: Depth::Int(16),
            tolerance: 0.0,
        },
        Case {
            name: "ima-adpcm",
            fmt: Fmt::adpcm(0x0011, 256),
            data: ima,
            expected: vec![1000.0 / 32768.0; 505],
            depth: Depth::Int(16),
            tolerance: 0.0,
        },
        Case {
            name: "ms-adpcm",
            fmt: Fmt::adpcm(0x0002, 256),
            data: ms,
            expected: vec![1000.0 / 32768.0; 500],
            depth: Depth::Int(16),
            tolerance: 0.0,
        },
    ]
}

#[test]
fn wav_decodes_every_format_tag() {
    for case in cases().into_iter().chain(coded_cases()) {
        for (form, fmt) in [
            ("plain", case.fmt.plain()),
            ("extensible", case.fmt.extensible()),
        ] {
            let file = read(case.name, &wav(&fmt, &case.data))
                .unwrap_or_else(|e| panic!("{} {form}: {e}", case.name));
            assert_eq!(file.data.depth(), case.depth, "{} {form}", case.name);
            assert_eq!(file.data.fs(), f64::from(case.fmt.rate));
            assert_close(&channel(&file, 0), &case.expected, case.tolerance);
        }
    }
    let mp3_in_wav = Fmt::pcm(0x0055, 1, 16);
    let error = read("tag55.wav", &wav(&mp3_in_wav.plain(), &[0; 4])).unwrap_err();
    assert!(
        matches!(&error, Error::Unsupported { format: Format::Wav, coding, .. } if coding == "format tag 0x0055"),
        "{error}",
    );
    assert!(error.to_string().contains("tag55.wav"), "{error}");
    let mut rf64 = wav(&Fmt::pcm(1, 1, 16).plain(), &[0; 4]);
    rf64[..4].copy_from_slice(b"RF64");
    let error = read("big.wav", &rf64).unwrap_err();
    assert!(
        matches!(&error, Error::Unsupported { coding, .. } if coding == "RF64"),
        "{error}",
    );
}

#[test]
fn riff_size_zero_or_max_reads_to_the_end() {
    let data: Vec<u8> = (0..100i16).flat_map(i16::to_le_bytes).collect();
    for size in [0, u32::MAX] {
        for data_size in [0, u32::MAX] {
            let fmt = chunk(*b"fmt ", &Fmt::pcm(1, 1, 16).plain(), true);
            let mut data_chunk = b"data".to_vec();
            data_chunk.extend_from_slice(&data_size.to_le_bytes());
            data_chunk.extend_from_slice(&data);
            let file = read("streamed.wav", &riff(Some(size), &[fmt, data_chunk])).unwrap();
            assert_eq!(
                file.data.frames(),
                100,
                "RIFF size {size:#x}, data size {data_size:#x}"
            );
        }
    }
    let no_fmt = riff(None, &[chunk(*b"data", &data, true)]);
    assert!(matches!(
        read("no-fmt.wav", &no_fmt),
        Err(Error::Damaged {
            format: Format::Wav,
            ..
        }),
    ));
}

fn acid(flags: u32, root: u16, beats: u32, tempo: f32) -> Vec<u8> {
    let mut body = flags.to_le_bytes().to_vec();
    body.extend_from_slice(&root.to_le_bytes());
    body.extend_from_slice(&[0; 6]);
    body.extend_from_slice(&beats.to_le_bytes());
    body.extend_from_slice(&[0; 4]);
    body.extend_from_slice(&tempo.to_le_bytes());
    body
}

#[test]
fn chunks_walk_with_the_pad_byte_or_without() {
    // Three frames of 24-bit mono: 9 bytes, odd.
    let data: Vec<u8> = (1..=9).collect();
    for pad in [true, false] {
        let bytes = riff(
            None,
            &[
                chunk(*b"fmt ", &Fmt::pcm(1, 1, 24).plain(), true),
                chunk(*b"data", &data, pad),
                chunk(*b"acid", &acid(2, 62, 8, 120.0), true),
            ],
        );
        let file = read("odd.wav", &bytes).unwrap();
        assert_eq!(file.data.frames(), 3, "pad {pad}");
        assert_eq!(
            file.acid,
            Acid {
                tempo_bpm: Some(120.0),
                beats: Some(8),
                key: Some(2),
            },
            "pad {pad}",
        );
    }
}

#[test]
fn truncated_wav_holds_its_whole_frames() {
    let mut bytes = wav(
        &Fmt::pcm(1, 2, 16).plain(),
        &(0..400u16).flat_map(u16::to_le_bytes).collect::<Vec<_>>(),
    );
    // 800 bytes of data stated; 501 kept: 125 whole frames and one byte.
    bytes.truncate(bytes.len() - 299);
    let file = read("cut.wav", &bytes).unwrap();
    assert_eq!(file.data.frames(), 125);
}

fn acid_of(body: &[u8]) -> Acid {
    let bytes = riff(
        None,
        &[
            chunk(*b"fmt ", &Fmt::pcm(1, 1, 16).plain(), true),
            chunk(*b"acid", body, true),
            chunk(*b"data", &[0; 4], true),
        ],
    );
    read("acid.wav", &bytes).unwrap().acid
}

#[test]
fn acid_root_note_needs_flag_bit_2() {
    assert_eq!(acid_of(&acid(0, 60, 4, 100.0)).key, None);
    assert_eq!(acid_of(&acid(2, 60, 4, 100.0)).key, Some(0));
}

#[test]
fn acid_unset_fields_read_as_none() {
    assert_eq!(
        acid_of(&acid(2, 0xFFFF, 0xFFFF_FFFF, -1.0)),
        Acid::default()
    );
}

#[test]
fn acid_tempo_zero_is_none() {
    assert_eq!(acid_of(&acid(0, 0, 4, 0.0)).tempo_bpm, None);
}

fn be_chunk(id: [u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// An 80-bit IEEE 754 extended float of an integer rate, as COMM holds it.
fn extended(rate: u32) -> [u8; 10] {
    let zeros = u64::from(rate).leading_zeros();
    let exponent = (16383 + 63 - zeros) as u16;
    let mut out = [0; 10];
    out[..2].copy_from_slice(&exponent.to_be_bytes());
    out[2..].copy_from_slice(&(u64::from(rate) << zeros).to_be_bytes());
    out
}

/// An AIFF (`compression` `None`) or AIFF-C file of mono `frames`.
fn aiff(compression: Option<&[u8; 4]>, bits: u16, frames: u32, samples: &[u8]) -> Vec<u8> {
    let mut comm = 1u16.to_be_bytes().to_vec();
    comm.extend_from_slice(&frames.to_be_bytes());
    comm.extend_from_slice(&bits.to_be_bytes());
    comm.extend_from_slice(&extended(48000));
    let mut chunks = Vec::new();
    if let Some(kind) = compression {
        comm.extend_from_slice(kind);
        comm.extend_from_slice(&[0, 0]);
        chunks.push(be_chunk(*b"FVER", &0xA280_5140u32.to_be_bytes()));
    }
    chunks.push(be_chunk(*b"COMM", &comm));
    let mut ssnd = vec![0; 8];
    ssnd.extend_from_slice(samples);
    chunks.push(be_chunk(*b"SSND", &ssnd));
    let body = chunks.concat();
    let mut out = b"FORM".to_vec();
    out.extend_from_slice(&(4 + body.len() as u32).to_be_bytes());
    out.extend_from_slice(if compression.is_some() {
        b"AIFC"
    } else {
        b"AIFF"
    });
    out.extend_from_slice(&body);
    out
}

#[test]
fn aiff_reads_its_last_frames() {
    let values: Vec<i16> = (1..=20).map(|v| v * 1000).collect();
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_be_bytes()).collect();
    let file = read("tail.aiff", &aiff(None, 16, 20, &bytes)).unwrap();
    let expected: Vec<f32> = values.iter().map(|&v| f32::from(v) / 32768.0).collect();
    assert_close(&channel(&file, 0), &expected, 0.0);
    assert_eq!(file.data.fs(), 48000.0);
}

#[test]
fn aifc_decodes_by_compression_type() {
    let values = [0.5f32, -0.25, 0.0, -1.0];
    let be16: Vec<u8> = values
        .iter()
        .flat_map(|&v| ((v * 32768.0) as i16).to_be_bytes())
        .collect();
    let le16: Vec<u8> = values
        .iter()
        .flat_map(|&v| ((v * 32768.0) as i16).to_le_bytes())
        .collect();
    let fl32: Vec<u8> = values.iter().flat_map(|v| v.to_be_bytes()).collect();
    let fl64: Vec<u8> = values
        .iter()
        .flat_map(|&v| f64::from(v).to_be_bytes())
        .collect();
    let ulaw = [(0x80u8, 32124i16), (0x00, -32124), (0xFF, 0), (0xEF, 132)];
    let alaw = [(0xD5u8, 8i16), (0x55, -8), (0xAA, 32256), (0x2A, -32256)];
    let law = |pairs: &[(u8, i16)]| -> (Vec<u8>, Vec<f32>) {
        pairs
            .iter()
            .map(|&(c, v)| (c, f32::from(v) / 32768.0))
            .unzip()
    };
    let (ulaw_codes, ulaw_values) = law(&ulaw);
    let (alaw_codes, alaw_values) = law(&alaw);
    for (kind, bits, bytes, expected) in [
        (b"NONE", 16, be16, values.to_vec()),
        (b"sowt", 16, le16, values.to_vec()),
        (b"fl32", 32, fl32, values.to_vec()),
        (b"fl64", 64, fl64, values.to_vec()),
        (b"ulaw", 16, ulaw_codes, ulaw_values),
        (b"alaw", 16, alaw_codes, alaw_values),
    ] {
        let name = String::from_utf8_lossy(kind);
        let file = read("c.aifc", &aiff(Some(kind), bits, 4, &bytes))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_close(&channel(&file, 0), &expected, 0.0);
    }
    let error = read("ima.aifc", &aiff(Some(b"ima4"), 16, 4, &[0; 34])).unwrap_err();
    assert!(
        matches!(&error, Error::Unsupported { format: Format::Aiff, coding, .. } if coding.contains("'ima4'")),
        "{error}",
    );
}

#[test]
fn many_channels_play_as_channels_1_and_2() {
    let frames: Vec<u8> = (0..10i16)
        .flat_map(|frame| (0..6i16).flat_map(move |c| (frame * 100 + c).to_le_bytes()))
        .collect();
    let file = read("surround.wav", &wav(&Fmt::pcm(1, 6, 16).plain(), &frames)).unwrap();
    assert_eq!(file.channels, 6);
    assert_eq!(file.data.channel_count(), 2);
    for c in 0..2i16 {
        let expected: Vec<f32> = (0..10)
            .map(|frame| f32::from(frame * 100 + c) / 32768.0)
            .collect();
        assert_close(&channel(&file, c as usize), &expected, 0.0);
    }
}

#[test]
fn format_is_found_by_content() {
    let wav_bytes = wav(&Fmt::pcm(1, 1, 16).plain(), &[0; 8]);
    let aiff_bytes = aiff(None, 16, 4, &[0; 8]);
    let mut aifc_head = aiff_bytes.clone();
    aifc_head[8..12].copy_from_slice(b"AIFC");
    assert_eq!(sniff(&wav_bytes), Some(Format::Wav));
    assert_eq!(sniff(b"RF64\0\0\0\0WAVE"), Some(Format::Wav));
    assert_eq!(sniff(&aiff_bytes), Some(Format::Aiff));
    assert_eq!(sniff(&aifc_head), Some(Format::Aiff));
    assert_eq!(sniff(b"ID3\x04\0\0\0\0\0\0"), Some(Format::Mp3));
    assert_eq!(sniff(&[0xFF, 0xFB, 0x90, 0x64]), Some(Format::Mp3));
    assert_eq!(sniff(b"fLaC\0\0\0\x22"), Some(Format::Flac));
    assert_eq!(sniff(b"MThd\0\0\0\x06"), Some(Format::Midi));
    assert_eq!(sniff(b"FORM\0\0\0\0SVX8"), None);
    assert_eq!(sniff(b"OggS"), None);
    assert_eq!(read("extensionless", &wav_bytes).unwrap().data.frames(), 4);
    assert_eq!(read("misnamed.wav", &aiff_bytes).unwrap().data.frames(), 4);
    assert!(matches!(
        read("text.wav", b"not audio at all"),
        Err(Error::UnknownFormat { .. }),
    ));
}

#[test]
fn flac_is_read() {
    // A FLAC stream of 16-bit mono at 44100 Hz holding 4 frames of silence: STREAMINFO, then
    // one frame of a constant subframe (RFC 9639 sections 8.2, 9.1, 9.2.2).
    let mut bytes = b"fLaC".to_vec();
    bytes.extend_from_slice(&[0x80, 0, 0, 34]);
    bytes.extend_from_slice(&[0x00, 0x10, 0x00, 0x10, 0, 0, 0, 0, 0, 0]);
    // 44100 Hz (20 bits), 1 channel (3 bits: 0), 16 bits (5 bits: 15), 4 frames (36 bits).
    let streaminfo: u64 = (44100 << 44) | (15 << 36) | 4;
    bytes.extend_from_slice(&streaminfo.to_be_bytes());
    bytes.extend_from_slice(&[0; 16]);
    let mut frame = vec![
        0xFF, 0xF8, // sync, fixed block size
        0x69, // block size: 8-bit field follows (0b0110); rate 44100 (0b1001)
        0x08, // mono (0b0000), 16 bits (0b100), reserved 0
        0x00, // frame number 0
        0x03, // block size − 1
    ];
    frame.push(crc8(&frame));
    frame.extend_from_slice(&[0x00, 0x00, 0x00]); // constant subframe, value 0
    let crc = crc16(&frame);
    frame.extend_from_slice(&crc.to_be_bytes());
    bytes.extend_from_slice(&frame);
    let file = read("silence.flac", &bytes).unwrap();
    assert_eq!(file.data.depth(), Depth::Int(16));
    assert_close(&channel(&file, 0), &[0.0; 4], 0.0);
}

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in bytes {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x07
            };
        }
    }
    crc
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x8005
            };
        }
    }
    crc
}

#[test]
fn adpcm_length_is_the_fact_count() {
    let mut block = 1000i16.to_le_bytes().to_vec();
    block.extend_from_slice(&[0, 0]);
    block.resize(256, 0);
    let bytes = riff(
        None,
        &[
            chunk(*b"fmt ", &Fmt::adpcm(0x0011, 256).plain(), true),
            chunk(*b"fact", &300u32.to_le_bytes(), true),
            chunk(*b"data", &block, true),
        ],
    );
    assert_eq!(read("short.wav", &bytes).unwrap().data.frames(), 300);
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixture_path(name)).unwrap()
}

/// Each fixture is a 440 Hz sine of 0.5 s; the frame counts of the files without a LAME header
/// are the decoded MPEG frames (`ffprobe -count_packets`) less the 529-frame decoder delay.
const MP3S: [(&str, f64, usize, usize); 7] = [
    ("mono-44100-128k.mp3", 44100.0, 1, 22050),
    ("mono-44100-128k-noheader.mp3", 44100.0, 1, 21 * 1152 - 529),
    ("stereo-44100-320k.mp3", 44100.0, 2, 22050),
    ("stereo-44100-32k.mp3", 44100.0, 2, 22050),
    ("mono-22050-vbr.mp3", 22050.0, 1, 11025),
    ("mono-22050-vbr-noheader.mp3", 22050.0, 1, 22 * 576 - 529),
    ("mono-11025-32k.mp3", 11025.0, 1, 5513),
];

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, x| peak.max(x.abs()))
}

#[test]
fn mono_mp3_stays_mono() {
    let file = read_sample(&fixture_path("mono-44100-128k.mp3")).unwrap();
    assert_eq!(file.channels, 1);
    assert_eq!(file.data.channel_count(), 1);
    assert_eq!(file.data.fs(), 44100.0);
    assert_eq!(file.data.depth(), Depth::Float);
    assert_eq!(
        file.mp3.as_deref(),
        Some(&fixture("mono-44100-128k.mp3")[..])
    );
}

/// An ID3v2.3 frame: id, size, flags, body.
fn id3_frame(id: [u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(body);
    out
}

#[test]
fn id3v2_is_skipped_by_its_size() {
    // A UTF-16 title starting with its 0xFF 0xFE byte order mark, and a picture holding what
    // looks like the fixture's own frame header.
    let title = id3_frame(*b"TIT2", b"\x01\xFF\xFEt\0i\0");
    let mut picture_body = b"\0image/jpeg\0\x03\0".to_vec();
    picture_body.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xFB, 0x90, 0xC4, 0xFF, 0xFF, 0x00]);
    let picture = id3_frame(*b"APIC", &picture_body);
    let frames = [title, picture].concat();
    let size = frames.len();
    let mut tagged = b"ID3\x03\0\0".to_vec();
    tagged.extend((0..4).rev().map(|i| ((size >> (7 * i)) & 0x7F) as u8));
    tagged.extend_from_slice(&frames);
    let plain = fixture("mono-44100-128k.mp3");
    tagged.extend_from_slice(&plain);
    let tagged = read("tagged.mp3", &tagged).unwrap();
    let plain = read("plain.mp3", &plain).unwrap();
    assert_eq!(tagged.data.fs(), 44100.0);
    assert_eq!(channel(&tagged, 0), channel(&plain, 0));
}

#[test]
fn mp3_of_any_rate_and_mode_decodes() {
    for (name, fs, channels, frames) in MP3S {
        let file = read_sample(&fixture_path(name)).unwrap();
        assert_eq!(file.data.fs(), fs, "{name}");
        assert_eq!(file.channels, channels, "{name}");
        assert_eq!(file.data.frames(), frames, "{name}");
        for index in 0..channels {
            assert!(
                peak(&channel(&file, index)) > 0.05,
                "{name} channel {index} is silent"
            );
        }
    }
}

/// The length of the MPEG-1 layer III frame whose header starts `bytes`.
fn mpeg1_frame_len(bytes: &[u8]) -> usize {
    const KBITS: [usize; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const RATES: [usize; 3] = [44100, 48000, 32000];
    assert_eq!(bytes[1] & 0xFE, 0xFA, "an MPEG-1 layer III header");
    let kbits = KBITS[usize::from(bytes[2] >> 4)];
    let rate = RATES[usize::from((bytes[2] >> 2) & 3)];
    144_000 * kbits / rate + usize::from((bytes[2] >> 1) & 1)
}

#[test]
fn damaged_frame_decodes_as_silence() {
    let clean = fixture("mono-44100-128k.mp3");
    let mut damaged = clean.clone();
    let mut start = 0;
    for _ in 0..10 {
        start += mpeg1_frame_len(&damaged[start..]);
    }
    let end = start + mpeg1_frame_len(&damaged[start..]);
    // Garbage after the header, without a frame sync in it.
    let mut noise = 0x1234_5678_u32;
    for byte in &mut damaged[start + 4..end] {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *byte = (noise >> 24) as u8 & 0x7F;
    }
    let clean = channel(&read("clean.mp3", &clean).unwrap(), 0);
    let damaged = channel(&read("damaged.mp3", &damaged).unwrap(), 0);
    assert_eq!(damaged.len(), clean.len());
    // The frames of the reservoir's reach after the damage may differ; the rest is in place.
    let after = 14 * 1152;
    assert_close(&damaged[after..], &clean[after..], 1e-6);
    let longest_silence = damaged[..after]
        .split(|&x| x != 0.0)
        .map(<[f32]>::len)
        .max();
    assert!(
        longest_silence >= Some(1152),
        "the damaged frame plays as silence: {longest_silence:?} frames",
    );
}

#[test]
fn gapless_trim_cuts_delay_and_padding() {
    let sine = |fs: f64, frames: usize| -> Vec<f32> {
        (0..frames)
            .map(|i| (std::f64::consts::TAU * 440.0 * i as f64 / fs).sin() as f32 / 8.0)
            .collect()
    };
    // With a LAME header: the source's length, its first frames the source's.
    for name in ["mono-44100-128k.mp3", "mono-22050-vbr.mp3"] {
        let file = read_sample(&fixture_path(name)).unwrap();
        let fs = file.data.fs();
        let decoded = channel(&file, 0);
        assert_eq!(decoded.len(), (fs / 2.0) as usize, "{name}");
        assert_close(&decoded[..2000], &sine(fs, 2000), 0.02);
    }
    // Without one: 529 frames cut, 1152-frame and 576-frame MPEG frames alike.
    for (name, frames) in [
        ("mono-44100-128k-noheader.mp3", 21 * 1152 - 529),
        ("mono-22050-vbr-noheader.mp3", 22 * 576 - 529),
    ] {
        assert_eq!(
            read_sample(&fixture_path(name)).unwrap().data.frames(),
            frames,
            "{name}",
        );
    }
}

#[test]
fn decode_progress_is_byte_position() {
    for name in ["stereo-44100-32k.mp3", "stereo-44100-320k.mp3"] {
        let mut shares = Vec::new();
        let mut blocks = vec![Vec::new(); 2];
        let file = read_sample_by_blocks(&fixture_path(name), &mut |share, block| {
            shares.push(share);
            for (all, block) in blocks.iter_mut().zip(block) {
                all.extend_from_slice(block);
            }
            ControlFlow::Continue(())
        })
        .unwrap()
        .unwrap();
        assert!(
            shares.windows(2).all(|w| w[0] <= w[1]),
            "{name}: {shares:?}"
        );
        assert!(shares.len() > 10, "{name}: progress during the decode");
        assert!((0.0..=1.0).contains(&shares[0]), "{name}: {shares:?}");
        // The reader's skipped bytes and the Xing frame are not counted: a frame short.
        assert!(shares[shares.len() - 1] > 0.85, "{name}: {shares:?}");
        let Samples::F32(planes) = file.data.samples() else {
            panic!("{name}: an MP3 decodes to f32");
        };
        assert_eq!(
            blocks,
            planes.iter().map(|p| p.to_vec()).collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_decode_stops_when_its_block_handler_breaks() {
    let mut calls = 0;
    let file = read_sample_by_blocks(&fixture_path("stereo-44100-320k.mp3"), &mut |_, _| {
        calls += 1;
        ControlFlow::Break(())
    })
    .unwrap();
    assert!(file.is_none());
    assert_eq!(calls, 1);
}

#[test]
fn mp3_decode_writes_no_file() {
    // Other tests' own folders come and go meanwhile.
    let listing = || -> Vec<_> {
        std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| !name.to_string_lossy().starts_with("cleo-formats-"))
            .collect()
    };
    let before = listing();
    read_sample(&fixture_path("stereo-44100-320k.mp3")).unwrap();
    assert_eq!(listing(), before);
}
