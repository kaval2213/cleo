//! The song's samples: the user's files and embedded audio, each file held once in memory.

use crate::{Error, Job, Song, write_file};
use cleo_engine::NodeId;
use cleo_formats::{
    Acid, Format, SampleFile, read_sample, read_sample_bytes, sniff, write_flac, write_wav,
};
use cleo_module::{Depth, SampleData, SampleSettings, Samples};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub name: String,
    /// The song's own; each `None` takes the file's.
    pub settings: Settings,
    /// What the file says: its `acid` chunk's.
    pub file_settings: Settings,
    pub location: Location,
    /// The format of the file or song entry the data comes from; `None` for audio made in Cleo
    /// and not saved since, or none at all.
    pub format: Option<Format>,
    pub data: Arc<SampleData>,
    /// An MP3's own bytes, which a song including the sample writes as they are.
    pub mp3: Option<Arc<[u8]>>,
    /// Set when the song's load found no audio for it: the data is then empty.
    pub broken: Option<Broken>,
}

/// A file read ahead of its import, by the sample worker's `Decode`: while it is held, an
/// import of the file takes its data without reading the file again.
pub struct ReadAhead(Loaded);

impl ReadAhead {
    pub fn new(path: &Path, file: SampleFile) -> Self {
        let loaded = Loaded::from(file);
        // Unshared, an import reads the file itself.
        if let Ok(canonical) = path.canonicalize()
            && let Ok(metadata) = metadata(&canonical)
        {
            share(&canonical, &metadata, &loaded);
        }
        Self(loaded)
    }

    /// Its steps in Memoria at the song tempo `tempo`, by the file's own settings.
    pub fn memoria_steps(&self, tempo: u16) -> u32 {
        memoria_steps(Settings::from(self.0.acid), &self.0.data, tempo)
    }
}

/// A sample's steps in Memoria: its beats × 4, else its sixteenths at the song tempo `tempo`;
/// at least one.
pub fn memoria_steps(settings: Settings, data: &SampleData, tempo: u16) -> u32 {
    let steps = settings.steps.map_or_else(
        || 4.0 * data.frames() as f64 * f64::from(tempo) / 60.0 / data.fs(),
        f64::from,
    );
    (steps as u32).max(1)
}

/// Why a sample plays nothing, and what it keeps so that a save writes its references back.
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    /// The error's message, naming the file.
    pub cause: String,
    /// The path from the song's folder as the song stored it.
    pub relative: Option<String>,
}

/// A row of the missing samples dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub id: u32,
    /// The sample's name in the song.
    pub name: String,
    /// The path the song stored; `None` for audio the song itself lacked.
    pub path: Option<PathBuf>,
    /// The stored path's last element split at `/` and `\` on any system, the name searched for.
    pub file_name: String,
}

/// How [`Song::import_sample`] came by the file's sample.
#[derive(Debug, PartialEq)]
pub enum Imported {
    /// The song had it.
    Reused,
    New,
    /// New, its data to come from the job.
    Decoding(Job),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveMode {
    /// The song holds the user's files by path.
    ByPath,
    /// Every sample travels in the song.
    Include,
    /// As `Include`, integer samples as FLAC.
    Compress,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub tempo_bpm: Option<f32>,
    /// Beats × 4.
    pub steps: Option<f32>,
    /// 0–11 from C.
    pub key: Option<u8>,
    /// −100 to +100.
    pub fine_tune_cents: Option<f32>,
    /// −36 to +12.
    pub gain_db: Option<f32>,
    pub stretch_off: Option<bool>,
    pub pitch_shift_off: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    /// The data travels in the song.
    Embedded,
    /// The user's file, by its canonical path.
    File(PathBuf),
}

impl Song {
    /// The id of the sample of the file: the song's own when it has one, else a new sample
    /// named after the file. A new MP3 not yet in memory comes with no data and the job that
    /// decodes it, whose result goes to [`set_sample_data`](Self::set_sample_data).
    pub fn import_sample(&mut self, path: &Path) -> Result<(u32, Imported), cleo_formats::Error> {
        let io_error = |source| cleo_formats::Error::Io {
            path: path.to_owned(),
            source,
        };
        let path = path.canonicalize().map_err(io_error)?;
        let location = Location::File(path.clone());
        if let Some((&id, _)) =
            (self.samples.iter()).find(|(_, sample)| sample.location == location)
        {
            return Ok((id, Imported::Reused));
        }
        let stem = path.file_stem().unwrap_or(path.as_os_str());
        let name = stem.to_string_lossy().into_owned();
        let metadata = metadata(&path)?;
        let (loaded, imported) = match shared(&path, &metadata) {
            Some(loaded) => (loaded, Imported::New),
            None if is_mp3(&path)? => {
                // Its bytes at once, so a save while it decodes still includes it.
                let bytes = std::fs::read(&path).map_err(io_error)?;
                let loaded = Loaded {
                    data: silence(),
                    mp3: Some(bytes.into()),
                    acid: Acid::default(),
                    format: Some(Format::Mp3),
                };
                (loaded, Imported::Decoding(Job::Decode(path.clone())))
            }
            None => (load(&path)?, Imported::New),
        };
        let sample = Sample {
            name,
            settings: Settings::default(),
            file_settings: Settings::from(loaded.acid),
            location,
            format: loaded.format,
            data: loaded.data,
            mp3: loaded.mp3,
            broken: None,
        };
        Ok((self.add_sample(sample), imported))
    }

    /// Puts a decoded file's data into the sample, or makes it broken by the error; returns
    /// each user's edit that plays the data. A sample deleted meanwhile is left alone.
    pub fn set_sample_data(
        &mut self,
        id: u32,
        file: Result<SampleFile, cleo_formats::Error>,
    ) -> Vec<(NodeId, Box<dyn Any + Send>)> {
        let Some(sample) = self.samples.get_mut(&id) else {
            return Vec::new();
        };
        let file = match file {
            Ok(file) => file,
            Err(error) => {
                sample.data = silence();
                sample.mp3 = None;
                sample.format = None;
                sample.broken = Some(Broken {
                    cause: error.to_string(),
                    relative: None,
                });
                return Vec::new();
            }
        };
        let loaded = Loaded::from(file);
        if let Location::File(path) = &sample.location
            && let Ok(metadata) = metadata(path)
        {
            share(path, &metadata, &loaded);
        }
        sample.file_settings = Settings::from(loaded.acid);
        sample.format = loaded.format;
        sample.data = Arc::clone(&loaded.data);
        sample.mp3 = loaded.mp3;
        sample.broken = None;
        let mut edits: Vec<_> = (self.tracks.iter())
            .filter_map(|track| {
                let edit = track.module.sample_loaded(id, Arc::clone(&loaded.data))?;
                Some((track.uid, edit))
            })
            .collect();
        edits.extend(self.settings_edits(id));
        edits
    }

