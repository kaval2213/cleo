//! The waveform overview: per pixel column the minimum and maximum of the frames under it,
//! from the overview's blocks, or from the frames themselves where a column covers fewer than
//! a block; channels stacked, the same frame at the same x.

use crate::theme;
use cleo_model::{BLOCK, Overview};
use cleo_module::{SampleData, Samples};
use egui::{Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

/// The overview's frames from `start`, `per_column` frames a pixel column; `frames` the decoded
/// sample when it is there (not while an MP3 decodes), read where a column covers fewer than a
/// block.
pub fn overview(
    ui: &mut Ui,
    size: Vec2,
    overview: &Overview,
    frames: Option<&SampleData>,
    start: f64,
    per_column: f64,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) || overview.channel_count() == 0 {
        return response;
    }
    let painter = ui.painter_at(rect);
    let stroke = Stroke::new(1.0, theme::palette(ui).accent);
    let width = rect.width().round() as usize;
    let height = rect.height() / overview.channel_count() as f32;
    for channel in 0..overview.channel_count() {
        let band = Rect::from_min_size(
            rect.left_top() + Vec2::new(0.0, channel as f32 * height),
            Vec2::new(rect.width(), height),
        );
        let y = |value: f32| band.center().y - value.clamp(-1.0, 1.0) * band.height() / 2.0;
        let mut previous = None;
        for (x, column) in columns(overview, frames, channel, start, per_column, width)
            .into_iter()
            .enumerate()
        {
            let Some(column) = column else { break };
            let (min, max) = connected(previous, column);
            previous = Some(column);
            let x = rect.left() + x as f32 + 0.5;
            // At least a pixel, so silence draws its line.
            let (top, bottom) = (y(max), y(min).max(y(max) + 1.0));
            painter.line_segment([Pos2::new(x, top), Pos2::new(x, bottom)], stroke);
        }
    }
    response
}

/// Each column's minimum and maximum, full scale 1; `None` past the overview's frames.
fn columns(
    overview: &Overview,
    frames: Option<&SampleData>,
    channel: usize,
    start: f64,
    per_column: f64,
    width: usize,
) -> Vec<Option<(f32, f32)>> {
    let blocks = overview.blocks(channel);
    let read =
        frames.filter(|data| per_column < BLOCK as f64 && data.frames() >= overview.frames());
    (0..width)
        .map(|column| {
            let from = (start + column as f64 * per_column).floor().max(0.0) as usize;
            let to = ((start + (column + 1) as f64 * per_column).floor() as usize).max(from + 1);
            let to = to.min(overview.frames());
            if from >= to {
                return None;
            }
            if let Some(data) = read {
                return Some(frame_range(data, channel, from, to));
            }
            let under = &blocks[from / BLOCK..=(to - 1) / BLOCK];
            let min = under.iter().map(|block| block.0).min().expect("a block");
            let max = under.iter().map(|block| block.1).max().expect("a block");
            Some((f32::from(min) / 32767.0, f32::from(max) / 32767.0))
        })
        .collect()
}

fn frame_range(data: &SampleData, channel: usize, from: usize, to: usize) -> (f32, f32) {
    let fold = |range: (f32, f32), x: f32| (range.0.min(x), range.1.max(x));
    let start = (f32::INFINITY, f32::NEG_INFINITY);
    match data.samples() {
        Samples::I16 { channels, scale } => (channels[channel][from..to].iter())
            .map(|&x| f32::from(x) * scale)
            .fold(start, fold),
        Samples::F32(channels) => channels[channel][from..to]
            .iter()
            .copied()
            .fold(start, fold),
    }
}

