//! Audio export and stems: the song rendered offline on the song worker, its own engine built
//! from a snapshot, so the live engine and the song are left alone until the render ends.

use crate::writing::{create_temporary, resolve, with_extension};
use crate::{Error, Model, Settings, Song, write_file};
use cleo_engine::{BARS, Engine, EngineSetup, RENDER_BLOCK, Remote, RenderProgress, StripId};
use cleo_formats::{AudioWriter, Container, encode_mp3};
use cleo_module::{Depth, SampleData, Samples};
use std::fs::{self, File};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioFormat {
    /// 16 or 24 bits.
    Wav(u8),
    /// 16 or 24 bits.
    Aiff(u8),
    /// Through the encoder [`find_mp3_encoder`](cleo_formats::find_mp3_encoder) gave.
    Mp3 { encoder: PathBuf },
}

impl AudioFormat {
    fn extension(&self) -> &'static str {
        match self {
            Self::Wav(_) => "wav",
            Self::Aiff(_) => "aif",
            Self::Mp3 { .. } => "mp3",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Export {
    /// The master's output; a name without an extension gets the format's.
    File { path: PathBuf, format: AudioFormat },
    /// Each strip's output with its sample's name (the track's, or the master's shown name),
    /// each a new embedded sample once the render ends.
    Stems(Vec<(StripId, String)>),
}

/// What [`Files::export`](crate::Files::export) ended with.
#[derive(Debug, PartialEq, Eq)]
pub enum Exported {
    File(PathBuf),
    /// The new samples' ids, in the order asked.
    Stems(Vec<u32>),
    /// `moved` notes were moved to the nearest sixteenth.
    MusicXml {
        path: PathBuf,
        moved: usize,
    },
}

#[derive(Debug)]
pub struct ExportJob {
    pub(crate) song: Box<Song>,
    pub(crate) setup: EngineSetup,
    pub(crate) fs: u32,
    pub(crate) bars: Range<u16>,
    pub(crate) export: Export,
    pub(crate) progress: Arc<RenderProgress>,
}

#[derive(Debug)]
pub enum Rendered {
    File(PathBuf),
    /// Each stem's name and audio; the settings are every stem's file settings.
    Stems(Vec<(String, SampleData)>, Settings),
    MusicXml {
        path: PathBuf,
        moved: usize,
    },
}

/// `None` when cancelled: no file is left of it, and an existing one is kept.
pub(crate) fn render(job: ExportJob) -> Result<Option<Rendered>, Error> {
    let ExportJob {
        song,
        setup,
        fs,
        bars,
        export,
        progress,
    } = job;
    let setup = EngineSetup {
        fs: fs.into(),
        max_block: setup.max_block.max(RENDER_BLOCK),
        realtime: false,
        ..setup
    };
    let (mut engine, mut remote) = Model::build(&song, setup);
    let mut render = Render {
        engine: &mut engine,
        remote: &mut remote,
        bars: bars.clone(),
        progress: &progress,
        fs,
    };
    match export {
        Export::File { path, format } => {
            let path = with_extension(path, format.extension());
            let written = match format {
                AudioFormat::Wav(bits) => render.replace(&path, Container::Wav, bits)?,
                AudioFormat::Aiff(bits) => render.replace(&path, Container::Aiff, bits)?,
                AudioFormat::Mp3 { encoder } => render.mp3(&path, &encoder)?,
            };
            Ok(written.then_some(Rendered::File(path)))
        }
        Export::Stems(chosen) => {
            let strips: Vec<StripId> = chosen.iter().map(|&(strip, _)| strip).collect();
            let Some(planes) = render.planes(&strips) else {
                return Ok(None);
            };
            let timeline = &song.transport.timeline;
            let sixteenths: u32 = (bars.start..bars.end.min(BARS as u16))
                .map(|bar| u32::from(timeline.bar_length(bar.into())))
                .sum();
            let settings = Settings {
                tempo_bpm: Some(timeline.tempo_at(bars.start.into()).into()),
                steps: Some(sixteenths as f32),
                ..Settings::default()
            };
            let stems = (chosen.into_iter().zip(planes))
                .map(|((_, name), channels)| {
                    let channels = channels.map(Vec::into_boxed_slice);
                    let samples = Samples::F32(Box::new(channels));
                    (name, SampleData::new(fs.into(), Depth::Float, samples))
                })
                .collect();
            Ok(Some(Rendered::Stems(stems, settings)))
        }
    }
}

struct Render<'a> {
    engine: &'a mut Engine,
    remote: &'a mut Remote,
    bars: Range<u16>,
    progress: &'a RenderProgress,
    fs: u32,
}

impl Render<'_> {
    /// Each strip's left and right; `None` when cancelled.
    fn planes(&mut self, strips: &[StripId]) -> Option<Vec<[Vec<f32>; 2]>> {
        // shortcut: the planes grow by doubling and are copied to fit, up to twice a stem's size at
        // the peak; reserve the range's frames if long stems run out of memory.
        let mut planes = vec![[Vec::new(), Vec::new()]; strips.len()];
        let done = (self.engine).render(
            self.remote,
            self.bars.clone(),
            strips,
            self.progress,
            |index, [left, right]| {
                planes[index][0].extend_from_slice(left);
                planes[index][1].extend_from_slice(right);
            },
        );
        done.then_some(planes)
    }

