//! The song worker: opening and saving songs off the UI thread, in the order asked.

use crate::export::{ExportJob, Rendered, render};
use crate::midi_import::import_midi;
use crate::musicxml::{self, MusicXmlJob};
use crate::romantext::{self, RomanTextImport};
use crate::{Error, Location, MidiImport, SaveMode, Song, open_song, save_song};
use cleo_formats::Format;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

#[derive(Debug)]
pub enum SongJob {
    Open(PathBuf),
    /// [`Model::save_job`](crate::Model::save_job)'s.
    Save(SaveJob),
    /// Adds to the song in memory when it comes back.
    ImportMidi(PathBuf),
    /// [`Files::export`](crate::Files::export)'s.
    Export(ExportJob),
    /// [`Files::export_musicxml`](crate::Files::export_musicxml)'s.
    ExportMusicXml(MusicXmlJob),
    /// Sets Beatrice and the bar lengths when it comes back.
    ImportRomanText(PathBuf),
    /// [`Files::export_romantext`](crate::Files::export_romantext)'s text.
    ExportRomanText {
        path: PathBuf,
        text: String,
    },
    /// Comes back in its turn, for the UI to start the new song after the jobs before it.
    New,
    /// Comes back in its turn, for the shell to quit after the jobs before it.
    Quit,
}

#[derive(Debug)]
pub struct SaveJob {
    pub(crate) path: PathBuf,
    pub(crate) song: Box<Song>,
    pub(crate) mode: SaveMode,
    pub(crate) point: SavePoint,
}

/// The model's modified state when its song was taken for a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SavePoint {
    pub(crate) place: Option<u64>,
    pub(crate) edits: u64,
}

#[derive(Debug)]
pub enum SongDone {
    /// The song and the ids of the modules it skipped, as [`open_song`] gives them.
    Opened(PathBuf, Result<(Box<Song>, Vec<String>), Error>),
    /// For [`Model::apply_saved`](crate::Model::apply_saved).
    Saved(Saved),
    ImportedMidi(Result<MidiImport, cleo_formats::Error>),
    ImportedRomanText(Result<RomanTextImport, Error>),
    /// `None` when cancelled.
    Exported(Result<Option<Rendered>, Error>),
    New,
    Quit,
}

#[derive(Debug)]
pub struct Saved {
    pub(crate) path: PathBuf,
    pub(crate) mode: SaveMode,
    pub(crate) point: SavePoint,
    /// The samples whose location or format the save changed.
    pub(crate) moved: Vec<(u32, Location, Option<Format>)>,
    pub(crate) result: Result<(), Error>,
}

/// Runs sequences of jobs in the order submitted; the UI takes their results each frame with
/// [`drain`](Self::drain).
pub struct SongWorker {
    jobs: Option<mpsc::Sender<Vec<SongJob>>>,
    results: mpsc::Receiver<SongDone>,
    thread: Option<JoinHandle<()>>,
}

impl SongWorker {
    /// `wake` runs on the worker's thread after each result, so the UI polls again.
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, queue) = mpsc::channel::<Vec<SongJob>>();
        let (send, results) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("song worker".into())
            .spawn(move || {
                for sequence in queue {
                    for job in sequence {
                        let done = run(job);
                        let failed =
                            matches!(&done, SongDone::Saved(saved) if saved.result.is_err());
                        if send.send(done).is_err() {
                            return;
                        }
                        wake();
                        if failed {
                            break;
                        }
                    }
                }
            })
            .expect("a thread starts");
        Self {
            jobs: Some(jobs),
            results,
            thread: Some(thread),
        }
    }

    /// A failed save drops the jobs after it in `sequence`: "save first" guards what follows.
    pub fn submit(&mut self, sequence: Vec<SongJob>) {
        (self.jobs.as_ref().expect("set until drop"))
            .send(sequence)
            .expect("the worker runs until drop");
    }

    /// The results arrived since the last call.
    pub fn drain(&mut self) -> Vec<SongDone> {
        self.results.try_iter().collect()
    }
}

impl Drop for SongWorker {
    fn drop(&mut self) {
        // Closing the queue ends the thread's loop after the job it runs.
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the song worker does not panic");
        }
    }
}

fn run(job: SongJob) -> SongDone {
    match job {
        SongJob::Open(path) => {
            let song = open_song(&path).map(|(song, skipped)| (Box::new(song), skipped));
            SongDone::Opened(path, song)
        }
        SongJob::Save(SaveJob {
            path,
            mut song,
            mode,
            point,
        }) => {
            let before = places(&song);
            let result = save_song(&path, &mut song, mode);
            let moved = places(&song)
                .into_iter()
                .filter(|place| !before.contains(place))
                .collect();
            SongDone::Saved(Saved {
                path,
                mode,
                point,
                moved,
                result,
            })
        }
        SongJob::ImportMidi(path) => SongDone::ImportedMidi(import_midi(&path)),
        SongJob::Export(job) => SongDone::Exported(render(job)),
        SongJob::ExportMusicXml(job) => SongDone::Exported(musicxml::write(job)),
        SongJob::ImportRomanText(path) => SongDone::ImportedRomanText(romantext::read(&path)),
        SongJob::ExportRomanText { path, text } => {
            SongDone::Exported(romantext::write(path, &text))
        }
        SongJob::New => SongDone::New,
        SongJob::Quit => SongDone::Quit,
    }
}

