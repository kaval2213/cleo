//! A clock master and a clock slave, as a drum machine or a sequencer would be on the other end
//! of a MIDI cable, for the synchronisation tests.

use crate::midi::{
    MidiError, MidiIn, MidiOut, open_input, open_output, promote_to_real_time, sleep_until,
};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CLOCK: u8 = 0xf8;

enum Order {
    Start(f64),
    Continue(f64),
    Stop,
    SongPosition(u16),
}

/// Sends start, continue, stop and song position when told, and 24 clocks a beat from start or
/// continue until stop.
pub struct ClockMaster {
    orders: Option<mpsc::Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

impl ClockMaster {
    /// To the output named `port`.
    pub fn open(port: &str) -> Result<Self, MidiError> {
        open_output(port).map(Self::new)
    }

    /// From a new port named `name`, which others open as an input.
    #[cfg(unix)]
    pub fn virtual_port(name: &str) -> Result<Self, MidiError> {
        crate::midi::virtual_output(name).map(Self::new)
    }

    fn new(mut output: MidiOut) -> Self {
        let (orders, taken) = mpsc::channel();
        let thread = thread::spawn(move || {
            promote_to_real_time();
            // The next clock's time and the time between clocks.
            let mut next: Option<(Instant, Duration)> = None;
            loop {
                let order = match next {
                    None => match taken.recv() {
                        Ok(order) => order,
                        Err(_) => return,
                    },
                    Some((at, period)) => {
                        sleep_until(at);
                        output.send(&[CLOCK]);
                        next = Some((at + period, period));
                        match taken.try_recv() {
                            Ok(order) => order,
                            Err(TryRecvError::Empty) => continue,
                            Err(TryRecvError::Disconnected) => return,
                        }
                    }
                };
                let clock = |bpm: f64| Some((Instant::now(), Duration::from_secs_f64(2.5 / bpm)));
                match order {
                    Order::Start(bpm) => {
                        output.send(&[0xfa]);
                        next = clock(bpm);
                    }
                    Order::Continue(bpm) => {
                        output.send(&[0xfb]);
                        next = clock(bpm);
                    }
                    Order::Stop => {
                        output.send(&[0xfc]);
                        next = None;
                    }
                    Order::SongPosition(sixteenths) => {
                        let low = (sixteenths & 0x7f) as u8;
                        let high = ((sixteenths >> 7) & 0x7f) as u8;
                        output.send(&[0xf2, low, high]);
                    }
                }
            }
        });
        Self {
            orders: Some(orders),
            thread: Some(thread),
        }
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            // The thread only ends when this is dropped.
            let _ = orders.send(order);
        }
    }

    /// Start, then the clocks at `bpm` from now.
    pub fn start(&self, bpm: f64) {
        self.order(Order::Start(bpm));
    }

    /// Continue, then the clocks at `bpm` from now.
    pub fn resume(&self, bpm: f64) {
        self.order(Order::Continue(bpm));
    }

    /// Stop, and no more clocks.
    pub fn stop(&self) {
        self.order(Order::Stop);
    }

    /// MIDI sixteenths from the song's start, 0–16383.
    pub fn song_position(&self, sixteenths: u16) {
        self.order(Order::SongPosition(sixteenths));
    }
}

impl Drop for ClockMaster {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A message a `ClockSlave` received, with the time it arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub at: Instant,
    pub bytes: Vec<u8>,
}

/// Keeps every message it receives.
pub struct ClockSlave {
    heard: Arc<Mutex<Vec<Heard>>>,
    _input: MidiIn,
}

impl ClockSlave {
    /// From the input named `port`.
    pub fn open(port: &str) -> Result<Self, MidiError> {
        let heard = Arc::default();
        let input = open_input(port, keep(&heard))?;
        Ok(Self {
            heard,
            _input: input,
        })
    }

    /// On a new port named `name`, which others open as an output.
    #[cfg(unix)]
    pub fn virtual_port(name: &str) -> Result<Self, MidiError> {
        let heard = Arc::default();
        let input = crate::midi::virtual_input(name, keep(&heard))?;
        Ok(Self {
            heard,
            _input: input,
        })
    }

    /// What arrived since the last call.
    pub fn take(&self) -> Vec<Heard> {
        std::mem::take(&mut self.heard.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn keep(heard: &Arc<Mutex<Vec<Heard>>>) -> impl FnMut(Instant, &[u8]) + Send + 'static {
    let heard = Arc::clone(heard);
    move |at, bytes| {
        let message = Heard {
            at,
            bytes: bytes.to_vec(),
        };
        heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message);
    }
}

/// The tempo and the steadiness of the clocks among `heard`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockStats {
    pub clocks: usize,
    /// From the first clock to the last.
    pub bpm: f64,
    /// The farthest a clock arrived from the even line through the first and the last.
    pub jitter: Duration,
}

/// `None` with fewer than two clocks.
pub fn clock_stats(heard: &[Heard]) -> Option<ClockStats> {
    let clocks: Vec<Instant> = heard
        .iter()
        .filter(|message| message.bytes == [CLOCK])
        .map(|message| message.at)
        .collect();
    let [first, .., last] = clocks[..] else {
        return None;
    };
    let period = last.duration_since(first).as_secs_f64() / (clocks.len() - 1) as f64;
    let jitter = clocks
        .iter()
        .enumerate()
        .map(|(i, at)| (at.duration_since(first).as_secs_f64() - i as f64 * period).abs())
        .fold(0.0, f64::max);
    Some(ClockStats {
        clocks: clocks.len(),
        bpm: 2.5 / period,
        jitter: Duration::from_secs_f64(jitter),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_measure_the_tempo_and_the_farthest_clock() {
        let start = Instant::now();
        let at = |ms: f64| Heard {
            at: start + Duration::from_secs_f64(ms / 1000.0),
            bytes: vec![CLOCK],
        };
        // 120 BPM is a clock every 20.8333 ms; the third is 1 ms late.
        let mut heard = vec![at(0.0), at(20.8333), at(42.6667), at(62.5)];
        heard.insert(
            1,
            Heard {
                at: start,
                bytes: vec![0xfa],
            },
        );
        let stats = clock_stats(&heard).expect("four clocks");
        assert_eq!(stats.clocks, 4);
        assert!((stats.bpm - 120.0).abs() < 0.01, "{}", stats.bpm);
        assert!(
            stats.jitter.as_secs_f64().mul_add(1000.0, -1.0).abs() < 0.001,
            "{:?}",
            stats.jitter
        );
        assert_eq!(clock_stats(&heard[..2]), None, "one clock");
    }
}
