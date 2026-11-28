# Media placement v1: files at their messages, previews

Status: contract and owner adapter on branch `nova/s544-entry-files`, isolated tests only; not merged, not installed.
Asked by the client (541 → 647, iOS `docs/handoff/ATTACHMENTS-IN-MESSAGES-541.md` at `36f95a0`): an incoming picture
must stand as a thumbnail inside the message it belongs to, and the phone's own caption must not show twice.

## What was lost, and where

The journal knows each file's message: `Item::User.attachments` (with `delivery` when a phone sent it) and
`Event::Shots.shots`, each in an entry with its `seq`. Two places dropped it:

- `phone/projection.rs` projects `Item::User` to `Content::User { text }` and shots to `Withheld` — the text only;
- `serve/session_files.rs::named()` walked the entries and kept the paths without their `seq`.

The phone got `Entries` (with `seq`) and `Files` (with capabilities) and nothing joining them, so it could only guess
by time or name — which it must not.

## Decision: new operations, not a new field

The app codec is positional and strict (`wire.rs`, `app/codec.rs`): a record is its fields in order, an unknown tag is
an error, and `decode` refuses trailing bytes. A field appended to `FileRef` is not transparent: the codec of
TestFlight 0.1.0 (3) — contract `65475cb55`, whose `crates/nova-phone/src` the app vendors byte for byte
(`Vendor/nova-phone-contract/UPSTREAM.json` at the iOS tag `testflight-0.1.0-3`) — answers a `Files` frame with
`entry: Option<u64>` after its `FileRef` with `err:trailing bytes`, `None` or `Some` alike (probe below). Changing
`Content::User` the same way would break every `Entries` page.

So placement v1 adds two media operations with tags no earlier codec used, and changes no earlier byte:

| Tag | Intent (phone → owner) | Answer (owner → phone) |
|---|---|---|
| media intent 10 | `Placed { target }` | body 7 `Placed { files: Vec<Placement> }` |
| media intent 11 | `Preview { target, blob: Id, edge: u16 }` | body 8 `Preview { blob: Id, picture: Option<Picture> }` |

Field order on the wire (`media/codec.rs`):

- `Placement { entry: u64, file: FileRef, message: Option<[u8; 16]> }` (`FileRef` as before: `blob`, `manifest`);
- `Picture { width: u16, height: u16, sha256: Id, png: bytes ≤ PREVIEW_MAX }` (`PREVIEW_MAX` = 256 KiB, one chunk);
- `Option` is `0` or `1` + value, `Vec` a `u16` count ≤ 128, as everywhere in the codec.

Validation (`media/validate.rs`): `Preview.edge` in `PREVIEW_EDGE_MIN..=PREVIEW_EDGE_MAX` (32..=512); `Placed` has no
zero blob, no blob twice, no zero message id, valid manifests; a `Picture` is non-empty, `width`/`height` > 0, its
longer side ≤ 512 and ≤ the asked `edge`, and the answer names the asked `blob`.

## Identities both sides share

| What | Identity | Who knows it |
|---|---|---|
| A message (journal entry) | `entry` = the entry's `seq` — the same `seq` `Entries`/`Watch` carry | owner journal; phone timeline |
| A file to download | `file.blob`, the scope's capability (device binding + session incarnation), as in `Files` | owner store; phone |
| A file's bytes | `file.manifest.sha256` (and `size`) | both, checked on download |
| The phone's own message | `message` = the 16-byte id the phone gave `SayWith` | phone; owner via `delivery` |

- A user message with attachments: every attachment's `entry` is that message's `seq`; the phone's own upload keeps
  the capability `Finish` gave it (no second offer of the Hub's copy).
- A tool's pictures (`Event::Shots`): `entry` is the shots entry's `seq`; on the phone that entry is `Withheld`, and
  the card takes its place.
- `message` is `Some` only when the entry's delivery is THIS binding's (`device_id` = `phone:<digest of binding>`), so a
  phone recognises its own `SayWith` and shows the caption once — in the card — instead of again as the entry's text.
- Order: newest entry first, at most 64 (`session_files::MAX_OFFERED`); a file named twice stands at its newest entry.
  What people attached takes these places first; the tools' shots fill the rest (a Dispatcher's 148 shots once
  pushed the phone's own pictures out of the list, and they stood at the end of its feed).
- Stable: asking again gives the same capability and entry while the file and its journal stay.

## Preview

`Preview { blob, edge }` → a PNG fitted into `edge` px on its longer side (never enlarged), with its SHA-256, which the
client checks before showing it (`client::media::Media::preview`). `None` when the file is not a picture the owner
draws: a document or video (`manifest.kind` not `Image`, never decoded), HEIC, a picture claiming over 50 MP, or a
preview over 256 KiB. `NotFound` for a capability of another scope; `Storage` when the file changed since its offer.
The owner draws on the connection's thread, never the Hub's, one preview at a time (memory stays one picture's), and
caches nothing: the phone keeps what it showed by `blob` + `sha256`. Traffic: a 256-px preview of a 12 MP photo is tens
of KiB instead of the file (up to 50 MiB).

## An owner before placement v1

An installed owner without this change decodes the first frame with the old codec: tag 10/11 is
`unknown media operation`, the exchange ends the connection before its challenge (`exchange.rs`, `failed`), and the
phone reads a transport error before proof. `client::media::Media::placed` turns that into `Placed::Unsupported` only
after `Files` on a fresh connection to the same owner is answered; a lost network stays a transport error. With
`Unsupported` the phone keeps today's behaviour: `Files` in «Файлы разговора» and its own remembered places.
A phone of TestFlight 0.1.0 (3) never sends tags 10/11 and so never meets bodies 7/8.

## Evidence (isolated: no train, no install, no service touched)

- `scripts/check-phone-media-compat`: the codec of `65475cb55` itself, built from this repository's history, decodes
  this tree's frames: all 17 retained media frames `ok` (decode and re-encode byte for byte), placement intents
  `err:unknown media operation`, placement answers `err:media result tag`. Skips (77) when the revision is not in the
  clone. Probe of the rejected alternative: the `Files` frame with an `entry` field appended → `err:trailing bytes`.
- `crates/nova-phone/tests/d1_artifact/placement_vectors.json`: 6 positive signed frames, 5 negatives (edge under and
  over, duplicate blob, zero message id, picture over the edge); `media_vectors.json` unchanged.
- Owner end to end (`owner/run/placement_tests.rs`, `scripts/check-phone-stand`): relay → TLS → owner → real Hub; a
  1600×1200 PNG uploaded and sent with «вот фото», a 900×300 tool shot in the journal → `Placed` gives the shot at its
  entry and the photo at the `seq` that `Entries` serves as `User { text: "вот фото" }`, with the phone's message id and
  the capability `Finish` gave; previews 256×192 and 128×43, hashes checked.
- Unit: `serve/placement.rs` (entries, own vs other phone's id, upload capability kept), `serve/preview.rs` (fit,
  clamp, straight alpha, not a picture, other scope, changed file), `session_files.rs`.

## Limits

- The D1 fixture (simulator demo backend) keeps no session journal: it answers `Placed` with `Refused(NotFound)`, and
  `Preview` from its store. Demo and real placement must stay apart in the client.
- Previews are drawn on every ask; the client caches. HEIC has no preview (no decoder on the owner).
- `entry` is a journal `seq`: a session started anew (compaction into a new session) has its own entries.
- Real phone, real network and the installed owner are not exercised here: that is acceptance after install.
