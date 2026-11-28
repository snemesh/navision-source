// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Handing the AI arrow's answer on to Помощник: the answer and the
//! picture's path typed into a chat, for the user to read and send
//! (Помощник's agent reads the picture by its path) — the chat the picture
//! came from when Помощник opened it here (`--chat`), else a new one. The
//! compositor opens the chat; the request goes on a thread, and the answer
//! wakes the window.

use nova_app::Waker;
use std::sync::{mpsc, Arc};

/// Whoever opens Помощник with a question.
pub trait Assistant: Send + Sync {
    fn ask(&self, question: String) -> Result<(), String>;
}

/// Помощник through the compositor's socket, as Files' «Спросить» opens
/// it: in chat `session` when the picture is of one, else a new chat.
#[derive(Default)]
pub struct Compositor {
    pub session: Option<u64>,
}

impl Compositor {
    fn request(&self, question: String) -> nova_ipc::Request {
        match self.session {
            Some(session) => nova_ipc::Request::AskIn { session, question },
            None => nova_ipc::Request::Ask { question, cwd: None },
        }
    }
}

impl Assistant for Compositor {
    fn ask(&self, question: String) -> Result<(), String> {
        let mut client = nova_ipc::Client::connect_to(&nova_ipc::socket_path()).map_err(|e| e.to_string())?;
        client.act(&self.request(question)).map_err(|e| e.to_string())
    }
}

pub struct Handoff {
    assistant: Arc<dyn Assistant>,
    pending: Option<mpsc::Receiver<Result<(), String>>>,
}

impl Default for Handoff {
    fn default() -> Self {
        Self::new(Arc::new(Compositor::default()))
    }
}

impl Handoff {
    pub fn new(assistant: Arc<dyn Assistant>) -> Self {
        Self { assistant, pending: None }
    }

    /// Open a chat with `question`; [`Self::poll`] tells how it went.
    pub fn send(&mut self, question: String, waker: &Waker) {
        let (tx, rx) = mpsc::channel();
        let (assistant, waker) = (self.assistant.clone(), waker.clone());
        let spawned = std::thread::Builder::new().name("nova-shot-handoff".into()).spawn(move || {
            let _ = tx.send(assistant.ask(question));
            waker();
        });
        match spawned {
            Ok(_) => self.pending = Some(rx),
            Err(err) => tracing::warn!(%err, "cannot hand the answer on"),
        }
    }

    /// How the last [`Self::send`] went, once it did.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        let done = self.pending.as_ref()?.try_recv().ok()?;
        self.pending = None;
        Some(done)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Помощник that keeps what it was asked.
    #[derive(Default)]
    pub(crate) struct Kept(pub Mutex<Vec<String>>);

    impl Assistant for Kept {
        fn ask(&self, question: String) -> Result<(), String> {
            self.0.lock().unwrap().push(question);
            Ok(())
        }
    }

    #[test]
    fn a_picture_of_a_chat_goes_back_to_that_chat() {
        let back = Compositor { session: Some(12) }.request("Кнопка съехала".into());
        assert_eq!(back, nova_ipc::Request::AskIn { session: 12, question: "Кнопка съехала".into() });
        let new = Compositor::default().request("Что тут?".into());
        assert_eq!(new, nova_ipc::Request::Ask { question: "Что тут?".into(), cwd: None });
    }

    #[test]
    fn the_question_goes_on_a_thread_and_the_answer_comes_back() {
        let kept = Arc::new(Kept::default());
        let mut h = Handoff::new(kept.clone());
        assert!(h.poll().is_none(), "nothing sent");
        h.send("Кнопка съехала".into(), &(Arc::new(|| {}) as Waker));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut done = None;
        while done.is_none() && std::time::Instant::now() < until {
            done = h.poll();
        }
        assert_eq!(done, Some(Ok(())));
        assert_eq!(*kept.0.lock().unwrap(), ["Кнопка съехала"]);
    }
}
