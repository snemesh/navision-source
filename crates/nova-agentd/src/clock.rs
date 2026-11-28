// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wall clock's jumps: a thread sleeps on a timer the kernel cancels
//! whenever the clock is set, and speaks up then. The clock is set when
//! someone sets it (the user, NTP's step) and when the machine wakes from
//! sleep, which is the jump that matters here: the hub waits for its
//! deadlines on the monotonic clock, and that one stands still while the
//! machine sleeps, so «Отложить до 9:00», a daily run and going on after
//! the limit would come late by as long as the sleep was.
//!
//! Nothing polls: the timer is set to a moment that never comes, and the
//! thread waits in `read(2)`.

use std::{
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
};

/// Call `tell` every time the wall clock jumps, until it returns false.
pub fn watch(tell: impl Fn() -> bool + Send + 'static) {
    // SAFETY: no pointers; the result is checked before it is owned.
    let fd = unsafe { libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC) };
    if fd < 0 {
        return tracing::warn!(err = %io::Error::last_os_error(), "cannot watch the wall clock: what is due after a sleep waits for the next message");
    }
    // SAFETY: a descriptor just made, owned by nobody else.
    let timer = unsafe { OwnedFd::from_raw_fd(fd) };
    let spawned = std::thread::Builder::new().name("nova-agentd-clock".into()).spawn(move || loop {
        if let Err(err) = arm(&timer) {
            return tracing::warn!(%err, "the wall clock's timer cannot be set");
        }
        let mut fired = 0u64;
        // SAFETY: eight writable bytes, as a timer's read needs.
        let n = unsafe { libc::read(timer.as_raw_fd(), (&mut fired as *mut u64).cast(), 8) };
        if n >= 0 {
            // The moment that never comes came: wait for it again.
            continue;
        }
        let err = io::Error::last_os_error();
        match err.raw_os_error() {
            Some(libc::ECANCELED) => {
                if !tell() {
                    return;
                }
            }
            Some(libc::EINTR) => {}
            _ => return tracing::warn!(%err, "the wall clock's timer failed"),
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot watch the wall clock");
    }
}

/// Set the timer to the end of time, cancelled when the clock is set.
fn arm(timer: &OwnedFd) -> io::Result<()> {
    let never = libc::timespec { tv_sec: libc::time_t::MAX, tv_nsec: 0 };
    let spec = libc::itimerspec { it_interval: libc::timespec { tv_sec: 0, tv_nsec: 0 }, it_value: never };
    let flags = libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET;
    // SAFETY: a valid descriptor and a valid spec; no old value is asked for.
    match unsafe { libc::timerfd_settime(timer.as_raw_fd(), flags, &spec, std::ptr::null_mut()) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timer_is_set_and_waits() {
        // SAFETY: as in `watch`.
        let fd = unsafe { libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC | libc::TFD_NONBLOCK) };
        assert!(fd >= 0);
        // SAFETY: a descriptor just made.
        let timer = unsafe { OwnedFd::from_raw_fd(fd) };
        arm(&timer).unwrap();
        let mut fired = 0u64;
        // SAFETY: eight writable bytes.
        let n = unsafe { libc::read(timer.as_raw_fd(), (&mut fired as *mut u64).cast(), 8) };
        assert_eq!((n, io::Error::last_os_error().kind()), (-1, io::ErrorKind::WouldBlock), "nothing to read: the clock did not jump");
    }
}
