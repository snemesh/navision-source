// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service's core, without D-Bus: players by name with the ids the
//! compositor knows them by, what is told when — a player only when
//! something of it changed (a position that moved on as it plays is no
//! change), a cover only when its address did — and acts passed on to the
//! player they name. Players come from a [`Source`]; covers are fetched
//! elsewhere ([`crate::art`]) and come back through [`Media::art_done`],
//! ratings — read when a player comes and when its track changes, pressed
//! on 👍 and 👎 — are [`crate::rating`]'s, back through [`Media::rated`].

pub mod source;

use crate::rating::{Job, Who};
use nova_media::{position_after, wire::Message, Act, Art, Player, Rating};
use source::{Read, Source};
use std::time::Instant;

/// How far a position may stray from where it should be by now and still
/// be the same: players round, and their clocks drift.
const DRIFT_US: i64 = 1_500_000;

/// What the core asks of the service.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Tell(Message),
    /// The cover at `url` for player `id`.
    Fetch { id: u64, url: String },
    /// Read a player's rating, or press 👍 or 👎.
    Rate(Job),
}

struct Known {
    name: String,
    owner: Option<String>,
    player: Player,
    /// When `player.position` was read.
    read_at: Instant,
    art_url: String,
    track: String,
}

pub struct Media<S> {
    source: S,
    known: Vec<Known>,
    /// Names on the bus whose first read failed (not exported yet, a `GetAll` that timed out), with their owner:
    /// read again on that owner's next change (#2805). As many as there are players' names; gone with the name.
    unread: Vec<(String, Option<String>)>,
    next: u64,
}

impl<S: Source> Media<S> {
    pub fn new(source: S) -> Self {
        Self { source, known: Vec::new(), unread: Vec::new(), next: 1 }
    }

    /// The players there are already.
    pub fn start(&mut self, now: Instant) -> Vec<Out> {
        let names = self.source.names().unwrap_or_else(|err| {
            tracing::warn!(%err, "cannot list the players");
            Vec::new()
        });
        names.iter().flat_map(|name| self.look(name, now)).collect()
    }

    /// `name` has a new owner (empty: none, it left).
    pub fn owner_changed(&mut self, name: &str, owner: &str, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        self.unread.retain(|(n, _)| n != name);
        let had = self.known.iter().position(|k| k.name == name);
        if let Some(at) = had.filter(|&at| owner.is_empty() || self.known[at].owner.as_deref().is_some_and(|o| o != owner)) {
            // Gone, or another program took the name: a new player, if any.
            let gone = self.known.remove(at);
            out.push(Out::Tell(Message::Gone { id: gone.player.id }));
        }
        if !owner.is_empty() {
            out.extend(self.look(name, now));
            if let Some(k) = self.known.iter_mut().find(|k| k.name == name) {
                k.owner = Some(owner.to_owned());
            }
            if let Some((_, o)) = self.unread.iter_mut().find(|(n, _)| n == name) {
                *o = Some(owner.to_owned());
            }
        }
        out
    }

    /// Something of the players `owner` answers for changed.
    pub fn changed(&mut self, owner: &str, now: Instant) -> Vec<Out> {
        let mut names: Vec<String> = self.known.iter().filter(|k| k.owner.as_deref() == Some(owner)).map(|k| k.name.clone()).collect();
        // Read whole now, as a player that is seen for the first time.
        let (again, rest) = std::mem::take(&mut self.unread).into_iter().partition(|(_, o)| o.as_deref() == Some(owner));
        self.unread = rest;
        names.extend(again.into_iter().map(|(n, _): (String, _)| n));
        let out = names.iter().flat_map(|name| self.look(name, now)).collect();
        // Still unreadable: it stays this owner's.
        for (_, o) in self.unread.iter_mut().filter(|(n, _)| names.contains(n)) {
            *o = Some(owner.to_owned());
        }
        out
    }

    /// A player of `owner` jumped to `position` (MPRIS `Seeked`).
    pub fn seeked(&mut self, owner: &str, position: i64, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        for k in self.known.iter_mut().filter(|k| k.owner.as_deref() == Some(owner)) {
            k.player.position = position.max(0);
            k.read_at = now;
            out.push(Out::Tell(Message::Player { player: k.player.clone() }));
        }
        out
    }

