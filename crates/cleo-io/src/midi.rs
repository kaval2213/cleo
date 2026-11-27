use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use rtrb::Consumer;
use std::fmt;
use std::sync::mpsc::{self, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CLIENT: &str = "Cleo";
// shortcut: the sender looks at its queue this often while it is empty, so a message due sooner
// than that after it is queued goes up to this late; wake the sender from the engine if heard.
const POLL: Duration = Duration::from_millis(1);

/// The system's MIDI inputs by name, the name `open_input` takes.
pub fn input_ports() -> Vec<String> {
    MidiInput::new(CLIENT).map_or_else(
        |_| Vec::new(),
        |midi| {
            let ports = midi.ports();
            ports
                .iter()
                .filter_map(|port| midi.port_name(port).ok())
                .collect()
        },
    )
}

/// The system's MIDI outputs by name, the name `open_output` takes.
pub fn output_ports() -> Vec<String> {
    MidiOutput::new(CLIENT).map_or_else(
        |_| Vec::new(),
        |midi| {
            let ports = midi.ports();
            ports
                .iter()
                .filter_map(|port| midi.port_name(port).ok())
                .collect()
        },
    )
}

/// An open input; dropping it closes the port.
pub struct MidiIn {
    _connection: MidiInputConnection<()>,
}

/// Opens the input named `name`; `receive` gets each message with the time it arrived, on the
/// backend's thread. System exclusive and active sensing are not passed on.
pub fn open_input(
    name: &str,
    receive: impl FnMut(Instant, &[u8]) + Send + 'static,
) -> Result<MidiIn, MidiError> {
    let midi = midi_input()?;
    let port = midi
        .ports()
        .into_iter()
        .find(|port| midi.port_name(port).is_ok_and(|port| port == name))
        .ok_or_else(|| MidiError::NoPort(name.to_owned()))?;
    let connection = midi
        .connect(&port, CLIENT, stamped(receive), ())
        .map_err(|error| MidiError::System(error.to_string()))?;
    Ok(MidiIn {
        _connection: connection,
    })
}

fn midi_input() -> Result<MidiInput, MidiError> {
    let mut midi = MidiInput::new(CLIENT).map_err(|error| MidiError::System(error.to_string()))?;
    midi.ignore(Ignore::SysexAndActiveSense);
    Ok(midi)
}

/// midir's own time stamp counts from a point of each backend; an `Instant` is the engine's
/// clock.
fn stamped(
    mut receive: impl FnMut(Instant, &[u8]) + Send + 'static,
) -> impl FnMut(u64, &[u8], &mut ()) + Send + 'static {
    move |_, bytes, ()| receive(Instant::now(), bytes)
}

/// An open output.
pub struct MidiOut {
    connection: MidiOutputConnection,
}

impl MidiOut {
    pub(crate) fn send(&mut self, bytes: &[u8]) {
        // A port gone since it opened fails each send, as a pulled cable would.
        let _ = self.connection.send(bytes);
    }
}

/// Opens the output named `name`.
pub fn open_output(name: &str) -> Result<MidiOut, MidiError> {
    let midi = MidiOutput::new(CLIENT).map_err(|error| MidiError::System(error.to_string()))?;
    let port = midi
        .ports()
        .into_iter()
        .find(|port| midi.port_name(port).is_ok_and(|port| port == name))
        .ok_or_else(|| MidiError::NoPort(name.to_owned()))?;
    let connection = midi
        .connect(&port, CLIENT)
        .map_err(|error| MidiError::System(error.to_string()))?;
    Ok(MidiOut { connection })
}

/// A new input port other programs send to, named `name`.
#[cfg(all(unix, feature = "test-util"))]
pub(crate) fn virtual_input(
    name: &str,
    receive: impl FnMut(Instant, &[u8]) + Send + 'static,
) -> Result<MidiIn, MidiError> {
    use midir::os::unix::VirtualInput;
    let connection = midi_input()?
        .create_virtual(name, stamped(receive), ())
        .map_err(|error| MidiError::System(error.to_string()))?;
    Ok(MidiIn {
        _connection: connection,
    })
}

/// A new output port other programs listen to, named `name`.
#[cfg(all(unix, feature = "test-util"))]
pub(crate) fn virtual_output(name: &str) -> Result<MidiOut, MidiError> {
    use midir::os::unix::VirtualOutput;
    let connection = MidiOutput::new(CLIENT)
        .map_err(|error| MidiError::System(error.to_string()))?
        .create_virtual(name)
        .map_err(|error| MidiError::System(error.to_string()))?;
    Ok(MidiOut { connection })
}

/// The thread that sends timed messages, each when it is due, to every checked output; dropping
/// it ends the thread and closes the outputs.
pub struct MidiSender {
    outputs: Option<mpsc::Sender<Vec<MidiOut>>>,
    thread: Option<JoinHandle<()>>,
}

impl MidiSender {
    /// Sends what `queue` holds, in its order; `wire` gives a message's due time and its bytes
    /// with how many of them.
    pub fn spawn<T: Send + 'static>(
        mut queue: Consumer<T>,
        mut wire: impl FnMut(T) -> (Instant, ([u8; 3], usize)) + Send + 'static,
    ) -> Self {
        let (outputs, checked) = mpsc::channel();
        let thread = thread::spawn(move || {
            promote_to_real_time();
            let mut sending: Vec<MidiOut> = Vec::new();
            loop {
                match checked.try_recv() {
                    Ok(outputs) => sending = outputs,
                    Err(TryRecvError::Disconnected) => return,
                    Err(TryRecvError::Empty) => {}
                }
                let Ok(message) = queue.pop() else {
                    thread::sleep(POLL);
                    continue;
                };
                let (due, (bytes, length)) = wire(message);
                sleep_until(due);
                for output in &mut sending {
                    output.send(&bytes[..length]);
                }
            }
        });
        Self {
            outputs: Some(outputs),
            thread: Some(thread),
        }
    }

    /// The checked outputs, replacing the earlier ones, which close.
    pub fn set_outputs(&self, outputs: Vec<MidiOut>) {
        if let Some(sender) = &self.outputs {
            // The thread only ends when this is dropped.
            let _ = sender.send(outputs);
        }
    }
}

impl Drop for MidiSender {
    fn drop(&mut self) {
        self.outputs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Makes the calling thread's sleeps end on time: macOS coalesces the timers of a process with
/// no window, or a hidden one, by tens of milliseconds, but not a time-constraint thread's.
pub(crate) fn promote_to_real_time() {
    // shortcut: a refused priority leaves the thread at normal priority unreported; report it
    // like the audio callback's `RealtimeDenied` if users see a late clock from it.
    // 0 frames: the library's default slice, 50 ms; the thread sleeps between messages.
    let _ = audio_thread_priority::promote_current_thread_to_real_time(0, 48000);
}

pub(crate) fn sleep_until(due: Instant) {
    if let Some(wait) = due.checked_duration_since(Instant::now()) {
        thread::sleep(wait);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MidiError {
    NoPort(String),
    /// The system's reason.
    System(String),
}

impl fmt::Display for MidiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPort(name) => write!(f, "no MIDI port {name}"),
            Self::System(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for MidiError {}
