// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screen thread: feeds the keeper's copy of the screen with what the
//! programs wrote, off the way to foot. The pump never waits for it: when it
//! falls far behind (a flood faster than it parses), the oldest bytes are let
//! go and the copy picks up again from newer ones; only a redraw or a dump
//! waits for it to catch up.

use crate::screen::Screen;
use std::{
    fs::File,
    io::Write,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
};

/// Bytes waiting for the screen thread before newer ones are let go.
pub const BACKLOG: usize = 16 << 20;

pub enum ToScreen {
    Bytes(Vec<u8>),
    Resize(u16, u16),
    /// Whether a terminal shows the session (it answers the programs then).
    Attached(bool),
    /// Where answers go while nobody shows the session: the PTY.
    Master(File),
    Redraw(Sender<Vec<u8>>),
    Dump(usize, Sender<String>),
    Title(Sender<String>),
}

#[derive(Clone)]
pub struct Shadow {
    tx: Sender<ToScreen>,
    backlog: Arc<AtomicUsize>,
}

impl Shadow {
    pub fn start(cols: u16, rows: u16) -> Self {
        let (tx, rx) = mpsc::channel();
        let backlog = Arc::new(AtomicUsize::new(0));
        let b = backlog.clone();
        std::thread::Builder::new().name("screen".into()).spawn(move || run(Screen::new(cols, rows), rx, b)).expect("screen thread");
        Self { tx, backlog }
    }

    /// Hand over what the programs wrote; never waits.
    pub fn bytes(&self, data: Vec<u8>) {
        self.backlog.fetch_add(data.len(), Ordering::AcqRel);
        self.send(ToScreen::Bytes(data));
    }

    pub fn send(&self, msg: ToScreen) {
        let _ = self.tx.send(msg);
    }

    /// Ask the screen thread something; it answers after what came before.
    pub fn ask<T>(&self, msg: impl FnOnce(Sender<T>) -> ToScreen) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        self.send(msg(tx));
        rx.recv().ok()
    }
}

fn run(mut screen: Screen, rx: Receiver<ToScreen>, backlog: Arc<AtomicUsize>) {
    // Behind the pump and foot when the CPUs are busy: the copy is for later.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 10) };
    let mut attached = false;
    let mut lost = false;
    let mut master: Option<File> = None;
    for msg in rx {
        match msg {
            ToScreen::Bytes(data) => {
                // Far behind: skip to newer bytes, the end of a flood is
                // what the screen shows.
                if backlog.fetch_sub(data.len(), Ordering::AcqRel) > BACKLOG {
                    lost = true;
                    continue;
                }
                if std::mem::take(&mut lost) {
                    // Whatever escape sequence was cut, the copy goes on
                    // from plain text with plain colours.
                    screen.recover();
                }
                screen.feed(&data);
                let replies = screen.take_replies();
                if let (false, Some(m)) = (attached, master.as_mut()) {
                    if !replies.is_empty() {
                        let _ = m.write_all(&replies);
                    }
                }
            }
            ToScreen::Resize(cols, rows) => screen.resize(cols, rows),
            ToScreen::Attached(a) => attached = a,
            ToScreen::Master(m) => master = Some(m),
            ToScreen::Redraw(reply) => {
                let _ = reply.send(screen.redraw());
            }
            ToScreen::Dump(history, reply) => {
                let _ = reply.send(screen.text(history));
            }
            ToScreen::Title(reply) => {
                let _ = reply.send(screen.title());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_come_after_the_bytes_before_them() {
        let s = Shadow::start(20, 3);
        s.bytes(b"\x1b]2;make\x07hello".to_vec());
        assert_eq!(s.ask(|tx| ToScreen::Dump(0, tx)).unwrap(), "hello");
        assert_eq!(s.ask(ToScreen::Title).unwrap(), "make");
    }

    #[test]
    fn a_flood_never_waits_and_the_copy_goes_on() {
        let s = Shadow::start(20, 3);
        let chunk = vec![b'x'; 1 << 20];
        let t = std::time::Instant::now();
        for _ in 0..64 {
            s.bytes(chunk.clone());
        }
        assert!(t.elapsed() < std::time::Duration::from_millis(500), "handing over is not parsing");
        s.bytes(b"\x1b[2J\x1b[Hlast".to_vec());
        assert_eq!(s.ask(|tx| ToScreen::Dump(0, tx)).unwrap(), "last");
        assert!(s.backlog.load(Ordering::Acquire) == 0);
    }
}
