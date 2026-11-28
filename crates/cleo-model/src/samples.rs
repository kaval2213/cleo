//! The song's samples: the user's files and embedded audio, each file held once in memory.

use crate::Song;
use cleo_engine::NodeId;
use cleo_formats::{Acid, read_sample};
use cleo_module::{Depth, SampleData, Samples};
use std::any::Any;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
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
    pub data: Arc<SampleData>,
    /// An MP3's own bytes, which a song including the sample writes as they are.
    pub mp3: Option<Arc<[u8]>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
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
    /// named after the file, `true` then.
    pub fn import_sample(&mut self, path: &Path) -> Result<(u32, bool), cleo_formats::Error> {
        let io_error = |source| cleo_formats::Error::Io {
            path: path.to_owned(),
            source,
        };
        let path = path.canonicalize().map_err(io_error)?;
        let location = Location::File(path.clone());
        if let Some((&id, _)) =
            (self.samples.iter()).find(|(_, sample)| sample.location == location)
        {
            return Ok((id, false));
        }
        let file = load(&path)?;
        let stem = path.file_stem().unwrap_or(path.as_os_str());
        let sample = Sample {
            name: stem.to_string_lossy().into_owned(),
            settings: Settings::default(),
            file_settings: Settings {
                tempo_bpm: file.acid.tempo_bpm,
                steps: file.acid.beats.map(|beats| beats as f32 * 4.0),
                key: file.acid.key,
                ..Settings::default()
            },
            location,
            data: file.data,
            mp3: file.mp3,
        };
        Ok((self.add_sample(sample), true))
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
            data: Arc::new(data),
            mp3: None,
        })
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
                None => Arc::new(SampleData::new(
                    44100.0,
                    Depth::Float,
                    Samples::F32([].into()),
                )),
            })
            .collect()
    }
}

struct Loaded {
    data: Arc<SampleData>,
    mp3: Option<Arc<[u8]>>,
    acid: Acid,
}

/// A file once loaded, while any song or module holds its data.
struct Held {
    len: u64,
    modified: SystemTime,
    data: Weak<SampleData>,
    mp3: Option<Weak<[u8]>>,
    acid: Acid,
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
        })
    }
}

/// Every song and module playing one file shares its data; a file changed since (its length
/// or time) is read anew.
static FILES: Mutex<BTreeMap<PathBuf, Held>> = Mutex::new(BTreeMap::new());

fn load(canonical: &Path) -> Result<Loaded, cleo_formats::Error> {
    let metadata = std::fs::metadata(canonical).map_err(|source| cleo_formats::Error::Io {
        path: canonical.to_owned(),
        source,
    })?;
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let files = || FILES.lock().expect("no panic while holding the map");
    let held = files()
        .get(canonical)
        .filter(|held| (held.len == metadata.len()) && (held.modified == modified))
        .and_then(Held::upgrade);
    if let Some(loaded) = held {
        return Ok(loaded);
    }
    // Read unlocked: another song's long read must not wait for this one.
    let file = read_sample(canonical)?;
    let loaded = Loaded {
        data: Arc::new(file.data),
        mp3: file.mp3.map(Arc::from),
        acid: file.acid,
    };
    let mut files = files();
    files.retain(|_, held| held.data.strong_count() > 0);
    files.insert(
        canonical.to_owned(),
        Held {
            len: metadata.len(),
            modified,
            data: Arc::downgrade(&loaded.data),
            mp3: loaded.mp3.as_ref().map(Arc::downgrade),
            acid: loaded.acid,
        },
    );
    Ok(loaded)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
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

    pub(crate) fn probe_of(song: &mut Song, sample: u32) -> NodeId {
        let mut state = ProbeState::default();
        state.sample = Some(sample);
        song.add(ModuleState::Probe(state), "Probe")
    }

    #[test]
    fn one_file_is_one_sample_and_one_copy_while_in_use() {
        let dir = TempDir::new();
        let path = dir.0.join("Loop.wav");
        write_sample(&path, 0.25, 100);
        let mut first = Song::new(120);
        let (id, new) = first.import_sample(&path).unwrap();
        assert!(new);
        let same_file = dir.0.join(".").join("Loop.wav");
        assert_eq!(first.import_sample(&same_file).unwrap(), (id, false));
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