    /// The compositor asks player `id` to do `act`.
    pub fn act(&mut self, id: u64, act: Act) -> Vec<Out> {
        let Some(k) = self.known.iter().find(|k| k.player.id == id) else {
            return vec![Out::Tell(Message::Failed { id, error: format!("нет плеера {id}") })];
        };
        if let Act::Like | Act::Dislike = act {
            let press = if act == Act::Like { Rating::Like } else { Rating::Dislike };
            return vec![rate(k, Some(press))];
        }
        let (name, track) = (k.name.clone(), k.track.clone());
        match self.source.act(&name, &track, act) {
            Ok(()) => Vec::new(),
            Err(error) => {
                tracing::debug!(name, ?act, error, "a player refused");
                vec![Out::Tell(Message::Failed { id, error })]
            }
        }
    }

    /// The rating of player `id`'s track was read: told when it changed.
    pub fn rated(&mut self, id: u64, rating: Option<Rating>) -> Vec<Out> {
        let Some(k) = self.known.iter_mut().find(|k| k.player.id == id && k.player.rating != rating) else { return Vec::new() };
        k.player.rating = rating;
        vec![Out::Tell(Message::Player { player: k.player.clone() })]
    }

    /// Covers are drawn at other sizes now: every one is fetched again.
    pub fn refetch(&self) -> Vec<Out> {
        self.known.iter().filter(|k| !k.art_url.is_empty()).map(|k| Out::Fetch { id: k.player.id, url: k.art_url.clone() }).collect()
    }

    /// The cover at `url` of player `id` is read; told unless the player
    /// has moved on to another since.
    pub fn art_done(&self, id: u64, url: &str, art: Art) -> Vec<Out> {
        let current = self.known.iter().any(|k| k.player.id == id && k.art_url == url);
        if current { vec![Out::Tell(Message::Art { id, art })] } else { Vec::new() }
    }

