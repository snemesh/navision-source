// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the composer asks of the service beside the chat, as Claude Code's:
//! «/btw вопрос» — a question on the side, answered by a copy of the chat's
//! conversation on a card over the composer and kept nowhere — and, once a
//! turn ends here, a guess of the next message, shown in the empty composer
//! (Tab takes it, Enter sends it). Each is asked on a connection and a
//! thread of its own ([`ask`]), gone with its answer: the worker that shows
//! the chat never waits for a model. Nothing is asked by itself but the
//! guess, and only after a turn the window saw end.
//!
//! «Вернуть в чат», as T3 Code's «Bring back»: an answer that came goes to
//! the chat with the user's next message there ([`nova_agent::aside`]);
//! till then its card stands folded over the composer, saying so, and ×
//! takes it back.

use crate::BrainApp;
pub use nova_agent::aside::Carried;
use nova_agent::{
    client::Client,
    wire::{Message, Request},
    Waker,
};
use std::{
    path::PathBuf,
    sync::mpsc::{channel, Receiver},
};

/// A question on the side and its answer.
#[derive(Debug)]
pub struct Aside {
    pub chat: u64,
    pub question: String,
    /// `None` while it is being answered; an error says why there is none.
    pub answer: Option<Result<String, String>>,
    /// «Вернуть в чат» was pressed: the answer goes with the next message.
    pub carried: bool,
    rx: Option<Receiver<Result<String, String>>>,
}

/// The guess of the next message in one chat.
#[derive(Debug, Default)]
struct Next {
    chat: u64,
    text: String,
    rx: Option<Receiver<Result<String, String>>>,
}

/// The composer's side questions.
#[derive(Debug, Default)]
pub struct Side {
    socket: PathBuf,
    pub aside: Option<Aside>,
    next: Next,
    /// «Итог» of each chat summed up ([`crate::summary`]).
    pub summaries: crate::summary::Summaries,
}

impl Side {
    pub fn new(socket: PathBuf) -> Side {
        Side { socket, ..Side::default() }
    }

    /// The service's socket the side questions go to.
    pub(crate) fn socket(&self) -> PathBuf {
        self.socket.clone()
    }
}

/// `request` on a connection of its own to the service at `socket`; its
/// [`Message::Said`] (or why there is none) comes on the receiver, and
/// `wake` wakes the window then.
pub(crate) fn ask(socket: PathBuf, request: Request, wake: Waker) -> Receiver<Result<String, String>> {
    let (tx, rx) = channel();
    let spawned = nova_jobs::spawn("nova-brain-side", wake, {
        let tx = tx.clone();
        move || {
            let said = Client::connect(&socket, None).and_then(|(mut client, _)| client.request(&request)).map_err(|e| e.to_string()).and_then(|m| match m {
                Message::Said { text } => Ok(text),
                other => Err(format!("unexpected reply: {other:?}")),
            });
            let _ = tx.send(said);
        }
    });
    if let Err(err) = spawned {
        let _ = tx.send(Err(err.to_string()));
    }
    rx
}

