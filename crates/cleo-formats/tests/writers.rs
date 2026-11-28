use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use cleo_formats::{
    AudioWriter, Container, Error, SampleFile, encode_mp3, read_sample, write_flac, write_wav,
};
use cleo_module::{Depth, SampleData, Samples};

/// A folder of its own in the temp folder, deleted when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cleo-writers-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `frames` values on the grid of `bits` walking the whole scale, both ends included.
fn ramp(frames: u16, bits: u8, channel: u8) -> Vec<f32> {
    let full = 1i64 << (bits - 1);
    (0..i64::from(frames))
        .map(|i| {
            let k = match i {
                0 => -full,
                1 => full - 1,
                _ => (i * 7919 + i64::from(channel) * 104729) % (2 * full) - full,
            };
            k as f32 / full as f32
        })
        .collect()
}

fn planes(data: &SampleData) -> Vec<Vec<f32>> {
    match data.samples() {
        Samples::I16 { channels, scale } => channels
            .iter()
            .map(|c| c.iter().map(|&x| f32::from(x) * scale).collect())
            .collect(),
        Samples::F32(channels) => channels.iter().map(|c| c.to_vec()).collect(),
    }
}

fn f32_data(fs: f64, depth: Depth, planes: &[Vec<f32>]) -> SampleData {
    SampleData::new(
        fs,
        depth,
        Samples::F32(
            planes
                .iter()
                .map(|p| p.clone().into_boxed_slice())
                .collect(),
        ),
    )
}

fn assert_same(read: &SampleFile, fs: f64, depth: Depth, expected: &[Vec<f32>]) {
    assert_eq!(read.data.fs(), fs, "rate");
    assert_eq!(read.data.depth(), depth, "depth");
    assert_eq!(read.channels, expected.len(), "channels");
    let actual = planes(&read.data);
    for (channel, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(a.len(), e.len(), "channel {channel}'s frames");
        for (i, (a, e)) in a.iter().zip(e).enumerate() {
            assert!(
                a.to_bits() == e.to_bits(),
                "channel {channel} frame {i}: {a} against {e}"
            );
        }
    }
}

fn write_blocks(path: &Path, container: Container, depth: Depth, fs: u32, planes: &[Vec<f32>]) {
    let mut writer = AudioWriter::new(
        File::create(path).unwrap(),
        container,
        depth,
        fs,
        planes.len(),
    )
    .unwrap();
    // Odd block sizes, as a render's last block.
    let frames = planes[0].len();
    let mut at = 0;
    for size in [1, 1000, 333].into_iter().cycle() {
        if at == frames {
            break;
        }
        let end = (at + size).min(frames);
        let block: Vec<&[f32]> = planes.iter().map(|p| &p[at..end]).collect();
        writer.write(&block).unwrap();
        at = end;
    }
    writer.finish().unwrap();
}

#[test]
fn wav_and_aiff_blocks_round_trip_exactly() {
    let dir = TempDir::new();
    for container in [Container::Wav, Container::Aiff] {
        for bits in [16, 24] {
            for channels in [1u8, 2] {
                // An odd frame count: 24-bit mono data has an odd length and a pad byte.
                let expected: Vec<Vec<f32>> = (0..channels).map(|c| ramp(2501, bits, c)).collect();
                let path = dir.join(&format!("{container:?}-{bits}-{channels}"));
                write_blocks(&path, container, Depth::Int(bits), 48000, &expected);
                if container == Container::Aiff {
                    let bytes = std::fs::read(&path).unwrap();
                    let be = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
                    let data = 2501 * usize::from(channels * bits / 8);
                    assert_eq!(be(42) as usize, 8 + data, "SSND's size leaves out the pad");
                    assert_eq!(be(4) as usize + 8, bytes.len(), "FORM's size");
                    assert_eq!(bytes.len() % 2, 0, "padded");
                }
                assert_same(
                    &read_sample(&path).unwrap(),
                    48000.0,
                    Depth::Int(bits),
                    &expected,
                );
            }
        }
    }
}

#[test]
fn float_wav_blocks_round_trip_exactly() {
    let dir = TempDir::new();
    let expected = vec![
        (0..777).map(|i| (i as f32 * 0.37).sin() * 1.5).collect(),
        (0..777)
            .map(|i| 1.0 / (i as f32 + 0.5))
            .collect::<Vec<f32>>(),
    ];
    let path = dir.join("float.wav");
    write_blocks(&path, Container::Wav, Depth::Float, 96000, &expected);
    assert_same(
        &read_sample(&path).unwrap(),
        96000.0,
        Depth::Float,
        &expected,
    );
}

