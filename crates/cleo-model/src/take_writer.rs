//! The take writer: a thread for each armed Memoria that moves its take's blocks off the audio
//! thread into memory and gives each block back to the pool.

use cleo_engine::NodeId;
use cleo_module::{Depth, SampleData, Samples};
use cleo_modules::{TakeMessage, TakeWriter};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The pool holds 2 s, so a poll this often never lets it run dry.
const POLL: Duration = Duration::from_millis(10);

/// A finished take, as the module's end of it says.
pub(crate) struct Take {
    pub node: NodeId,
    pub start: u32,
    pub steps: u32,
    pub pool_ran_out: bool,
    pub data: SampleData,
}

/// Starts the thread; the take goes to `done` when it ends. A recorder the module drops
/// without a take ends the thread with nothing sent.
pub(crate) fn start(
    node: NodeId,
    fs: f64,
    writer: TakeWriter,
    done: Sender<Take>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("take writer".into())
        .spawn(move || {
            if let Some(take) = collect(node, fs, writer) {
                // A song closed meanwhile has no receiver and no use for the take.
                let _ = done.send(take);
            }
        })
        .expect("a thread starts")
}

fn collect(node: NodeId, fs: f64, mut writer: TakeWriter) -> Option<Take> {
    // shortcut: the planes grow by doubling, up to twice a take's size at its end; size them
    // from the recording's length if long takes run short of memory.
    let (mut left, mut right) = (Vec::new(), Vec::new());
    loop {
        match writer.takes.pop() {
            Ok(TakeMessage::Block(block)) => {
                left.extend_from_slice(&block.left[..block.frames]);
                right.extend_from_slice(&block.right[..block.frames]);
                (writer.free.push(block))
                    .unwrap_or_else(|_| unreachable!("the free queue holds every block"));
            }
            Ok(TakeMessage::End {
                start,
                steps,
                pool_ran_out,
            }) => {
                let planes = Samples::F32([left.into(), right.into()].into());
                return Some(Take {
                    node,
                    start,
                    steps,
                    pool_ran_out,
                    data: SampleData::new(fs, Depth::Float, planes),
                });
            }
            Err(_) if (writer.takes.is_abandoned()) && (writer.takes.is_empty()) => return None,
            Err(_) => thread::sleep(POLL),
        }
    }
}