    /// Each user's edit that plays the sample with its settings as they now stand.
    pub(crate) fn settings_edits(&self, id: u32) -> Vec<(NodeId, Box<dyn Any + Send>)> {
        let settings = self.settings_of(&[id])[0];
        (self.tracks.iter())
            .filter_map(|track| Some((track.uid, track.module.sample_settings(id, settings)?)))
            .collect()
    }

    /// The file found for a missing sample becomes its data, as
    /// [`set_sample_data`](Self::set_sample_data) puts it; a user's file sample is then of that
    /// file, an embedded one stays embedded.
    pub fn locate_sample(
        &mut self,
        id: u32,
        path: &Path,
        file: SampleFile,
    ) -> Vec<(NodeId, Box<dyn Any + Send>)> {
        if let Some(Sample {
            location: Location::File(stored),
            ..
        }) = self.samples.get_mut(&id)
        {
            // Gone since it was read: kept as found.
            *stored = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        }
        self.set_sample_data(id, Ok(file))
    }

    /// The job that detects the sample's tempo, for a WAV with none in the song or the file.
    pub fn tempo_job(&self, id: u32) -> Option<Job> {
        let sample = self.samples.get(&id)?;
        let wav = sample.format == Some(Format::Wav);
        let untimed =
            sample.settings.tempo_bpm.is_none() && sample.file_settings.tempo_bpm.is_none();
        (wav && untimed && sample.broken.is_none()).then(|| Job::Tempo(Arc::clone(&sample.data)))
    }

    /// The tempo detected in the sample becomes the file's, with the steps it takes, unless a
    /// tempo was set since the job was made; returns each user's edit that plays the settings.
    pub fn set_detected_tempo(&mut self, id: u32, bpm: f32) -> Vec<(NodeId, Box<dyn Any + Send>)> {
        let Some(sample) = self.samples.get_mut(&id) else {
            return Vec::new();
        };
        if sample.settings.tempo_bpm.is_some() || sample.file_settings.tempo_bpm.is_some() {
            return Vec::new();
        }
        let seconds = sample.data.frames() as f64 / sample.data.fs();
        sample.file_settings.tempo_bpm = Some(bpm);
        sample.file_settings.steps = Some((f64::from(bpm) / 60.0 * seconds * 4.0) as f32);
        self.settings_edits(id)
    }

    /// An embedded sample of recorded or rendered audio, named `name`, or `name_2`, `name_3`, …
    /// when a sample has that name.
    pub fn create_sample(&mut self, name: &str, data: SampleData) -> u32 {
        let taken = |name: &str| self.samples.values().any(|sample| sample.name == name);
        let name = std::iter::once(name.to_owned())
            .chain((2..=self.samples.len() + 1).map(|n| format!("{name}_{n}")))
            .find(|candidate| !taken(candidate))
            .expect("more candidates than samples");
        self.add_sample(Sample {
            name,
            settings: Settings::default(),
            file_settings: Settings::default(),
            location: Location::Embedded,
            format: None,
            data: Arc::new(data),
            mp3: None,
            broken: None,
        })
    }

    /// Writes the sample as a new file at `path`, its extension the content's (WAV, or an MP3's
    /// own bytes), `_2`, `_3`, … appended past any file of that name; the sample is then that
    /// file's. Returns the file written.
    pub fn export_sample(&mut self, id: u32, path: &Path) -> Result<PathBuf, Error> {
        let sample = &self.samples[&id];
        let encoding = sample.encoding(SaveMode::Include);
        let path = free_name(path, extension(encoding));
        write_file(&path, |file| sample.write_entry(SaveMode::Include, file))?;
        let canonical = path.canonicalize().map_err(|source| Error::Write {
            path: path.clone(),
            source,
        })?;
        let sample = self.samples.get_mut(&id).expect("written above");
        sample.location = Location::File(canonical.clone());
        sample.format = Some(encoding.format());
        Ok(canonical)
    }

    fn add_sample(&mut self, sample: Sample) -> u32 {
        let id = self.samples.last_key_value().map_or(0, |(&id, _)| id + 1);
        self.samples.insert(id, sample);
        id
    }

    /// The tracks whose modules play the sample.
    pub fn sample_users(&self, id: u32) -> Vec<NodeId> {
        (self.tracks.iter())
            .filter(|track| track.module.sample_ids().contains(&id))
            .map(|track| track.uid)
            .collect()
    }

    /// Removes the sample; returns each user's edit that stops its module playing it.
    pub fn delete_sample(&mut self, id: u32) -> Vec<(NodeId, Box<dyn Any + Send>)> {
        self.samples.remove(&id);
        (self.tracks.iter_mut())
            .filter_map(|track| Some((track.uid, track.module.drop_sample(id)?)))
            .collect()
    }

    /// The data of each sample the module plays, in its order; an id the song lacks plays
    /// nothing.
    pub(crate) fn samples_of(&self, ids: &[u32]) -> Vec<Arc<SampleData>> {
        ids.iter()
            .map(|id| match self.samples.get(id) {
                Some(sample) => Arc::clone(&sample.data),
                None => silence(),
            })
            .collect()
    }

    /// The settings each sample the module plays has, in its order; an id the song lacks has
    /// none.
    pub(crate) fn settings_of(&self, ids: &[u32]) -> Vec<SampleSettings> {
        (ids.iter())
            .map(|id| {
                (self.samples.get(id)).map_or_else(SampleSettings::default, |sample| {
                    let settings = sample.settings.over(sample.file_settings);
                    SampleSettings {
                        fine_tune_cents: settings.fine_tune_cents.unwrap_or(0.0),
                        gain_db: settings.gain_db.unwrap_or(0.0),
                        key: settings
                            .key
                            .filter(|_| settings.pitch_shift_off != Some(true)),
                        tempo_bpm: settings.tempo_bpm,
                    }
                })
            })
            .collect()
    }

    /// Every broken sample, one row each: what locating or listening to any one of them shows.
    pub fn missing_samples(&self) -> Vec<Missing> {
        (self.samples.iter())
            .filter(|(_, sample)| sample.broken.is_some())
            .map(|(&id, sample)| {
                let path = match &sample.location {
                    Location::File(path) => Some(path.clone()),
                    Location::Embedded => None,
                };
                let file_name = match &path {
                    Some(path) => file_name(&path.to_string_lossy()).to_owned(),
                    None => sample.name.clone(),
                };
                Missing {
                    id,
                    name: sample.name.clone(),
                    path,
                    file_name,
                }
            })
            .collect()
    }
}

/// The last element of a stored path, split at `/` and `\` whatever the system, so a song made
/// on Windows finds its files by name on Linux.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn silence() -> Arc<SampleData> {
    Arc::new(SampleData::new(
        44100.0,
        Depth::Float,
        Samples::F32([].into()),
    ))
}

