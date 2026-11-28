// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The production [`Registry`]: the registry in the authority's private directory, written whole and durably before
//! any change is seen. One writer: the directory is `flock`ed for the process's life, so a second process cannot
//! open it at all; inside the process the in-memory book is the registry, and a change is kept only after its file
//! is durable. A write that failed poisons the value: it answers views but refuses every change until a restart reads
//! the file again (the outcome may be unknown, and guessing could repeat a `state`).
//!
//! Also the producer side of the D-C feed: [`DiskRegistry::snapshot`] and [`DiskRegistry::since`].
mod book;
mod record;
#[cfg(test)]
mod tests;

use crate::{ports::{Registration, Registry, View}, root_key::FileKey};
use book::Book;
use nova_phone::trust::{Id, PublicKey, Result, Role};
use nova_phone_feed::{Snapshot, Update};
use nova_private_dir::PrivateDir;
use std::path::Path;

/// The uid of the computer's owner user, the only one the service talks to; written once at init.
pub const OWNER_FILE: &str = "owner";

/// The registry's file in the authority's directory.
pub const REGISTRY_FILE: &str = "registry";
/// Largest registry file read back: 256 devices with their tombstones and the feed's log take well under it.
const MAX_FILE: u64 = 32 * 1024 * 1024;

/// The adapter's own clock, for `until` in `confirmed` (the port gives it no time).
pub trait Clock {
    /// Unix seconds.
    fn now(&self) -> u64;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }
}

pub struct DiskRegistry<C> {
    dir: PrivateDir,
    book: Book,
    root: PublicKey,
    clock: C,
    /// A write failed: no more changes in this process.
    broken: bool,
}

impl<C: Clock> DiskRegistry<C> {
    fn new(dir: PrivateDir, book: Book, root: [u8; 32], clock: C) -> Self {
        Self { dir, book, root: PublicKey { role: Role::Root, public: root.to_vec() }, clock, broken: false }
    }

    /// An empty registry of the computer `root`. Fails if one exists.
    pub fn create(mut dir: PrivateDir, root: [u8; 32], clock: C) -> Result<Self> {
        if dir.has(REGISTRY_FILE).map_err(|_| "cannot read the registry")? { return Err("a registry exists"); }
        let book = Book::default();
        dir.create(REGISTRY_FILE, &record::encode(&book)?).map_err(|_| "cannot store the registry")?;
        Ok(Self::new(dir, book, root, clock))
    }

    /// The registry stored in `dir`, every signed document checked under `root`.
    pub fn open(dir: PrivateDir, root: [u8; 32], clock: C) -> Result<Self> {
        let bytes = dir.read(REGISTRY_FILE, MAX_FILE).map_err(|_| "cannot read the registry")?.ok_or("no registry")?;
        let root_key = PublicKey { role: Role::Root, public: root.to_vec() };
        Ok(Self::new(dir, record::decode_book(&bytes, &root_key)?, root, clock))
    }

    /// Keeps `next` once its file is durable; a failure poisons this value.
    fn commit(&mut self, next: Book, what: &'static str) -> Result<()> {
        let bytes = record::encode(&next).inspect_err(|why| tracing::error!(what, why, "registry change not encodable; nothing written"))?;
        if let Err(error) = self.dir.replace(REGISTRY_FILE, &bytes) {
            self.broken = true;
            tracing::error!(what, %error, "registry write failed, outcome unknown: the registry refuses every change until the service restarts");
            return Err("registry write failed; outcome unknown");
        }
        self.book = next;
        Ok(())
    }

    /// A change of a copy, kept if it changed anything. Every refusal of a poisoned registry is logged.
    fn change(&mut self, what: &'static str, change: impl FnOnce(&mut Book) -> Result<bool>) -> Result<()> {
        if self.broken {
            tracing::warn!(what, "change refused: the registry is poisoned by an earlier failed write; restart the service");
            return Err("the registry needs a restart after a failed write");
        }
        let mut next = self.book.clone();
        if change(&mut next)? { self.commit(next, what) } else { Ok(()) }
    }

    /// A write failed in this process: every change is refused until a restart reads the file again.
    pub fn broken(&self) -> bool { self.broken }

    /// The owner applied the feed up to `generation`; stored durably. Returns whether that is news.
    pub fn acknowledge(&mut self, generation: u64) -> Result<bool> {
        let mut news = false;
        self.change("acknowledge", |book| { news = book.acknowledge(generation)?; Ok(news) })?;
        Ok(news)
    }

