// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Placement v1 (docs/phone/b2-media-placement.md): the session's offered files, each at the journal entry that names
//! it, so the phone puts a picture inside its message instead of guessing by time or name. A projection of what the
//! journal and the media store already hold: no policy of its own, nothing written but the offers `Files` makes too.
use super::{media_store::MediaStore, session_files::{self, Named}};
use nova_agent::follow::Delivery;
use nova_phone::app::{media::{MediaError, Placement}, Id};
use std::path::Path;

/// The session's files placed, newest entry first (the order and bound of `session_files::named`). `device`: the
/// delivery `device_id` of the asking phone's binding — only its own messages get their message id back.
pub(crate) fn placed(store: &MediaStore, scope: Id, journals: &Path, session: u64, device: &str) -> Result<Vec<Placement>, MediaError> {
    let named = session_files::offer(store, scope, journals, session).map_err(|e| {
        tracing::warn!(session, %e, "phone: the session's files are not placed");
        MediaError::Storage
    })?;
    Ok(placements(store, scope, &named, device))
}

/// Each named file this scope can download (an offer, or the phone's own upload delivered there) at its entry.
fn placements(store: &MediaStore, scope: Id, named: &[Named], device: &str) -> Vec<Placement> {
    named.iter().filter_map(|n| store.serving(scope, &n.path).map(|file| Placement { entry: n.entry, file, message: own(n.delivery.as_ref(), device) }))
        .collect()
}

/// The phone's own message id when `delivery` is this device's (`media::delivery` writes it as 32 hex digits).
fn own(delivery: Option<&Delivery>, device: &str) -> Option<[u8; 16]> {
    let d = delivery.filter(|d| d.device_id == device)?;
    let hex = d.client_msg_id.as_bytes();
    if hex.len() != 32 { return None; }
    let mut id = [0u8; 16];
    for (i, pair) in hex.chunks(2).enumerate() { id[i] = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?; }
    (id != [0; 16]).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::{Entry, Item};
    use nova_phone::app::media::{Manifest, MediaKind};

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nova-phone-placement-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("7/files")).unwrap();
        std::fs::create_dir_all(d.join("7/shots")).unwrap();
        d
    }
    fn user(seq: u64, text: &str, files: &[&Path], delivery: Option<(&str, &str)>) -> String {
        let mut v = serde_json::json!({"type": "user", "text": text, "attachments": files.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()});
        if let Some((device, msg)) = delivery { v["delivery"] = serde_json::json!({"device_id": device, "client_msg_id": msg}); }
        serde_json::to_string(&Entry { seq, at: 0, item: serde_json::from_value::<Item>(v).unwrap() }).unwrap()
    }

    #[test]
    fn each_file_stands_at_the_entry_naming_it_and_only_this_phone_gets_its_message_id() {
        let d = dir("entries");
        let store = MediaStore::open(d.join("media"), true).unwrap();
        let (mine, theirs, typed) = (d.join("7/files/фото.jpg"), d.join("7/files/b.png"), d.join("7/files/plan.pdf"));
        for f in [&mine, &theirs, &typed] { std::fs::write(f, b"bytes").unwrap(); }
        let msg = "0102030405060708090a0b0c0d0e0f10";
        let journal = [user(3, "подпись", &[&mine], Some(("phone:me", msg))), user(5, "", &[&theirs], Some(("phone:other", msg))),
            user(9, "из окна", &[&typed], None)].join("\n");
        std::fs::write(d.join("7.jsonl"), journal).unwrap();
        let scope = [7; 32];
        let got = placed(&store, scope, &d, 7, "phone:me").unwrap();
        let by: Vec<_> = got.iter().map(|p| (p.entry, p.file.manifest.name.as_str(), p.message)).collect();
        let id = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        assert_eq!(by, vec![(9, "plan.pdf", None), (5, "b.png", None), (3, "фото.jpg", Some(id))], "newest first; another phone's id never");
        let files = store.files(scope).unwrap();
        for p in &got { assert!(files.contains(&p.file), "a placement is a capability `Files` lists too"); }
        assert_eq!(placed(&store, scope, &d, 7, "phone:me").unwrap(), got, "stable: the same capability and entry on every ask");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_phones_own_upload_keeps_the_capability_finish_gave_it() {
        let d = dir("upload");
        let store = MediaStore::open(d.join("media"), true).unwrap();
        let copy = d.join("7/files/IMG_1.jpg");
        std::fs::write(&copy, b"jpeg").unwrap();
        let (scope, upload_blob) = ([7; 32], [42; 32]);
        let manifest = Manifest { name: "IMG_1.jpg".into(), kind: MediaKind::Image, size: 4, sha256: [9; 32] };
        store.publish(scope, upload_blob, copy.canonicalize().unwrap(), &manifest).unwrap();
        std::fs::write(d.join("7.jsonl"), user(4, "смотри", &[&copy], Some(("phone:me", "000000000000000000000000000000ff")))).unwrap();
        let got = placed(&store, scope, &d, 7, "phone:me").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].entry, got[0].file.blob), (4, upload_blob), "no second offer of a file the phone sent");
        let mut want = [0; 16];
        want[15] = 0xff;
        assert_eq!(got[0].message, Some(want));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_malformed_or_foreign_delivery_gives_no_message_id() {
        let d = |id: &str, m: &str| Delivery { device_id: id.into(), client_msg_id: m.into() };
        assert_eq!(own(Some(&d("phone:me", "zz")), "phone:me"), None);
        assert_eq!(own(Some(&d("phone:me", &"0".repeat(32))), "phone:me"), None, "the zero id is never a message");
        assert_eq!(own(Some(&d("phone:me", &"g".repeat(32))), "phone:me"), None);
        assert_eq!(own(Some(&d("desk", &"1".repeat(32))), "phone:me"), None);
        assert_eq!(own(None, "phone:me"), None);
    }
}
