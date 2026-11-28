// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service: hello to the compositor, then one thread that sleeps on a
//! channel fed by the request reader, the bus signal reader and the cover
//! worker, handles what comes and writes the messages. The players are
//! looked at once the compositor has said how big covers are (its first
//! line), so no cover is drawn twice. A burst of property signals is read
//! once.

use crate::{
    art::{fetch::Fetcher, Job, Worker},
    event::Event,
    media::{Media, Out},
    mpris::{signals, Mpris},
    rating::{self, pear::Pear},
};
use nova_media::wire::{Message, Request, PROTOCOL};
use std::{
    io::{BufRead, Write},
    sync::mpsc,
    time::{Duration, Instant},
};
use zbus::blocking::Connection;

/// How long property signals gather before the players are read again:
/// browsers send several for one change of track.
const GATHER: Duration = Duration::from_millis(30);

/// Serves on `conn` until `input` ends; the exit code.
pub fn serve(conn: Connection, input: impl BufRead + Send + 'static, mut output: impl Write) -> i32 {
    let (events, inbox) = mpsc::channel();
    let reader = events.clone();
    if let Err(err) = std::thread::Builder::new().name("requests".into()).spawn(move || read(input, reader)) {
        tracing::error!(%err, "cannot read requests");
        return 1;
    }
    // Signals are read before the rules ask for them, so none is missed.
    if let Err(err) = signals::spawn(&conn, events.clone()) {
        tracing::error!(%err, "cannot read the bus");
        return 1;
    }
    let covers = events.clone();
    let worker = match Worker::spawn(Fetcher, move |job, art| covers.send(Event::Art { job, art }).is_ok()) {
        Ok(worker) => worker,
        Err(err) => {
            tracing::error!(%err, "cannot start the cover worker");
            return 1;
        }
    };
    let rated = events.clone();
    let ratings = match rating::Worker::spawn(Pear::new(), move |id, rating| rated.send(Event::Rated { id, rating }).is_ok()) {
        Ok(ratings) => ratings,
        Err(err) => {
            tracing::error!(%err, "cannot start the ratings worker");
            return 1;
        }
    };
    let mut service = Service { media: Media::new(Mpris::new(conn)), worker, ratings, sizes: (288, 36), started: false };
    while let Ok(first) = inbox.recv() {
        let mut batch = vec![first];
        if matches!(batch[0], Event::Changed { .. }) {
            let until = Instant::now() + GATHER;
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                match inbox.recv_timeout(left) {
                    // The compositor waits for nobody.
                    Ok(event @ Event::Request(_)) => {
                        batch.push(event);
                        break;
                    }
                    Ok(event) => batch.push(event),
                    Err(_) => break,
                }
            }
        }
        batch.extend(inbox.try_iter());
        let (messages, done) = service.handle(batch);
        if !nova_child::write_lines(&mut output, &messages) || done {
            break;
        }
    }
    0
}

struct Service<S> {
    media: Media<S>,
    worker: Worker,
    ratings: rating::Worker,
    /// The covers' sizes, large and small.
    sizes: (u32, u32),
    started: bool,
}

impl<S: crate::media::source::Source> Service<S> {
    /// What to tell for `batch`, and whether the service is done.
    fn handle(&mut self, batch: Vec<Event>) -> (Vec<Message>, bool) {
        let now = Instant::now();
        let mut out = Vec::new();
        let mut changed: Vec<String> = Vec::new();
        for event in batch {
            match event {
                Event::InputClosed => return (Vec::new(), true),
                Event::Request(Request::Configure { large, small }) => {
                    let sizes = (large.clamp(16, 1024), small.clamp(8, 256));
                    let again = sizes != self.sizes;
                    self.sizes = sizes;
                    if !self.started {
                        self.started = true;
                        out.extend(self.media.start(now));
                    } else if again {
                        out.extend(self.media.refetch());
                    }
                }
                Event::Request(Request::Act { id, act }) => out.extend(self.media.act(id, act)),
                Event::Owner { name, owner } => out.extend(self.media.owner_changed(&name, &owner, now)),
                Event::Changed { sender } => {
                    if !changed.contains(&sender) {
                        changed.push(sender);
                    }
                }
                Event::Seeked { sender, position } => out.extend(self.media.seeked(&sender, position, now)),
                Event::Art { job, art } if (job.large, job.small) == self.sizes => out.extend(self.media.art_done(job.id, &job.url, art)),
                // Drawn at sizes no longer wanted: the new ones are on their way.
                Event::Art { .. } => {}
                Event::Rated { id, rating } => out.extend(self.media.rated(id, rating)),
            }
        }
        for sender in changed {
            out.extend(self.media.changed(&sender, now));
        }
        let mut messages = Vec::new();
        for o in out {
            match o {
                Out::Tell(message) => messages.push(message),
                Out::Fetch { id, url } => self.worker.want(Job { id, url, large: self.sizes.0, small: self.sizes.1 }),
                Out::Rate(job) => self.ratings.want(job),
            }
        }
        (messages, false)
    }
}

