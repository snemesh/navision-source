// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A program on its scene socket (untrusted: `nova-remoted/src/app.rs`)
//! that sends descriptors with messages that carry none does not grow its
//! reader's descriptor table, and the next `Bitmap` gets its own memfd,
//! not a stale one (`Inbox::take_fd`).

use nova_remote_feed::{
    app::{Pixels, ToDaemon},
    conn::Filled,
    Inbox, Outbox,
};
use std::{
    io,
    os::fd::{AsFd, AsRawFd, OwnedFd},
    os::unix::net::UnixStream,
};

fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd").unwrap().count()
}

/// Pump `out` into `inbox` until everything went, handing each whole
/// message to `each` as the daemon reads it.
fn pump(out: &mut Outbox, a: &UnixStream, b: &UnixStream, inbox: &mut Inbox, mut each: impl FnMut(&mut Inbox, ToDaemon)) {
    loop {
        let done = out.flush(a.as_fd()).unwrap();
        loop {
            match inbox.fill(b.as_fd()) {
                Ok(Filled::Bytes(_)) => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                other => panic!("{other:?}"),
            }
        }
        while let Some(msg) = inbox.read::<ToDaemon>() {
            each(inbox, msg.unwrap());
        }
        if done {
            return;
        }
    }
}

#[test]
fn descriptors_that_come_with_other_messages_do_not_pile_up() {
    let (program, daemon) = UnixStream::pair().unwrap();
    program.set_nonblocking(true).unwrap();
    daemon.set_nonblocking(true).unwrap();
    let spare: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
    let mut out = Outbox::default();
    let mut inbox = Inbox::default();
    let before = open_fds();
    const SENT: usize = 500;
    for i in 0..SENT {
        out.push(&ToDaemon::Forget { id: i as u64 }, Some(spare.try_clone().unwrap())).unwrap();
        // Flush as we go, so the program's own table does not fill.
        pump(&mut out, &program, &daemon, &mut inbox, |inbox, msg| {
            // As the daemon does: a descriptor is taken only for a Bitmap.
            if matches!(msg, ToDaemon::Bitmap { .. }) {
                inbox.take_fd();
            }
        });
    }
    let kept = open_fds().saturating_sub(before);
    // Then a real bitmap with its own sealed memfd.
    let mut px = Pixels::create(1, 1).unwrap();
    px.pixels_mut().fill(7);
    let memfd = px.seal().unwrap();
    let ino = rustix::fs::fstat(&memfd).unwrap().st_ino;
    out.push(&ToDaemon::Bitmap { id: 1, w: 1, h: 1 }, Some(memfd)).unwrap();
    let mut got = None;
    pump(&mut out, &program, &daemon, &mut inbox, |inbox, msg| {
        if matches!(msg, ToDaemon::Bitmap { .. }) {
            got = inbox.take_fd();
        }
    });
    let got = got.expect("a descriptor for the bitmap");
    let got_ino = rustix::fs::fstat(&got).unwrap().st_ino;
    eprintln!("descriptors kept by the daemon's Inbox after {SENT} messages that carry none for it: {kept}; bitmap got fd {} (its memfd: {})", got.as_raw_fd(), got_ino == ino);
    assert!(kept < 16, "the daemon's Inbox kept {kept} descriptors that came with messages that carry none (no bound per program)");
    assert_eq!(got_ino, ino, "the Bitmap got a stale descriptor, not the memfd sent with it");
}