fn places(song: &Song) -> Vec<(u32, Location, Option<Format>)> {
    (song.samples.iter())
        .map(|(&id, sample)| (id, sample.location.clone(), sample.format))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Model;
    use crate::samples::tests::{data, write_sample};
    use crate::writing::tests::TempDir;
    use cleo_engine::EngineSetup;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn setup() -> EngineSetup {
        EngineSetup {
            fs: 8000.0,
            max_block: 1024,
            driver_inputs: 0,
            driver_outputs: 2,
            workers: 0,
            realtime: false,
        }
    }

    fn model() -> Model {
        Model::new(Song::new(120), setup()).0
    }

    /// Everything done up to a `Quit` submitted after the jobs asked.
    fn finish(worker: &mut SongWorker) -> Vec<SongDone> {
        worker.submit(vec![SongJob::Quit]);
        let mut done = Vec::new();
        while !matches!(done.last(), Some(SongDone::Quit)) {
            done.extend(worker.drain());
            thread::yield_now();
        }
        done.pop();
        done
    }

    fn the_saved(done: Vec<SongDone>) -> Saved {
        match <[_; 1]>::try_from(done) {
            Ok([SongDone::Saved(saved)]) => saved,
            other => panic!("one save expected: {other:?}"),
        }
    }

    #[test]
    fn a_failed_save_drops_the_rest_of_its_sequence() {
        let dir = TempDir::new();
        let model = model();
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = Arc::clone(&wakes);
        let mut worker = SongWorker::new(move || {
            woken.fetch_add(1, Ordering::Relaxed);
        });
        worker.submit(vec![
            model.save_job(dir.0.join("missing/song.cleo"), SaveMode::Include),
            SongJob::New,
            SongJob::Open(dir.0.join("other.cleo")),
        ]);
        let saved = the_saved(finish(&mut worker));
        assert!(matches!(saved.result, Err(Error::Write { .. })));

        worker.submit(vec![
            model.save_job(dir.0.join("song.cleo"), SaveMode::Include),
            SongJob::New,
        ]);
        let done = finish(&mut worker);
        assert!(
            matches!(&done[..], [SongDone::Saved(saved), SongDone::New] if saved.result.is_ok()),
            "a save that works lets the rest run: {done:?}",
        );
        assert_eq!(wakes.load(Ordering::Relaxed), 5, "a wake after each result");
    }

    #[test]
    fn an_edit_during_a_save_keeps_the_song_modified() {
        let dir = TempDir::new();
        let path = dir.0.join("song.cleo");
        let mut worker = SongWorker::new(|| {});
        for edit_meanwhile in [false, true] {
            let mut model = model();
            model.create_sample("Take", data(0.5, 10));
            let job = model.save_job(path.clone(), SaveMode::Compress);
            if edit_meanwhile {
                let mut info = model.song().info.clone();
                info.author = "A".to_owned();
                model.set_info(info);
            }
            worker.submit(vec![job]);
            model.apply_saved(the_saved(finish(&mut worker))).unwrap();
            assert_eq!(model.modified(), edit_meanwhile);
            assert_eq!(model.file(), Some(path.as_path()));
            assert_eq!(model.save_mode(), Some(SaveMode::Compress));
        }
    }

    #[test]
    fn a_save_merges_only_the_samples_it_moved() {
        let dir = TempDir::new();
        let mut model = model();
        let deleted = model.create_sample("Gone", data(0.5, 10));
        let reloaded = model.create_sample("Kept", data(0.5, 10));
        let file = dir.0.join("Loop.wav");
        write_sample(&file, 0.25, 10);
        let (user_file, _) = model.import_sample(&file).unwrap();
        let job = model.save_job(dir.0.join("song.cleo"), SaveMode::ByPath);
        model.delete_sample(deleted);
        let other = dir.0.join("Other.wav");
        write_sample(&other, 0.75, 10);
        model.set_sample_data(reloaded, cleo_formats::read_sample(&other));
        let data_meanwhile = model.song().samples[&reloaded].data.clone();
        model
            .export_sample(user_file, &dir.0.join("Exported.wav"))
            .unwrap();
        let user_file_meanwhile = model.song().samples[&user_file].clone();
        worker_save(&mut model, job);

        let samples = &model.song().samples;
        assert!(
            !samples.contains_key(&deleted),
            "a deleted sample stays deleted"
        );
        let kept = &samples[&reloaded];
        assert_eq!(
            kept.location,
            Location::File(dir.0.join("song samples/Kept.wav").canonicalize().unwrap(),),
        );
        assert_eq!(kept.format, Some(Format::Wav));
        assert_eq!(kept.data, data_meanwhile, "the data set meanwhile stays");
        assert_eq!(
            samples[&user_file], user_file_meanwhile,
            "a sample the save did not move keeps where it went meanwhile"
        );
    }

    fn worker_save(model: &mut Model, job: SongJob) {
        let mut worker = SongWorker::new(|| {});
        worker.submit(vec![job]);
        model.apply_saved(the_saved(finish(&mut worker))).unwrap();
    }

    #[test]
    fn opening_a_bad_file_gives_its_error_and_leaves_the_model() {
        let dir = TempDir::new();
        let bad = dir.0.join("bad.cleo");
        std::fs::write(&bad, "not a zip").unwrap();
        let mut model = model();
        model.create_sample("Take", data(0.5, 10));
        let song = model.song().clone();
        let mut worker = SongWorker::new(|| {});
        worker.submit(vec![SongJob::Open(bad)]);
        let done = finish(&mut worker);
        assert!(
            matches!(
                &done[..],
                [SongDone::Opened(_, Err(Error::NotASong { .. }))]
            ),
            "{done:?}",
        );
        assert_eq!(model.song(), &song);
        assert!(model.modified());
        assert_eq!(model.file(), None);
    }
}
