//! `RTKit` (through the realtime features) sets `RLIMIT_RTTIME`'s soft limit to one buffer's
//! time, and a realtime thread that runs that long without blocking (an overload) gets
//! `SIGXCPU`, whose default action ends the process and loses the unsaved song. Ignored, an
//! overload plays on as xruns; only a hang reaches the hard limit's `SIGKILL`.
#![expect(unsafe_code, reason = "the signal's disposition is set through libc")]

/// For the whole process: the audio callbacks and the engine's workers alike.
pub(crate) fn ignore() {
    // SAFETY: `SIG_IGN` installs no handler, so no code runs in a signal context; `signal` only
    // replaces the process's disposition of `SIGXCPU`, which nothing else in Cleo sets.
    unsafe {
        libc::signal(libc::SIGXCPU, libc::SIG_IGN);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_ignored_sigxcpu_leaves_the_process_running() {
        super::ignore();
        // SAFETY: `raise` sends the signal to this thread; its disposition is ignore.
        let sent = unsafe { libc::raise(libc::SIGXCPU) };
        assert_eq!(sent, 0, "the signal was sent, and the test still runs");
    }
}
