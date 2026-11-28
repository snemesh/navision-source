// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's archive of a chat or a dispatcher with work in its tree, as
//! a model: «×» or «В архив» takes everything under it to the archive, and
//! work there — a turn, an approval waiting, a schedule — is not cut short
//! unasked ([`nova_agent::at_work`]). The press opens a card ([`Asking`]):
//! «Под ним работают 3 задачи. Убрать в архив вместе с ними?», who works
//! and why, «Оставить» and «В архив»; only «В архив» archives, with the
//! work. Esc, «Оставить» or a press beside it leaves everything as it was.
//!
//! What the window sees itself (a turn, an approval, a schedule) opens the
//! card at once; the service has the last word — a close it refuses
//! ([`nova_agent::wire::Message::AtWork`]: a start being resolved, a place
//! in a queue the window does not see) brings the chat back and opens the
//! card with what the service said.

use crate::io::Req;
use crate::words::archive as w;
use crate::BrainApp;
use nova_agent::at_work::{seen_at_work, under, Why, Working};

/// At most this many of those at work are named on the card; the rest
/// are counted («и ещё 4»): the card stays a card, not a list page.
const NAMED: usize = 5;

/// The card, and the chats sent to the archive meanwhile: a refusal of the
/// service brings its chat back to the list (it left it at once), named as
/// it was. Each is forgotten once the list says it is gone.
#[derive(Default)]
pub struct Card {
    asking: Option<Asking>,
    left: std::collections::HashMap<u64, crate::SessionInfo>,
}

impl Card {
    /// The list says these are gone: archived, nothing to bring back.
    pub(crate) fn gone(&mut self, removed: &[u64]) {
        self.left.retain(|id, _| !removed.contains(id));
    }
}

/// The card that asks before archiving work.
#[derive(Debug, Clone, PartialEq)]
pub struct Asking {
    pub id: u64,
    /// The name as the lists show it.
    pub title: String,
    /// Sessions going with it (it included).
    pub going: usize,
    pub working: Vec<Working>,
    /// Where the card stands (the press that opened it); `None`: over the body.
    pub at: Option<(f32, f32)>,
}

impl Asking {
    /// Those at work under it, not it.
    fn under_working(&self) -> usize {
        self.working.iter().filter(|k| k.id != self.id).count()
    }

    /// The card's question: «Под ним работают 3 задачи. Убрать в архив вместе с ними?».
    pub fn question(&self) -> String {
        match self.under_working() {
            0 => w::ask_working(&self.title),
            n => w::ask_under(&crate::words::tidy::tasks(n)),
        }
    }

    /// What goes and who works, one line each, as the card lists them.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![match self.going {
            0 | 1 => w::going_alone(&self.title),
            n => w::going_with(&self.title, &crate::words::tidy::tasks(n - 1)),
        }];
        for k in self.working.iter().take(NAMED) {
            let name = match k.id == self.id {
                true => self.title.clone(),
                false => nova_agent::archive_ask::named(&nova_agent::archive_ask::Asked { id: k.id, title: k.title.clone() }),
            };
            out.push(match k.why {
                Why::Turn => w::works(&name),
                Why::Waits => w::waits(&name),
                Why::Repeats => w::repeats(&name),
                Why::Resumes => w::resumes(&name),
            });
        }
        if self.working.len() > NAMED {
            out.push(w::and_more(self.working.len() - NAMED));
        }
        out
    }
}

/// The name a card gives a chat.
fn shown(title: &str) -> String {
    if title.trim().is_empty() { crate::title::untitled().to_string() } else { crate::title::shown(title) }
}

impl BrainApp {
    /// The card that asks before archiving work, while it is open.
    pub fn archive_asking(&self) -> Option<&Asking> {
        self.archive_work.asking.as_ref()
    }

    /// The user's «×» or «В архив» on session `id`: archived with everything
    /// under it, or, with work in that tree, the card first.
    pub fn close(&mut self, id: u64) {
        self.close_at(id, None);
    }

    /// [`BrainApp::close`], its card standing at `at`.
    pub fn close_at(&mut self, id: u64, at: Option<(f32, f32)>) {
        match self.seen_working(id) {
            Some((going, working)) => {
                let title = shown(&self.sessions.iter().find(|s| s.id == id).map(|s| s.title.clone()).unwrap_or_default());
                self.archive_work.asking = Some(Asking { id, title, going, working, at });
            }
            None => self.close_now(id, false),
        }
    }

    /// «В архив» on the card: the tree goes, its work with it.
    pub fn archive_confirm(&mut self) {
        if let Some(a) = self.archive_work.asking.take() {
            self.close_now(a.id, true);
        }
    }

    /// «Оставить», Esc or a press beside the card: nothing goes.
    pub fn archive_cancel(&mut self) {
        self.archive_work.asking = None;
    }

    /// The service kept session `id`'s tree: `working` work in it, of
    /// `going` sessions. The chat comes back and the card asks.
    pub(crate) fn at_work_kept(&mut self, id: u64, going: usize, working: Vec<Working>) {
        let left = self.archive_work.left.remove(&id);
        let title = shown(left.as_ref().map_or("", |s| s.title.as_str()));
        // Back in the list: the followed list tells nothing of a close the service did not do.
        if let Some(s) = left.filter(|_| !self.sessions.iter().any(|s| s.id == id)) {
            self.sessions.push(s);
        }
        self.note = None;
        self.archive_work.asking = Some(Asking { id, title, going, working, at: None });
        self.refresh();
    }