impl From<Acid> for Settings {
    fn from(acid: Acid) -> Self {
        Self {
            tempo_bpm: acid.tempo_bpm,
            steps: acid.beats.map(|beats| beats as f32 * 4.0),
            key: acid.key,
            ..Self::default()
        }
    }
}

impl Settings {
    /// The song's values, each unset one the file's.
    #[must_use]
    pub fn over(self, file: Self) -> Self {
        Self {
            tempo_bpm: self.tempo_bpm.or(file.tempo_bpm),
            steps: self.steps.or(file.steps),
            key: self.key.or(file.key),
            fine_tune_cents: self.fine_tune_cents.or(file.fine_tune_cents),
            gain_db: self.gain_db.or(file.gain_db),
            stretch_off: self.stretch_off.or(file.stretch_off),
            pitch_shift_off: self.pitch_shift_off.or(file.pitch_shift_off),
        }
    }

    /// The edge rule on values the user sets: as [`clamped`](Self::clamped), a tempo 1–999 BPM
    /// and a length of at least one sixteenth.
    pub(crate) fn limited(self) -> Self {
        Self {
            tempo_bpm: self.tempo_bpm.map(|bpm| bpm.clamp(1.0, 999.0)),
            steps: self.steps.map(|steps| steps.max(1.0)),
            ..self
        }
        .clamped()
    }

    /// The edge rule on values read from a file: clamped to their ranges, a NaN or a tempo or
    /// length of 0 and below none.
    pub(crate) fn clamped(self) -> Self {
        let positive = |value: Option<f32>| value.filter(|value| *value > 0.0);
        let within = |value: Option<f32>, low: f32, high: f32| {
            value
                .filter(|value| !value.is_nan())
                .map(|value| value.clamp(low, high))
        };
        Self {
            tempo_bpm: positive(self.tempo_bpm),
            steps: positive(self.steps),
            key: self.key.map(|key| key.min(11)),
            fine_tune_cents: within(self.fine_tune_cents, -100.0, 100.0),
            gain_db: within(self.gain_db, -36.0, 12.0),
            ..self
        }
    }
}

/// Where a sample's audio is in a song file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stored {
    /// An entry of the song's archive, by its name.
    Entry(String),
    /// The user's file: its path as the saving system writes it, and from the song's folder with
    /// `/`.
    File {
        path: String,
        relative: Option<String>,
    },
    /// A broken embedded sample: the song has no audio for it.
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Encoding {
    Wav,
    Flac,
    Mp3,
}

/// Where each sample's audio goes when the song is saved in `mode` into the folder `dir`
/// (canonical; `None` when unknown, then no path from it).
pub(crate) fn stored(song: &Song, mode: SaveMode, dir: Option<&Path>) -> BTreeMap<u32, Stored> {
    (song.samples.iter())
        .map(|(&id, sample)| {
            let stored = match (&sample.location, &sample.broken) {
                (Location::Embedded, Some(_)) => Stored::Nothing,
                (Location::File(path), Some(broken)) => Stored::File {
                    path: path.to_string_lossy().into_owned(),
                    relative: broken.relative.clone(),
                },
                (Location::File(path), None) if mode == SaveMode::ByPath => Stored::File {
                    path: path.to_string_lossy().into_owned(),
                    relative: dir.and_then(|dir| relative(dir, path)),
                },
                _ => Stored::Entry(entry_name(id, sample.encoding(mode))),
            };
            (id, stored)
        })
        .collect()
}

fn entry_name(id: u32, encoding: Encoding) -> String {
    format!("samples/{id}.{}", extension(encoding))
}

impl Encoding {
    fn format(self) -> Format {
        match self {
            Encoding::Wav => Format::Wav,
            Encoding::Flac => Format::Flac,
            Encoding::Mp3 => Format::Mp3,
        }
    }
}

fn extension(encoding: Encoding) -> &'static str {
    match encoding {
        Encoding::Wav => "wav",
        Encoding::Flac => "flac",
        Encoding::Mp3 => "mp3",
    }
}

/// The extensions an exported name must not meet, besides the bare name.
const AUDIO_EXTENSIONS: [&str; 4] = ["wav", "aif", "aiff", "mp3"];

/// `path` without its audio extension, `_2`, `_3`, … appended while that name exists bare or
/// with any audio extension, then `.extension`.
fn free_name(path: &Path, extension: &str) -> PathBuf {
    let audio = (path.extension().and_then(OsStr::to_str)).is_some_and(|found| {
        (AUDIO_EXTENSIONS.iter()).any(|known| known.eq_ignore_ascii_case(found))
    });
    let base = if audio {
        path.with_extension("")
    } else {
        path.to_owned()
    };
    let with = |base: &OsStr, suffix: &str| {
        let mut name = OsString::from(base);
        name.push(suffix);
        PathBuf::from(name)
    };
    let taken = |base: &Path| {
        base.exists()
            || (AUDIO_EXTENSIONS.iter())
                .any(|known| with(base.as_os_str(), &format!(".{known}")).exists())
    };
    let base = std::iter::once(base.clone())
        .chain((2..=u32::MAX).map(|n| with(base.as_os_str(), &format!("_{n}"))))
        .find(|candidate| !taken(candidate))
        .expect("fewer files than numbers");
    with(base.as_os_str(), &format!(".{extension}"))
}

/// By path's first part: every embedded sample that has audio exported into `<song> samples/`
/// beside the song at `song_path`, named after the sample.
pub(crate) fn export_embedded(song: &mut Song, song_path: &Path) -> Result<(), Error> {
    let ids: Vec<u32> = (song.samples.iter())
        .filter(|(_, sample)| (sample.location == Location::Embedded) && sample.broken.is_none())
        .map(|(&id, _)| id)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let mut folder = song_path.file_stem().unwrap_or_default().to_owned();
    folder.push(" samples");
    let folder = song_path.with_file_name(folder);
    std::fs::create_dir_all(&folder).map_err(|source| Error::Write {
        path: folder.clone(),
        source,
    })?;
    for id in ids {
        let name = file_name_of(&song.samples[&id].name);
        song.export_sample(id, &folder.join(name))?;
    }
    Ok(())
}

