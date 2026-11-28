// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Memory pressure from the kernel: a thread sleeps on a PSI trigger
//! (`/proc/pressure/memory`) and speaks up when memory runs short.
//!
//! The trigger fires when tasks stalled on memory for 0.5 s within 2 s (an
//! unprivileged trigger needs a window that is a multiple of 2 s), at most
//! once per window. Nothing polls: the thread waits in `poll(2)` with no
//! timeout. Without PSI (an old kernel, `psi=0`) it says so once and ends.

use std::{
    fs::OpenOptions,
    io::{self, Write},
    os::unix::{fs::OpenOptionsExt, io::AsRawFd},
};

const PSI: &str = "/proc/pressure/memory";
/// 500 ms of stall within a 2 s window.
const TRIGGER: &[u8] = b"some 500000 2000000\0";

/// Call `tell` on every trigger, until it returns false.
pub fn watch(tell: impl Fn() -> bool + Send + 'static) {
    let file = match OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(PSI).and_then(|mut f| f.write_all(TRIGGER).map(|()| f)) {
        Ok(file) => file,
        Err(err) => {
            tracing::info!(%err, "no memory pressure triggers ({PSI}): unused journals are unloaded only when sessions sleep");
            return;
        }
    };
    let spawned = std::thread::Builder::new().name("nova-agentd-memory".into()).spawn(move || {
        let mut fd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLPRI, revents: 0 };
        loop {
            // SAFETY: one valid pollfd, owned by `file`, which outlives the loop.
            let n = unsafe { libc::poll(&mut fd, 1, -1) };
            if n < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                tracing::warn!(err = %io::Error::last_os_error(), "memory pressure trigger failed");
                return;
            }
            if fd.revents & libc::POLLERR != 0 {
                tracing::warn!("memory pressure trigger is gone");
                return;
            }
            if fd.revents & libc::POLLPRI != 0 && !tell() {
                return;
            }
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot watch memory pressure");
    }
}
