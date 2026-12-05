//! The waveform overviews of Memoria's takes, which the track view's cells and Memoria's take
//! view draw.

use crate::widgets;
use cleo_model::{Job, JobId, Overview, Recording, SampleWorker, Song};
use cleo_module::SampleData;
use cleo_modules::{MemoriaEntry, ModuleState};
use egui::{Color32, Painter, Rect};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The waveform overview of each song sample a Memoria take names, with the data it was made
/// of, kept up to date by [`update`](Self::update) on the sample worker.
#[derive(Default)]
pub(crate) struct Overviews {
    held: BTreeMap<u32, (Arc<SampleData>, Overview)>,
    /// The overview jobs under way: the sample and the data each reads.
    asked: BTreeMap<JobId, (u32, Arc<SampleData>)>,
}

impl Overviews {
    /// Asks for the overview of each named sample whose data it lacks, keeping the one before
    /// drawn until it comes, and drops the others; true while jobs are under way.
    pub(crate) fn update(&mut self, song: &Song, worker: &mut SampleWorker) -> bool {
        let named: BTreeSet<u32> = (song.tracks.iter())
            .filter_map(|track| match &track.module {
                ModuleState::Memoria(state) => Some(state.takes.keys().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        let current = |id: &u32| song.samples.get(id).map(|sample| &sample.data);
        self.held.retain(|id, _| named.contains(id));
        self.asked.retain(|&job, (id, data)| {
            let wanted =
                named.contains(id) && current(id).is_some_and(|now| Arc::ptr_eq(now, data));
            if !wanted {
                worker.cancel(job);
            }
            wanted
        });
        for id in named {
            let Some(data) = current(&id) else { continue };
            let held = (self.held.get(&id)).is_some_and(|(held, _)| Arc::ptr_eq(held, data));
            let asked = (self.asked.values()).any(|(_, asked)| Arc::ptr_eq(asked, data));
            if held || asked {
                continue;
            }
            if data.frames() == 0 {
                // A decoding file's frames grow it.
                self.held
                    .insert(id, (Arc::clone(data), Overview::default()));
            } else {
                let job = worker.submit(Job::Overview(Arc::clone(data)));
                self.asked.insert(job, (id, Arc::clone(data)));
            }
        }
        !self.asked.is_empty()
    }

    /// An overview job's result; one no longer asked for is dropped.
    pub(crate) fn done(&mut self, job: JobId, overview: Overview) {
        if let Some((id, data)) = self.asked.remove(&job) {
            self.held.insert(id, (data, overview));
        }
    }

    /// The next frames of the sample's decoding file.
    pub(crate) fn grow(&mut self, id: u32, frames: &[Vec<f32>]) {
        if let Some((_, overview)) = self.held.get_mut(&id) {
            overview.push(frames, |x| x);
        }
    }

    /// The overview's channels, none before it comes.
    pub(crate) fn channels(&self, id: u32) -> usize {
        self.held
            .get(&id)
            .map_or(0, |(_, overview)| overview.channel_count())
    }

    /// Draws into `rect` the entry's part of its take of `steps` sixteenths: the take's frames
    /// `τ` of its step to the next, its channels stacked.
    pub(crate) fn draw_step(
        &self,
        painter: &Painter,
        rect: Rect,
        colour: Color32,
        steps: u32,
        entry: MemoriaEntry,
    ) {
        if let Some((data, overview)) = self.held.get(&entry.take) {
            draw_part(
                painter,
                rect,
                colour,
                overview,
                Some(data),
                steps,
                entry.step,
            );
        }
    }
}

/// Draws into `rect` the song sixteenth `sixteenth`'s part of the take under way.
pub(crate) fn draw_recorded(
    painter: &Painter,
    rect: Rect,
    colour: Color32,
    recording: &Recording,
    sixteenth: u32,
) {
    let (overview, steps) = (&recording.overview, recording.steps);
    draw_part(
        painter,
        rect,
        colour,
        overview,
        None,
        steps,
        sixteenth - recording.start,
    );
}

fn draw_part(
    painter: &Painter,
    rect: Rect,
    colour: Color32,
    overview: &Overview,
    data: Option<&SampleData>,
    steps: u32,
    step: u32,
) {
    // As the module reads it: steps 0 read as 1.
    let per_step = overview.frames() as f64 / f64::from(steps.max(1));
    let start = f64::from(step) * per_step;
    let per_column = per_step / f64::from(rect.width());
    widgets::overview(painter, rect, colour, overview, data, start, per_column);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cleo_engine::NodeId;
    use cleo_module::{Depth, Samples};

    /// A Memoria track playing a take of 4 steps from bar 1's sixteenth 2.
    pub(crate) fn memoria_song() -> (Song, NodeId, u32) {
        let mut song = Song::new(120);
        song.add(ModuleState::new("probe").unwrap(), "Probe");
        let uid = song.add(ModuleState::new("memoria").unwrap(), "Memoria");
        let channels = vec![vec![0.5_f32; 1000].into()];
        let data = SampleData::new(48000.0, Depth::Float, Samples::F32(channels.into()));
        let take = song.create_sample("Take", data);
        let ModuleState::Memoria(state) = &mut song.track_mut(uid).module else {
            unreachable!("added above");
        };
        state.takes.insert(take, 4);
        let entries = state.score.entry(1).or_default();
        for step in 0..4 {
            entries[2 + step as usize] = Some(MemoriaEntry { take, step });
        }
        (song, uid, take)
    }

    #[test]
    fn overviews_follow_the_takes_data() {
        let (mut song, uid, take) = memoria_song();
        let mut worker = SampleWorker::new();
        let mut overviews = Overviews::default();
        assert!(
            overviews.update(&song, &mut worker),
            "the take's overview asked for"
        );
        let (&job, _) = overviews.asked.first_key_value().unwrap();
        overviews.done(job, Overview::default());
        assert!(
            !overviews.update(&song, &mut worker),
            "held, not asked again"
        );
        let data = SampleData::new(48000.0, Depth::Float, Samples::F32(Box::new([])));
        song.samples.get_mut(&take).unwrap().data = Arc::new(data);
        assert!(
            !overviews.update(&song, &mut worker),
            "empty data grows by its frames"
        );
        overviews.grow(take, &[vec![0.25; 300]]);
        assert_eq!(overviews.held[&take].1.frames(), 300);
        let ModuleState::Memoria(state) = &mut song.track_mut(uid).module else {
            unreachable!();
        };
        state.takes.clear();
        overviews.update(&song, &mut worker);
        assert!(overviews.held.is_empty(), "dropped with its take");
    }
}
