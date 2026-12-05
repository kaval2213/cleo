//! The take writer: a thread for each armed Memoria that moves its take's blocks off the audio
//! thread to the model and gives each block back to the pool.

use cleo_engine::NodeId;
use cleo_modules::{TakeMessage, TakeWriter};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The pool holds 2 s, so a poll this often never lets it run dry.
const POLL: Duration = Duration::from_millis(10);

/// What a take writer sends the model about its Memoria's take.
pub(crate) enum Written {
    /// The take's next frames, with the song sixteenth of its frame 0 and the sixteenths it has
    /// recorded so far, the last one partly.
    Frames {
        node: NodeId,
        start: u32,
        steps: u32,
        left: Vec<f32>,
        right: Vec<f32>,
    },
    /// The take ended; the free blocks ran out first.
    End { node: NodeId, pool_ran_out: bool },
    /// The module dropped the recorder: a take under way is lost.
    Dropped(NodeId),
}

/// Starts the thread, which ends after the take's end or the recorder's drop.
pub(crate) fn start(node: NodeId, mut writer: TakeWriter, sent: Sender<Written>) -> JoinHandle<()> {
    thread::Builder::new()
        .name("take writer".into())
        .spawn(move || {
            loop {
                let written = match writer.takes.pop() {
                    Ok(TakeMessage::Block(block)) => {
                        let frames = Written::Frames {
                            node,
                            start: block.start,
                            steps: block.steps,
                            left: block.left[..block.frames].to_vec(),
                            right: block.right[..block.frames].to_vec(),
                        };
                        (writer.free.push(block))
                            .unwrap_or_else(|_| unreachable!("the free queue holds every block"));
                        frames
                    }
                    Ok(TakeMessage::End { pool_ran_out }) => Written::End { node, pool_ran_out },
                    Err(_) if (writer.takes.is_abandoned()) && (writer.takes.is_empty()) => {
                        Written::Dropped(node)
                    }
                    Err(_) => {
                        thread::sleep(POLL);
                        continue;
                    }
                };
                let last = !matches!(written, Written::Frames { .. });
                // A song closed meanwhile has no receiver and no use for the take.
                if (sent.send(written).is_err()) || last {
                    return;
                }
            }
        })
        .expect("a thread starts")
}