    /// The master's output into `out`; false when cancelled. A failed write stops the render.
    fn write(&mut self, out: &mut File, container: Container, bits: u8) -> io::Result<bool> {
        let mut writer = AudioWriter::new(out, container, Depth::Int(bits), self.fs, 2)?;
        let mut failed = None;
        let done = (self.engine).render(
            self.remote,
            self.bars.clone(),
            &[StripId::Master],
            self.progress,
            |_, [left, right]| {
                if failed.is_some() {
                    return;
                }
                if let Err(error) = writer.write(&[left, right]) {
                    failed = Some(error);
                    self.progress.cancel.store(true, Relaxed);
                }
            },
        );
        if let Some(error) = failed {
            return Err(error);
        }
        if done {
            writer.finish()?;
        }
        Ok(done)
    }

    /// Through [`write_file`], so a cancel or a failure keeps the old file.
    fn replace(&mut self, path: &Path, container: Container, bits: u8) -> Result<bool, Error> {
        let mut cancelled = false;
        let written = write_file(path, |file| {
            cancelled = !self.write(file, container, bits)?;
            if cancelled {
                return Err(io::Error::other("cancelled"));
            }
            Ok(())
        });
        match written {
            Err(_) if cancelled => Ok(false),
            written => written.map(|()| true),
        }
    }

    /// A 16-bit WAV beside the target, encoded into another temporary file renamed over the
    /// target; both temporary files are deleted.
    // shortcut: the encoding has no progress and no cancel; kill the encoder's child if a long
    // song's encode is too slow to wait for.
    fn mp3(&mut self, path: &Path, encoder: &Path) -> Result<bool, Error> {
        let failed = |source| Error::Write {
            path: path.to_owned(),
            source,
        };
        let target = resolve(path).map_err(failed)?;
        let folder = target.parent().expect("a resolved file path has a folder");
        let name = target.file_name().expect("a resolved file path has a name");
        let (wav, mut file) = create_temporary(folder, name).map_err(failed)?;
        let written = self
            .write(&mut file, Container::Wav, 16)
            .and_then(|done| file.sync_all().map(|()| done))
            .map_err(failed);
        drop(file);
        let result = written.and_then(|done| {
            if !done {
                return Ok(false);
            }
            let (mp3, file) = create_temporary(folder, name).map_err(failed)?;
            drop(file);
            let renamed = encode_mp3(encoder, &wav, &mp3)
                .map_err(Error::Format)
                .and_then(|()| fs::rename(&mp3, &target).map_err(failed));
            if renamed.is_err() {
                let _ = fs::remove_file(&mp3);
            }
            renamed.map(|()| true)
        });
        let _ = fs::remove_file(&wav);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::load;
    use crate::resources::tests::{Folder, write_takes};
    use crate::writing::tests::TempDir;
    use cleo_engine::{SeqEvent, SeqKind, Sequence};
    use cleo_formats::read_sample;
    use cleo_modules::ModuleState;

    fn setup() -> EngineSetup {
        EngineSetup {
            fs: 8000.0,
            max_block: 512,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        }
    }

    /// A probe holding a key over `bar`.
    fn song(bar: u16) -> Song {
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("probe").unwrap(), "Probe");
        let note = SeqEvent {
            tick: 0,
            kind: SeqKind::Note {
                channel: 0,
                key: 60,
                velocity: 100,
                length: 4 * 96,
            },
        };
        song.track_mut(uid).sequences = vec![Sequence::new(bar, 1, 96, vec![note])];
        song
    }

    fn job(song: Song, fs: u32, bars: Range<u16>, export: Export) -> ExportJob {
        ExportJob {
            song: Box::new(song),
            setup: setup(),
            fs,
            bars,
            export,
            progress: Arc::default(),
        }
    }

    fn master(song: Song, bars: Range<u16>) -> Vec<f32> {
        let stems = Export::Stems(vec![(StripId::Master, "Master".into())]);
        let Ok(Some(Rendered::Stems(mut stems, _))) = render(job(song, 8000, bars, stems)) else {
            panic!("the stems are rendered");
        };
        let (_, data) = stems.pop().unwrap();
        let Samples::F32(channels) = data.samples() else {
            panic!("stems are float");
        };
        channels[0].to_vec()
    }