    /// Session `id` leaves the list now; the service is asked to archive it
    /// with its tree (`with_work`: the user said so on the card).
    fn close_now(&mut self, id: u64, with_work: bool) {
        self.note_archived(id);
        if let Some(s) = self.sessions.iter().find(|s| s.id == id) {
            self.archive_work.left.insert(id, s.clone());
        }
        // The next chat is where this one was ([`crate::aim`]).
        let place = self.current.filter(|&c| c == id).map(|_| self.next_place());
        self.sessions.retain(|s| s.id != id);
        if let Some(place) = place {
            self.start_new_in(place);
        }
        self.ask(Req::Close { id, with_work });
    }

    /// What the window itself sees at work in `id`'s tree: how many go and
    /// who works; `None`: nothing it sees.
    fn seen_working(&self, id: u64) -> Option<(usize, Vec<Working>)> {
        let tree: Vec<u64> = std::iter::once(id).chain(under(&self.sessions, id)).collect();
        let working: Vec<Working> = tree
            .iter()
            .filter_map(|k| self.sessions.iter().find(|s| s.id == *k))
            .filter_map(|s| seen_at_work(s).map(|why| Working { id: s.id, title: s.title.clone(), why }))
            .collect();
        (!working.is_empty()).then_some((tree.len(), working))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat, Provider, Role, SessionInfo, State};
    use std::sync::mpsc::Receiver;

    fn app() -> (BrainApp, Receiver<crate::io::Asked>) {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/p".into(), profile: None };
        // Nothing here waits for the window's threads: the requests are tapped, never sent.
        let woke = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wake: crate::Waker = std::sync::Arc::new(move || {
            woke.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let mut a = BrainApp::new("/nonexistent/nova-brain-archive-work.sock".into(), chat, wake);
        let asked = a.tap_requests();
        (a, asked)
    }

    /// The closes asked of the service since the last look.
    fn closes(asked: &Receiver<crate::io::Asked>) -> Vec<(u64, bool)> {
        asked.try_iter().filter_map(|(r, _)| match r {
            Req::Close { id, with_work } => Some((id, with_work)),
            _ => None,
        }).collect()
    }

    fn chat(id: u64, parent: Option<u64>, state: State) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: format!("Ч{id}"), state, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn work_under_asks_first_and_only_the_cards_press_archives_it() {
        let (mut a, asked) = app();
        a.sessions = vec![chat(1, None, State::Idle), chat(2, Some(1), State::Working), chat(3, Some(2), State::Waiting), chat(4, Some(1), State::Idle), chat(9, None, State::Idle)];
        a.close(1);
        let card = a.archive_asking().cloned().expect("asked first");
        assert_eq!((card.going, card.working.len()), (4, 2));
        assert_eq!(card.question(), "Под ним работают 2 задачи. Убрать в архив вместе с ними?");
        assert!(card.lines().iter().any(|l| l == "3 «Ч3» ждёт вашего ответа"), "{:?}", card.lines());
        assert_eq!(a.sessions.len(), 5, "nothing left the list");
        assert!(closes(&asked).is_empty(), "nor was asked to");
        a.archive_cancel();
        assert!(a.archive_asking().is_none() && a.sessions.len() == 5, "«Оставить» leaves it");
        a.close(1);
        a.archive_confirm();
        assert!(a.archive_asking().is_none());
        assert!(!a.sessions.iter().any(|s| s.id == 1), "«В архив»: it goes");
        assert_eq!(closes(&asked), [(1, true)], "with its work");
        a.close(9);
        assert!(a.archive_asking().is_none(), "nothing at work: no card");
        assert_eq!(closes(&asked), [(9, false)]);
    }

    #[test]
    fn a_close_the_service_keeps_brings_the_chat_back_with_the_card() {
        let (mut a, _asked) = app();
        a.sessions = vec![chat(1, None, State::Idle)];
        a.close(1);
        assert!(a.sessions.is_empty());
        a.at_work_kept(1, 2, vec![Working { id: 2, title: String::new(), why: Why::Turn }]);
        let card = a.archive_asking().cloned().expect("the service's card");
        assert_eq!(card.title, "Ч1");
        assert_eq!(card.lines()[1], "2 работает: ход прервётся");
        assert!(a.note().is_none(), "not said to be archived");
    }

    /// Ревью-2: с живым списком службы чат, архив которого служба отклонила
    /// (`AtWork`), должен вернуться в список — карточка спрашивает о нём.
    #[test]
    fn review2_a_kept_close_brings_the_chat_back_while_the_list_is_followed() {
        let (mut a, _asked) = app();
        a.heard_listing(Some(nova_agent::watch::Listing::Whole { sessions: vec![chat(1, None, State::Idle)], limits: vec![] }));
        a.close(1);
        assert!(a.sessions.is_empty(), "the chat leaves at once");
        a.at_work_kept(1, 2, vec![Working { id: 2, title: String::new(), why: Why::Turn }]);
        // The worker answers the window's `refresh()` with the service's list, the chat in it.
        a.on_res(crate::io::Res::Sessions(vec![chat(1, None, State::Idle)], vec![]));
        assert!(a.archive_asking().is_some(), "the card asks");
        assert!(a.sessions.iter().any(|s| s.id == 1), "the kept chat is back in the sidebar: {:?}", a.sessions.iter().map(|s| s.id).collect::<Vec<_>>());
    }
}