/// A column's span reaching the previous one's, so a trace has no gaps between columns.
pub(super) fn connected(previous: Option<(f32, f32)>, (min, max): (f32, f32)) -> (f32, f32) {
    match previous {
        Some((before_min, before_max)) => (min.min(before_max), max.max(before_min)),
        None => (min, max),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cleo_module::Depth;

    /// A wave with a one-frame spike, a channel each, the right one inverted.
    fn wave(frames: usize, channels: usize) -> Vec<Vec<f32>> {
        let left: Vec<f32> = (0..frames)
            .map(|i| match i {
                700 => -0.9,
                _ => 0.6 * (i as f32 * 0.013).sin(),
            })
            .collect();
        let right = left.iter().map(|x| -x).collect();
        [left, right].into_iter().take(channels).collect()
    }

    fn data(channels: &[Vec<f32>]) -> SampleData {
        let samples = channels.iter().map(|c| c.clone().into()).collect();
        SampleData::new(48000.0, Depth::Float, Samples::F32(samples))
    }

    fn built(channels: &[Vec<f32>]) -> Overview {
        let mut overview = Overview::default();
        overview.push(channels, |x| x);
        overview
    }

    /// The block's value of a frame range: its min and max at the blocks' 16-bit precision.
    fn quantised(x: f32) -> f32 {
        f32::from((x * 32767.0).round() as i16) / 32767.0
    }

    /// Per column, the frames under it one by one, or the whole blocks under it.
    fn brute_force(
        channel: &[f32],
        start: f64,
        per_column: f64,
        width: usize,
    ) -> Vec<Option<(f32, f32)>> {
        (0..width)
            .map(|column| {
                let from = (start + column as f64 * per_column).floor() as usize;
                let to =
                    ((start + (column + 1) as f64 * per_column).floor() as usize).max(from + 1);
                let to = to.min(channel.len());
                if from >= to {
                    return None;
                }
                let blocks = per_column >= BLOCK as f64;
                let (from, to) = if blocks {
                    (from / BLOCK * BLOCK, ((to - 1) / BLOCK + 1) * BLOCK)
                } else {
                    (from, to)
                };
                let frames = &channel[from..to.min(channel.len())];
                let min = frames.iter().copied().fold(f32::INFINITY, f32::min);
                let max = frames.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                Some(if blocks {
                    (quantised(min), quantised(max))
                } else {
                    (min, max)
                })
            })
            .collect()
    }

    #[test]
    fn columns_are_the_min_and_max_under_them_at_every_zoom() {
        for count in [1, 2] {
            let channels = wave(20000, count);
            let (data, overview) = (data(&channels), built(&channels));
            for (start, per_column) in [(3.0, 0.4), (650.5, 37.3), (0.0, 1000.7)] {
                for (channel, frames) in channels.iter().enumerate() {
                    let width = 40;
                    let drawn = columns(&overview, Some(&data), channel, start, per_column, width);
                    let expected = brute_force(frames, start, per_column, width);
                    assert_eq!(drawn, expected, "{count} channels, {per_column} a column");
                }
            }
            let spike = columns(&overview, Some(&data), 0, 650.5, 37.3, 40);
            assert_eq!(spike[1].unwrap().0, -0.9, "the one-frame spike is drawn");
        }
    }

    #[test]
    fn growing_source_draws_without_gaps() {
        let channels = wave(5000, 2);
        let mut growing = Overview::default();
        let mut start = 0;
        for size in [1, 255, 7, 300, 513, 3].into_iter().cycle() {
            let end = (start + size).min(5000);
            let chunk: Vec<&[f32]> = channels.iter().map(|c| &c[start..end]).collect();
            growing.push(&chunk, |x| x);
            start = end;
            for per_column in [0.5, 9.0, 300.0] {
                let drawn = columns(&growing, None, 1, 0.0, per_column, 20000);
                let covered = (end as f64 / per_column).ceil() as usize;
                assert!(
                    drawn[..covered].iter().all(Option::is_some),
                    "every column up to frame {end} at {per_column} a column",
                );
                assert!(
                    drawn[covered..].iter().all(Option::is_none),
                    "nothing past it"
                );
            }
            if start == 5000 {
                break;
            }
        }
    }

    #[test]
    fn connected_columns_reach_each_other() {
        assert_eq!(connected(None, (0.2, 0.3)), (0.2, 0.3));
        assert_eq!(
            connected(Some((-0.5, -0.4)), (0.2, 0.3)),
            (-0.4, 0.3),
            "rising"
        );
        assert_eq!(
            connected(Some((0.5, 0.6)), (0.2, 0.3)),
            (0.2, 0.5),
            "falling"
        );
        assert_eq!(
            connected(Some((-1.0, 1.0)), (0.2, 0.3)),
            (0.2, 0.3),
            "overlapping"
        );
    }
}