    #[test]
    fn an_export_plays_the_songs_takes() {
        let folder = Folder::new("export-takes");
        write_takes(
            &folder.0,
            &[("click-1-1.flac", 16384, 1.0 / 32768.0)],
            &[("click", "[1.0]")],
        );
        let mut song = Song::new(120);
        let uid = song.add(ModuleState::new("probe-drums").unwrap(), "Drums");
        let note = SeqEvent {
            tick: 0,
            kind: SeqKind::Note {
                channel: 0,
                key: 37,
                velocity: 127,
                length: 96,
            },
        };
        song.track_mut(uid).sequences = vec![Sequence::new(0, 1, 96, vec![note])];
        let loudness = |song: Song| {
            let stems = Export::Stems(vec![(StripId::Master, "Master".into())]);
            let Ok(Some(Rendered::Stems(stems, _))) = render(job(song, 48000, 0..1, stems)) else {
                panic!("the stems are rendered");
            };
            let Samples::F32(channels) = stems[0].1.samples() else {
                panic!("stems are float");
            };
            channels[0].iter().map(|x| x.abs()).sum::<f32>()
        };
        let click = loudness(song.clone());
        song.takes
            .insert("probe-drums", load(&folder.0, "probe-drums").0);
        let take = loudness(song);
        // 100 frames of half scale against the probe's click of one frame at full scale.
        assert!(take > 20.0 * click, "{take} against {click}");
    }

    #[test]
    fn an_export_lasts_its_range_at_its_bar_tempos_and_lengths() {
        let mut song = song(1);
        song.transport.timeline.bar_tempos[1] = Some(90);
        song.transport.timeline.bar_lengths[2] = 12;
        let dir = TempDir::new();
        for format in [
            AudioFormat::Wav(16),
            AudioFormat::Wav(24),
            AudioFormat::Aiff(16),
        ] {
            let path = dir.0.join("song");
            let export = Export::File { path, format };
            let Ok(Some(Rendered::File(path))) = render(job(song.clone(), 48000, 1..3, export))
            else {
                panic!("the file is written");
            };
            let read = read_sample(&path).unwrap();
            // 16 sixteenths and 12 at 90 BPM.
            assert_eq!(read.data.frames(), 224_000, "{}", path.display());
            assert_eq!(read.data.fs(), 48000.0);
            assert_eq!(read.channels, 2);
        }
        assert_eq!(dir.entries(), ["song.aif", "song.wav"]);
    }

    #[test]
    fn stems_hold_the_range_and_its_tempo_and_steps() {
        let mut song = song(1);
        song.transport.timeline.bar_lengths[1] = 12;
        let stems = Export::Stems(vec![(StripId::Master, "Master".into())]);
        let Ok(Some(Rendered::Stems(stems, settings))) = render(job(song, 8000, 1..3, stems))
        else {
            panic!("the stems are rendered");
        };
        assert_eq!(settings.tempo_bpm, Some(120.0));
        assert_eq!(settings.steps, Some(28.0));
        let [(name, data)] = &stems[..] else {
            panic!("one stem");
        };
        assert_eq!(name, "Master");
        assert_eq!(data.depth(), Depth::Float);
        assert_eq!(data.frames(), 28 * 1000);
    }

    #[test]
    fn a_range_ends_before_the_next_bar_sounds() {
        let sound = master(song(1), 0..2);
        assert!(sound.iter().any(|&x| x != 0.0), "the probe sounds in bar 1");
        // The note's bar starts as the range ends: neither its bar nor the end jump's 396 sound.
        assert!(master(song(1), 0..1).iter().all(|&x| x == 0.0));
        assert!(master(song(396), 396..397).iter().any(|&x| x != 0.0));
        assert!(master(song(396), 399..400).iter().all(|&x| x == 0.0));
    }

    #[test]
    fn a_cancelled_export_leaves_no_file_and_keeps_the_old_one() {
        let dir = TempDir::new();
        let formats = [
            AudioFormat::Wav(16),
            AudioFormat::Aiff(24),
            AudioFormat::Mp3 {
                encoder: dir.0.join("no encoder"),
            },
        ];
        for format in formats {
            let path = dir.0.join(format!("song.{}", format.extension()));
            fs::write(&path, "old").unwrap();
            let job = job(song(1), 8000, 0..2, Export::File { path, format });
            job.progress.cancel.store(true, Relaxed);
            assert!(matches!(render(job), Ok(None)));
        }
        for name in dir.entries() {
            assert_eq!(fs::read(dir.0.join(name)).unwrap(), b"old");
        }
        assert_eq!(dir.entries().len(), 3);
    }

    #[test]
    #[ignore = "needs lame or ffmpeg"]
    fn mp3_export_decodes_back_to_the_range() {
        let dir = TempDir::new();
        let path = dir.0.join("song.mp3");
        fs::write(&path, "old").unwrap();
        let encoder = cleo_formats::find_mp3_encoder(None).unwrap();
        let export = Export::File {
            path: path.clone(),
            format: AudioFormat::Mp3 { encoder },
        };
        assert!(matches!(
            render(job(song(1), 44100, 0..2, export)),
            Ok(Some(Rendered::File(_)))
        ));
        let read = read_sample(&path).unwrap();
        assert!(
            read.data.frames().abs_diff(176_400) <= 1152,
            "{}",
            read.data.frames()
        );
        assert_eq!(dir.entries(), ["song.mp3"]);
    }
}
