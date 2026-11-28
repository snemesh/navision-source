// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test doubles of the ports and one honest phone, shared by the automaton's test modules. Published keys only.
use crate::*;
use nova_phone::trust::*;
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

// The published test keys and signing helpers of nova-phone's trust tests, not a second copy of them.
#[allow(dead_code)] // the helpers of retained vectors are not used here
#[path = "../../nova-phone/tests/trust/support.rs"]
mod support;
pub use support::{device_key, id, intent, raw_sign, root, sign};

pub const NOW: u64 = 1_800_000_000;

/// The root key. `other_document` flips a grant before signing; `before` runs inside `sign` (a race in the middle).
#[derive(Default)]
pub struct Key { pub other_document: bool, pub before: Option<Box<dyn Fn()>> }

impl RootKey for Key {
    fn public(&self) -> [u8; 32] { root() }
    fn sign(&self, body: Body) -> Result<Signed> {
        if let Some(before) = &self.before { before(); }
        match body {
            Body::Receipt(mut receipt) => {
                if self.other_document { receipt.grants.say = !receipt.grants.say; }
                Ok(sign(Body::Receipt(receipt)))
            }
            _ => Err("the root key signs receipts and declarations only"),
        }
    }
}

/// Randomness: counts up; `broken` gives zeros or fails from the given call on.
#[derive(Default)]
pub struct Counter { pub n: u8, pub broken: Option<(u8, bool)> }

impl Fresh for Counter {
    fn fresh(&mut self) -> Result<Id> {
        self.n += 1;
        match self.broken {
            Some((from, zero)) if self.n >= from => if zero { Ok([0; 32]) } else { Err("no source") },
            _ => Ok(id(self.n)),
        }
    }
}

/// A registry record and whether it was activated (and decides).
#[derive(Clone, Debug)]
pub struct Record { pub registration: Registration, pub active: Option<bool> }

/// The durable registry as the root service would keep it; one value shared by every automaton of a test.
#[derive(Default)]
pub struct Book {
    pub state: u64,
    pub declaration: u8,
    pub known: Option<Known>,
    pub records: Vec<Record>,
    pub abandoned: Vec<Id>,
    /// The adapter's own clock, for `until` checks in `confirmed`.
    pub clock: u64,
    /// The next write fails without writing.
    pub full: bool,
    /// The next write is made and then reported as failed (outcome unknown to the caller).
    pub lost: bool,
    /// Activations fail without writing.
    pub refuse_confirm: bool,
    /// Activations stored, in order.
    pub serving: Vec<(Id, bool)>,
}

#[derive(Clone, Default)]
pub struct Shared(pub Rc<RefCell<Book>>);

impl Registry for Shared {
    fn view(&self, link: Option<&Id>) -> View {
        let book = self.0.borrow();
        let known = link.and_then(|link| book.known.clone().filter(|k| k.keys.link.id() == *link));
        View { state: book.state, declaration: id(50 + book.declaration), known }
    }
    fn register(&mut self, registration: &Registration, expected: u64) -> Result<()> {
        let mut book = self.0.borrow_mut();
        if book.state != expected { return Err("the registry changed"); }
        if std::mem::take(&mut book.full) { return Err("store"); }
        book.state += 1;
        book.records.push(Record { registration: registration.clone(), active: None });
        if std::mem::take(&mut book.lost) { return Err("outcome unknown"); }
        Ok(())
    }
    fn confirmed(&mut self, receipt: &Id, decides: bool) -> Result<()> {
        let mut book = self.0.borrow_mut();
        if book.refuse_confirm { return Err("store"); }
        let clock = book.clock;
        let record = book.records.iter_mut().find(|r| r.registration.digest == *receipt).ok_or("unknown registration")?;
        if record.active.is_none() && clock >= record.registration.until { return Err("registration past its end"); }
        if record.active == Some(decides) { return Ok(()); }
        record.active = Some(decides);
        book.state += 1;
        book.serving.push((*receipt, decides));
        Ok(())
    }
    fn held(&self, receipt: &Id) -> Option<(Registration, Option<bool>)> {
        self.0.borrow().records.iter().find(|r| r.registration.digest == *receipt).map(|r| (r.registration.clone(), r.active))
    }
    fn abandon(&mut self, receipt: &Id) {
        let mut book = self.0.borrow_mut();
        book.abandoned.push(*receipt);
        book.records.retain(|r| r.registration.digest != *receipt || r.active.is_some());
    }
    fn expire(&mut self, now: u64) {
        self.0.borrow_mut().records.retain(|r| r.active.is_some() || now < r.registration.until);
    }
}