/// The sample's name with every character no system takes in a file name as `_`, and `_` after a
/// Windows device name (`AUX`, `com1.v2`), which Windows opens as the device whatever follows its
/// first dot. Trailing dots and spaces stay: the export's extension follows them.
fn file_name_of(name: &str) -> String {
    let mut file: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let base = file.split('.').next().unwrap_or_default();
    let device = base.trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| {
        let mut digit = device.strip_prefix(prefix).unwrap_or_default().chars();
        matches!((digit.next(), digit.next()), (Some(c), None) if "0123456789¹²³".contains(c))
    };
    let named = ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str());
    if named || numbered("COM") || numbered("LPT") {
        let end = base.len();
        file.insert(end, '_');
    }
    file
}

/// `path` from `dir`, both absolute, with `/` separators; `None` on another Windows drive.
// shortcut: on Linux and macOS a path to another volume goes through `..` up to `/`, so a song
// moved without that volume tries a path that most likely does not exist, then `path`; upgrade to
// a device check if such a path ever finds a wrong file.
fn relative(dir: &Path, path: &Path) -> Option<String> {
    let dir: Vec<Component> = dir.components().collect();
    let path: Vec<Component> = path.components().collect();
    if dir.first() != path.first() {
        return None;
    }
    let common = (dir.iter().zip(&path)).take_while(|(a, b)| a == b).count();
    let ups = std::iter::repeat_n("..".into(), dir.len() - common);
    let downs = path[common..]
        .iter()
        .map(|part| part.as_os_str().to_string_lossy());
    Some(ups.chain(downs).collect::<Vec<_>>().join("/"))
}

impl Sample {
    fn encoding(&self, mode: SaveMode) -> Encoding {
        let flac = matches!(self.data.depth(), Depth::Int(bits) if bits <= 24)
            && (self.data.fs() <= 96000.0);
        if self.mp3.is_some() {
            Encoding::Mp3
        } else if (mode == SaveMode::Compress) && flac {
            Encoding::Flac
        } else {
            Encoding::Wav
        }
    }

    /// The sample once its entry of a song saved in `mode` is written.
    pub(crate) fn embed(&mut self, mode: SaveMode) {
        self.format = Some(self.encoding(mode).format());
        self.location = Location::Embedded;
    }

    /// Writes the sample's entry of a song saved in `mode`.
    pub(crate) fn write_entry(&self, mode: SaveMode, out: &mut impl Write) -> io::Result<()> {
        match (self.encoding(mode), &self.mp3) {
            (Encoding::Mp3, Some(mp3)) => out.write_all(mp3),
            (Encoding::Flac, _) => write_flac(out, &self.data),
            _ => {
                // The zip's writer cannot seek back to the WAV header's sizes.
                let mut wav = Cursor::new(Vec::new());
                write_wav(&mut wav, &self.data)?;
                out.write_all(wav.get_ref())
            }
        }
    }

    /// The sample stored in the song at `song_path`, broken when its audio cannot be read; the
    /// file settings are the song's for audio in the song, the file's own for a user's file.
    pub(crate) fn open(
        song_path: &Path,
        name: String,
        settings: Settings,
        file_settings: Settings,
        stored: Stored,
        entry: &mut impl FnMut(&str) -> Result<Option<Vec<u8>>, Error>,
    ) -> Self {
        let (location, loaded, relative) = match stored {
            Stored::Entry(entry_name) => {
                let named = song_path.join(&entry_name);
                let loaded = match entry(&entry_name) {
                    Ok(Some(bytes)) => read_sample_bytes(&named, bytes)
                        .map(|file| Loaded {
                            acid: Acid::default(),
                            ..Loaded::from(file)
                        })
                        .map_err(|error| error.to_string()),
                    Ok(None) => Err(format!("{}: missing from the song", named.display())),
                    Err(error) => Err(error.to_string()),
                };
                (Location::Embedded, loaded, None)
            }
            Stored::File { path, relative } => {
                let dir = song_path.parent().unwrap_or(Path::new(""));
                match open_file(dir, &path, relative.as_deref()) {
                    Ok((canonical, loaded)) => (Location::File(canonical), Ok(loaded), None),
                    Err(error) => (
                        Location::File(path.into()),
                        Err(error.to_string()),
                        relative,
                    ),
                }
            }
            Stored::Nothing => (
                Location::Embedded,
                Err(format!("{}: no audio for {name}", song_path.display())),
                None,
            ),
        };
        let (data, mp3, format, file_settings, broken) = match loaded {
            Ok(loaded) => {
                let file_settings = match location {
                    Location::Embedded => file_settings,
                    // The user's file may have changed since the save.
                    Location::File(_) => Settings::from(loaded.acid),
                };
                (loaded.data, loaded.mp3, loaded.format, file_settings, None)
            }
            Err(cause) => (
                silence(),
                None,
                None,
                file_settings,
                Some(Broken { cause, relative }),
            ),
        };
        Self {
            name,
            settings,
            file_settings,
            location,
            format,
            data,
            mp3,
            broken,
        }
    }
}

/// The user's file by `relative` from `dir` (a song moved with its samples), else by `path`;
/// the error is the first existing candidate's, or the stored path's when none exists.
fn open_file(
    dir: &Path,
    path: &str,
    relative: Option<&str>,
) -> Result<(PathBuf, Loaded), cleo_formats::Error> {
    let by_relative = relative.map(|relative| {
        (relative.split(['/', '\\'])).fold(dir.to_owned(), |path, part| path.join(part))
    });
    let mut missing = None;
    for candidate in by_relative.into_iter().chain([PathBuf::from(path)]) {
        match candidate.canonicalize() {
            Ok(canonical) => return Ok((canonical.clone(), load(&canonical)?)),
            Err(source) => {
                missing = Some(cleo_formats::Error::Io {
                    path: candidate,
                    source,
                });
            }
        }
    }
    Err(missing.expect("the stored path is a candidate"))
}

struct Loaded {
    data: Arc<SampleData>,
    mp3: Option<Arc<[u8]>>,
    acid: Acid,
    format: Option<Format>,
}

/// A file once loaded, while any song or module holds its data.
struct Held {
    len: u64,
    modified: SystemTime,
    data: Weak<SampleData>,
    mp3: Option<Weak<[u8]>>,
    acid: Acid,
    format: Option<Format>,
}

impl Held {
    fn upgrade(&self) -> Option<Loaded> {
        let mp3 = match &self.mp3 {
            Some(mp3) => Some(mp3.upgrade()?),
            None => None,
        };
        Some(Loaded {
            data: self.data.upgrade()?,
            mp3,
            acid: self.acid,
            format: self.format,
        })
    }
}