    /// Reads `name` again and says what changed.
    fn look(&mut self, name: &str, now: Instant) -> Vec<Out> {
        let read = match self.source.read(name) {
            Ok(read) => read,
            Err(err) => {
                tracing::debug!(name, %err, "cannot read a player");
                if !self.known.iter().any(|k| k.name == name) && !self.unread.iter().any(|(n, _)| n == name) {
                    let owner = self.source.owner(name);
                    self.unread.push((name.to_owned(), owner));
                }
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        let Some(k) = self.known.iter_mut().find(|k| k.name == name) else {
            let id = self.next;
            self.next += 1;
            let owner = self.source.owner(name);
            let player = player(id, name, &read);
            out.push(Out::Tell(Message::Player { player: player.clone() }));
            if !read.art_url.is_empty() {
                out.push(Out::Fetch { id, url: read.art_url.clone() });
            }
            let known = Known { name: name.to_owned(), owner, player, read_at: now, art_url: read.art_url, track: read.track };
            out.push(rate(&known, None));
            self.known.push(known);
            return out;
        };
        // Another track has a rating of its own.
        let new_track = k.track != read.track || k.player.title != read.title;
        let new = Player { rating: k.player.rating, ..player(k.player.id, name, &read) };
        if !same(&k.player, &new, now.saturating_duration_since(k.read_at).as_secs_f64()) {
            k.player = new.clone();
            k.read_at = now;
            out.push(Out::Tell(Message::Player { player: new }));
        }
        k.track = read.track;
        if new_track {
            out.push(rate(k, None));
        }
        if k.art_url != read.art_url {
            k.art_url = read.art_url;
            out.push(if k.art_url.is_empty() { Out::Tell(Message::Art { id: k.player.id, art: Art::default() }) } else { Out::Fetch { id: k.player.id, url: k.art_url.clone() } });
        }
        out
    }
}

fn player(id: u64, bus: &str, r: &Read) -> Player {
    Player {
        id,
        bus: bus.to_owned(),
        name: r.name.clone(),
        desktop: r.desktop.clone(),
        status: r.status,
        title: r.title.clone(),
        artist: r.artist.clone(),
        album: r.album.clone(),
        length: r.length,
        position: r.position,
        rate: r.rate,
        volume: r.volume,
        can: r.can,
        rating: None,
    }
}

/// A rating job for `k`: read it, or press first.
fn rate(k: &Known, press: Option<Rating>) -> Out {
    let who = Who { name: k.player.name.clone(), desktop: k.player.desktop.clone(), bus: k.name.clone() };
    Out::Rate(Job { id: k.player.id, who, press })
}

/// `new` says nothing `old` did not, `elapsed` seconds after `old` was read.
fn same(old: &Player, new: &Player, elapsed: f64) -> bool {
    let expected = position_after(old, elapsed);
    (new.position - expected).abs() <= DRIFT_US && Player { position: old.position, ..new.clone() } == *old
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_media::{Pixels, Status};
    use source::fake::Fake;
    use std::time::Duration;

    fn read(title: &str, status: Status) -> Read {
        Read { name: "YouTube Music".into(), title: title.into(), status, rate: 1.0, length: 200_000_000, art_url: format!("https://i/{title}.jpg"), track: format!("/t/{title}"), ..Default::default() }
    }

    fn told(out: &[Out]) -> Vec<&Message> {
        out.iter().filter_map(|o| match o { Out::Tell(m) => Some(m), _ => None }).collect()
    }

    #[test]
    fn a_player_whose_first_read_failed_is_read_on_its_next_change() {
        let fake = Fake::default();
        let mut m = Media::new(fake.clone());
        let t0 = Instant::now();
        let name = "org.mpris.MediaPlayer2.chromium.instance1";
        // The name comes, but its properties cannot be read yet.
        assert!(m.owner_changed(name, ":1.42", t0).is_empty());
        assert!(m.changed(":1.42", t0).is_empty(), "still unreadable: nothing to tell");
        fake.players.borrow_mut().insert(name.into(), read("Numb", Status::Playing));
        let out = m.changed(":1.42", t0);
        assert!(matches!(told(&out)[..], [Message::Player { player }] if player.title == "Numb"), "read whole on its change: {out:?}");
        // One that leaves before it could be read is forgotten.
        let other = "org.mpris.MediaPlayer2.vlc";
        assert!(m.owner_changed(other, ":1.50", t0).is_empty());
        assert!(m.owner_changed(other, "", t0).is_empty());
        fake.players.borrow_mut().insert(other.into(), read("Gone", Status::Playing));
        assert!(m.changed(":1.50", t0).is_empty(), "its name left: not read again");
    }

    #[test]
    fn players_are_told_with_their_covers_and_only_when_they_change() {
        let fake = Fake::default();
        fake.players.borrow_mut().insert("org.mpris.MediaPlayer2.youtube".into(), read("Numb", Status::Playing));
        let mut m = Media::new(fake.clone());
        let t0 = Instant::now();
        let out = m.start(t0);
        assert!(matches!(told(&out)[..], [Message::Player { player }] if player.id == 1 && player.title == "Numb" && player.playing()));
        assert!(out.contains(&Out::Fetch { id: 1, url: "https://i/Numb.jpg".into() }));

        // Ten seconds on, it says it is ten seconds further: nothing new.
        fake.players.borrow_mut().get_mut("org.mpris.MediaPlayer2.youtube").unwrap().position = 10_200_000;
        assert!(m.changed(":org.mpris.MediaPlayer2.youtube", t0 + Duration::from_secs(10)).is_empty(), "playing on as it should is no news");
        // Paused: told.
        fake.players.borrow_mut().get_mut("org.mpris.MediaPlayer2.youtube").unwrap().status = Status::Paused;
        let out = m.changed(":org.mpris.MediaPlayer2.youtube", t0 + Duration::from_secs(10));
        assert!(matches!(told(&out)[..], [Message::Player { player }] if player.status == Status::Paused && player.position == 10_200_000));
        // The next track: told, with its cover fetched; the old cover's answer is stale.
        fake.players.borrow_mut().insert("org.mpris.MediaPlayer2.youtube".into(), read("Faint", Status::Playing));
        let out = m.changed(":org.mpris.MediaPlayer2.youtube", t0 + Duration::from_secs(11));
        assert!(out.contains(&Out::Fetch { id: 1, url: "https://i/Faint.jpg".into() }));
        let art = Art { small: Pixels::new(1, vec![0; 4]), large: None };
        assert!(m.art_done(1, "https://i/Numb.jpg", art.clone()).is_empty(), "a cover of the track before is dropped");
        assert_eq!(m.art_done(1, "https://i/Faint.jpg", art.clone()), [Out::Tell(Message::Art { id: 1, art })]);
        // A track without a cover clears it.
        fake.players.borrow_mut().get_mut("org.mpris.MediaPlayer2.youtube").unwrap().art_url.clear();
        assert!(told(&m.changed(":org.mpris.MediaPlayer2.youtube", t0 + Duration::from_secs(11))).contains(&&Message::Art { id: 1, art: Art::default() }));
        assert_eq!(m.refetch(), [], "nothing to fetch again");
    }

    #[test]
    fn players_come_and_go_with_their_names() {
        let fake = Fake::default();
        let mut m = Media::new(fake.clone());
        let t0 = Instant::now();
        assert!(m.start(t0).is_empty());
        fake.players.borrow_mut().insert("org.mpris.MediaPlayer2.firefox.instance_1_5".into(), read("Видео", Status::Playing));
        let out = m.owner_changed("org.mpris.MediaPlayer2.firefox.instance_1_5", ":1.42", t0);
        assert!(matches!(told(&out)[..], [Message::Player { player }] if player.id == 1 && player.bus.ends_with("instance_1_5")));
        assert!(!m.changed(":1.42", t0 + Duration::from_secs(60)).is_empty(), "its signals come from its new owner");
        let out = m.seeked(":1.42", 5_000_000, t0);
        assert!(matches!(told(&out)[..], [Message::Player { player }] if player.position == 5_000_000));
        // Another program takes the name: a new player.
        let out = m.owner_changed("org.mpris.MediaPlayer2.firefox.instance_1_5", ":1.50", t0);
        assert_eq!(told(&out)[0], &Message::Gone { id: 1 });
        assert!(matches!(told(&out)[1], Message::Player { player } if player.id == 2));
        assert_eq!(told(&m.owner_changed("org.mpris.MediaPlayer2.firefox.instance_1_5", "", t0)), [&Message::Gone { id: 2 }]);
        assert!(m.owner_changed("org.mpris.MediaPlayer2.nobody", "", t0).is_empty());
    }

    #[test]
    fn ratings_are_read_per_track_and_pressed_apart_from_mpris() {
        let fake = Fake::default();
        fake.players.borrow_mut().insert("org.mpris.MediaPlayer2.youtube".into(), read("Numb", Status::Playing));
        let mut m = Media::new(fake.clone());
        let t0 = Instant::now();
        let rates = |out: &[Out]| out.iter().filter_map(|o| match o { Out::Rate(j) => Some((j.id, j.press)), _ => None }).collect::<Vec<_>>();
        assert_eq!(rates(&m.start(t0)), [(1, None)], "a new player's rating is read");
        assert!(matches!(&m.rated(1, Some(Rating::Like))[..], [Out::Tell(Message::Player { player })] if player.rating == Some(Rating::Like)));
        assert!(m.rated(1, Some(Rating::Like)).is_empty(), "the same rating is no news");
        fake.players.borrow_mut().get_mut("org.mpris.MediaPlayer2.youtube").unwrap().status = Status::Paused;
        let out = m.changed(":org.mpris.MediaPlayer2.youtube", t0);
        assert!(rates(&out).is_empty(), "a pause keeps the track and its rating");
        assert!(matches!(&out[..], [Out::Tell(Message::Player { player })] if player.rating == Some(Rating::Like)));
        fake.players.borrow_mut().insert("org.mpris.MediaPlayer2.youtube".into(), read("Faint", Status::Playing));
        assert_eq!(rates(&m.changed(":org.mpris.MediaPlayer2.youtube", t0)), [(1, None)], "another track is read again");
        assert_eq!(rates(&m.act(1, Act::Dislike)), [(1, Some(Rating::Dislike))], "👎 goes to the rater");
        assert!(fake.acts.borrow().is_empty(), "not to MPRIS");
        assert!(matches!(&m.rated(1, None)[..], [Out::Tell(Message::Player { player })] if player.rating.is_none()), "its API gone: no buttons");
    }

    #[test]
    fn acts_go_to_their_player_with_its_track() {
        let fake = Fake::default();
        fake.players.borrow_mut().insert("a".into(), read("Numb", Status::Playing));
        fake.players.borrow_mut().insert("stubborn".into(), read("Faint", Status::Paused));
        let mut m = Media::new(fake.clone());
        m.start(Instant::now());
        assert!(m.act(1, Act::SetPosition { position: 3 }).is_empty());
        assert_eq!(fake.acts.borrow()[0], ("a".into(), "/t/Numb".into(), Act::SetPosition { position: 3 }));
        assert_eq!(m.act(2, Act::Next), [Out::Tell(Message::Failed { id: 2, error: "refused".into() })]);
        assert!(matches!(&m.act(9, Act::Play)[..], [Out::Tell(Message::Failed { id: 9, .. })]));
        assert_eq!(m.refetch().len(), 2, "both covers again at the new size");
    }
}
