//! Sample files dropped on Memoria's take view: read by the sample worker while hovered, for
//! the preview's length, and placed once every file of a drop is read.

use cleo_engine::NodeId;
use cleo_model::{Done, Job, JobId, Model, ReadAhead, SampleWorker};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

enum Ahead {
    Reading(JobId),
    Read(ReadAhead),
    Failed(cleo_formats::Error),
}

/// Files dropped on Memoria `uid` from the song sixteenth `start`.
struct Pending {
    uid: NodeId,
    start: u32,
    files: Vec<PathBuf>,
}

/// What [`Drops::place`] asks of the window.
#[derive(Default)]
pub(crate) struct Placed {
    pub(crate) errors: Vec<cleo_formats::Error>,
    /// Each new sample's job, its tempo detection.
    pub(crate) jobs: Vec<(Job, u32)>,
}

/// The files a take view shows a drop of, and the drops waiting for their reads.
#[derive(Default)]
pub(crate) struct Drops {
    /// The first file of a drop shown over a take view since the last update.
    hovered: Option<PathBuf>,
    reads: HashMap<PathBuf, Ahead>,
    pending: Vec<Pending>,
}

impl Drops {
    /// The file hovered over a take view, whose steps the preview shows.
    pub(crate) fn hover(&mut self, file: &Path) {
        self.hovered = Some(file.to_owned());
    }

    pub(crate) fn drop(&mut self, uid: NodeId, start: u32, files: Vec<PathBuf>) {
        self.pending.push(Pending { uid, start, files });
    }

    /// The file's steps in Memoria at the song tempo, once it is read.
    pub(crate) fn steps(&self, file: &Path, tempo: u16) -> Option<u32> {
        match self.reads.get(file)? {
            Ahead::Read(read) => Some(read.memoria_steps(tempo)),
            _ => None,
        }
    }

    /// Asks for the reads of the file hovered since the last update and of the drops' files,
    /// and forgets the others; true while reads are under way.
    pub(crate) fn update(&mut self, worker: &mut SampleWorker) -> bool {
        let hovered = self.hovered.take();
        let wanted: Vec<&PathBuf> = (self.pending.iter())
            .flat_map(|pending| &pending.files)
            .chain(&hovered)
            .collect();
        self.reads.retain(|file, read| {
            let kept = wanted.contains(&file);
            if let (false, Ahead::Reading(job)) = (kept, read) {
                worker.cancel(*job);
            }
            kept
        });
        for file in wanted {
            if !self.reads.contains_key(file) {
                let job = worker.submit(Job::Decode(file.clone()));
                self.reads.insert(file.clone(), Ahead::Reading(job));
            }
        }
        (self.reads.values()).any(|read| matches!(read, Ahead::Reading(_)))
    }

    /// A read's result, taken; another job's given back.
    pub(crate) fn done(&mut self, job: JobId, done: Done) -> Option<Done> {
        let Some((file, read)) = (self.reads.iter_mut())
            .find(|(_, read)| matches!(read, Ahead::Reading(reading) if *reading == job))
        else {
            return Some(done);
        };
        if let Done::Decoded(decoded) = done {
            *read = match decoded {
                Ok(sample) => Ahead::Read(ReadAhead::new(file, sample)),
                Err(error) => Ahead::Failed(error),
            };
        }
        None
    }

    /// Each drop whose files are all read: the files imported and placed one after the other
    /// as one step, the ones that failed left out.
    pub(crate) fn place(&mut self, model: &mut Model) -> Placed {
        let mut placed = Placed::default();
        let reads = &mut self.reads;
        self.pending.retain(|pending| {
            let reading = (pending.files.iter())
                .any(|file| matches!(reads.get(file), None | Some(Ahead::Reading(_))));
            if reading {
                return true;
            }
            let reads: Vec<Option<Ahead>> = pending
                .files
                .iter()
                .map(|file| reads.remove(file))
                .collect();
            // A track removed meanwhile takes nothing.
            if !model
                .song()
                .tracks
                .iter()
                .any(|track| track.uid == pending.uid)
            {
                return false;
            }
            let mut ids = Vec::new();
            for (file, read) in pending.files.iter().zip(reads) {
                let imported = match read {
                    Some(Ahead::Failed(error)) => Err(error),
                    // The read is held until the import has taken its data.
                    _ => model.import_sample(file),
                };
                match imported {
                    Ok((id, job)) => {
                        ids.push(id);
                        placed.jobs.extend(job.map(|job| (job, id)));
                    }
                    Err(error) => placed.errors.push(error),
                }
            }
            if !ids.is_empty() {
                model.drop_samples(pending.uid, pending.start, &ids);
            }
            false
        });
        placed
    }
}