/// Every song and module playing one file shares its data; a file changed since (its length
/// or time) is read anew.
static FILES: Mutex<BTreeMap<PathBuf, Held>> = Mutex::new(BTreeMap::new());

fn metadata(path: &Path) -> Result<std::fs::Metadata, cleo_formats::Error> {
    std::fs::metadata(path).map_err(|source| cleo_formats::Error::Io {
        path: path.to_owned(),
        source,
    })
}

fn is_mp3(path: &Path) -> Result<bool, cleo_formats::Error> {
    let mut head = Vec::with_capacity(12);
    (std::fs::File::open(path).and_then(|file| file.take(12).read_to_end(&mut head))).map_err(
        |source| cleo_formats::Error::Io {
            path: path.to_owned(),
            source,
        },
    )?;
    Ok(sniff(&head) == Some(Format::Mp3))
}

fn load(canonical: &Path) -> Result<Loaded, cleo_formats::Error> {
    let metadata = metadata(canonical)?;
    if let Some(loaded) = shared(canonical, &metadata) {
        return Ok(loaded);
    }
    // Read unlocked: another song's long read must not wait for this one.
    let loaded = Loaded::from(read_sample(canonical)?);
    share(canonical, &metadata, &loaded);
    Ok(loaded)
}

fn files() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Held>> {
    FILES.lock().expect("no panic while holding the map")
}

/// The file's data while any song or module still holds it and the file is unchanged.
fn shared(canonical: &Path, metadata: &std::fs::Metadata) -> Option<Loaded> {
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    files()
        .get(canonical)
        .filter(|held| (held.len == metadata.len()) && (held.modified == modified))
        .and_then(Held::upgrade)
}

fn share(canonical: &Path, metadata: &std::fs::Metadata, loaded: &Loaded) {
    let mut files = files();
    files.retain(|_, held| held.data.strong_count() > 0);
    files.insert(
        canonical.to_owned(),
        Held {
            len: metadata.len(),
            modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            data: Arc::downgrade(&loaded.data),
            mp3: loaded.mp3.as_ref().map(Arc::downgrade),
            acid: loaded.acid,
            format: loaded.format,
        },
    );
}

impl From<SampleFile> for Loaded {
    fn from(file: SampleFile) -> Self {
        Self {
            data: Arc::new(file.data),
            mp3: file.mp3.map(Arc::from),
            acid: file.acid,
            format: Some(file.format),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::file::{song_from_ron, song_to_ron};
    use crate::writing::tests::TempDir;
    use cleo_modules::{ModuleState, ProbeState};
    use std::fs::File;
    use std::time::Duration;

    pub(crate) fn data(value: f32, frames: usize) -> SampleData {
        SampleData::new(
            44100.0,
            Depth::Int(16),
            Samples::I16 {
                channels: [vec![(value * 32768.0) as i16; frames].into()].into(),
                scale: 1.0 / 32768.0,
            },
        )
    }

    pub(crate) fn write_sample(path: &Path, value: f32, frames: usize) {
        cleo_formats::write_wav(File::create(path).unwrap(), &data(value, frames)).unwrap();
    }

    /// Imports the file, an MP3 decoded in the call as the worker would.
    pub(crate) fn import_now(song: &mut Song, path: &Path) -> u32 {
        let (id, imported) = song.import_sample(path).unwrap();
        if let Imported::Decoding(Job::Decode(path)) = imported {
            assert!(song.set_sample_data(id, read_sample(&path)).is_empty());
        }
        id
    }

    pub(crate) fn probe_of(song: &mut Song, sample: u32) -> NodeId {
        let mut state = ProbeState::default();
        state.sample = Some(sample);
        song.add(ModuleState::Probe(state), "Probe")
    }

    fn ramp(fs: f64, depth: Depth, full: f32) -> SampleData {
        // Whole steps of the depth, so every form writes them back exactly.
        let ramp = (0..100).map(|i| (i as f32 - 50.0) * 7.0 / full).collect();
        SampleData::new(fs, depth, Samples::F32([ramp].into()))
    }

    pub(crate) fn mp3_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cleo-formats/tests/data/mono-44100-128k.mp3")
    }

    fn entry_names(path: &Path) -> Vec<String> {
        let mut archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        (0..archive.len())
            .map(|index| {
                archive
                    .by_index(index)
                    .unwrap()
                    .name()
                    .unwrap()
                    .into_owned()
            })
            .filter(|name| name.starts_with("samples/"))
            .collect()
    }

    /// A 16-bit file, a 24-bit and a float recording, an MP3 and a 16-bit recording at
    /// 192000 Hz, saved in `mode`: the entries written, and the song as saved and as opened.
    fn saved(mode: SaveMode) -> (Vec<String>, Song, Song) {
        let dir = TempDir::new();
        let wav = dir.0.join("Loop.wav");
        write_sample(&wav, 0.25, 100);
        let mut song = Song::new(120);
        let (file, _) = song.import_sample(&wav).unwrap();
        song.samples.get_mut(&file).unwrap().file_settings.tempo_bpm = Some(128.0);
        song.create_sample("deep", ramp(48000.0, Depth::Int(24), 8_388_608.0));
        song.create_sample("float", ramp(96000.0, Depth::Float, 1000.0));
        import_now(&mut song, &mp3_path());
        let fast = Samples::I16 {
            channels: [vec![1000; 100].into()].into(),
            scale: 1.0 / 32768.0,
        };
        song.create_sample("fast", SampleData::new(192000.0, Depth::Int(16), fast));
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut song, mode).unwrap();
        let (opened, _) = crate::open_song(&path).unwrap();
        (entry_names(&path), song, opened)
    }

    #[test]
    fn modules_get_the_song_settings_over_the_file_and_no_key_without_pitch_shift() {
        let mut song = Song::new(120);
        let id = song.create_sample("Loop", data(0.5, 100));
        let sample = song.samples.get_mut(&id).unwrap();
        sample.file_settings = Settings {
            key: Some(4),
            gain_db: Some(-3.0),
            fine_tune_cents: Some(20.0),
            tempo_bpm: Some(94.0),
            ..Settings::default()
        };
        sample.settings.fine_tune_cents = Some(-10.0);
        let played = SampleSettings {
            fine_tune_cents: -10.0,
            gain_db: -3.0,
            key: Some(4),
            tempo_bpm: Some(94.0),
        };
        assert_eq!(
            song.settings_of(&[id, id + 1]),
            [played, SampleSettings::default()]
        );
        song.samples.get_mut(&id).unwrap().settings.pitch_shift_off = Some(true);
        let unkeyed = SampleSettings {
            key: None,
            ..played
        };
        assert_eq!(song.settings_of(&[id]), [unkeyed]);
    }

