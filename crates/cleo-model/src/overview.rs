//! The waveform overview: what a view draws of a sample without reading every frame.

use cleo_module::{SampleData, Samples};

/// Frames a block of the overview covers.
pub const BLOCK: usize = 256;

/// Frames built between two looks at the cancel flag.
const CHUNK: usize = 256 * BLOCK;

/// Per channel, the minimum and maximum of every block of [`BLOCK`] frames, the last block
/// possibly partial; the channels' blocks cover the same frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overview {
    channels: Vec<Vec<(i16, i16)>>,
    frames: usize,
}

impl Overview {
    /// The blocks of one channel, each `(min, max)` at full scale 32767.
    pub fn blocks(&self, channel: usize) -> &[(i16, i16)] {
        &self.channels[channel]
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Adds the next frames of a growing source, a slice per channel of one length; `value`
    /// turns an element into its sample value.
    pub fn push<T: Copy>(&mut self, chunk: &[impl AsRef<[T]>], value: impl Fn(T) -> f32) {
        if self.channels.is_empty() {
            self.channels = vec![Vec::new(); chunk.len()];
        }
        let partial = self.frames % BLOCK;
        for (blocks, samples) in self.channels.iter_mut().zip(chunk) {
            let mut rest = samples.as_ref();
            if partial != 0 {
                let (head, tail) = rest.split_at((BLOCK - partial).min(rest.len()));
                let (min, max) = min_max(head, &value);
                let last = blocks.last_mut().expect("a partial block exists");
                *last = (last.0.min(min), last.1.max(max));
                rest = tail;
            }
            blocks.extend(rest.chunks(BLOCK).map(|block| min_max(block, &value)));
        }
        self.frames += chunk.first().map_or(0, |samples| samples.as_ref().len());
    }
}

/// The sample's overview, `None` once `cancelled` returns true.
pub(crate) fn overview_of(data: &SampleData, cancelled: &dyn Fn() -> bool) -> Option<Overview> {
    match data.samples() {
        Samples::I16 { channels, scale } => {
            build(channels, cancelled, |x: i16| f32::from(x) * scale)
        }
        Samples::F32(channels) => build(channels, cancelled, |x: f32| x),
    }
}

fn build<T: Copy>(
    channels: &[Box<[T]>],
    cancelled: &dyn Fn() -> bool,
    value: impl Fn(T) -> f32,
) -> Option<Overview> {
    let mut overview = Overview {
        channels: vec![Vec::new(); channels.len()],
        frames: 0,
    };
    let frames = channels.first().map_or(0, |channel| channel.len());
    for start in (0..frames).step_by(CHUNK) {
        if cancelled() {
            return None;
        }
        let end = (start + CHUNK).min(frames);
        let chunk: Vec<&[T]> = channels.iter().map(|c| &c[start..end]).collect();
        overview.push(&chunk, &value);
    }
    Some(overview)
}

fn min_max<T: Copy>(samples: &[T], value: impl Fn(T) -> f32) -> (i16, i16) {
    let (min, max) = samples
        .iter()
        .map(|&x| value(x))
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), x| {
            (min.min(x), max.max(x))
        });
    (to_i16(min), to_i16(max))
}

/// Full scale at 32767, clamped; a NaN is 0.
fn to_i16(x: f32) -> i16 {
    (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writing::tests::TempDir;
    use cleo_formats::{AudioWriter, Container, read_sample};
    use cleo_module::Depth;
    use std::fs::File;

    /// Every block's min and max from the frames one by one.
    fn brute_force(data: &SampleData) -> Vec<Vec<(i16, i16)>> {
        let values: Vec<Vec<f32>> = match data.samples() {
            Samples::I16 { channels, scale } => channels
                .iter()
                .map(|c| c.iter().map(|&x| f32::from(x) * scale).collect())
                .collect(),
            Samples::F32(channels) => channels.iter().map(|c| c.to_vec()).collect(),
        };
        values
            .iter()
            .map(|channel| {
                (channel.chunks(BLOCK))
                    .map(|block| {
                        let points: Vec<i16> = block.iter().map(|&x| to_i16(x)).collect();
                        (*points.iter().min().unwrap(), *points.iter().max().unwrap())
                    })
                    .collect()
            })
            .collect()
    }

    fn blocks(overview: &Overview) -> Vec<Vec<(i16, i16)>> {
        (0..overview.channel_count())
            .map(|channel| overview.blocks(channel).to_vec())
            .collect()
    }

    /// 1000 frames of a slow wave of peak 0.5 with one spike of −0.9 at frame 300.
    fn wave(frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| match i {
                300 => -0.9,
                _ => 0.5 * (i as f32 * 0.01).sin(),
            })
            .collect()
    }

    #[test]
    fn overview_is_built_from_decoded_samples() {
        let dir = TempDir::new();
        let wave = wave(1000);
        for (name, container, bits) in [
            ("24.wav", Container::Wav, 24),
            ("16.aiff", Container::Aiff, 16),
        ] {
            let path = dir.0.join(name);
            let mut writer = AudioWriter::new(
                File::create(&path).unwrap(),
                container,
                Depth::Int(bits),
                44100,
                1,
            )
            .unwrap();
            writer.write(&[&wave]).unwrap();
            writer.finish().unwrap();
            let data = read_sample(&path).unwrap().data;
            let overview = overview_of(&data, &|| false).unwrap();
            assert_eq!(blocks(&overview), brute_force(&data), "{name}");
            let peak = |f: fn(&(i16, i16)) -> i16| overview.blocks(0).iter().map(f);
            assert_eq!(peak(|b| b.0).min(), Some(to_i16(-0.9)), "{name}'s spike");
            assert!(
                (peak(|b| b.1).max().unwrap() - to_i16(0.5)).abs() <= 2,
                "{name}'s wave peaks at 0.5",
            );
        }
    }

    #[test]
    fn overview_points_are_min_and_max_of_all_frames() {
        let left = wave(5000);
        let right: Vec<f32> = left.iter().map(|x| -x).collect();
        let data = SampleData::new(
            44100.0,
            Depth::Float,
            Samples::F32([left.clone().into(), right.clone().into()].into()),
        );
        let whole = overview_of(&data, &|| false).unwrap();
        assert_eq!(blocks(&whole), brute_force(&data));
        assert_eq!(
            whole.blocks(0)[1].0,
            to_i16(-0.9),
            "the one-frame spike is kept"
        );
        assert_eq!(
            whole.blocks(1)[1].1,
            to_i16(0.9),
            "the channels are aligned"
        );

        let mut grown = Overview::default();
        let mut start = 0;
        for size in [1, 255, 7, 300, 513, 3].into_iter().cycle() {
            let end = (start + size).min(left.len());
            grown.push(&[&left[start..end], &right[start..end]], |x| x);
            start = end;
            if start == left.len() {
                break;
            }
        }
        assert_eq!(grown, whole);
    }

    #[test]
    fn a_cancelled_build_gives_nothing() {
        let data = SampleData::new(
            44100.0,
            Depth::Float,
            Samples::F32([wave(1000).into()].into()),
        );
        assert_eq!(overview_of(&data, &|| true), None);
    }
}
