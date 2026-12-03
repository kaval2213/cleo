//! The sample worker: the slow work on samples, one job at a time, off the UI thread.

use crate::overview::{Overview, overview_of};
use crate::tempo::estimate_tempo;
use crate::{Error, Missing, resources};
use cleo_formats::{SampleFile, read_sample_by_blocks};
use cleo_module::SampleData;
use cleo_modules::Takes;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct JobId(u64);

#[derive(Debug, PartialEq)]
pub enum Job {
    Overview(Arc<SampleData>),
    /// Decodes a sample file, an MP3 reporting as it goes.
    Decode(PathBuf),
    /// Estimates a loop's tempo, for [`Model::set_detected_tempo`](crate::Model).
    Tempo(Arc<SampleData>),
    /// Looks in the folder for each row's file in turn, its exact name first, then ignoring
    /// case; a found one goes to [`Model::locate_sample`](crate::Model).
    Search {
        folder: PathBuf,
        rows: Vec<Missing>,
    },
    /// Loads a module's table of takes from the resource folder, for
    /// [`Model::takes_loaded`](crate::Model).
    Resources {
        folder: PathBuf,
        module: &'static str,
    },
}

#[derive(Debug)]
pub enum Done {
    Overview(Overview),
    /// The share of a decoding file read.
    Progress(f32),
    /// The next frames of a decoding file, a `Vec` per channel, for its growing overview.
    Frames(Vec<Vec<f32>>),
    Decoded(Result<SampleFile, cleo_formats::Error>),
    /// In BPM; `None` for no beat found.
    Tempo(Option<f32>),
    /// The folder a search is walking.
    Searching(PathBuf),
    /// A readable file for the missing sample of the id.
    Found(u32, PathBuf, SampleFile),
    /// A module's table of takes, and the lines it left out.
    Resources(&'static str, Arc<Takes>, Vec<Error>),
}

enum Message {
    Done(JobId, Done),
    End(JobId),
}

type Queued = (JobId, Arc<AtomicBool>, Job);

/// Runs jobs in the order submitted; the UI takes their results each frame with
/// [`drain`](Self::drain).
pub struct SampleWorker {
    jobs: Option<mpsc::Sender<Queued>>,
    results: mpsc::Receiver<Message>,
    /// The cancel flags of the jobs not yet ended.
    running: BTreeMap<JobId, Arc<AtomicBool>>,
    next: u64,
    thread: Option<JoinHandle<()>>,
}

impl SampleWorker {
    pub fn new() -> Self {
        let (jobs, queue) = mpsc::channel::<Queued>();
        let (send, results) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("sample worker".into())
            .spawn(move || {
                for (id, cancel, job) in queue {
                    if !cancel.load(Ordering::Relaxed) {
                        run(id, &cancel, job, &send);
                    }
                    if send.send(Message::End(id)).is_err() {
                        return;
                    }
                }
            })
            .expect("a thread starts");
        Self {
            jobs: Some(jobs),
            results,
            running: BTreeMap::new(),
            next: 0,
            thread: Some(thread),
        }
    }

    pub fn submit(&mut self, job: Job) -> JobId {
        let id = JobId(self.next);
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.running.insert(id, Arc::clone(&cancel));
        (self.jobs.as_ref().expect("set until drop"))
            .send((id, cancel, job))
            .expect("the worker runs until drop");
        id
    }