/// The first line, before anything else can be said.
pub fn hello(output: &mut impl Write) -> bool {
    nova_child::write_lines(output, &[Message::Hello { protocol: PROTOCOL }])
}

/// The compositor's requests, until it closes stdin.
fn read(input: impl BufRead, events: mpsc::Sender<Event>) {
    nova_child::read_requests(input, |request| events.send(Event::Request(request)).is_ok());
    let _ = events.send(Event::InputClosed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{art::fetch::Fetch, media::source::{fake::Fake, Read}};
    use nova_media::{Act, Art, Status};

    struct NoFetch;
    impl Fetch for NoFetch {
        fn fetch(&self, _: &str) -> Result<Vec<u8>, String> {
            Err("offline".into())
        }
    }

    struct NoRatings;
    impl rating::Rater for NoRatings {
        fn takes(&self, _: &rating::Who) -> bool {
            false
        }
        fn read(&mut self) -> Option<nova_media::Rating> {
            None
        }
        fn press(&mut self, _: nova_media::Rating) -> Option<nova_media::Rating> {
            None
        }
    }

    #[test]
    fn requests_are_read_until_the_end() {
        let (tx, rx) = mpsc::channel();
        let input = "{\"kind\":\"configure\",\"large\":600,\"small\":44}\nnot json\n\n{\"kind\":\"act\",\"id\":2,\"act\":{\"do\":\"next\"}}\n";
        read(std::io::Cursor::new(input), tx);
        let got: Vec<Event> = rx.try_iter().collect();
        assert_eq!(got, [Event::Request(Request::Configure { large: 600, small: 44 }), Event::Request(Request::Act { id: 2, act: Act::Next }), Event::InputClosed]);
    }

    #[test]
    fn players_are_looked_at_once_sizes_are_known_and_covers_of_old_sizes_dropped() {
        let fake = Fake::default();
        fake.players.borrow_mut().insert("p".into(), Read { title: "Numb".into(), status: Status::Playing, rate: 1.0, art_url: "https://c".into(), ..Default::default() });
        let (tx, rx) = mpsc::channel();
        let worker = Worker::spawn(NoFetch, move |job, _| tx.send(job).is_ok()).unwrap();
        let ratings = rating::Worker::spawn(NoRatings, |_, _| true).unwrap();
        let mut s = Service { media: Media::new(fake.clone()), worker, ratings, sizes: (288, 36), started: false };
        let (told, done) = s.handle(vec![Event::Changed { sender: ":p".into() }]);
        assert!(told.is_empty() && !done, "nothing is looked at before the sizes");
        let (told, _) = s.handle(vec![Event::Request(Request::Configure { large: 600, small: 44 })]);
        assert!(matches!(&told[..], [Message::Player { player }] if player.title == "Numb"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Job { id: 1, url: "https://c".into(), large: 600, small: 44 }, "fetched once, at the sizes asked for");
        let stale = Job { id: 1, url: "https://c".into(), large: 288, small: 36 };
        assert!(s.handle(vec![Event::Art { job: stale, art: Art::default() }]).0.is_empty());
        let fresh = Job { id: 1, url: "https://c".into(), large: 600, small: 44 };
        assert_eq!(s.handle(vec![Event::Art { job: fresh, art: Art::default() }]).0, [Message::Art { id: 1, art: Art::default() }]);
        let reads = *fake.reads.borrow();
        s.handle(vec![Event::Changed { sender: ":p".into() }, Event::Changed { sender: ":p".into() }]);
        assert_eq!(*fake.reads.borrow(), reads + 1, "a burst is one read");
        assert!(s.handle(vec![Event::InputClosed]).1);
    }

    #[test]
    fn messages_go_as_lines() {
        let mut out = Vec::new();
        assert!(hello(&mut out));
        assert!(nova_child::write_lines(&mut out, &[Message::Gone { id: 1 }]));
        assert_eq!(String::from_utf8(out).unwrap(), "{\"kind\":\"hello\",\"protocol\":1}\n{\"kind\":\"gone\",\"id\":1}\n");
    }
}
