use crate::engine::Engine;
use crate::remote::{Command, Remote, StripId};
use std::ops::Range;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Instant;

/// The frames of a render's block; an engine that renders has blocks at least this large.
pub const RENDER_BLOCK: usize = 1024;
/// The rates a render offers beside the device's.
pub const RENDER_RATES: [u32; 4] = [44100, 48000, 88200, 96000];
/// Below half a 16-bit step.
const SILENT: f32 = 0.5 / 32768.0;
const MAX_TAIL_SECONDS: f64 = 2.0;

/// Shared between a render and whoever shows or cancels it.
#[derive(Debug, Default)]
pub struct RenderProgress {
    /// The range's frames rendered, of `total`.
    pub frames: AtomicU64,
    /// Set once the render has the song's timeline.
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Engine {
    /// Renders bars `bars`, end exclusive, of an engine no device plays: stopped, the loop off,
    /// the driver inputs silent, blocks are dropped until one is silent on every output read, at
    /// most 2 s, then the range plays from its start. After each block `write` gets each of
    /// `strips`' output, by its index in `strips`. False when cancelled.
    pub fn render(
        &mut self,
        remote: &mut Remote,
        bars: Range<u16>,
        strips: &[StripId],
        progress: &RenderProgress,
        mut write: impl FnMut(usize, [&[f32]; 2]),
    ) -> bool {
        assert!(
            self.max_block >= RENDER_BLOCK,
            "a rendering engine's blocks hold {RENDER_BLOCK} frames"
        );
        remote.send(Command::Stop);
        remote.send(Command::Loop {
            on: false,
            start: bars.start,
            end: bars.end,
        });
        remote.send(Command::Locate(bars.start.into()));
        let tail_blocks = (MAX_TAIL_SECONDS * self.fs / RENDER_BLOCK as f64) as usize;
        for _ in 0..tail_blocks {
            if progress.cancel.load(Relaxed) {
                return false;
            }
            self.render_block(remote, RENDER_BLOCK);
            let silent = strips.iter().all(|&strip| {
                self.read(strip)
                    .iter()
                    .flat_map(|channel| &channel[..RENDER_BLOCK])
                    .all(|x| x.abs() < SILENT)
            });
            if silent {
                break;
            }
        }
        let timeline = self.playhead.timeline();
        let seconds = timeline.seconds_at(bars.end.into()) - timeline.seconds_at(bars.start.into());
        let total = (seconds * self.fs).round() as u64;
        progress.total.store(total, Relaxed);
        remote.send(Command::Play);
        let mut done = 0;
        while done < total {
            if progress.cancel.load(Relaxed) {
                return false;
            }
            let frames = (total - done).min(RENDER_BLOCK as u64) as usize;
            self.render_block(remote, frames);
            for (index, &strip) in strips.iter().enumerate() {
                let [left, right] = self.read(strip);
                write(index, [&left[..frames], &right[..frames]]);
            }
            done += frames as u64;
            progress.frames.store(done, Relaxed);
        }
        true
    }

    fn render_block(&mut self, remote: &mut Remote, frames: usize) {
        self.process(&[], &mut [], frames, Instant::now());
        remote.flush();
    }

    fn read(&self, strip: StripId) -> &[Vec<f32>; 2] {
        self.strip_output(strip)
            .expect("a rendered strip stays in the engine")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::{INSTRUMENT, close, dc, send, through};
    use crate::strip::volume_gain;
    use crate::{EngineSetup, NodeId};
    use cleo_module::{Block, Module};
    use std::any::Any;
    use std::f32::consts::FRAC_1_SQRT_2;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    const FS: f64 = 48000.0;

    fn engine(driver_outputs: usize) -> (Engine, Remote) {
        Engine::new(EngineSetup {
            fs: FS,
            max_block: RENDER_BLOCK,
            driver_inputs: 0,
            driver_outputs,
            workers: 0,
            realtime: false,
        })
    }

    /// Each strip's last frame of the last block, left and right.
    fn render(
        engine: &mut Engine,
        remote: &mut Remote,
        bars: Range<u16>,
        strips: &[StripId],
    ) -> Vec<[f32; 2]> {
        let mut last = vec![[0.0; 2]; strips.len()];
        let done = engine.render(
            remote,
            bars,
            strips,
            &RenderProgress::default(),
            |index, [left, right]| last[index] = [left[left.len() - 1], right[right.len() - 1]],
        );
        assert!(done, "not cancelled");
        last
    }

    /// One block's driver outputs.
    fn drive(engine: &mut Engine, channels: usize) -> Vec<f32> {
        let mut outputs = vec![vec![0.0; RENDER_BLOCK]; channels];
        let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
        engine.process(&[], &mut slices, RENDER_BLOCK, Instant::now());
        outputs
            .iter()
            .map(|output| output[RENDER_BLOCK - 1])
            .collect()
    }

    fn plug(remote: &mut Remote, driver: usize, strip: StripId, channel: usize) {
        remote.send(Command::PlugOutput {
            driver,
            source: Some((strip, channel)),
        });
    }

    fn strip_gain() -> f32 {
        volume_gain(100) * FRAC_1_SQRT_2
    }

    /// A looping, playing engine, as live and as its snapshot.
    fn looping() -> (Engine, Remote) {
        let (mut engine, mut remote) = engine(2);
        dc(&mut remote, 1, 1.0);
        remote.send(Command::Loop {
            on: true,
            start: 0,
            end: 1,
        });
        remote.send(Command::Play);
        drive(&mut engine, 2);
        (engine, remote)
    }

    #[test]
    fn render_leaves_the_live_transport_alone() {
        let (mut live, live_remote) = looping();
        let (mut snapshot, mut remote) = looping();
        let progress = RenderProgress::default();
        assert!(snapshot.render(&mut remote, 0..3, &[StripId::Master], &progress, |_, _| {}));
        let bar = 4.0 * 60.0 / 125.0 * FS;
        assert_eq!(progress.total.load(Relaxed), (3.0 * bar).round() as u64);
        assert_eq!(progress.frames.load(Relaxed), progress.total.load(Relaxed));
        let end = remote.transport().position();
        assert!(
            (end - 3.0).abs() < 1e-3,
            "the render played past the loop: {end}"
        );
        // Past the loop's end: the live engine jumped back.
        for _ in 0..(1.5 * bar / RENDER_BLOCK as f64) as usize {
            drive(&mut live, 2);
        }
        let transport = live_remote.transport();
        assert!(transport.playing(), "the live engine plays on");
        assert!(
            transport.position() < 1.0,
            "and loops: {}",
            transport.position()
        );
    }

    /// Sounds only in its blocks' last quarter, for its first blocks; counts its blocks.
    struct Tail {
        sounding: usize,
        blocks: Arc<AtomicUsize>,
    }

    impl Module for Tail {
        fn process(&mut self, block: &mut Block<'_>) {
            let blocks = self.blocks.fetch_add(1, Relaxed);
            for output in &mut block.outputs {
                let quarter = 3 * output.len() / 4;
                output.fill(0.0);
                if blocks < self.sounding {
                    output[quarter..].fill(1.0);
                }
            }
        }

        fn edit(&mut self, _: Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>> {
            None
        }

        fn stop(&mut self) {}
    }

    fn tail(sounding: usize) -> (Engine, Remote, Arc<AtomicUsize>) {
        let (engine, mut remote) = engine(2);
        let blocks = Arc::default();
        remote.add_node(
            NodeId(1),
            &INSTRUMENT,
            Box::new(Tail {
                sounding,
                blocks: Arc::clone(&blocks),
            }),
        );
        (engine, remote, blocks)
    }

    #[test]
    fn tail_ends_on_a_whole_silent_block() {
        let (mut engine, mut remote, _) = tail(5);
        let progress = RenderProgress::default();
        let mut loud = 0.0_f32;
        let strips = [StripId::Master, StripId::Node(NodeId(1))];
        engine.render(&mut remote, 0..1, &strips, &progress, |_, channels| {
            for x in channels.into_iter().flatten() {
                loud = loud.max(x.abs());
            }
        });
        assert_eq!(loud, 0.0, "the tail stayed out of the render");

        let (mut engine, mut remote, blocks) = tail(usize::MAX);
        render(&mut engine, &mut remote, 0..1, &strips);
        let played = remote.transport().position();
        assert!((played - 1.0).abs() < 1e-3, "{played}");
        let total = (4.0 * 60.0 / 125.0 * FS).round() as usize;
        let tail_blocks = blocks.load(Relaxed) - total.div_ceil(RENDER_BLOCK);
        assert_eq!(
            tail_blocks,
            (2.0 * FS) as usize / RENDER_BLOCK,
            "at most 2 s"
        );
    }

    #[test]
    fn song_render_reads_the_master() {
        let (mut engine, mut remote) = engine(4);
        let loud = dc(&mut remote, 1, 1.0);
        dc(&mut remote, 2, 0.5);
        for channel in 0..2 {
            plug(&mut remote, channel, StripId::Node(loud), channel);
            plug(&mut remote, 2 + channel, StripId::Master, channel);
        }
        let [master] = render(&mut engine, &mut remote, 0..1, &[StripId::Master])[..] else {
            unreachable!("one strip read");
        };
        let expected = 1.5 * strip_gain() * strip_gain();
        assert!(master.iter().all(|&y| close(y, expected)), "{master:?}");
        let outputs = drive(&mut engine, 4);
        assert!(close(outputs[0], strip_gain()), "{outputs:?}");
        assert!(close(outputs[2], expected), "{outputs:?}");
    }

    #[test]
    fn stems_leave_the_connections() {
        let (mut engine, mut remote) = engine(4);
        let a = dc(&mut remote, 1, 1.0);
        let b = dc(&mut remote, 2, 0.5);
        let effect = through(&mut remote, 3);
        send(&mut remote, a, effect, false, 100);
        for channel in 0..2 {
            plug(&mut remote, 2 + channel, StripId::Node(effect), channel);
        }
        let strips = [StripId::Node(a), StripId::Node(b), StripId::Master];
        let stems = render(&mut engine, &mut remote, 0..1, &strips);
        let effect_out = strip_gain() * volume_gain(100) * strip_gain();
        let master = (1.5 * strip_gain() + effect_out) * strip_gain();
        for (stem, expected) in stems.iter().zip([strip_gain(), 0.5 * strip_gain(), master]) {
            assert!(stem.iter().all(|&y| close(y, expected)), "{stem:?}");
        }
        let outputs = drive(&mut engine, 4);
        let expected = [master, master, effect_out, effect_out];
        for (output, expected) in outputs.iter().zip(expected) {
            assert!(close(*output, expected), "{outputs:?}");
        }
    }
}
