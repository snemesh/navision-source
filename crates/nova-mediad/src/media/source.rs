// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where players come from: the session bus's MPRIS players now
//! ([`crate::mpris`]); another kind of player (a web API, a player of
//! NovaOS's own) would be another [`Source`].

use nova_media::{Act, Can, Status};

/// Everything a source tells about one player at one look.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Read {
    pub name: String,
    pub desktop: String,
    pub status: Status,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub length: i64,
    pub position: i64,
    pub rate: f64,
    pub volume: Option<f64>,
    pub can: Can,
    /// Where its cover is (`file://`, `https://`); empty when it has none.
    pub art_url: String,
    /// The track's id, which `SetPosition` names.
    pub track: String,
}

pub trait Source {
    /// The players there are now, by name.
    fn names(&mut self) -> Result<Vec<String>, String>;
    /// Who answers for `name` now (on the bus: its unique name).
    fn owner(&mut self, name: &str) -> Option<String>;
    /// Everything about player `name`.
    fn read(&mut self, name: &str) -> Result<Read, String>;
    /// Asks player `name`, playing `track`, to do `act`.
    fn act(&mut self, name: &str, track: &str, act: Act) -> Result<(), String>;
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

    /// Players kept in a map the test changes, and the acts asked of them.
    #[derive(Default, Clone)]
    pub struct Fake {
        pub players: Rc<RefCell<BTreeMap<String, Read>>>,
        pub acts: Rc<RefCell<Vec<(String, String, Act)>>>,
        pub reads: Rc<RefCell<usize>>,
    }

    impl Source for Fake {
        fn names(&mut self) -> Result<Vec<String>, String> {
            Ok(self.players.borrow().keys().cloned().collect())
        }
        fn owner(&mut self, name: &str) -> Option<String> {
            self.players.borrow().contains_key(name).then(|| format!(":{name}"))
        }
        fn read(&mut self, name: &str) -> Result<Read, String> {
            *self.reads.borrow_mut() += 1;
            self.players.borrow().get(name).cloned().ok_or_else(|| format!("no {name}"))
        }
        fn act(&mut self, name: &str, track: &str, act: Act) -> Result<(), String> {
            if name.contains("stubborn") {
                return Err("refused".into());
            }
            self.acts.borrow_mut().push((name.into(), track.into(), act));
            Ok(())
        }
    }
}
