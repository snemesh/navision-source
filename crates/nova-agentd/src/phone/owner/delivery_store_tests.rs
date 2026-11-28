// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The directory store: private and ours, pinned by its descriptor, one locked owner, a failure at every step of a
//! write — and the production ledger over it delivering one message id once under concurrent fresh proofs.
use super::*;
use crate::phone::{d1_fixture::keys, owner::delivery::{Ledger, LedgerError, Reservation}};
use nova_phone::app::{Intent, Outcome};
use std::{os::unix::fs::PermissionsExt, sync::{atomic::{AtomicU32, Ordering}, Arc, Mutex}};

const NAMESPACE: [u8; 32] = [21; 32];

fn say(message: u8) -> Intent { Intent::Say { target: keys::target(), message: [message; 16], text: "a".into() } }

fn scratch() -> PathBuf {
    let root = crate::journal::tests::scratch();
    std::fs::create_dir_all(&root).unwrap();
    // Not group-writable whatever the umask: the walk refuses ancestors others may change (an unsafe one is a test).
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    root
}

fn ledger(path: &std::path::Path, init: bool) -> Result<Ledger<Dir>, LedgerError> {
    Ledger::open(Dir::open(path.to_path_buf(), init).map_err(LedgerError::Store)?, init, NAMESPACE)
}