impl Shared {
    pub fn book(&self) -> std::cell::RefMut<'_, Book> { self.0.borrow_mut() }
}

pub type Authority = Pairings<Key, Shared, Counter>;

pub fn authority() -> Authority { over(Shared::default(), Key::default(), NOW) }

/// An authority process over this registry, started at `now`.
pub fn over(registry: Shared, key: Key, now: u64) -> Authority {
    Pairings::new(key, registry, Counter { n: 100, broken: None }, Limits::default(), now)
}

pub fn wanted() -> Wanted { Wanted { projects: vec!["alpha".into(), "beta".into()], say: true, decide: true } }

#[derive(Default)]
pub struct Marks(BTreeSet<Id>);

impl Burnt for Marks {
    fn burn(&mut self, offer: Id) -> std::result::Result<(), BurnError> {
        if self.0.insert(offer) { Ok(()) } else { Err(BurnError::Used) }
    }
}

pub fn phone(offer: &Offer, marks: &mut Marks, decision: bool) -> Attempt { phone_at(offer, marks, decision, NOW) }

/// [`phone`] at `now`.
pub fn phone_at(offer: &Offer, marks: &mut Marks, decision: bool, now: u64) -> Attempt {
    let decision = decision.then(|| device_key(Role::Decision).public);
    let keys = Keys { link: device_key(Role::Link).public, request: device_key(Role::Device).public, decision };
    let draft = Draft::new(offer.clone(), keys, "iPhone Тест".into(), id(200), now, marks).unwrap();
    let signature = raw_sign(Role::Link, &draft.preimage().unwrap());
    draft.sign(&signature).unwrap()
}

/// One run up to the question: the offer's digest, the object to ask about, the phone's attempt and its code.
pub fn asked<K: RootKey, R: Registry, F: Fresh>(a: &mut Pairings<K, R, F>, decision: bool) -> (Id, Pending, Attempt, u32) {
    let (digest, pending, attempt, code, _) = asked_with_reveal(a, decision);
    (digest, pending, attempt, code)
}

/// As [`asked`], with the bytes of the reveal the authority accepted.
pub fn asked_with_reveal<K: RootKey, R: Registry, F: Fresh>(a: &mut Pairings<K, R, F>, decision: bool) -> (Id, Pending, Attempt, u32, Vec<u8>) {
    asked_with_reveal_at(a, decision, NOW)
}

/// [`asked_with_reveal`] at `now`.
pub fn asked_with_reveal_at<K: RootKey, R: Registry, F: Fresh>(a: &mut Pairings<K, R, F>, decision: bool, now: u64)
    -> (Id, Pending, Attempt, u32, Vec<u8>) {
    let offer = a.offer(wanted(), now).unwrap();
    let digest = offer.digest().unwrap();
    let mut attempt = phone_at(&offer, &mut Marks::default(), decision, now);
    let nonce = a.commit(attempt.commit(), now).unwrap();
    let reveal = attempt.nonce(&nonce, now).unwrap();
    let (code, signed_intent) = (reveal.code, reveal.signed_intent.to_vec());
    let pending = a.reveal(&digest, &signed_intent, now).unwrap();
    (digest, pending, attempt, code, signed_intent)
}

pub fn confirmations(paired: &Paired) -> Vec<Vec<u8>> {
    paired.confirmations.iter().map(|c| paired.confirmation(c.role, &raw_sign(c.role, &c.preimage)).unwrap()).collect()
}

/// A scratch directory 0700 under the temp dir, removed on drop.
pub struct Scratch(std::path::PathBuf);

impl Scratch {
    pub fn new() -> Self {
        use std::{os::unix::fs::PermissionsExt, sync::atomic::{AtomicU32, Ordering}};
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("nova-phone-authd-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        // The walk refuses ancestors others may write, whatever the umask.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
    pub fn path(&self, name: &str) -> std::path::PathBuf { self.0.join(name) }
}

impl Default for Scratch {
    fn default() -> Self { Self::new() }
}

impl Drop for Scratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// The adapter's clock, moved by the test.
#[derive(Clone, Default)]
pub struct At(pub Rc<std::cell::Cell<u64>>);

impl Clock for At {
    fn now(&self) -> u64 { self.0.get() }
}
