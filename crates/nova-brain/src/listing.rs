// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's sessions as the service tells them: a watching connection
//! of its own ([`nova_agent::watch::sessions`]) brings the whole list, then
//! every session opened, changed or closed anywhere — another window,
//! `nova-ctl agent`, the dispatcher's tasks — and [`BrainApp::take_listing`]
//! applies it on the window's thread without waiting.
//!
//! While that connection is live it alone sets the list: the answers to
//! [`Req::List`](crate::io::Req::List), which come on the worker's
//! connection and may be older than a change already applied, give only
//! the accounts' limits. While it is not (the service restarting, or an
//! older service that does not know it) the window lists as before, and
//! the next connection starts from the whole list again.
//!
//! A chat opened elsewhere comes in without taking the selection; the
//! shown chat closed elsewhere leaves the window on a new chat, as closing
//! it here does — also when it closed while the service was away.
//!
//! A whole list is the service back: when the journal's connection was
//! lost and the worker stopped waiting for it ([`crate::io`]'s
//! `COME_BACK`), it is asked for again at once (#1140). So the window
//! reconnects by the event of the service listening again, however long it
//! was away, not by a count of seconds.

use crate::BrainApp;
use nova_agent::{listed, watch::Listing, Waker};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};

/// The followed list's connection.
pub struct Follow {
    rx: Receiver<Option<Listing>>,
    /// The service told the whole list on this connection: it sets the
    /// list from now on.
    pub(crate) live: bool,
}

impl Follow {
    /// Follow the service at `socket`; `wake` wakes the window on news.
    pub fn start(socket: PathBuf, wake: Waker) -> Follow {
        let (tx, rx) = mpsc::channel();
        // Its first word (the whole list, or that the service is away) is a
        // job of the window; what it hears after that is news.
        let on = nova_jobs::first_word(&wake.clone(), move |heard| {
            if tx.send(heard).is_ok() {
                wake();
            }
        });
        let followed = nova_agent::watch::sessions(socket, on);
        if let Err(err) = followed {
            tracing::warn!(%err, "cannot follow the session list: it is asked for instead");
        }
        Follow { rx, live: false }
    }
}

impl BrainApp {
    /// Take in what the service told of the list; true when there was news.
    pub(crate) fn take_listing(&mut self) -> bool {
        let heard: Vec<Option<Listing>> = self.listing.rx.try_iter().collect();
        let news = !heard.is_empty();
        for h in heard {
            self.heard_listing(h);
        }
        if news {
            self.queue_changed();
        }
        news
    }

    /// Apply one thing heard of the list (`None`: the service went away).
    pub(crate) fn heard_listing(&mut self, heard: Option<Listing>) {
        // A whole list is a connection's first word: limits read long ago are read again.
        let whole = matches!(heard, Some(Listing::Whole { .. }));
        let old = match heard {
            None => {
                // Kept as it was; the worker lists again once it is back.
                self.listing.live = false;
                return;
            }
            // Every board after the whole list, then those that changed.
            Some(Listing::Boards(tallies)) => return self.board_heard(tallies),
            // The groups follow them (#1331).
            Some(Listing::Projects(projects)) => return self.projects.heard(projects),
            Some(Listing::Whole { sessions, limits }) => {
                self.listing.live = true;
                self.boards_relisted();
                self.limits = limits;
                let old = std::mem::replace(&mut self.sessions, sessions);
                self.talk.companions.clear();
                self.keep_companions_out(&[]);
                self.service_back();
                old
            }
            // Changes come only after the whole list on their connection.
            Some(Listing::Changed { .. }) if !self.listing.live => return,
            Some(Listing::Changed { change, limits }) => {
                if let Some(limits) = limits {
                    self.limits = limits;
                }
                let old = self.sessions.clone();
                listed::apply(&mut self.sessions, &change.changed, &change.removed);
                self.archive_work.gone(&change.removed);
                self.keep_companions_out(&change.removed);
                if self.current.is_some_and(|id| change.removed.contains(&id)) {
                    self.start_new(None);
                }
                old
            }
        };
        self.side_listed(&old);
        self.resume_talk();
        if whole {
            self.freshen_limits(crate::limits::now_ms());
        }
    }
}