#[test]
fn the_store_survives_a_restart_with_one_owner_at_a_time() {
    let root = scratch();
    let path = root.join("delivery");
    let mut first = ledger(&path, true).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
    first.reserve(&say(1), &keys::binding()).unwrap();
    assert!(Dir::open(path.clone(), false).is_err(), "the lock is held");
    drop(first);
    let mut again = ledger(&path, false).unwrap();
    assert_eq!(again.reserve(&say(1), &keys::binding()).unwrap(), Reservation::Known(Outcome::Uncertain));
    drop(again);
    std::fs::write(path.join("pending"), b"unfinished").unwrap();
    assert!(Dir::open(path.clone(), false).is_err(), "an unfinished write is a person's decision, not an empty ledger");
    std::fs::remove_file(path.join("pending")).unwrap();
    std::fs::remove_file(path.join("snapshot")).unwrap();
    assert!(matches!(ledger(&path, false), Err(LedgerError::Corrupt(_))), "missing snapshot");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_directory_wider_than_0700_or_not_ours_is_refused() {
    let root = scratch();
    let path = root.join("delivery");
    drop(ledger(&path, true).unwrap());
    for mode in [0o777, 0o750, 0o701] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        assert!(Dir::open(path.clone(), false).is_err(), "{mode:o}");
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(Dir::open(path.clone(), false).is_ok());
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        std::os::unix::fs::chown(&path, Some(65534), None).unwrap();
        assert!(Dir::open(path.clone(), false).is_err(), "another user's directory");
    } else {
        eprintln!("skipped the foreign-owner case: only root can give the directory to another user");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn symlinks_are_refused_and_the_open_directory_stays_pinned() {
    let root = scratch();
    let path = root.join("delivery");
    drop(ledger(&path, true).unwrap());
    std::os::unix::fs::symlink(&path, root.join("alias")).unwrap();
    assert!(Dir::open(root.join("alias"), false).is_err(), "the directory itself through a symlink");
    std::fs::rename(path.join("snapshot"), root.join("saved")).unwrap();
    std::os::unix::fs::symlink(root.join("saved"), path.join("snapshot")).unwrap();
    assert!(Dir::open(path.clone(), false).and_then(|mut d| d.load()).is_err(), "the snapshot as a symlink");
    std::fs::remove_file(path.join("snapshot")).unwrap();
    std::fs::rename(root.join("saved"), path.join("snapshot")).unwrap();
    // After the open, the path may move or become a symlink to elsewhere: the store writes where it opened.
    let mut open = ledger(&path, false).unwrap();
    std::fs::rename(&path, root.join("moved")).unwrap();
    std::fs::create_dir(root.join("decoy")).unwrap();
    std::os::unix::fs::symlink(root.join("decoy"), &path).unwrap();
    open.reserve(&say(2), &keys::binding()).unwrap();
    assert!(!root.join("decoy/snapshot").exists());
    drop(open);
    let mut moved = ledger(&root.join("moved"), false).unwrap();
    assert_eq!(moved.reserve(&say(2), &keys::binding()).unwrap(), Reservation::Known(Outcome::Uncertain));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_lock_is_the_directory_itself_so_no_name_inside_can_let_a_second_owner_in() {
    // Review 582, finding 4: a lock file could be replaced between its check and the write. The lock is now the
    // directory's own inode: whatever happens to the names inside, a second store of the same directory is refused.
    let root = scratch();
    let path = root.join("delivery");
    let mut first = ledger(&path, true).unwrap();
    std::fs::write(path.join("lock"), b"").unwrap();
    std::fs::remove_file(path.join("lock")).unwrap();
    assert!(Dir::open(path.clone(), false).is_err(), "still locked: no name decides it");
    first.reserve(&say(1), &keys::binding()).unwrap();
    // The same directory reached by another path (a hard link is impossible for directories; a bind of the parent is
    // the same inode): still the one lock.
    std::fs::rename(&path, root.join("moved")).unwrap();
    assert!(Dir::open(root.join("moved"), false).is_err(), "the moved directory is still locked");
    drop(first);
    assert!(Dir::open(root.join("moved"), false).is_ok(), "the lock goes with its owner");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_unsafe_ancestor_is_refused_before_the_directory_is_opened() {
    // Review 582, finding 4: `O_NOFOLLOW` guards only the last component; the walk guards every one.
    let root = scratch();
    std::fs::create_dir(root.join("real")).unwrap();
    std::fs::set_permissions(root.join("real"), std::fs::Permissions::from_mode(0o755)).unwrap();
    drop(ledger(&root.join("real/delivery"), true).unwrap());
    std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
    assert!(Dir::open(root.join("link/delivery"), false).is_err(), "a symlinked parent");
    assert!(Dir::open(root.join("link/fresh"), true).is_err(), "nor is anything created through it");
    assert!(!root.join("real/fresh").exists());
    assert!(Dir::open(root.join("real/../real/delivery"), false).is_err(), "`..` is refused");
    std::fs::set_permissions(root.join("real"), std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(Dir::open(root.join("real/delivery"), false).is_err(), "a parent others may write and rename in");
    std::fs::set_permissions(root.join("real"), std::fs::Permissions::from_mode(0o1777)).unwrap();
    assert!(Dir::open(root.join("real/delivery"), false).is_ok(), "a sticky one, as /tmp, keeps our entries ours");
    std::fs::set_permissions(root.join("real"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Dir::open(root.join("real/delivery"), false).is_ok());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_failure_at_every_step_freezes_and_reopens_honestly() {
    // (step, the next open: Some(outcome of the failed id) | None = refused for its pending marker)
    let cases = [(Step::Marker, Some(Reservation::New)), (Step::Write, None), (Step::Rename, None), (Step::Unmark, None),
        (Step::AfterAll, Some(Reservation::Known(Outcome::Uncertain)))];
    for (step, reopened) in cases {
        let root = scratch();
        let path = root.join("delivery");
        let mut open = ledger(&path, true).unwrap();
        open.reserve(&say(1), &keys::binding()).unwrap();
        open.store_mut().fail_at(Some(step));
        assert!(matches!(open.reserve(&say(2), &keys::binding()), Err(LedgerError::Store(_))), "{step:?}");
        open.store_mut().fail_at(None);
        assert!(matches!(open.reserve(&say(3), &keys::binding()), Err(LedgerError::Frozen)), "{step:?}: frozen until a restart");
        drop(open);
        match reopened {
            None => assert!(Dir::open(path.clone(), false).is_err(), "{step:?}: pending marker"),
            Some(outcome) => {
                let mut again = ledger(&path, false).unwrap();
                assert_eq!(again.reserve(&say(2), &keys::binding()).unwrap(), outcome, "{step:?}");
                assert_eq!(again.reserve(&say(1), &keys::binding()).unwrap(), Reservation::Known(Outcome::Uncertain), "{step:?}");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

mod path {
    //! The production path of one Say, with fakes only where the outside is: admission, release guard, ledger, gate.
    use crate::phone::{d1_fixture::keys, owner::{admission::{Admission, Admitted, Limits, Profile}, feed::{tests::registration, Event, View},
        gate::Gate, guard::{self, Incarnations, Sessions}, ports::{Clock, Fresh, Registration, Respond}}};
    use nova_phone::app::{Document, Id, Intent, Payload, Signed};
    use std::sync::{Arc, Mutex};

    struct Owner;
    impl Respond for Owner { fn sign(&self, d: Document) -> Result<Signed, &'static str> { Ok(keys::sign(d)) } }
    struct Now;
    impl Clock for Now { fn now(&self) -> u64 { 100 } }
    struct Counter(u8);
    impl Fresh for Counter { fn fresh(&mut self) -> Id { self.0 += 1; [self.0; 32] } }
    pub struct Hub;
    impl Sessions for Hub {
        fn created(&self, _: u64) -> Option<i64> { Some(1) }
        fn member(&self, project: &str, _: u64) -> bool { project == keys::target().project }
    }
    impl Incarnations for Hub { fn incarnation(&self, _: u64, _: i64) -> Id { keys::target().incarnation } }

    /// `n` admitted copies of `intent`, each by its own fresh challenge and proof, and the view and gate they run under.
    pub fn admitted(intent: &Intent, n: usize) -> (Arc<Mutex<View>>, Gate, Vec<Admitted>) {
        let view = Arc::new(Mutex::new(View::default()));
        let own = Registration { binding: keys::binding(), ..registration(1) };
        view.lock().unwrap().apply(Event::Snapshot { generation: 1, declaration: keys::declaration(), registrations: vec![own], tombstones: vec![] });
        let limits = Limits { per_registration: n, total: n, ..Limits::default() };
        let mut door = Admission::new(view.clone(), Owner, Now, Counter(1), Profile::ONE, limits);
        let challenges: Vec<Signed> = (0..n).map(|_| {
            door.challenge(&keys::sign(Document { context: keys::initial([6; 32]), payload: Payload::Intent(intent.clone()) }), [6; 32]).unwrap()
        }).collect();
        let admitted = challenges.iter().map(|c| {
            let proof = Document { context: c.document.context.clone(), payload: Payload::Proof { challenge: c.digest().unwrap() } };
            door.prove(&keys::sign(proof), [6; 32]).unwrap()
        }).collect();
        (view.clone(), Gate::new(view), admitted)
    }

    pub fn release(view: &Arc<Mutex<View>>, admitted: &Admitted) -> crate::phone::owner::gate::Release {
        guard::release(view, Profile::ONE, &Hub, &Hub, admitted).unwrap()
    }
}

#[test]
fn concurrent_fresh_proofs_of_one_message_id_reach_the_consumer_once() {
    // Review 578, item 6: several copies of one Say, each admitted by its own fresh proof, race on their own threads
    // through the production path — release guard, ledger on a real directory, gate — to a counted consumer.
    for _ in 0..16 {
        let root = scratch();
        let ledger = Arc::new(Mutex::new(ledger(&root.join("delivery"), true).unwrap()));
        let (view, gate, admitted) = path::admitted(&say(7), 8);
        let consumed = Arc::new(AtomicU32::new(0));
        let outcomes: Vec<Outcome> = admitted.into_iter().map(|admitted| {
            let (ledger, consumed, view, gate) = (ledger.clone(), consumed.clone(), view.clone(), gate.clone());
            std::thread::spawn(move || {
                let release = path::release(&view, &admitted);
                let reserved = ledger.lock().unwrap().reserve(&admitted.intent, &admitted.context.binding).unwrap();
                match reserved {
                    Reservation::New => {
                        gate.send(&release, || consumed.fetch_add(1, Ordering::SeqCst)).unwrap();
                        ledger.lock().unwrap().accept(&admitted.intent, &admitted.context.binding).unwrap();
                        Outcome::Accepted
                    }
                    Reservation::Known(outcome) => outcome,
                }
            })
        }).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(consumed.load(Ordering::SeqCst), 1, "exactly one call of the consumer");
        assert_eq!(outcomes.len(), 8);
        assert!(outcomes.iter().all(|o| matches!(o, Outcome::Accepted | Outcome::Uncertain)), "{outcomes:?}");
        std::fs::remove_dir_all(root).unwrap();
    }
}
