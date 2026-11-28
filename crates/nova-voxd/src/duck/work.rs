// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One service's side of ducking: it says in the session's record
//! ([`super::ledger`]) what level it asks for, and moves every lowered
//! stream towards the lowest level a live service asks for — or back to
//! its own volume when none asks — one step at a time, each step written
//! down before the mixer sets it. Any service may finish another's fade:
//! they all aim at the same level from the same record.

use super::{
    ledger::{Book, Held, Open},
    lowered::{Lowered, Stream},
    Mixer, Order, Timing,
};
use std::sync::{mpsc, Arc};

/// Starts whatever gives back what holder `id` lowered once its service
/// dies ([`super::keeper`]); called when the service first holds.
pub type Watch = Arc<dyn Fn(&Book, &str) + Send + Sync>;

/// How a fade went.
pub enum Back {
    /// All of it is where it should be.
    Done,
    /// New speech came in the middle.
    Cut(Order),
    /// The mixer failed; what is not there yet is still known.
    Failed,
    /// The service is ending; given back at once.
    Ended,
}

pub struct Work {
    mixer: Box<dyn Mixer>,
    /// The session's record; none: this service's memory only.
    book: Option<Book>,
    timing: Timing,
    id: String,
    held: Option<Held>,
    watch: Option<Watch>,
    lowered: Lowered,
    /// The level this service asks for while its speech is heard.
    pub level: Option<f32>,
}

/// Levels closer than this are the same.
const SAME_LEVEL: f32 = 1e-4;

impl Work {
    pub fn new(mixer: Box<dyn Mixer>, book: Option<Book>, timing: Timing, id: String, watch: Option<Watch>) -> Self {
        Self { mixer, book, timing, id, held: None, watch, lowered: Lowered::default(), level: None }
    }

    /// Locks the record, says this service's level and reads what is
    /// lowered; the level to aim at is returned with it.
    fn begin<'b>(&mut self, book: Option<&'b Book>) -> (Option<Open<'b>>, f32) {
        let open = book.and_then(|b| b.open().map_err(|err| tracing::warn!(%err, "duck: cannot open the record of what is lowered")).ok());
        let Some(o) = open else { return (None, self.level.unwrap_or(1.0)) };
        if self.held.is_none() && self.level.is_some() {
            match o.hold(&self.id) {
                Ok(held) => {
                    self.held = Some(held);
                    if let (Some(watch), Some(b)) = (&self.watch, book) {
                        watch(b, &self.id);
                    }
                }
                Err(err) => tracing::warn!(%err, "duck: cannot hold; a kill of this service is given back at the next start only"),
            }
        }
        if let Some(held) = &mut self.held {
            held.ask(self.level);
        }
        let mut levels = o.levels();
        if self.held.is_none() {
            levels.extend(self.level);
        }
        self.lowered = o.lowered.clone();
        let level = levels.into_iter().fold(1.0f32, f32::min);
        (Some(o), level)
    }

    fn save(&self, open: &mut Option<Open<'_>>) {
        if let Some(o) = open {
            o.lowered = self.lowered.clone();
            o.save();
        }
    }

    fn streams(&mut self) -> Option<Vec<Stream>> {
        self.mixer.streams().map_err(|error| tracing::warn!(%error, "duck: cannot list the streams")).ok()
    }

    fn remember(&mut self, on: bool) {
        if let Err(error) = self.mixer.remember(on) {
            tracing::warn!(%error, on, "duck: cannot switch the session manager's volume memory");
        }
    }

    /// Moves the streams in `steps` to where the live services want them.
    /// With an `inbox`, new speech cuts the fade short and is returned.
    pub fn converge(&mut self, steps: usize, inbox: Option<&mpsc::Receiver<Order>>) -> Back {
        let book = self.book.clone();
        'fade: loop {
            let (mut open, level) = self.begin(book.as_ref());
            let Some(streams) = self.streams() else { return Back::Failed };
            let moves = if level < 1.0 { self.lowered.lower(level, &streams) } else { self.lowered.restore(&streams) };
            if level < 1.0 && !moves.is_empty() {
                // Kept before anything moves, then the session manager
                // stops remembering: a kill from here on is given back.
                self.save(&mut open);
                self.remember(false);
            }
            for at in 1..=steps {
                if at > 1 {
                    let (again, now) = self.begin(book.as_ref());
                    if (now - level).abs() > SAME_LEVEL {
                        // Another service began or ended its speech: aim anew.
                        continue 'fade;
                    }
                    open = again;
                }
                let moves = self.lowered.toward(level, steps - at + 1);
                if !moves.is_empty() {
                    // The step is written down first: killed while the
                    // mixer sets it, it is known either way.
                    self.save(&mut open);
                    let changes: Vec<(u32, Vec<f32>)> = moves.iter().map(|m| (m.id, m.to.clone())).collect();
                    if let Err(error) = self.mixer.set(&changes) {
                        tracing::warn!(%error, "duck: cannot set the volumes");
                        return Back::Failed;
                    }
                    for m in &moves {
                        self.lowered.played(m.serial, &m.to);
                    }
                }
                if at == steps || moves.is_empty() {
                    if level >= 1.0 {
                        self.lowered.clear();
                        self.remember(true);
                    } else if self.level.is_none() {
                        tracing::info!(level, "duck: the others stay lowered: another service speaks");
                    }
                    self.save(&mut open);
                    return Back::Done;
                }
                self.save(&mut open);
                drop(open.take());
                std::thread::sleep(self.timing.step);
                match inbox.map(mpsc::Receiver::try_recv) {
                    Some(Ok(Order::On(l))) => return Back::Cut(Order::On(l)),
                    Some(Err(mpsc::TryRecvError::Disconnected)) => {
                        self.level = None;
                        self.converge(1, None);
                        return Back::Ended;
                    }
                    _ => {}
                }
            }
            return Back::Done;
        }
    }

    /// The service's part is over: its holder file goes, then its lock.
    pub fn finish(&mut self) {
        if self.held.is_none() {
            return;
        }
        if let Some(o) = self.book.as_ref().and_then(|b| b.open().ok()) {
            o.release(&self.id);
        }
        self.held = None;
    }
}