    /// Stops the job; no result of it comes after this call.
    pub fn cancel(&mut self, id: JobId) {
        if let Some(cancel) = self.running.remove(&id) {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Submitted, and neither ended nor cancelled by the last [`drain`](Self::drain).
    pub fn is_running(&self, id: JobId) -> bool {
        self.running.contains_key(&id)
    }

    pub fn cancel_all(&mut self) {
        for cancel in std::mem::take(&mut self.running).into_values() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The results arrived since the last call, of jobs not cancelled.
    pub fn drain(&mut self) -> Vec<(JobId, Done)> {
        let mut done = Vec::new();
        for message in self.results.try_iter() {
            match message {
                Message::Done(id, result) if self.running.contains_key(&id) => {
                    done.push((id, result));
                }
                Message::Done(..) => {}
                Message::End(id) => {
                    self.running.remove(&id);
                }
            }
        }
        done
    }
}

impl Default for SampleWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SampleWorker {
    fn drop(&mut self) {
        self.cancel_all();
        // Closing the queue ends the thread's loop.
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the sample worker does not panic");
        }
    }
}

fn run(id: JobId, cancel: &AtomicBool, job: Job, send: &mpsc::Sender<Message>) {
    let cancelled = || cancel.load(Ordering::Relaxed);
    // The UI gone, the next loop turn ends the thread.
    let report = |done| {
        let _ = send.send(Message::Done(id, done));
    };
    let done = match job {
        Job::Overview(data) => overview_of(&data, &cancelled).map(Done::Overview),
        Job::Decode(path) => {
            let mut on_block = |share, block: &[Vec<f32>]| {
                if cancelled() {
                    return ControlFlow::Break(());
                }
                report(Done::Frames(block.to_vec()));
                report(Done::Progress(share));
                ControlFlow::Continue(())
            };
            read_sample_by_blocks(&path, &mut on_block)
                .transpose()
                .map(Done::Decoded)
        }
        Job::Tempo(data) => Some(Done::Tempo(estimate_tempo(&data))),
        Job::Resources { folder, module } => {
            let (takes, errors) = resources::load(&folder, module);
            Some(Done::Resources(module, takes, errors))
        }
        Job::Search { folder, rows } => {
            for row in rows {
                if cancelled() {
                    break;
                }
                let exact = OsStr::new(&row.file_name);
                let lower = row.file_name.to_lowercase();
                let any_case = |name: &OsStr| {
                    (name != exact) && (name.to_string_lossy().to_lowercase() == lower)
                };
                let found = find(&folder, &|name| name == exact, &cancelled, &report)
                    .or_else(|| find(&folder, &any_case, &cancelled, &report));
                if let Some((path, file)) = found {
                    report(Done::Found(row.id, path, file));
                }
            }
            None
        }
    };
    if let Some(done) = done {
        report(done);
    }
}

/// Walks the folder depth first in name order for a readable file whose name `matches`; an
/// unreadable folder or file is passed over.
fn find(
    folder: &Path,
    matches: &dyn Fn(&OsStr) -> bool,
    cancelled: &dyn Fn() -> bool,
    report: &dyn Fn(Done),
) -> Option<(PathBuf, SampleFile)> {
    report(Done::Searching(folder.to_owned()));
    let mut entries: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if cancelled() {
            return None;
        }
        let path = entry.path();
        // Not following a link to a folder, which could loop.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if let Some(found) = find(&path, matches, cancelled, report) {
                return Some(found);
            }
        } else if matches(&entry.file_name()) {
            let mut stop_on_cancel = |_, _: &[Vec<f32>]| {
                if cancelled() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            if let Ok(Some(file)) = read_sample_by_blocks(&path, &mut stop_on_cancel) {
                return Some((path, file));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::tests::{data, mp3_path, write_sample};
    use crate::writing::tests::TempDir;
    use crate::{Location, Song};
    use cleo_formats::read_sample;
    use std::time::{Duration, Instant};

    /// Drains until the job ends, or fails after 10 s.
    fn wait(worker: &mut SampleWorker, id: JobId) -> Vec<(JobId, Done)> {
        let start = Instant::now();
        let mut done = Vec::new();
        while worker.running.contains_key(&id) {
            assert!(start.elapsed() < Duration::from_secs(10), "the job ends");
            done.extend(worker.drain());
            thread::yield_now();
        }
        done.extend(worker.drain());
        done
    }

    #[test]
    fn a_job_cancelled_while_queued_gives_no_result_and_the_next_one_does() {
        let mut worker = SampleWorker::new();
        // Whether it ran before the cancel or not, its result must not come.
        let cancelled = worker.submit(Job::Overview(Arc::new(data(0.5, 1000))));
        worker.cancel(cancelled);
        let next = worker.submit(Job::Overview(Arc::new(data(0.25, 1000))));
        let done = wait(&mut worker, next);
        assert_eq!(done.len(), 1);
        let (id, Done::Overview(overview)) = &done[0] else {
            panic!("an overview: {done:?}");
        };
        assert_eq!(*id, next);
        assert_eq!(overview.frames(), 1000);
        assert!(worker.running.is_empty(), "no job left");
    }

    #[test]
    fn decoding_mp3_overview_grows_to_complete() {
        let path = mp3_path().with_file_name("stereo-44100-32k.mp3");
        let mut worker = SampleWorker::new();
        let id = worker.submit(Job::Decode(path.clone()));
        let mut growing = Overview::default();
        let mut shares = Vec::new();
        let mut decoded = None;
        for (from, done) in wait(&mut worker, id) {
            assert_eq!(from, id);
            match done {
                Done::Frames(frames) => growing.push(&frames, |x: f32| x),
                Done::Progress(share) => shares.push(share),
                Done::Decoded(file) => decoded = Some(file.unwrap()),
                other => panic!("a decode sends no {other:?}"),
            }
        }
        let decoded = decoded.expect("the decode ends in its data");
        assert_eq!(decoded.data, read_sample(&path).unwrap().data);
        let whole = overview_of(&decoded.data, &|| false).unwrap();
        assert_eq!(growing.channel_count(), 2);
        assert_eq!(growing, whole);
        assert!(shares.windows(2).all(|w| w[0] <= w[1]), "{shares:?}");
        assert!(shares.len() > 10, "{shares:?}");
    }

    #[test]
    fn a_cancelled_decode_sends_no_decoded() {
        let mut worker = SampleWorker::new();
        let decode = worker.submit(Job::Decode(mp3_path()));
        // Cancelled once it sends frames, or before it starts when the test thread is slow.
        let start = Instant::now();
        while !(worker.drain().iter()).any(|(_, done)| matches!(done, Done::Frames(_))) {
            if start.elapsed() > Duration::from_millis(100) {
                break;
            }
            thread::yield_now();
        }
        worker.cancel(decode);
        let next = worker.submit(Job::Overview(Arc::new(data(0.25, 1000))));
        let done = wait(&mut worker, next);
        assert!(
            done.iter().all(|(id, _)| *id == next),
            "nothing of the decode after its cancel: {done:?}"
        );
    }

    /// A song whose samples, of the user's files `<name>.wav`, are all gone.
    fn missing_song(names: &[&str]) -> Song {
        let samples: Vec<String> = (names.iter().enumerate())
            .map(|(id, name)| {
                format!("{id}: (name: {name:?}, path: Some(\"/nowhere/{name}.wav\")),")
            })
            .collect();
        let samples = samples.join(" ");
        let text = format!("(format: \"cleo-song\", samples: {{ {samples} }})");
        let path = Path::new("/nowhere/song.cleo");
        let (song, _) = crate::file::song_from_ron(path, &text, |_| Ok(None)).unwrap();
        assert_eq!(song.missing_samples().len(), names.len());
        song
    }

    fn search(folder: &Path, rows: Vec<Missing>) -> Job {
        Job::Search {
            folder: folder.to_owned(),
            rows,
        }
    }

    fn found(done: Vec<(JobId, Done)>) -> Vec<(u32, PathBuf, SampleFile)> {
        (done.into_iter())
            .filter_map(|(_, done)| match done {
                Done::Found(id, path, file) => Some((id, path, file)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn cancel_stops_the_whole_search() {
        let dir = TempDir::new();
        std::fs::create_dir(dir.0.join("0")).unwrap();
        write_sample(&dir.0.join("0/a.wav"), 0.25, 10);
        // Enough folders before the others' files that the cancel comes first.
        for n in 1..3000 {
            std::fs::create_dir(dir.0.join(n.to_string())).unwrap();
        }
        std::fs::create_dir(dir.0.join("z")).unwrap();
        write_sample(&dir.0.join("z/b.wav"), 0.25, 10);
        write_sample(&dir.0.join("z/c.wav"), 0.25, 10);
        let mut song = missing_song(&["a", "b", "c"]);
        let mut worker = SampleWorker::new();
        let job = worker.submit(search(&dir.0, song.missing_samples()));

        let start = Instant::now();
        let first = loop {
            assert!(start.elapsed() < Duration::from_secs(10), "a is found");
            let mut drained = found(worker.drain());
            if !drained.is_empty() {
                assert_eq!(drained.len(), 1, "found before the cancel");
                break drained.remove(0);
            }
            thread::yield_now();
        };
        worker.cancel(job);
        let (id, path, file) = first;
        assert!(song.locate_sample(id, &path, file).is_empty());
        let next = worker.submit(Job::Overview(Arc::new(data(0.25, 1000))));
        let done = wait(&mut worker, next);
        assert!(
            done.iter().all(|(id, _)| *id == next),
            "nothing of the search after its cancel: {done:?}"
        );
        assert!(worker.running.is_empty(), "no job left");
        assert_eq!(song.samples[&0].broken, None, "a stays found");
        let missing: Vec<u32> = song.missing_samples().iter().map(|row| row.id).collect();
        assert_eq!(missing, [1, 2]);
    }

    #[test]
    fn unreadable_match_keeps_the_sample_missing() {
        let dir = TempDir::new();
        std::fs::create_dir(dir.0.join("sub")).unwrap();
        std::fs::write(dir.0.join("Loop.wav"), b"RIFF\x04\0\0\0WAVE").unwrap();
        let readable = dir.0.join("sub/Loop.wav");
        write_sample(&readable, 0.25, 10);
        let mut song = missing_song(&["Loop"]);
        let mut worker = SampleWorker::new();
        let job = worker.submit(search(&dir.0, song.missing_samples()));
        let done = wait(&mut worker, job);
        let searched: Vec<&PathBuf> = (done.iter())
            .filter_map(|(_, done)| match done {
                Done::Searching(path) => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(searched, [&dir.0, &dir.0.join("sub")]);
        let [(id, path, file)] = <[_; 1]>::try_from(found(done)).unwrap();
        assert_eq!((id, &path), (0, &readable));
        song.locate_sample(id, &path, file);
        assert_eq!(song.missing_samples(), []);
        assert_eq!(
            song.samples[&0].location,
            Location::File(readable.canonicalize().unwrap())
        );
        assert_eq!(song.samples[&0].data.frames(), 10);
    }

    #[test]
    fn an_exact_name_anywhere_wins_over_one_of_another_case() {
        let dir = TempDir::new();
        for folder in ["A", "b"] {
            std::fs::create_dir(dir.0.join(folder)).unwrap();
        }
        write_sample(&dir.0.join("A/LOOP.WAV"), 0.25, 10);
        write_sample(&dir.0.join("b/Loop.wav"), 0.25, 10);
        write_sample(&dir.0.join("b/KICK.wav"), 0.25, 10);
        let song = missing_song(&["Loop", "Kick"]);
        let mut worker = SampleWorker::new();
        let job = worker.submit(search(&dir.0, song.missing_samples()));
        let found: Vec<(u32, PathBuf)> = (found(wait(&mut worker, job)).into_iter())
            .map(|(id, path, _)| (id, path))
            .collect();
        assert_eq!(
            found,
            [(0, dir.0.join("b/Loop.wav")), (1, dir.0.join("b/KICK.wav"))]
        );
    }
}
