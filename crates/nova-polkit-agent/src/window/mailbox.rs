// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's side of [`Prompt`]: the agent's thread posts what the
//! dialog must do, and the main thread takes it — waiting for the next
//! request while no window is open, or woken inside the open window's
//! event loop. Messages for a request that is not shown any more are
//! dropped; a new request waits for the window before it to close.

use nova_app::Waker;
use nova_polkit::prompt::{Answers, Prompt, View};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
};

/// What the agent asks of the dialog.
#[derive(Debug)]
pub enum Ui {
    /// Boxed: a view with its words is far larger than the other messages.
    Open(Box<View>, Answers),
    Retry(u64, String),
    Say(u64, String),
    Close(u64),
}

#[derive(Default)]
struct Inner {
    queue: VecDeque<Ui>,
    /// The open window's loop.
    waker: Option<Waker>,
    stopped: bool,
}

/// Between the agent's thread and the window.
#[derive(Default)]
pub struct Mailbox {
    inner: Mutex<Inner>,
    ready: Condvar,
}

impl Mailbox {
    fn post(&self, ui: Ui) {
        let Ok(mut inner) = self.inner.lock() else { return };
        inner.queue.push_back(ui);
        if let Some(wake) = &inner.waker {
            wake();
        }
        self.ready.notify_all();
    }

    /// The agent stops: the window closes and [`Self::next_request`] returns `None`.
    pub fn stop(&self) {
        let Ok(mut inner) = self.inner.lock() else { return };
        inner.stopped = true;
        if let Some(wake) = &inner.waker {
            wake();
        }
        self.ready.notify_all();
    }

    /// Sleeps until a request is to be shown (messages for closed
    /// requests before it are dropped); `None` once stopped.
    pub fn next_request(&self) -> Option<(View, Answers)> {
        let mut inner = self.inner.lock().ok()?;
        loop {
            if inner.stopped {
                return None;
            }
            while let Some(ui) = inner.queue.pop_front() {
                if let Ui::Open(view, answers) = ui {
                    return Some((*view, answers));
                }
            }
            inner = self.ready.wait(inner).ok()?;
        }
    }

    /// The open window wants to be woken for new messages (`None`: it closed).
    pub fn set_waker(&self, waker: Option<Waker>) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.waker = waker;
        }
    }

    /// Messages for the open window: everything before the next request,
    /// which stays for [`Self::next_request`]. Returns them and whether a
    /// next request waits (the window should then close).
    pub fn take(&self) -> (Vec<Ui>, bool) {
        let Ok(mut inner) = self.inner.lock() else { return (Vec::new(), true) };
        let mut out = Vec::new();
        while let Some(ui) = inner.queue.pop_front() {
            if matches!(ui, Ui::Open(..)) {
                inner.queue.push_front(ui);
                return (out, true);
            }
            out.push(ui);
        }
        (out, inner.stopped)
    }
}

/// The dialog as a NovaOS window, driven through a [`Mailbox`].
pub struct WindowPrompt(pub Arc<Mailbox>);

impl Prompt for WindowPrompt {
    fn open(&mut self, view: View, answers: Answers) {
        self.0.post(Ui::Open(Box::new(view), answers));
    }

    fn retry(&mut self, id: u64, message: &str) {
        self.0.post(Ui::Retry(id, message.to_owned()));
    }

    fn say(&mut self, id: u64, message: &str) {
        self.0.post(Ui::Say(id, message.to_owned()));
    }

    fn close(&mut self, id: u64) {
        self.0.post(Ui::Close(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_polkit::{actions::Text, driver, prompt::Words};

    fn view(id: u64) -> View {
        View { id, text: Text::default(), user: "u".into(), action_id: "a".into(), words: Words::admin("u") }
    }

    /// Answers whose channel nobody reads.
    fn answers(id: u64) -> Answers {
        let (tx, rx) = driver::channel();
        std::mem::forget(rx);
        Answers::new(id, tx)
    }

    #[test]
    fn a_new_request_waits_for_the_open_window_to_close() {
        let mb = Mailbox::default();
        mb.post(Ui::Open(Box::new(view(1)), answers(1)));
        assert_eq!(mb.next_request().map(|(v, _)| v.id), Some(1));
        mb.post(Ui::Retry(1, "Неверный пароль".into()));
        mb.post(Ui::Close(1));
        mb.post(Ui::Open(Box::new(view(2)), answers(2)));
        mb.post(Ui::Close(2));
        let (msgs, next) = mb.take();
        assert_eq!(msgs.len(), 2, "retry and close of request 1");
        assert!(next, "request 2 waits");
        assert_eq!(mb.next_request().map(|(v, _)| v.id), Some(2));
        let (msgs, next) = mb.take();
        assert!(matches!(msgs[..], [Ui::Close(2)]) && !next);
    }

    #[test]
    fn stopping_ends_the_wait_and_closes_the_window() {
        let mb = Arc::new(Mailbox::default());
        let waiter = {
            let mb = mb.clone();
            std::thread::spawn(move || mb.next_request().is_none())
        };
        std::thread::sleep(std::time::Duration::from_millis(20));
        mb.stop();
        assert!(waiter.join().unwrap());
        assert!(mb.take().1, "an open window closes");
    }

    #[test]
    fn stale_messages_before_a_request_are_dropped() {
        let mb = Mailbox::default();
        mb.post(Ui::Close(7));
        mb.post(Ui::Open(Box::new(view(8)), answers(8)));
        assert_eq!(mb.next_request().map(|(v, _)| v.id), Some(8));
    }
}
