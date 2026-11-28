// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session list for the windows that follow it
//! ([`Request::FollowSessions`]): the whole list once, written to the
//! client's queue by the hub itself so that every change after it queues
//! after it, then what changed ([`nova_agent::listed`]) after every step of
//! the hub that changed it — a session opened or closed by anyone (another
//! window, `nova-ctl`, the dispatcher), renamed, at work, waiting, done.
//!
//! Nothing runs for it with nobody following: the list as told is kept
//! only while someone does. A follower that does not read is cut off by
//! its bounded queue ([`crate::server::QUEUE`]) like any client, and its
//! next connection starts from the whole list: nobody waits for it, and no
//! change is held for it.
//!
//! [`Request::FollowSessions`]: nova_agent::wire::Request::FollowSessions

use super::Hub;
use crate::server::Client;
use nova_agent::{
    board::view::Tally,
    listed,
    wire::{AccountLimits, Message, SessionInfo},
};
use std::collections::BTreeMap;

/// Who follows the list, and what they were told last.
#[derive(Default)]
pub struct Followers {
    clients: Vec<Client>,
    told: BTreeMap<u64, SessionInfo>,
    limits: Vec<AccountLimits>,
    /// The projects' boards in a line, as told ([`Message::Boards`]).
    boards: BTreeMap<String, Tally>,
}

impl Hub {
    /// Request::FollowSessions: the whole list now, ahead of the reply,
    /// and every change after it.
    pub(super) fn follow_sessions(&mut self, client: &Client) -> Result<Option<Message>, String> {
        // The others hear what changed before the newcomer is counted in.
        self.tell_listing();
        if self.listing.clients.is_empty() {
            self.listing.told = self.sessions.iter().map(|(id, s)| (*id, s.info.clone())).collect();
            self.listing.limits = self.account_limits();
            self.listing.boards = self.board_tallies().into_iter().map(|t| (t.project.clone(), t)).collect();
        }
        let whole = Message::Sessions { sessions: self.list(), limits: self.listing.limits.clone() };
        // The boards as the others were told them, right after the list: none, nothing.
        let boards: Vec<Tally> = self.listing.boards.values().cloned().collect();
        let boards = (!boards.is_empty()).then(|| serde_json::to_string(&Message::Boards { boards }).unwrap_or_default());
        let sent = client.send(serde_json::to_string(&whole).unwrap_or_default()) && boards.is_none_or(|line| client.send(line));
        if !sent {
            // Cut off already (`Client::send`): it connects again.
            return Err("the client does not keep up".into());
        }
        if !self.listing.clients.iter().any(|c| c.id == client.id) {
            self.listing.clients.push(client.clone());
        }
        Ok(Some(Message::Ok))
    }

    /// The client is gone; with nobody left, nothing is kept for them.
    pub(super) fn unfollow_sessions(&mut self, client: u64) {
        let l = &mut self.listing;
        l.clients.retain(|c| c.id != client);
        if l.clients.is_empty() {
            (l.told, l.limits, l.boards) = (BTreeMap::new(), Vec::new(), BTreeMap::new());
        }
    }

    /// Tell the followers what changed in the list since they were told.
    pub(super) fn tell_listing(&mut self) {
        if self.listing.clients.is_empty() {
            return;
        }
        self.tell_boards();
        let change = listed::diff(&mut self.listing.told, self.sessions.values().map(|s| &s.info));
        let limits = self.account_limits();
        let limits = (limits != self.listing.limits).then(|| {
            self.listing.limits = limits.clone();
            limits
        });
        if change.is_empty() && limits.is_none() {
            return;
        }
        let line = serde_json::to_string(&Message::Listed { changed: change.changed, removed: change.removed, limits }).unwrap_or_default();
        self.listing.clients.retain(|c| c.send(line.clone()));
    }

    /// Tell the followers the projects as they are now (#1331): a window
    /// groups its chats by them. An older window ignores the line.
    pub(super) fn tell_projects(&mut self) {
        if self.listing.clients.is_empty() {
            return;
        }
        let line = serde_json::to_string(&Message::Projects { projects: self.catalog.clone() }).unwrap_or_default();
        self.listing.clients.retain(|c| c.send(line.clone()));
    }

