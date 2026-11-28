// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The clipboard's text for the compositor's own fields (the command bar,
//! the voice key, voice settings): asked of its owner, read on a thread,
//! handed back in the event loop. The owner writes at its own pace, so the
//! main thread never waits for it.

use crate::state::NovaState;
use smithay::{reexports::calloop::channel, wayland::selection::data_device::request_data_device_client_selection};
use std::{io::Read, time::Duration};

/// How long a paste waits for the clipboard's owner to write its text: a
/// live app writes at once; a hung one is told, and the field stays as it was.
pub const PASTE_WAIT: Duration = Duration::from_secs(3);

/// Why a paste got no text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoText {
    /// Nothing offers text, it could not be asked or read, or what came is
    /// not UTF-8 text.
    Unavailable,
    /// The owner did not write within [`PASTE_WAIT`].
    Slow,
    /// More than the field takes.
    TooLong,
}

impl NovaState {
    /// Reads the clipboard's text, at most `max` bytes, and hands it to
    /// `done` in the event loop.
    pub fn read_clipboard_text(&mut self, max: usize, done: impl FnOnce(&mut NovaState, Result<String, NoText>) + 'static) {
        let Ok((reader, writer)) = std::os::unix::net::UnixStream::pair() else { return done(self, Err(NoText::Unavailable)) };
        let _ = reader.set_read_timeout(Some(PASTE_WAIT));
        if request_data_device_client_selection(&self.seat, "text/plain;charset=utf-8".into(), writer.into()).is_err() {
            return done(self, Err(NoText::Unavailable));
        }
        let (tx, rx) = channel::channel::<Result<String, NoText>>();
        let mut done = Some(done);
        let watched = self.loop_handle.insert_source(rx, move |event, _, state| {
            if let (channel::Event::Msg(text), Some(done)) = (event, done.take()) {
                done(state, text);
            }
        });
        if let Err(err) = watched {
            tracing::warn!(error = %err.error, "cannot watch the clipboard read");
            return;
        }
        let spawned = nova_panic::spawn("read-clipboard", move || {
            let _ = tx.send(read_text(reader, max));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to read the clipboard");
        }
    }
}

/// The text `reader` gives, at most `max` bytes. The length is judged on
/// bytes before they are read as UTF-8: the limit may cut a letter in two.
fn read_text(reader: impl Read, max: usize) -> Result<String, NoText> {
    let mut bytes = Vec::new();
    match reader.take(max as u64 + 1).read_to_end(&mut bytes) {
        Ok(_) if bytes.len() > max => Err(NoText::TooLong),
        Ok(_) => String::from_utf8(bytes).map_err(|_| NoText::Unavailable),
        Err(err) if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Err(NoText::Slow),
        Err(_) => Err(NoText::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_russian_text_is_too_long_whatever_letter_the_limit_cuts() {
        // 6000 bytes of two-byte letters: the limit falls inside one or between two.
        for max in [4096, 4097] {
            assert_eq!(read_text("я".repeat(3000).as_bytes(), max), Err(NoText::TooLong), "max {max}");
        }
        assert_eq!(read_text("я".repeat(3000).as_bytes(), 6000).as_deref(), Ok("я".repeat(3000).as_str()), "all of it fits");
    }

    #[test]
    fn bytes_that_are_not_text_are_no_text_and_a_silent_owner_is_slow() {
        assert_eq!(read_text(&[0xff, 0xfe, b'a'][..], 4096), Err(NoText::Unavailable), "not UTF-8: no text was offered");
        let (_writer, reader) = std::os::unix::net::UnixStream::pair().unwrap();
        reader.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
        assert_eq!(read_text(reader, 4096), Err(NoText::Slow), "the owner wrote nothing in time");
    }
}