#[test]
fn integer_writes_clip_and_zero_nan() {
    let dir = TempDir::new();
    let path = dir.join("clip.wav");
    let block = vec![vec![1.5, -2.0, f32::NAN, 1.0]];
    write_blocks(&path, Container::Wav, Depth::Int(16), 44100, &block);
    let expected = vec![vec![32767.0 / 32768.0, -1.0, 0.0, 32767.0 / 32768.0]];
    assert_same(
        &read_sample(&path).unwrap(),
        44100.0,
        Depth::Int(16),
        &expected,
    );
}

#[test]
fn sample_wav_keeps_the_source_form() {
    let dir = TempDir::new();
    let i16_planes: Vec<Box<[i16]>> = (0..2)
        .map(|c| {
            (0..1001)
                .map(|i| ((i * 97 + c * 13) % 65536 - 32768) as i16)
                .collect()
        })
        .collect();
    let i16_data = SampleData::new(
        44100.0,
        Depth::Int(16),
        Samples::I16 {
            channels: i16_planes.into_boxed_slice(),
            scale: 1.0 / 32768.0,
        },
    );
    let int24 = vec![ramp(1001, 24, 0)];
    let float = vec![(0..1001).map(|i| (i as f32 * 0.01).cos() * 0.7).collect()];
    let cases = [
        (i16_data, Depth::Int(16)),
        (f32_data(48000.0, Depth::Int(24), &int24), Depth::Int(24)),
        (f32_data(48000.0, Depth::Int(20), &int24), Depth::Int(24)),
        (f32_data(96000.0, Depth::Float, &float), Depth::Float),
    ];
    for (i, (data, written)) in cases.iter().enumerate() {
        let path = dir.join(&format!("{i}.wav"));
        write_wav(File::create(&path).unwrap(), data).unwrap();
        assert_same(
            &read_sample(&path).unwrap(),
            data.fs(),
            *written,
            &planes(data),
        );
    }
}

#[test]
fn flac_round_trips_8_16_24_bits_at_each_rate() {
    let dir = TempDir::new();
    for fs in [44100.0, 48000.0, 96000.0] {
        for bits in [8, 16, 24] {
            for channels in [1u8, 2] {
                let expected: Vec<Vec<f32>> = (0..channels).map(|c| ramp(5001, bits, c)).collect();
                let data = f32_data(fs, Depth::Int(bits), &expected);
                let path = dir.join(&format!("{fs}-{bits}-{channels}.flac"));
                write_flac(File::create(&path).unwrap(), &data).unwrap();
                assert_same(
                    &read_sample(&path).unwrap(),
                    fs,
                    Depth::Int(bits),
                    &expected,
                );
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn failed_encoder_run_leaves_no_output() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new();
    let encoder = dir.join("lame");
    // Writes its output (the last argument), then fails as an encoder might midway.
    std::fs::write(
        &encoder,
        "#!/bin/sh\nfor last; do :; done\necho partial > \"$last\"\necho 'bad input' >&2\nexit 3\n",
    )
    .unwrap();
    std::fs::set_permissions(&encoder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mp3 = dir.join("out.mp3");
    let error = encode_mp3(&encoder, &dir.join("in.wav"), &mp3).unwrap_err();
    assert!(!mp3.exists(), "the partial output is deleted");
    let Error::Encoder { program, reason } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(program, &encoder);
    assert!(reason.ends_with("bad input"), "{reason}");
}

#[test]
fn missing_encoder_program_is_an_error() {
    let dir = TempDir::new();
    let mp3 = dir.join("out.mp3");
    let error = encode_mp3(&dir.join("no-such-lame"), &dir.join("in.wav"), &mp3).unwrap_err();
    assert!(matches!(error, Error::Encoder { .. }), "{error:?}");
    assert!(!mp3.exists());
}

#[test]
#[ignore = "needs lame or ffmpeg installed"]
fn mp3_export_decodes_back() {
    let dir = TempDir::new();
    let wav = dir.join("in.wav");
    let tone: Vec<f32> = (0..44100)
        .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 44100.0).sin() * 0.5)
        .collect();
    write_blocks(
        &wav,
        Container::Wav,
        Depth::Int(16),
        44100,
        &[tone.clone(), tone],
    );
    let encoder = cleo_formats::find_mp3_encoder(None).unwrap();
    let mp3 = dir.join("out.mp3");
    encode_mp3(&encoder, &wav, &mp3).unwrap();
    let read = read_sample(&mp3).unwrap();
    assert_eq!(read.channels, 2);
    // ffmpeg writes no gapless header the reader trims by, so allow a frame either way.
    assert!(
        read.data.frames().abs_diff(44100) <= 1152,
        "{}",
        read.data.frames()
    );
}
