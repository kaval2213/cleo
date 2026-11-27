//! The engine as clock master and as clock slave over virtual MIDI ports, in real time.
// Windows has no virtual MIDI ports; its users check the clock through a loopback port.
#![cfg(not(target_os = "windows"))]

use cleo_engine::{Command, Engine, EngineSetup, Remote, SyncMode, SyncOut, Timeline};
use cleo_io::clock::{ClockMaster, ClockSlave, Heard, clock_stats};
use cleo_io::{MidiSender, input_ports, open_input, open_output, output_ports};
use std::thread;
use std::time::{Duration, Instant};

const FS: f64 = 48000.0;
const BLOCK: usize = 256;
const START: &[u8] = &[0xfa];
const CONTINUE: &[u8] = &[0xfb];
const STOP: &[u8] = &[0xfc];

/// An engine whose blocks run on the calling thread at the priority of a device's callback, so
/// macOS does not coalesce `play`'s sleeps; `play` must run on the same thread.
fn engine(mode: SyncMode, latency_ms: u8, tempo: u16) -> (Engine, Remote) {
    let _realtime =
        audio_thread_priority::promote_current_thread_to_real_time(BLOCK as u32, FS as u32);
    let (engine, mut remote) = Engine::new(EngineSetup {
        fs: FS,
        max_block: BLOCK,
        driver_inputs: 0,
        driver_outputs: 2,
        workers: 0,
        realtime: false,
    });
    remote.send(Command::Sync { mode, latency_ms });
    remote.send(Command::Timeline(Box::new(Timeline {
        tempo,
        ..Timeline::default()
    })));
    (engine, remote)
}

/// Plays the engine for `seconds` of blocks, each when a device would ask for it.
fn play(engine: &mut Engine, seconds: f64) {
    let mut outputs = vec![vec![0.0; BLOCK]; 2];
    let start = Instant::now();
    for block in 0..(seconds * FS / BLOCK as f64) as usize {
        let due = start + Duration::from_secs_f64((block * BLOCK) as f64 / FS);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
        let mut slices: Vec<&mut [f32]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
        engine.process(&[], &mut slices, BLOCK, Instant::now());
    }
}

/// A port name unique to the test and the run.
fn unique(test: &str) -> String {
    format!("cleo {test} {}", std::process::id())
}

/// The system's full name of the virtual port `name`, which may take a moment to be listed.
fn listed(ports: fn() -> Vec<String>, name: &str) -> String {
    for _ in 0..100 {
        if let Some(port) = ports().into_iter().find(|port| port.contains(name)) {
            return port;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("no port {name} in {:?}", ports());
}

/// The engine as master, sending through a `MidiSender` to a slave on a virtual port.
fn master(test: &str, latency_ms: u8, tempo: u16) -> (Engine, Remote, MidiSender, ClockSlave) {
    let name = unique(test);
    let slave = ClockSlave::virtual_port(&name).expect("a virtual input");
    let (engine, mut remote) = engine(SyncMode::Master, latency_ms, tempo);
    let out = remote.take_sync_out().expect("taken once");
    let sender = MidiSender::spawn(out, |out: SyncOut| (out.due, out.message.bytes()));
    let port = open_output(&listed(output_ports, &name)).expect("the slave's port opens");
    sender.set_outputs(vec![port]);
    (engine, remote, sender, slave)
}

/// What is not a clock.
fn transport(heard: &[Heard]) -> Vec<&[u8]> {
    heard
        .iter()
        .map(|message| &message.bytes[..])
        .filter(|bytes| *bytes != [0xf8])
        .collect()
}

#[test]
#[ignore = "real time over virtual MIDI ports"]
fn master_clock_reaches_a_slave_at_the_tempo_and_the_latency() {
    let (mut engine, mut remote, _sender, slave) = master("master", 30, 120);
    remote.send(Command::Play);
    let played = Instant::now();
    play(&mut engine, 1.0);
    remote.send(Command::Stop);
    play(&mut engine, 0.1);
    thread::sleep(Duration::from_millis(50));
    let heard = slave.take();
    assert_eq!(transport(&heard), [START, STOP]);
    assert_eq!(heard[0].bytes, START);
    let late = heard[0].at.duration_since(played);
    assert!(
        (Duration::from_millis(30)..Duration::from_millis(60)).contains(&late),
        "start sent the latency after the block that played, not {late:?}",
    );
    let stats = clock_stats(&heard).expect("clocks");
    assert!(stats.clocks.abs_diff(48) <= 2, "{stats:?}");
    assert!((stats.bpm - 120.0).abs() < 1.0, "{stats:?}");
    assert!(stats.jitter < Duration::from_millis(10), "{stats:?}");
}

#[test]
#[ignore = "real time over virtual MIDI ports"]
fn master_locate_and_loop_reach_a_slave() {
    let (mut engine, mut remote, _sender, slave) = master("loop", 0, 400);
    remote.send(Command::Loop {
        on: true,
        start: 1,
        end: 2,
    });
    remote.send(Command::Locate(1.0));
    play(&mut engine, 0.05);
    remote.send(Command::Play);
    // A bar at 400 BPM is 0.6 s.
    play(&mut engine, 0.9);
    remote.send(Command::Stop);
    play(&mut engine, 0.05);
    thread::sleep(Duration::from_millis(50));
    let heard = slave.take();
    let position = &[0xf2, 16, 0][..];
    assert_eq!(
        transport(&heard),
        [position, position, CONTINUE, STOP, position, CONTINUE, STOP],
        "a locate while stopped, play, the loop's jump, stop",
    );
    let bytes: Vec<&[u8]> = heard.iter().map(|message| &message.bytes[..]).collect();
    let continued = bytes
        .iter()
        .position(|&bytes| bytes == CONTINUE)
        .expect("continue");
    let jumped = bytes.iter().position(|&bytes| bytes == STOP).expect("stop");
    assert_eq!(
        jumped - continued - 1,
        96,
        "a clock at each of the bar's ticks"
    );
}

#[test]
#[ignore = "real time over virtual MIDI ports"]
fn engine_follows_a_master_clock() {
    let name = unique("slave");
    let master = ClockMaster::virtual_port(&name).expect("a virtual output");
    let (mut engine, mut remote) = engine(SyncMode::Slave, 0, 125);
    let (_, mut input) = remote.add_midi_input().expect("a port is free");
    let _port = open_input(&listed(input_ports, &name), move |at, bytes| {
        input.push(at, bytes);
    })
    .expect("the master's port opens");

    let started = Instant::now();
    master.start(120.0);
    play(&mut engine, 1.5);
    let transport = remote.transport();
    assert!(transport.playing());
    assert!(
        transport.tempo().abs_diff(120) <= 1,
        "{}",
        transport.tempo()
    );
    // 120 BPM is half a bar a second.
    let expected = started.elapsed().as_secs_f64() / 2.0;
    let position = transport.position();
    assert!(
        (position - expected).abs() < 0.05,
        "{position}, not {expected}"
    );

    master.stop();
    play(&mut engine, 0.2);
    assert!(!transport.playing());
    let stopped = transport.position();
    assert!(
        (stopped - position).abs() < 0.05,
        "{stopped}, not {position}"
    );

    master.song_position(32);
    let resumed = Instant::now();
    master.resume(120.0);
    play(&mut engine, 0.5);
    assert!(transport.playing());
    let expected = 2.0 + resumed.elapsed().as_secs_f64() / 2.0;
    let position = transport.position();
    assert!(
        (position - expected).abs() < 0.05,
        "{position}, not {expected}"
    );
}
