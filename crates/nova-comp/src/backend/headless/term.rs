// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! SIGTERM ends a headless NovaOS the way its deadline (`--after`) does:
//! the event loop stops and NovaOS exits through its own end — the agents'
//! folder and lock marks removed, its state saved. That is how a check
//! closes the desk it is done with, at the event it waited for, instead of
//! a deadline guessed in advance; without it SIGTERM killed the process
//! with all of that left behind. Only the headless backend: a monitor's
//! session is ended by its supervisor.
//!
//! The handler only writes a byte to a pipe (async-signal-safe); the loop
//! reads the pipe as any other source. Nothing runs until a signal comes.

use anyhow::Context;
use smithay::reexports::calloop::{generic::Generic, Interest, LoopHandle, Mode, PostAction};
use std::{
    os::fd::{FromRawFd, OwnedFd},
    sync::atomic::{AtomicI32, Ordering},
};

/// The pipe's writing end, for the handler; -1 until it is made.
static WAKE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_term(_: libc::c_int) {
    let fd = WAKE.load(Ordering::Relaxed);
    if fd >= 0 {
        // Safety: write(2) is async-signal-safe; the byte is a static's.
        unsafe { libc::write(fd, [1u8].as_ptr().cast(), 1) };
    }
}

/// From now on SIGTERM calls `stop` (which stops `handle`'s loop) on the
/// loop's thread.
pub(super) fn stop_on_term<S: 'static>(handle: &LoopHandle<'static, S>, mut stop: impl FnMut(&mut S) + 'static) -> anyhow::Result<()> {
    let mut fds = [0; 2];
    // Safety: `fds` is two ints, as pipe2 wants.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        return Err(std::io::Error::last_os_error()).context("a pipe for SIGTERM");
    }
    // Safety: pipe2 just made it, and nothing else owns it. The writing end
    // stays open for the process's life: the handler may run at any time.
    let read = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    WAKE.store(fds[1], Ordering::Relaxed);
    // Safety: a zeroed sigaction with a handler that only writes to a pipe.
    unsafe {
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = on_term as *const () as libc::sighandler_t;
        act.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut act.sa_mask);
        if libc::sigaction(libc::SIGTERM, &act, std::ptr::null_mut()) != 0 {
            return Err(std::io::Error::last_os_error()).context("SIGTERM's handler");
        }
    }
    handle
        .insert_source(Generic::new(read, Interest::READ, Mode::Level), move |_, _, state| {
            tracing::info!("SIGTERM: ending");
            stop(state);
            Ok(PostAction::Remove)
        })
        .map_err(|e| anyhow::anyhow!("SIGTERM's source: {}", e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::stop_on_term;
    use smithay::reexports::calloop::EventLoop;
    use std::time::Duration;

    #[test]
    fn sigterm_stops_the_loop_instead_of_the_process() {
        let mut event_loop: EventLoop<'static, bool> = EventLoop::try_new().unwrap();
        stop_on_term(&event_loop.handle(), |stopped: &mut bool| *stopped = true).unwrap();
        // Safety: raise(3) on this process; the handler only writes to a pipe.
        unsafe { libc::raise(libc::SIGTERM) };
        let mut stopped = false;
        // The byte is in the pipe already: the dispatch returns at once, the
        // limit only ends a test whose source never fires.
        event_loop.dispatch(Duration::from_secs(5), &mut stopped).unwrap();
        // The test runner gets its own SIGTERM back.
        // Safety: restoring the default disposition.
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_DFL) };
        assert!(stopped, "the loop heard SIGTERM and the process lived on");
    }
}
