// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Files window's side of Quick Look's own window: it starts
//! `nova-files --look` when Space asks for it, tells it what is under the
//! cursor, takes the arrows pressed over there as its own, and hears when
//! it was closed. The other side is [`crate::look`].

use super::{file_mods, FilesWindow};
use crate::look::{key_of, Said};
use nova_app::Cx;
use nova_files::Key;
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
};

/// The running window. Dropped, its stdin ends and it closes itself.
pub struct Link {
    child: Option<Child>,
    stdin: ChildStdin,
    said: Receiver<Said>,
    /// What it was last told to show.
    shown: Option<PathBuf>,
}

impl Drop for Link {
    fn drop(&mut self) {
        // Reaped off the event loop: it may first save where it stood.
        if let Some(mut child) = self.child.take() {
            std::thread::spawn(move || child.wait());
        }
    }
}

impl Link {
    fn start(waker: nova_app::Waker) -> std::io::Result<Link> {
        let mut child = Command::new(std::env::current_exe()?).arg("--look").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        };
        let (tx, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(key) = key_of(&line) {
                    let _ = tx.send(Said::Key(key));
                    waker();
                }
            }
            let _ = tx.send(Said::Closed);
            waker();
        });
        Ok(Link { child: Some(child), stdin, said, shown: None })
    }
}

impl FilesWindow {
    /// Quick Look opens as a window of its own from now on.
    pub fn look_apart(&mut self) {
        self.app.look_apart = true;
    }

    /// Bring Quick Look's window in line with the list: open, closed, and
    /// showing the item under the cursor.
    pub(super) fn look_sync(&mut self) {
        if !self.app.look_apart {
            return;
        }
        if !self.app.quicklook {
            self.look = None;
            return;
        }
        if self.look.is_none() {
            match Link::start(self.waker.clone()) {
                Ok(link) => self.look = Some(link),
                Err(err) => {
                    // The panel over the list still shows it.
                    tracing::warn!(%err, "no window for Quick Look");
                    self.app.look_apart = false;
                    return;
                }
            }
        }
        let path = self.app.quicklook_entry().map(|e| e.path.clone());
        let Some((link, path)) = self.look.as_mut().zip(path) else { return };
        if link.shown.as_ref() != Some(&path) {
            let line = path.as_os_str().as_encoded_bytes();
            // A name with a line break in it has no line of its own to go in.
            if !line.contains(&b'\n') {
                let _ = link.stdin.write_all(line).and_then(|()| link.stdin.write_all(b"\n")).and_then(|()| link.stdin.flush());
            }
            link.shown = Some(path);
        }
    }

    /// What Quick Look's window said since the last time.
    pub(super) fn look_answers(&mut self, cx: &mut Cx) {
        let mut keys: Vec<Key> = Vec::new();
        let mut closed = false;
        if let Some(link) = &self.look {
            while let Ok(said) = link.said.try_recv() {
                match said {
                    Said::Key(key) => keys.push(key),
                    Said::Closed => closed = true,
                }
            }
        }
        if closed {
            self.look = None;
            self.app.quicklook = false;
            cx.redraw();
        }
        for key in keys {
            let effect = self.app.key(key, file_mods(Default::default()));
            self.effect(cx, effect);
            cx.redraw();
        }
        // This window may be covered and draw nothing while the other is used.
        self.look_sync();
    }
}

