//! Plays a 440 Hz sine on the default output, echoes the default input to it, and prints the
//! rate, block size, latency and xruns each second. Use headphones: the echo can howl.
//!
//! `cargo run -p cleo-io --example tone -- [block frames, 256] [rate, 48000]`

use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cleo_io::{Audio, Cpal, Device, StreamEvent, StreamRequest, Streams};

#[derive(Default)]
struct Shown {
    output_latency_frames: AtomicUsize,
    round_trip_frames: AtomicUsize,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let block_frames = args.next().map_or(Ok(256), |arg| arg.parse())?;
    let rate = args.next().map_or(Ok(48000), |arg| arg.parse())?;
    for device in Cpal.devices() {
        println!(
            "{} {:?} ({}): {} in, {} out, rates {:?} (default {:?}), blocks {:?}",
            device.host,
            device.name,
            device.id,
            device.inputs,
            device.outputs,
            device.rates,
            device.default_rate,
            device.block_frames,
        );
    }
    let shown = Arc::new(Shown::default());
    let mut request = StreamRequest {
        host: None,
        output: Device::Default,
        input: Some(Device::Default),
        rate,
        block_frames,
    };
    let streams = match Cpal.open(&request, tone(rate, &shown)) {
        Ok(streams) => streams,
        Err(error) => {
            println!("with input: {error}; without");
            request.input = None;
            Cpal.open(&request, tone(rate, &shown))?
        }
    };
    report(&streams, &shown);
    Ok(())
}

fn tone(rate: u32, shown: &Arc<Shown>) -> cleo_io::Process {
    let shown = Arc::clone(shown);
    let step = 440.0 / f64::from(rate);
    let mut phase = 0.0_f64;
    Box::new(move |inputs, outputs, frames, timing| {
        shown
            .output_latency_frames
            .store(timing.output_latency_frames, Ordering::Relaxed);
        shown
            .round_trip_frames
            .store(timing.round_trip_frames, Ordering::Relaxed);
        for frame in 0..frames {
            let tone = (0.1 * (phase * TAU).sin()) as f32;
            phase = (phase + step).fract();
            for (channel, output) in outputs.iter_mut().enumerate() {
                let echo = match inputs.len() {
                    0 => 0.0,
                    1 => inputs[0][frame],
                    _ => inputs.get(channel).map_or(0.0, |input| input[frame]),
                };
                output[frame] = tone + echo;
            }
        }
    })
}

fn report(streams: &Streams, shown: &Shown) {
    let ms = |frames: usize| frames as f64 * 1000.0 / f64::from(streams.rate);
    println!(
        "{} Hz, block {}, {} in, {} out; Ctrl+C ends",
        streams.rate, streams.block_frames, streams.inputs, streams.outputs,
    );
    loop {
        std::thread::sleep(Duration::from_secs(1));
        for event in streams.events() {
            match event {
                StreamEvent::RealtimeDenied(reason) => println!("realtime refused: {reason}"),
                StreamEvent::Lost(reason) => {
                    println!("stream lost: {reason}");
                    return;
                }
                StreamEvent::Error(reason) => println!("error: {reason}"),
            }
        }
        let output = shown.output_latency_frames.load(Ordering::Relaxed);
        let round_trip = shown.round_trip_frames.load(Ordering::Relaxed);
        println!(
            "output latency {output} frames ({:.1} ms), round trip {round_trip} frames ({:.1} ms), xruns {}",
            ms(output),
            ms(round_trip),
            streams.xruns(),
        );
    }
}
