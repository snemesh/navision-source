// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Actual on-disk registry/anchor recovery tests; caller-controlled anchor trust is explicitly separate.
use super::*;
use crate::journal::tests::scratch;

fn device() -> Device {
    Device { device_id: "synthetic".into(), capability: "public-fixture".into(), projects: vec!["A".into(), "B".into()],
        allow_say: true, revoked: false }
}
#[test]
fn actual_durable_narrower_grants_tombstones_and_exclusive_lock_survive_reopen() {
    let root = scratch(); std::fs::create_dir_all(&root).unwrap(); let dir = root.join("authority"); let anchor = root.join("anchor");
    assert!(Store::open(dir.clone(), false, Some(anchor.clone())).is_err());
    let store = Store::open(dir.clone(), true, Some(anchor.clone())).unwrap();
    assert!(Store::open(dir.clone(), false, Some(anchor.clone())).is_err(), "exclusive process lock");
    assert_eq!(store.enroll(device()).unwrap().projects.len(), 2);
    store.reduce("synthetic", vec!["A".into()], false).unwrap();
    assert!(!store.enroll(device()).unwrap().allow_say, "legacy importer cannot increase authority");
    assert!(store.reduce("synthetic", vec!["B".into()], false).is_err());
    drop(store);
    assert!(Store::open(dir.clone(), true, Some(anchor.clone())).is_err(), "explicit init cannot reset existing store");
    assert!(Store::open(dir.clone(), false, None).is_err(), "anchor policy cannot silently downgrade");
    let store = Store::open(dir.clone(), false, Some(anchor.clone())).unwrap();
    assert_eq!(store.enroll(device()).unwrap().projects, ["A"]);
    store.revoke("synthetic").unwrap(); store.revoke("not-enrolled-yet").unwrap(); drop(store);
    let store = Store::open(dir, false, Some(anchor)).unwrap();
    assert!(store.enroll(device()).is_err());
    let mut other = device(); other.device_id = "not-enrolled-yet".into(); assert!(store.enroll(other).is_err());
    drop(store); std::fs::remove_dir_all(root).unwrap();
}
/// #1995: a program another thread starts holds a copy of the locked file between its fork and exec.
#[test]
fn a_store_reopens_while_a_child_forked_in_its_life_still_lives() {
    let root = scratch(); std::fs::create_dir_all(&root).unwrap(); let dir = root.join("authority");
    let store = Store::open(dir.clone(), true, None).unwrap();
    let copy = crate::phone::held::tests::ForkedCopy::now();
    drop(store);
    let again = Store::open(dir.clone(), false, None).expect("the store that ended gave its lock back");
    assert!(Store::open(dir, false, None).is_err(), "exclusive while it lives");
    drop((again, copy)); std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn rollback_is_detected_with_retained_checkpoint_but_not_without_independent_anchor() {
    for anchored in [true, false] {
        let root = scratch(); std::fs::create_dir_all(&root).unwrap(); let dir = root.join("authority");
        let anchor = anchored.then(|| root.join("anchor"));
        let store = Store::open(dir.clone(), true, anchor.clone()).unwrap(); store.enroll(device()).unwrap();
        let old = std::fs::read(dir.join("snapshot")).unwrap(); store.revoke("synthetic").unwrap(); drop(store);
        std::fs::write(dir.join("snapshot"), old).unwrap();
        let reopened = Store::open(dir, false, anchor);
        if anchored { assert!(reopened.is_err(), "retained external checkpoint rejects older snapshot"); }
        else { assert!(reopened.unwrap().enroll(device()).is_ok(), "unanchored rollback is UNDETECTABLE, not a security guarantee"); }
        std::fs::remove_dir_all(root).unwrap();
    }
}
#[test]
fn pending_corrupt_missing_duplicate_and_checkpoint_alias_fail_closed() {
    for fault in ["pending", "dangling-pending", "corrupt", "missing", "duplicate"] {
        let root = scratch(); std::fs::create_dir_all(&root).unwrap(); let dir = root.join("authority");
        let store = Store::open(dir.clone(), true, None).unwrap(); store.enroll(device()).unwrap(); drop(store);
        match fault {
            "pending" => std::fs::write(dir.join("pending"), b"unfinished").unwrap(),
            "dangling-pending" => std::os::unix::fs::symlink("absent", dir.join("pending")).unwrap(),
            "corrupt" => std::fs::write(dir.join("snapshot"), b"truncated").unwrap(),
            "missing" => std::fs::remove_file(dir.join("snapshot")).unwrap(),
            _ => {
                let mut s: Snapshot = serde_json::from_str(&serde_json::from_slice::<Envelope>(&read(&dir.join("snapshot")).unwrap())
                    .unwrap().payload).unwrap();
                s.devices.push(device()); let payload = serde_json::to_string(&s).unwrap();
                let bytes = serde_json::to_vec(&Envelope { checksum: digest(payload.as_bytes()), payload }).unwrap();
                std::fs::write(dir.join("snapshot"), bytes).unwrap();
            }
        }
        assert!(Store::open(dir, false, None).is_err(), "{fault}"); std::fs::remove_dir_all(root).unwrap();
    }
    let root = scratch(); std::fs::create_dir_all(&root).unwrap(); let dir = root.join("authority");
    std::os::unix::fs::symlink(&dir, root.join("alias")).unwrap();
    assert!(Store::open(dir, true, Some(root.join("alias/anchor"))).is_err());
    std::fs::remove_dir_all(root).unwrap();
}
