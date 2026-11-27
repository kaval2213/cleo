//! Runs the clock master on one MIDI output and the clock slave on one input, joined by a
//! loopback port, and prints the tempo the slave measures and the clocks' jitter each second.
//!
//! `cargo run -p cleo-io --features test-util --example clock -- <out port> <in port> [bpm, 400]
//! [seconds, 60]`; without ports it lists them.

use std::thread;
use std::time::Duration;

use cleo_io::clock::{ClockMaster, ClockSlave, clock_stats};
use cleo_io::{input_ports, output_ports};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(out), Some(input)) = (args.next(), args.next()) else {
        println!("outputs: {:?}", output_ports());
        println!("inputs: {:?}", input_ports());
        return Ok(());
    };
    let bpm: f64 = args.next().map_or(Ok(400.0), |arg| arg.parse())?;
    let seconds: u32 = args.next().map_or(Ok(60), |arg| arg.parse())?;
    let slave = ClockSlave::open(&input)?;
    let master = ClockMaster::open(&out)?;
    master.start(bpm);
    let mut heard = Vec::new();
    for second in 1..=seconds {
        thread::sleep(Duration::from_secs(1));
        heard.extend(slave.take());
        if let Some(stats) = clock_stats(&heard) {
            println!(
                "{second:3} s: {} clocks, {:.3} BPM, jitter {:.3} ms",
                stats.clocks,
                stats.bpm,
                stats.jitter.as_secs_f64() * 1000.0,
            );
        } else {
            println!("{second:3} s: no clocks");
        }
    }
    master.stop();
    Ok(())
}
