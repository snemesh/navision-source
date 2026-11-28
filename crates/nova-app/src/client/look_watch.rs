// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Following the look: the settings file it is read from, and the clock
//! that turns light and dark. The file is read on a short thread of its
//! own when it changes, never on the window's; changes that come while a
//! read is on its way cost one more read after it, not one each.

use super::Client;
use crate::look;
use smithay_client_toolkit::reexports::calloop::{
    self,
    channel::{self, Sender},
    generic::Generic,
    timer::{TimeoutAction, Timer},
    Interest, PostAction,
};
use std::{cell::Cell, os::fd::OwnedFd, path::Path, rc::Rc};

/// Where the read of the settings file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    Idle,
    Busy,
    /// Busy, and the file changed again since the read began.
    Again,
}

impl Reading {
    /// The file changed: true when a read must start now.
    fn changed(self) -> (Reading, bool) {
        match self {
            Reading::Idle => (Reading::Busy, true),
            Reading::Busy | Reading::Again => (Reading::Again, false),
        }
    }

    /// A read came in: true when another must start.
    fn read(self) -> (Reading, bool) {
        match self {
            Reading::Again => (Reading::Busy, true),
            Reading::Idle | Reading::Busy => (Reading::Idle, false),
        }
    }
}

impl Client {
    /// Follow the look and light or dark: the settings file and the clock.
    pub(super) fn watch_look(&mut self) {
        if let Some(fd) = look::watch(&self.settings) {
            self.watch_settings(fd);
        }
        let until = look::local_hour().1;
        let _ = self.handle.insert_source(Timer::from_duration(until), |_, _, c: &mut Client| {
            c.update_mode();
            TimeoutAction::ToDuration(look::local_hour().1)
        });
    }

    /// The settings file's folder is watched on `fd`; what is read of the
    /// file comes back over a channel.
    fn watch_settings(&mut self, fd: OwnedFd) {
        let (tx, rx) = channel::channel::<String>();
        let reading = Rc::new(Cell::new(Reading::Idle));
        let path = self.settings.clone();
        let (state, again, again_path) = (reading.clone(), tx.clone(), path.clone());
        let inserted = self.handle.insert_source(rx, move |event, _, c: &mut Client| {
            let channel::Event::Msg(text) = event else { return };
            if c.looks.reread(&text, look::local_hour().0) {
                c.dirty = true;
            }
            c.follow_zoom(&text);
            c.call(|app, cx| app.settings_changed(cx));
            let (next, start) = state.get().read();
            state.set(next);
            if start {
                read(&again_path, &again, &state);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot follow the theme");
            return;
        }
        let source = Generic::new(fd, Interest::READ, calloop::Mode::Level);
        let inserted = self.handle.insert_source(source, move |_, fd: &mut calloop::generic::NoIoDrop<OwnedFd>, _: &mut Client| {
            look::drain(fd);
            let (next, start) = reading.get().changed();
            reading.set(next);
            if start {
                read(&path, &tx, &reading);
            }
            Ok(PostAction::Continue)
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot watch the theme");
        }
    }

    fn update_mode(&mut self) {
        if self.looks.at(look::local_hour().0) {
            self.dirty = true;
        }
    }
}

/// Read `path` on a thread of its own and send the text to `tx`; without a
/// thread, nothing is read and the next change tries again.
fn read(path: &Path, tx: &Sender<String>, reading: &Cell<Reading>) {
    let (path, tx) = (path.to_owned(), tx.clone());
    let spawned = std::thread::Builder::new().name("nova-app-look".into()).spawn(move || {
        let _ = tx.send(std::fs::read_to_string(&path).unwrap_or_default());
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot read the theme's settings");
        reading.set(Reading::Idle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_during_a_read_cost_one_more_read() {
        let (r, start) = Reading::Idle.changed();
        assert_eq!((r, start), (Reading::Busy, true));
        let (r, start) = r.changed();
        assert_eq!((r, start), (Reading::Again, false));
        let (r, start) = r.changed();
        assert_eq!((r, start), (Reading::Again, false), "many changes, one read after");
        let (r, start) = r.read();
        assert_eq!((r, start), (Reading::Busy, true));
        assert_eq!(r.read(), (Reading::Idle, false));
    }
}