impl BrainApp {
    /// The followed list is whole again: the service listens. A journal
    /// lost meanwhile is asked for again (its red line goes; it comes back
    /// if that fails), and a shown chat closed meanwhile leaves a new chat.
    fn service_back(&mut self) {
        if self.status.as_deref().is_some_and(crate::words::chat::is_link_trouble) {
            self.status = None;
            self.ask(crate::io::Req::Reconnect);
        }
        // The talk's own connection too, if it could not come back by itself.
        self.talk.follow.service_back();
        if self.current.is_some_and(|id| !self.sessions.iter().any(|s| s.id == id)) {
            self.start_new(None);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::io::Res;
    use crate::{Autonomy, BrainApp, NewChat, Provider};
    use nova_agent::{
        listed::Change,
        watch::Listing,
        wire::{SessionInfo, State},
    };

    /// A window's model over no service (for tests elsewhere too).
    pub(crate) fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-listing-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    fn info(id: u64, title: &str, updated: i64) -> SessionInfo {
        let mut i: SessionInfo = serde_json::from_str(&format!(r#"{{"id":{id},"provider":"claude","cwd":"/p","state":"idle"}}"#)).unwrap();
        (i.title, i.updated) = (title.into(), updated);
        i
    }

    fn whole(list: Vec<SessionInfo>) -> Option<Listing> {
        Some(Listing::Whole { sessions: list, limits: vec![] })
    }

    fn changed(changed: Vec<SessionInfo>, removed: Vec<u64>) -> Option<Listing> {
        Some(Listing::Changed { change: Change { changed, removed }, limits: None })
    }

    fn ids(a: &BrainApp) -> Vec<u64> {
        a.sessions.iter().map(|s| s.id).collect()
    }

    #[test]
    fn a_chat_opened_elsewhere_comes_in_without_taking_the_selection() {
        let mut a = app();
        a.heard_listing(whole(vec![info(2, "b", 20), info(1, "a", 10)]));
        a.select(1);
        a.heard_listing(changed(vec![info(3, "из nova-ctl", 30)], vec![]));
        assert_eq!(ids(&a), [3, 2, 1]);
        assert_eq!(a.current, Some(1), "the shown chat stays shown");
        let mut renamed = info(2, "b2", 20);
        renamed.state = State::Working;
        a.heard_listing(changed(vec![renamed], vec![]));
        assert_eq!((a.sessions[1].title.as_str(), a.sessions[1].state), ("b2", State::Working));
        a.heard_listing(changed(vec![], vec![3]));
        assert_eq!(ids(&a), [2, 1]);
        assert_eq!(a.current, Some(1));
    }

    #[test]
    fn the_shown_chat_closed_elsewhere_leaves_a_new_chat() {
        let mut a = app();
        a.heard_listing(whole(vec![info(1, "a", 10)]));
        a.select(1);
        a.heard_listing(changed(vec![], vec![1]));
        assert_eq!((a.current, ids(&a)), (None, vec![]));
    }

    #[test]
    fn a_list_answer_older_than_the_followed_list_does_not_undo_it() {
        let mut a = app();
        // Asked before the chat was opened elsewhere, answered after it was told.
        a.heard_listing(whole(vec![info(1, "a", 10)]));
        a.heard_listing(changed(vec![info(2, "b", 20)], vec![]));
        a.on_res(Res::Sessions(vec![info(1, "a", 10)], vec![]));
        assert_eq!(ids(&a), [2, 1], "the followed list stands");
    }

    #[test]
    fn without_the_followed_list_the_window_lists_as_before() {
        let mut a = app();
        a.on_res(Res::Sessions(vec![info(1, "a", 10)], vec![]));
        assert_eq!(ids(&a), [1], "an older service: List sets the list");
        a.heard_listing(changed(vec![info(9, "x", 1)], vec![]));
        assert_eq!(ids(&a), [1], "a change with no whole list before it is not applied");
    }

    #[test]
    fn a_service_back_after_a_long_absence_takes_the_journal_back_too() {
        // #1140: away longer than the worker waits; then the followed list is back.
        let mut a = app();
        a.heard_listing(whole(vec![info(1, "a", 10)]));
        a.select(1);
        a.heard_listing(None);
        a.on_res(Res::Failed(crate::words::chat::service_off().into()));
        assert!(a.status.is_some());
        // 1 was closed meanwhile.
        a.heard_listing(whole(vec![info(2, "b", 20)]));
        assert_eq!(a.status, None, "the red line goes: the journal is asked for again");
        assert_eq!(a.current, None, "the shown chat is gone: a new chat, as a change closing it does");
    }

    #[test]
    fn a_failed_dispatcher_can_be_asked_for_again() {
        let mut a = app();
        a.open_dispatcher();
        assert!(a.sidebar.want_dispatcher);
        a.on_res(Res::Failed(crate::words::chat::service_off().into()));
        assert!(!a.sidebar.want_dispatcher, "«Открыть разговор» asks again (#1140)");
    }

    #[test]
    fn a_service_back_after_a_restart_is_read_whole_again() {
        let mut a = app();
        a.heard_listing(whole(vec![info(1, "a", 10), info(2, "b", 5)]));
        a.heard_listing(None);
        assert!(!a.listing.live);
        assert_eq!(ids(&a), [1, 2], "kept while it is away");
        a.on_res(Res::Sessions(vec![info(1, "a", 10)], vec![]));
        assert_eq!(ids(&a), [1], "the worker's list after reconnecting applies meanwhile");
        // Back: 2 was closed and 4 opened while it was away.
        a.heard_listing(whole(vec![info(4, "d", 40), info(1, "a", 10)]));
        assert_eq!(ids(&a), [4, 1]);
        a.heard_listing(changed(vec![], vec![4]));
        assert_eq!(ids(&a), [1]);
    }
}
