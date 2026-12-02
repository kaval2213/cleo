use cleo_dsp::{Interpolator, Kernel, fixed_point};
use cleo_module::{SampleData, Samples};
use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

/// A sample to listen to, at its own rate whatever the song does.
#[derive(Debug)]
pub struct Preview {
    pub sample: Arc<SampleData>,
    /// The shared kernel bank the sample is read through.
    pub interpolator: &'static Interpolator,
    /// The fine tune's factor on the sample's own rate.
    pub rate: f64,
    /// Linear.
    pub gain: f32,
}

/// Plays one preview after the master strip, until its end or the next.
#[derive(Default)]
pub(crate) struct Player {
    playing: Option<Preview>,
    /// 32.32 frames into the sample.
    position: u64,
    increment: u64,
    ratio: f64,
}

impl Player {
    /// Starts `preview` from its first frame, or stops; returns what played.
    pub(crate) fn start(&mut self, preview: Option<Preview>, fs: f64) -> Option<Preview> {
        self.position = 0;
        if let Some(preview) = &preview {
            self.ratio = preview.sample.fs() / fs * preview.rate;
            self.increment = fixed_point(self.ratio);
        }
        std::mem::replace(&mut self.playing, preview)
    }

    pub(crate) fn playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Past its last frame, for handing back.
    pub(crate) fn ended(&self) -> bool {
        self.playing
            .as_ref()
            .is_some_and(|preview| self.position >= end(&preview.sample))
    }

    /// Adds `frames` of the preview to `output`: a mono sample on both sides, a stereo one as it
    /// is; from a third channel on each goes to both sides at −3 dB, as no channel layout is
    /// known.
    pub(crate) fn mix(&mut self, output: &mut [Vec<f32>; 2], frames: usize) {
        let Some(preview) = &self.playing else {
            return;
        };
        let kernel = preview.interpolator.kernel(self.ratio);
        let end = end(&preview.sample);
        let channels = preview.sample.channel_count();
        for i in 0..frames {
            if self.position >= end {
                return;
            }
            let mut frame = [0.0; 2];
            for c in 0..channels {
                let x = read(kernel, preview.sample.samples(), c, self.position);
                match c {
                    0 | 1 => frame[c] += x,
                    _ => {
                        frame[0] += FRAC_1_SQRT_2 * x;
                        frame[1] += FRAC_1_SQRT_2 * x;
                    }
                }
            }
            if channels == 1 {
                frame[1] = frame[0];
            }
            for (output, x) in output.iter_mut().zip(frame) {
                output[i] += preview.gain * x;
            }
            self.position += self.increment;
        }
    }
}

fn end(sample: &SampleData) -> u64 {
    (sample.frames() as u64) << 32
}

fn read(kernel: &Kernel, samples: &Samples, channel: usize, position: u64) -> f32 {
    match samples {
        Samples::I16 { channels, scale } => kernel.read(&channels[channel], position) * scale,
        Samples::F32(channels) => kernel.read(&channels[channel], position),
    }
}