    #[test]
    fn include_then_load_gives_the_same_samples() {
        let (entries, song, opened) = saved(SaveMode::Include);
        assert_eq!(
            entries,
            [
                "samples/0.wav",
                "samples/1.wav",
                "samples/2.wav",
                "samples/3.mp3",
                "samples/4.wav"
            ],
        );
        assert!(
            (song.samples.values()).all(|sample| sample.location == Location::Embedded),
            "included samples are the song's own",
        );
        assert_eq!(opened.samples, song.samples);
        assert_eq!(opened.samples[&0].file_settings.tempo_bpm, Some(128.0));
        assert_eq!(
            opened.samples[&3].mp3.as_deref(),
            Some(&*std::fs::read(mp3_path()).unwrap()),
        );
    }

    #[test]
    fn compress_writes_integers_as_flac_and_the_rest_as_include() {
        let (entries, song, opened) = saved(SaveMode::Compress);
        assert_eq!(
            entries,
            [
                "samples/0.flac",
                "samples/1.flac",
                "samples/2.wav",
                "samples/3.mp3",
                "samples/4.wav"
            ],
        );
        assert_eq!(opened.samples, song.samples);
    }

    #[test]
    fn a_moved_song_finds_its_samples_by_the_path_from_its_folder() {
        let dir = TempDir::new();
        let before = dir.0.join("before");
        std::fs::create_dir_all(before.join("sounds")).unwrap();
        let wav = before.join("sounds/Loop.wav");
        write_sample(&wav, 0.25, 100);
        let mut song = Song::new(120);
        let (id, _) = song.import_sample(&wav).unwrap();
        let canonical = before.canonicalize().unwrap();
        let text = song_to_ron(&song, &stored(&song, SaveMode::ByPath, Some(&canonical)));
        assert!(
            text.contains(r#"relative: Some("sounds/Loop.wav")"#),
            "{text}"
        );
        // As saved on Windows.
        let stored_path = format!("{:?}", wav.canonicalize().unwrap().to_str().unwrap());
        let text = text.replacen(&stored_path, r#""C:\\Users\\ada\\Loop.wav""#, 1);
        assert!(text.contains(r"C:\\Users\\ada"), "{text}");
        let after = dir.0.join("after");
        std::fs::rename(&before, &after).unwrap();

        let (opened, _) = song_from_ron(&after.join("song.cleo"), &text, |_| Ok(None)).unwrap();
        let sample = &opened.samples[&id];
        assert_eq!(sample.broken, None);
        let moved = after.join("sounds/Loop.wav").canonicalize().unwrap();
        assert_eq!(sample.location, Location::File(moved));
        assert_eq!(sample.data, song.samples[&id].data);
    }

    #[test]
    fn the_path_from_the_folder_goes_up_where_needed() {
        let path = |text: &str| PathBuf::from(text);
        assert_eq!(
            relative(&path("/a/songs"), &path("/a/sounds/x.wav")).as_deref(),
            Some("../sounds/x.wav"),
        );
        assert_eq!(
            relative(&path("/a/songs"), &path("/a/songs/x.wav")).as_deref(),
            Some("x.wav"),
        );
    }

    /// Two samples of the user's files that are gone, of one file name, and one whose entry the
    /// song lacks.
    const BROKEN: &str = r#"(
        format: "cleo-song",
        samples: {
            0: (name: "Kick", path: Some("C:\\kit\\Hit.wav"), relative: Some("../kit/Hit.wav")),
            1: (name: "Snare", path: Some("/home/ada/Hit.wav")),
            2: (name: "Take", entry: Some("samples/2.wav")),
        },
    )"#;

    #[test]
    fn missing_samples_are_one_row_each() {
        let (song, _) =
            song_from_ron(Path::new("/nowhere/song.cleo"), BROKEN, |_| Ok(None)).unwrap();
        let row = |id, name: &str, path: Option<&str>, file_name: &str| Missing {
            id,
            name: name.to_owned(),
            path: path.map(PathBuf::from),
            file_name: file_name.to_owned(),
        };
        assert_eq!(
            song.missing_samples(),
            [
                row(0, "Kick", Some(r"C:\kit\Hit.wav"), "Hit.wav"),
                row(1, "Snare", Some("/home/ada/Hit.wav"), "Hit.wav"),
                row(2, "Take", None, "Take"),
            ],
        );
        assert!(
            (song.samples.values()).all(|sample| sample.data.frames() == 0),
            "a broken sample plays nothing",
        );
    }

    #[test]
    fn a_broken_sample_is_saved_with_its_references() {
        let (song, _) =
            song_from_ron(Path::new("/nowhere/song.cleo"), BROKEN, |_| Ok(None)).unwrap();
        let text = song_to_ron(
            &song,
            &stored(&song, SaveMode::Include, Some(Path::new("/elsewhere"))),
        );
        let (again, _) =
            song_from_ron(Path::new("/nowhere/song.cleo"), &text, |_| Ok(None)).unwrap();
        assert_eq!(again.missing_samples(), song.missing_samples());
        assert!(
            text.contains(r#"relative: Some("../kit/Hit.wav")"#),
            "{text}"
        );
        assert_eq!(again.samples[&2].broken.as_ref().unwrap().relative, None);
    }

    #[test]
    fn failed_decode_makes_the_sample_broken() {
        let dir = TempDir::new();
        let wav = dir.0.join("Loop.wav");
        write_sample(&wav, 0.25, 100);
        let mut song = Song::new(120);
        song.import_sample(&wav).unwrap();
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut song, SaveMode::ByPath).unwrap();
        std::fs::write(&wav, b"RIFF\x04\0\0\0WAVE").unwrap();

        let (opened, _) = crate::open_song(&path).unwrap();
        let missing = opened.missing_samples();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].file_name, "Loop.wav");
        let cause = &opened.samples[&0].broken.as_ref().unwrap().cause;
        assert!(
            cause.contains("Loop.wav") && cause.contains("damaged"),
            "{cause}"
        );
        assert_eq!(opened.samples[&0].data.frames(), 0);
    }

    #[test]
    fn locate_lists_every_broken_sample() {
        let dir = TempDir::new();
        let mut song = Song::new(120);
        for name in ["a", "b", "c"] {
            let wav = dir.0.join(format!("{name}.wav"));
            write_sample(&wav, 0.25, 10);
            song.import_sample(&wav).unwrap();
        }
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut song, SaveMode::ByPath).unwrap();
        for name in ["a", "c"] {
            std::fs::remove_file(dir.0.join(format!("{name}.wav"))).unwrap();
        }
        let (opened, _) = crate::open_song(&path).unwrap();
        let ids: Vec<u32> = opened.missing_samples().iter().map(|row| row.id).collect();
        assert_eq!(ids, [0, 2]);
        assert_eq!(opened.samples[&1].broken, None);
    }

    #[test]
    fn a_located_sample_keeps_its_location_type() {
        let dir = TempDir::new();
        let wav = dir.0.join("Hit.wav");
        write_sample(&wav, 0.25, 10);
        let (mut song, _) =
            song_from_ron(Path::new("/nowhere/song.cleo"), BROKEN, |_| Ok(None)).unwrap();
        for id in [0, 2] {
            song.locate_sample(id, &wav, read_sample(&wav).unwrap());
        }
        assert_eq!(
            song.samples[&0].location,
            Location::File(wav.canonicalize().unwrap())
        );
        assert_eq!(song.samples[&2].location, Location::Embedded);
        let ids: Vec<u32> = song.missing_samples().iter().map(|row| row.id).collect();
        assert_eq!(ids, [1]);
    }

    fn detect(song: &Song, id: u32) -> f32 {
        let Some(Job::Tempo(data)) = song.tempo_job(id) else {
            panic!("a tempo job for {id}");
        };
        crate::tempo::estimate_tempo(&data).expect("a tempo")
    }

    #[test]
    fn a_tempo_set_between_the_jobs_submit_and_its_result_is_kept() {
        let dir = TempDir::new();
        let mut song = Song::new(120);
        let [by_song, by_file, detected] = ["by song", "by file", "detected"].map(|name| {
            let wav = dir.0.join(format!("{name}.wav"));
            write_sample(&wav, 0.5, 88200);
            song.import_sample(&wav).unwrap().0
        });
        let bpms = [by_song, by_file, detected].map(|id| detect(&song, id));
        song.samples.get_mut(&by_song).unwrap().settings.tempo_bpm = Some(90.0);
        song.samples
            .get_mut(&by_file)
            .unwrap()
            .file_settings
            .tempo_bpm = Some(95.0);
        for (id, bpm) in [by_song, by_file, detected].into_iter().zip(bpms) {
            song.set_detected_tempo(id, bpm);
        }
        assert_eq!(song.samples[&by_song].settings.tempo_bpm, Some(90.0));
        assert_eq!(song.samples[&by_song].file_settings, Settings::default());
        assert_eq!(song.samples[&by_file].file_settings.tempo_bpm, Some(95.0));
        assert_eq!(song.samples[&by_file].file_settings.steps, None);
        let settings = song.samples[&detected].file_settings;
        assert_eq!(settings.tempo_bpm, Some(bpms[2]));
        // 2 s of it.
        assert_eq!(settings.steps, Some(bpms[2] / 60.0 * 2.0 * 4.0));
    }

    #[test]
    fn only_a_wav_without_a_tempo_is_detected_and_an_included_one_once() {
        let dir = TempDir::new();
        let wav = dir.0.join("Loop.wav");
        write_sample(&wav, 0.5, 88200);
        let mut song = Song::new(120);
        let (loop_id, _) = song.import_sample(&wav).unwrap();
        let mp3 = import_now(&mut song, &mp3_path());
        let take = song.create_sample("Take", data(0.5, 88200));
        assert!(song.tempo_job(mp3).is_none(), "an MP3");
        assert!(song.tempo_job(take).is_none(), "audio made in Cleo");

        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut song, SaveMode::Include).unwrap();
        let (mut opened, _) = crate::open_song(&path).unwrap();
        assert!(opened.tempo_job(mp3).is_none());
        let bpm = detect(&opened, loop_id);
        detect(&opened, take);
        opened.set_detected_tempo(loop_id, bpm);
        crate::save_song(&path, &mut opened, SaveMode::Include).unwrap();
        let (again, _) = crate::open_song(&path).unwrap();
        assert!(
            again.tempo_job(loop_id).is_none(),
            "its tempo saved with the song"
        );
        assert_eq!(again.samples[&loop_id].file_settings.tempo_bpm, Some(bpm));
    }

    #[test]
    fn export_never_deletes_the_users_file() {
        let dir = TempDir::new();
        let (first, second) = (dir.0.join("first.wav"), dir.0.join("second.wav"));
        write_sample(&first, 0.25, 100);
        write_sample(&second, 0.5, 100);
        let mut song = Song::new(120);
        let (first_id, _) = song.import_sample(&first).unwrap();
        let (second_id, _) = song.import_sample(&second).unwrap();
        let path = dir.0.join("song.cleo");
        crate::save_song(&path, &mut song, SaveMode::Include).unwrap();
        let written = std::fs::read(&second).unwrap();

        let exported = song.export_sample(second_id, &second).unwrap();
        assert_eq!(exported, dir.0.join("second_2.wav").canonicalize().unwrap());
        crate::save_song(&path, &mut song, SaveMode::ByPath).unwrap();
        assert_eq!(std::fs::read(&second).unwrap(), written);
        assert!(first.exists());
        let first_export = dir.0.join("song samples/first.wav").canonicalize().unwrap();
        assert_eq!(
            song.samples[&first_id].location,
            Location::File(first_export)
        );
    }

    #[test]
    fn a_song_saved_by_path_holds_no_audio_and_loads_its_samples_from_beside_it() {
        let dir = TempDir::new();
        let mut song = Song::new(120);
        song.create_sample("Take", data(0.25, 100));
        song.create_sample("Bass: A/B", ramp(48000.0, Depth::Int(24), 8_388_608.0));
        import_now(&mut song, &mp3_path());
        let path = dir.0.join("My song.cleo");
        crate::save_song(&path, &mut song, SaveMode::Include).unwrap();
        crate::save_song(&path, &mut song, SaveMode::ByPath).unwrap();
        assert_eq!(entry_names(&path), [""; 0]);
        let folder = dir.0.join("My song samples");
        let mut files: Vec<String> = (std::fs::read_dir(&folder).unwrap())
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        assert_eq!(files, ["Bass_ A_B.wav", "Take.wav", "mono-44100-128k.mp3"]);

        let (opened, _) = crate::open_song(&path).unwrap();
        assert_eq!(opened.missing_samples(), []);
        assert_eq!(opened.samples, song.samples);
        assert!(
            (opened.samples.values()).all(|sample| matches!(
                &sample.location,
                Location::File(file) if file.starts_with(folder.canonicalize().unwrap()),
            )),
            "every sample from the song's folder",
        );
    }

    fn by_path_fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/by-path/Song.cleo")
    }

    fn by_path_fixture_song() -> Song {
        let mut song = Song::new(120);
        song.create_sample("Take", data(0.25, 100));
        song.create_sample("Bass", ramp(48000.0, Depth::Int(24), 8_388_608.0));
        import_now(&mut song, &mp3_path());
        song
    }

    fn names_and_data(song: &Song) -> Vec<(&str, &SampleData)> {
        (song.samples.values())
            .map(|sample| (sample.name.as_str(), &*sample.data))
            .collect()
    }

    /// The fixture was saved on Linux and is checked out on every system, so this is the song
    /// copied with its samples folder to another one, where the stored absolute paths are gone.
    #[test]
    fn a_song_saved_by_path_on_linux_loads_with_its_samples_folder() {
        let (opened, _) = crate::open_song(&by_path_fixture()).unwrap();
        assert_eq!(opened.missing_samples(), []);
        assert_eq!(
            names_and_data(&opened),
            names_and_data(&by_path_fixture_song())
        );
    }

    #[test]
    #[ignore = "writes the committed fixture"]
    fn write_by_path_fixture() {
        let dir = TempDir::new();
        let path = dir.0.join("Song.cleo");
        let mut song = by_path_fixture_song();
        crate::save_song(&path, &mut song, SaveMode::Include).unwrap();
        crate::save_song(&path, &mut song, SaveMode::ByPath).unwrap();
        let target = by_path_fixture().parent().unwrap().to_path_buf();
        std::fs::create_dir_all(target.join("Song samples")).unwrap();
        std::fs::copy(&path, by_path_fixture()).unwrap();
        for entry in std::fs::read_dir(dir.0.join("Song samples")).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(
                entry.path(),
                target.join("Song samples").join(entry.file_name()),
            )
            .unwrap();
        }
    }

    #[test]
    fn an_export_is_named_past_every_audio_file_of_its_name() {
        let dir = TempDir::new();
        std::fs::write(dir.0.join("Take"), b"").unwrap();
        std::fs::write(dir.0.join("Take_2.aif"), b"").unwrap();
        std::fs::write(dir.0.join("Take_3.txt"), b"").unwrap();
        assert_eq!(
            free_name(&dir.0.join("Take.Wav"), "mp3"),
            dir.0.join("Take_3.mp3")
        );
        assert_eq!(
            free_name(&dir.0.join("Kick.v2"), "wav"),
            dir.0.join("Kick.v2.wav")
        );
    }

    #[test]
    fn a_windows_device_name_gets_an_underscore() {
        for (name, file) in [
            ("Aux", "Aux_"),
            ("con.v2", "con_.v2"),
            ("NUL .x", "NUL _.x"),
            ("COM1", "COM1_"),
            ("lpt¹", "lpt¹_"),
            ("COM10", "COM10"),
            ("Console", "Console"),
            ("Kick.", "Kick."),
            ("A/B:c", "A_B_c"),
        ] {
            assert_eq!(file_name_of(name), file, "{name}");
        }
    }

    #[test]
    fn one_file_is_one_sample_and_one_copy_while_in_use() {
        let dir = TempDir::new();
        let path = dir.0.join("Loop.wav");
        write_sample(&path, 0.25, 100);
        let mut first = Song::new(120);
        let (id, imported) = first.import_sample(&path).unwrap();
        assert_eq!(imported, Imported::New);
        let same_file = dir.0.join(".").join("Loop.wav");
        assert_eq!(
            first.import_sample(&same_file).unwrap(),
            (id, Imported::Reused)
        );
        assert_eq!(first.samples.len(), 1);
        let sample = &first.samples[&id];
        assert_eq!(sample.name, "Loop");
        assert_eq!(
            sample.location,
            Location::File(path.canonicalize().unwrap())
        );

        let mut second = Song::new(120);
        let (other, _) = second.import_sample(&path).unwrap();
        let data = Arc::clone(&first.samples[&id].data);
        assert!(Arc::ptr_eq(&data, &second.samples[&other].data));
        let weak = Arc::downgrade(&data);
        drop((data, first, second));
        assert_eq!(weak.strong_count(), 0);
    }

    #[test]
    fn a_changed_file_is_read_anew() {
        let dir = TempDir::new();
        let path = dir.0.join("take.wav");
        write_sample(&path, 0.25, 100);
        let mut song = Song::new(120);
        let (id, _) = song.import_sample(&path).unwrap();
        write_sample(&path, 0.5, 200);
        let mut other = Song::new(120);
        let (changed, _) = other.import_sample(&path).unwrap();
        assert_eq!(other.samples[&changed].data.frames(), 200);
        assert_eq!(song.samples[&id].data.frames(), 100);

        // Same length, a later time.
        write_sample(&path, 0.75, 200);
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(10))
            .unwrap();
        let mut third = Song::new(120);
        let (again, _) = third.import_sample(&path).unwrap();
        assert!(!Arc::ptr_eq(
            &other.samples[&changed].data,
            &third.samples[&again].data,
        ));
    }

    #[test]
    fn an_unreadable_file_is_refused_naming_it() {
        let dir = TempDir::new();
        let path = dir.0.join("text.wav");
        std::fs::write(&path, b"not audio").unwrap();
        let mut song = Song::new(120);
        let error = song.import_sample(&path).unwrap_err();
        assert!(error.to_string().contains("text.wav"), "{error}");
        assert!(song.samples.is_empty());
    }

    #[test]
    fn created_samples_get_the_next_free_name() {
        let mut song = Song::new(120);
        let names: Vec<String> = (0..3)
            .map(|_| {
                let id = song.create_sample("Take", data(0.5, 10));
                song.samples[&id].name.clone()
            })
            .collect();
        assert_eq!(names, ["Take", "Take_2", "Take_3"]);
        assert!(
            song.samples
                .values()
                .all(|s| s.location == Location::Embedded)
        );
    }

    #[test]
    fn deleting_a_sample_drops_it_from_its_users() {
        let mut song = Song::new(120);
        let id = song.create_sample("Take", data(0.5, 10));
        let kept = song.create_sample("Other", data(0.5, 10));
        let user = probe_of(&mut song, id);
        let other = probe_of(&mut song, kept);
        assert_eq!(song.sample_users(id), [user]);
        let edits = song.delete_sample(id);
        assert_eq!(
            edits.iter().map(|(uid, _)| *uid).collect::<Vec<_>>(),
            [user]
        );
        assert!(!song.samples.contains_key(&id));
        assert_eq!(song.track(user).module.sample_ids(), [0_u32; 0]);
        assert_eq!(song.track(other).module.sample_ids(), [kept]);
    }
}