    /// The highest generation the owner acknowledged.
    pub fn acknowledged(&self) -> u64 { self.book.acknowledged }

    /// A new signed declaration in force: signed by this computer's root, of a higher generation.
    pub fn declare(&mut self, signed: &[u8]) -> Result<()> {
        let declared = record::declared(signed, &self.root)?;
        self.change("declare", |book| book.declare(declared).map(|()| true))
    }

    /// Names the computer's owner user once (init); never changed afterwards.
    pub fn set_owner(&mut self, uid: u32) -> Result<()> {
        self.dir.create(OWNER_FILE, uid.to_string().as_bytes()).map_err(|_| "cannot store the owner (is it set already?)")
    }

    /// The owner user named at init.
    pub fn owner(&self) -> Result<u32> {
        let bytes = self.dir.read(OWNER_FILE, 16).map_err(|_| "cannot read the owner")?.ok_or("no owner set")?;
        std::str::from_utf8(&bytes).ok().and_then(|s| s.trim().parse().ok()).ok_or("owner malformed")
    }

    /// The signed declaration in force and its generation.
    pub fn declared(&self) -> Option<(&[u8], u64)> { self.book.declaration.as_ref().map(|d| (d.signed.as_slice(), d.generation)) }

    /// Ends every registration of `device` for good.
    pub fn revoke(&mut self, device: &Id) -> Result<()> { self.change("revoke", |book| Ok(book.revoke(device))) }

    /// The whole D-C feed now: active registrations only.
    pub fn snapshot(&self) -> Snapshot { self.book.snapshot() }

    /// The feed's updates after `generation`; `None`: take a snapshot.
    pub fn since(&self, generation: u64) -> Result<Option<Vec<Update>>> { self.book.since(generation) }

    #[cfg(test)]
    pub(crate) fn dir_mut(&mut self) -> &mut PrivateDir { &mut self.dir }
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize { self.book.entries.iter().filter(|e| e.active.is_none()).count() }
}

impl<C: Clock> Registry for DiskRegistry<C> {
    fn view(&self, link: Option<&Id>) -> View { self.book.view(link) }

    fn register(&mut self, registration: &Registration, expected: u64) -> Result<()> {
        self.change("register", |book| book.register(registration, expected).map(|()| true))
    }

    fn confirmed(&mut self, receipt: &Id, decides: bool) -> Result<()> {
        let now = self.clock.now();
        self.change("confirmed", |book| book.confirmed(receipt, decides, now))
    }

    fn held(&self, receipt: &Id) -> Option<(Registration, Option<bool>)> {
        self.book.entries.iter().find(|e| e.registration.digest == *receipt).map(|e| (e.registration.clone(), e.active))
    }

    fn abandon(&mut self, receipt: &Id) {
        // The port gives no answer: a failure is logged and has poisoned the registry (refusing every later change);
        // the registration's durable `until` still ends it.
        if let Err(why) = self.change("abandon", |book| Ok(book.abandon(receipt))) { tracing::error!(why, "abandon not stored"); }
    }

    fn expire(&mut self, now: u64) {
        // As `abandon`; the service refuses to serve a registry poisoned at start (`main`).
        if let Err(why) = self.change("expire", |book| Ok(book.expire(now))) { tracing::error!(why, "expiry not stored"); }
    }
}

/// A new authority state at `path` (the directory must not exist): the directory 0700, a new root key, an empty
/// registry.
pub fn init<C: Clock>(path: &Path, clock: C) -> Result<(FileKey, DiskRegistry<C>)> {
    let mut dir = PrivateDir::open(path, true).map_err(|_| "cannot make the authority's directory")?;
    let key = FileKey::create(&mut dir)?;
    let public = crate::ports::RootKey::public(&key);
    Ok((key, DiskRegistry::create(dir, public, clock)?))
}

/// The authority state at `path`, held by this process until the values are dropped.
pub fn open<C: Clock>(path: &Path, clock: C) -> Result<(FileKey, DiskRegistry<C>)> {
    let dir = PrivateDir::open(path, false).map_err(|_| "cannot open the authority's directory (missing, not private, held or unfinished)")?;
    let key = FileKey::load(&dir)?;
    let public = crate::ports::RootKey::public(&key);
    Ok((key, DiskRegistry::open(dir, public, clock)?))
}
