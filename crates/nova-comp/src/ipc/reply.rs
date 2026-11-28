// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A control socket reply made off the main thread: sent once, and when the
//! work making it panics ([`nova_panic::spawn`]), an error is sent instead, so
//! the client is told rather than left waiting for good.

use nova_ipc::Message;
use smithay::reexports::calloop::channel::Sender;

/// The reply client `id` waits for, to send through the replies channel.
pub(super) struct Reply {
    replies: Sender<(u64, Message)>,
    id: u64,
    /// What it was for, in the error a panic sends.
    what: &'static str,
    sent: bool,
}

impl Reply {
    pub(super) fn new(replies: Sender<(u64, Message)>, id: u64, what: &'static str) -> Self {
        Self { replies, id, what, sent: false }
    }

    pub(super) fn send(mut self, msg: Message) {
        self.sent = true;
        let _ = self.replies.send((self.id, msg));
    }
}

impl Drop for Reply {
    /// Dropped unsent while its thread unwinds: the work panicked. Dropped
    /// unsent otherwise (the work was refused before it started), the
    /// refusal is the reply and nothing more is sent.
    fn drop(&mut self) {
        if !self.sent && std::thread::panicking() {
            let _ = self.replies.send((self.id, Message::Error { message: format!("{}: NovaOS failed doing it", self.what) }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::reexports::calloop::channel;

    #[test]
    fn sent_once() {
        let (tx, rx) = channel::channel();
        Reply::new(tx, 3, "test").send(Message::Ok);
        assert!(matches!(rx.recv(), Ok((3, Message::Ok))));
        assert!(rx.recv().is_err(), "nothing more");
    }

    #[test]
    fn dropped_unsent_by_a_refusal_sends_nothing() {
        let (tx, rx) = channel::channel();
        drop(Reply::new(tx, 3, "test"));
        assert!(rx.recv().is_err());
    }

    #[test]
    fn a_panicking_worker_sends_an_error() {
        let (tx, rx) = channel::channel();
        let reply = Reply::new(tx, 5, "screenshot");
        nova_panic::spawn("test-reply", move || {
            let _reply = reply;
            panic!("the encoder broke");
        })
        .unwrap()
        .join()
        .unwrap();
        match rx.recv() {
            Ok((5, Message::Error { message })) => assert!(message.starts_with("screenshot:"), "{message}"),
            other => panic!("an error reply, not {:?}", other.map(|(id, _)| id)),
        }
        assert!(rx.recv().is_err(), "one reply only");
    }
}
