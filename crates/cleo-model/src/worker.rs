//! The sample worker: the slow work on samples, one job at a time, off the UI thread.

use crate::overview::{Overview, overview_of};
use crate::tempo::estimate_tempo;
use cleo_formats::{SampleFile, read_sample_by_blocks};
use cleo_module::SampleData;
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::path::PathBuf;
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
    };
    if let Some(done) = done {
        report(done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::tests::{data, mp3_path};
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
}