/// The question of `/btw вопрос` typed in the draft; `None` for any other
/// draft (`/btwx` too).
pub fn btw(draft: &str) -> Option<&str> {
    let rest = draft.trim_start().strip_prefix("/btw")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

impl BrainApp {
    /// Ask `question` on the side of the chat shown; the card shows it at once.
    pub fn aside(&mut self, question: &str) {
        let Some(chat) = self.current else {
            self.status = Some(crate::words::composer::aside_needs_chat().into());
            return;
        };
        let side = &mut self.composer.side;
        let rx = ask(side.socket(), Request::Aside { id: chat, text: question.into() }, self.wake.clone());
        side.aside = Some(Aside { chat, question: question.into(), answer: None, carried: false, rx: Some(rx) });
    }

    /// The side question of the chat shown, if any.
    pub fn shown_aside(&self) -> Option<&Aside> {
        self.composer.side.aside.as_ref().filter(|a| Some(a.chat) == self.current)
    }

    /// × or Esc on the card: its answer is not waited for any more, nor
    /// brought back.
    pub fn close_aside(&mut self) {
        self.composer.side.aside = None;
    }

    /// «Вернуть в чат»: the answer shown goes to its chat with the next
    /// message there; nothing while there is none.
    pub fn carry_aside(&mut self) {
        if let Some(a) = self.composer.side.aside.as_mut().filter(|a| matches!(a.answer, Some(Ok(_)))) {
            a.carried = true;
        }
    }

    /// The answer brought back to chat `id`, taken for the message that
    /// goes now: the card goes with it.
    pub(crate) fn take_carried(&mut self, id: u64) -> Option<nova_agent::aside::Carried> {
        let side = &mut self.composer.side;
        let a = side.aside.as_ref().filter(|a| a.carried && a.chat == id)?;
        let carried = match &a.answer {
            Some(Ok(answer)) => nova_agent::aside::Carried::new(&a.question, answer),
            _ => return None,
        };
        side.aside = None;
        Some(carried)
    }

    /// The turn of the chat shown ended here: guess what is said next.
    pub(crate) fn want_next(&mut self, chat: u64) {
        let side = &mut self.composer.side;
        let rx = ask(side.socket(), Request::Next { id: chat }, self.wake.clone());
        side.next = Next { chat, text: String::new(), rx: Some(rx) };
    }

    /// The guess shown in the empty composer: the chat shown's, while
    /// nothing is typed or given and its agent rests.
    pub fn next_prompt(&self) -> Option<&str> {
        let next = &self.composer.side.next;
        let empty = self.composer.draft.text().is_empty() && self.composer.attachments.is_empty() && self.composer.preedit.is_empty();
        (Some(next.chat) == self.current && !next.text.is_empty() && empty && !self.working()).then_some(next.text.as_str())
    }

    /// → or Tab: the guess becomes the draft, to send or to change; false when
    /// none is shown.
    pub fn take_next(&mut self) -> bool {
        if self.next_prompt().is_none() {
            return false;
        }
        let text = std::mem::take(&mut self.composer.side.next.text);
        self.composer.draft.type_text(&text);
        true
    }

    /// A message went or the chat changed: the guess is no longer for it.
    pub(crate) fn drop_next(&mut self) {
        self.composer.side.next = Next::default();
    }

    /// Answers that came; true when one did.
    pub(crate) fn take_side(&mut self) -> bool {
        let side = &mut self.composer.side;
        let mut news = false;
        if let Some(a) = side.aside.as_mut() {
            if let Some(answer) = a.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
                a.answer = Some(answer.map(|t| t.trim().to_string()));
                a.rx = None;
                news = true;
            }
        }
        if let Some(said) = side.next.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            // No guess, or the service could not make one: the placeholder stays.
            side.next.text = said.unwrap_or_default();
            side.next.rx = None;
            news = true;
        }
        news |= side.summaries.take();
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat, Provider};

    #[test]
    fn btw_takes_its_question_and_nothing_else() {
        assert_eq!(btw("/btw а что такое PTY?"), Some("а что такое PTY?"));
        assert_eq!(btw("  /btw\n  почему так "), Some("почему так"));
        assert_eq!(btw("/btw"), Some(""));
        assert_eq!(btw("/btwx"), None);
        assert_eq!(btw("скажи /btw"), None);
    }

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-aside-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    /// Waits for the side thread's answer (no service: an error, at once).
    fn settle(a: &mut BrainApp) {
        nova_jobs::rest(&a.wake);
        assert!(a.take_side(), "no answer from the side thread");
    }

    #[test]
    fn a_side_question_waits_on_its_card_and_says_why_when_it_got_no_answer() {
        let mut a = app();
        a.aside("почему?");
        assert!(a.shown_aside().is_none() && a.status.is_some(), "no chat open: nothing to ask");
        a.current = Some(4);
        a.aside("почему?");
        assert_eq!(a.shown_aside().map(|s| (s.question.as_str(), s.answer.is_none())), Some(("почему?", true)), "waiting");
        settle(&mut a);
        assert!(matches!(a.shown_aside().unwrap().answer, Some(Err(_))), "no service: why");
        a.current = Some(5);
        assert!(a.shown_aside().is_none(), "another chat's card is not shown");
        a.current = Some(4);
        a.close_aside();
        assert!(a.shown_aside().is_none());
    }

    #[test]
    fn an_answer_brought_back_goes_with_the_next_message_of_its_chat_only() {
        let mut a = app();
        a.current = Some(4);
        a.aside("что такое PTY?");
        a.carry_aside();
        assert!(!a.shown_aside().unwrap().carried, "no answer yet: nothing to bring back");
        a.composer.side.aside.as_mut().unwrap().answer = Some(Ok("Псевдотерминал.".into()));
        a.carry_aside();
        assert_eq!(a.take_carried(5), None, "another chat's message does not take it");
        let c = a.take_carried(4).unwrap();
        assert_eq!((c.question.as_str(), c.answer.as_str()), ("что такое PTY?", "Псевдотерминал."));
        assert!(a.shown_aside().is_none() && a.take_carried(4).is_none(), "it went once, and its card with it");
    }

    #[test]
    fn the_guess_shows_in_the_empty_composer_and_tab_takes_it() {
        let mut a = app();
        a.current = Some(4);
        a.composer.side.next = Next { chat: 4, text: "запусти тесты".into(), rx: None };
        assert_eq!(a.next_prompt(), Some("запусти тесты"));
        a.composer.draft.type_text("з");
        assert_eq!(a.next_prompt(), None, "typing hides it");
        a.composer.draft = crate::Draft::default();
        assert!(a.take_next());
        assert_eq!(a.composer.draft.text(), "запусти тесты");
        assert!(!a.take_next() && a.next_prompt().is_none(), "taken once");
        a.want_next(4);
        settle(&mut a);
        assert_eq!(a.composer.side.next.text, "", "no service: no guess, nothing said");
    }
}