    /// Tell the followers the boards that changed since they were told:
    /// written on, or a work's session moved ([`Tally`]).
    fn tell_boards(&mut self) {
        let changed: Vec<Tally> = self.board_tallies().into_iter().filter(|t| self.listing.boards.get(&t.project) != Some(t)).collect();
        if changed.is_empty() {
            return;
        }
        for t in &changed {
            self.listing.boards.insert(t.project.clone(), t.clone());
        }
        let line = serde_json::to_string(&Message::Boards { boards: changed }).unwrap_or_default();
        self.listing.clients.retain(|c| c.send(line.clone()));
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use crate::server::Client;
    use nova_agent::{
        wire::{Message, Request, State},
        Event,
    };
    use std::sync::mpsc;

    /// What the follower got so far, in order.
    fn heard(rx: &mpsc::Receiver<String>) -> Vec<Message> {
        rx.try_iter().map(|l| serde_json::from_str(&l).unwrap()).collect()
    }

    #[test]
    fn followers_hear_sessions_opened_renamed_at_work_and_closed_by_anyone() {
        let mut w = World::new(scratch());
        let before = w.create();
        let (tx, rx) = mpsc::sync_channel(64);
        let window = Client::new(50, tx, None);
        assert_eq!(w.ask_as(&window, Request::FollowSessions), Message::Ok);
        let got = heard(&rx);
        assert!(matches!(&got[..], [Message::Sessions { sessions, .. }] if sessions.len() == 1 && sessions[0].id == before), "the whole list first: {got:?}");

        // Another client opens a chat: the follower hears it.
        let id = w.create();
        let got = heard(&rx);
        assert!(matches!(&got[..], [Message::Listed { changed, removed, .. }] if changed.len() == 1 && changed[0].id == id && removed.is_empty()), "{got:?}");

        // Its first message names it and sets it to work: one change, whole.
        assert_eq!(w.ask(Request::say(id, "почини тесты")), Message::Ok);
        let got = heard(&rx);
        let Some(Message::Listed { changed, .. }) = got.last() else { panic!("{got:?}") };
        assert_eq!((changed[0].title.as_str(), changed[0].state), ("почини тесты", State::Working));

        // Pieces streamed move `updated` only: nothing told.
        w.agent(Event::TurnStarted);
        heard(&rx);
        w.agent(Event::Text { id: "t".into(), delta: "кусок".into() });
        w.agent(Event::Text { id: "t".into(), delta: " ещё".into() });
        assert!(heard(&rx).iter().all(|m| !matches!(m, Message::Listed { changed, .. } if !changed.is_empty())), "no list per piece");

        // The turn ends: its state changes.
        w.agent(Event::TurnFinished { ok: true, error: None });
        let got = heard(&rx);
        assert!(got.iter().any(|m| matches!(m, Message::Listed { changed, .. } if changed.iter().any(|i| i.id == id && i.state == State::Idle))), "{got:?}");

        // Closed elsewhere: removed.
        assert_eq!(w.ask(Request::Close { id }), Message::Ok);
        let got = heard(&rx);
        assert!(got.iter().any(|m| matches!(m, Message::Listed { removed, .. } if removed == &[id])), "{got:?}");

        // Gone: nothing is kept for nobody.
        w.hub.drop_client(window.id);
        w.create();
        assert!(heard(&rx).is_empty());
        assert!(w.hub.listing.told.is_empty());
    }

    #[test]
    fn a_follower_that_does_not_read_is_cut_off_and_holds_nobody_up() {
        let mut w = World::new(scratch());
        let (tx, rx) = mpsc::sync_channel(1);
        let stuck = Client::new(51, tx, None);
        assert_eq!(w.ask_as(&stuck, Request::FollowSessions), Message::Ok);
        w.create();
        assert!(w.hub.listing.clients.is_empty(), "its queue was full: cut off");
        // The next connection starts from the whole list.
        drop(rx);
        let (tx, rx) = mpsc::sync_channel(64);
        let again = Client::new(52, tx, None);
        w.ask_as(&again, Request::FollowSessions);
        assert!(matches!(&heard(&rx)[..], [Message::Sessions { sessions, .. }] if sessions.len() == 1));
    }
}
