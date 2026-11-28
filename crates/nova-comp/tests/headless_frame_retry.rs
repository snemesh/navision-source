// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A headless frame that failed is tried again: `--frames` into a folder
//! that is not there fails every frame, and once the folder is made the
//! monitor draws on. It used to stay waiting for a vblank that never came
//! for the failed frame: nothing more was drawn, no client heard a frame
//! callback, a read-back waited for good.
//!
//! Needs a GPU or llvmpipe (`NOVA_SOFTWARE_RENDER=1`); skipped where the
//! compositor does not start.

use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{channel, Receiver},
    time::Duration,
};

/// A guard, not a wait: the compositor says each thing within a second or
/// two; a loaded runner building other crates may take many times that.
const GUARD: Duration = Duration::from_secs(120);

struct Comp {
    child: Child,
    dir: PathBuf,
    lines: Receiver<String>,
}

impl Comp {
    fn start() -> Comp {
        let dir = std::env::temp_dir().join(format!("nova-frame-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["rt", "cfg", "state", "data"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_nova-comp"))
            .args(["--backend", "headless", "--size", "800x600", "--frames"])
            .arg(dir.join("frames"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .env_remove("NOVA_COMP_SOCKET")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("NO_AT_BRIDGE", "1")
            .env("XDG_RUNTIME_DIR", dir.join("rt"))
            .env("XDG_CONFIG_HOME", dir.join("cfg"))
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("HOME", &dir)
            .env("NOVA_WAYLAND_SOCKET", "nova-frame-retry")
            .env("RUST_LOG", "info")
            .env("NO_COLOR", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, lines) = channel();
        for pipe in [Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(child.stderr.take().unwrap())] {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        Comp { child, dir, lines }
    }

    /// The log line that says `what`; `None` when the compositor ended first.
    fn hears(&self, what: &str) -> Option<String> {
        loop {
            match self.lines.recv_timeout(GUARD) {
                Ok(line) if line.contains(what) => return Some(line),
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("the compositor did not say «{what}» in {GUARD:?}"),
            }
        }
    }
}

impl Drop for Comp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_failed_headless_frame_is_tried_again() {
    let comp = Comp::start();
    if comp.hears("headless frame failed").is_none() {
        eprintln!("the headless compositor did not start here (no GPU, no llvmpipe): skipped");
        return;
    }
    // What failed the frames is put right: the try after it goes through.
    std::fs::create_dir_all(comp.dir.join("frames")).unwrap();
    assert!(comp.hears("headless frames are drawn again").is_some(), "the compositor ended instead of drawing the monitor again");
}
