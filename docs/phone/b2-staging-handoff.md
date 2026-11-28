# Staging handoff to the client (541) — candidate, NOT a production release

2026-11-17, s544. For parallel client work while P5–P9 continue. **Production HOLD unchanged:** nothing here is
canonical, importable as a production contract, or allowed into a release build; `canonical_release` and
`production_release` are false in the manifest. One writer per repository: 541 imports by the exporter, never
by editing NovaOS.

## The staging revision

| Field | Value |
|---|---|
| Revision | `2d220e05f41a98a3f7c92b4af59ecf07b23d7940` (branch `nova/s544`, pushed; PR 1843; not in main yet) |
| `signal_sha256` | `5b502ed2787338bf5f69889ce02e9ab702e2fd31625ece611942ee9185b7d848` |
| `tree_sha256` (exported crate files) | `4326096f2c2cfb3859e7d82a25e74dd2bea802d52a4a0441db290b2568f0601f` |
| Exporter `scripts/phone-export` SHA-256 | `0387f40b3de623efcff25a7ec514fa669ac6d994959d1c0c641cd1fbb0aabfbc` |
| Layers | trust `NAVISION-CONNECT-TRUST-CANDIDATE` profile 1; app `NAVISION-CONNECT-APP-CANDIDATE` profile 1; cargo feature `candidate` |
| Trust vectors `tests/trust/vectors.json` | `8b65b106e3572ac0f903059f2eba1f88134f0af7ff18e6f654361c5f00da7bff` |

Verify: in a clean NovaOS checkout, `git checkout --detach 2d220e05f41a98a3f7c92b4af59ecf07b23d7940`, then
`scripts/phone-export 2d220e05f41a98a3f7c92b4af59ecf07b23d7940 --out <empty dir>`; the printed `signal_sha256` must
equal the one above. The exporter refuses to describe a revision whose exporter is not itself.

### Receipt by 541 (2026-11-17)

541 reproduced `signal_sha256` and `tree_sha256` with the exporter from this revision, imported the export byte for
byte into a separate staging workspace the app and Release do not see (iOS repo `2b72dc5`, `50eaa4d`,
`docs/CANDIDATE-STAGING.md`), host tests 16/0. Open from 541: pairing frames on the connection and a locally served
stand — answered in [b2-pairing-transport.md](b2-pairing-transport.md) (design) and by the next staging row (stand).
Noted, not a blocker: `PairError::Input` covers both a bad name and bad keys; split when `device.rs` is next touched.

## What 541 may build on now

- The candidate trust and app layers (codec, vectors, `Device::pinned`, pairing automaton `trust::{Draft,
  Attempt, Burnt, Paired}`, client adapter `app::client` with its ports `Signer`, `Fresh`, `Connection`), as
  in [b2-app-candidate.md](b2-app-candidate.md), [b2-pairing-automata.md](b2-pairing-automata.md) and
  [b2-client-requirements.md](b2-client-requirements.md).
- **Local isolated integration tests** (simulator, Mac tests) against this candidate with the public test keys
  of the vectors: allowed and wanted. A stable candidate is enough for them; they need no production gate.
- Owner behaviour the client can rely on already (reviewed, P3/P5): denial is the connection's end (D-G); a
  revoke ends the stream with no byte sent after the cut; one intent per fresh connection; challenges are
  one-use and bound to the TLS exporter.

## What it is not

- Not a production contract: no App Store/TestFlight build, no real keys, no import into a release target.
- Not the criterion-6 fixture yet: the verified-peer stand (owner TLS → relay → real Hub → client adapter) is
  being built (P5); a following staging revision will name it. Until then the D1 simulator fixture revision 2
  ([b2-d1-serve-r2.md](b2-d1-serve-r2.md)) stays the only served peer, and it is on the older D1 protocol.
- The revision may change before P9; each staging revision is a new row here, earlier ones are not rewritten.

## Gates still open before a production signal (P9)

P5 (criterion-6 stand, TLS termination in the owner), P6 (independent review of transport/listener and client
adapter as a whole), P7 (installation and the live matrix with a person — needs the user's agreement), P2 (Apple
interop vectors from a device). See [b2-production-plan.md](b2-production-plan.md).

## RELEASE — profile 1 contract, 2026-11-17 (s544, plan R4)

**Revision `c77d52ca42822a46c9a7bcf6e753b16f08f12611`** (supersedes `8bd0e7126` before any import: it adds the
pairing constants `trust::{OFFER_SECONDS, CONFIRM_SECONDS, MAX_PAIRING_FRAME}`; wire bytes and vectors unchanged) (branch `nova/s544`, not yet in main — it goes there by the
train together with the server side, see the install request in the plan §3a). Import it with
`scripts/phone-export c77d52ca4 --out <empty dir>` run from that revision; compare:

| Field | Value |
|---|---|
| `release` / `cargo_feature` | `true` / `contract` |
| magics | `NAVISION-CONNECT-TRUST-1`, `NAVISION-CONNECT-APP-1`, profile 1 |
| `signal_sha256` | `f148ad5167bbe666c4ee0ac1aaeff7e747a81b5965c634951d0b54bffcbf0f62` |
| `tree_sha256` | `5c014cb237d7737ecb0833c2fcfaac07b9f5668cfdcfb924f71da1adf8176bb4` |
| exporter `scripts/phone-export` | `ef723e3de62d2edfe8ab4cfcea6c846e8028c644c00977046551d67299c70485` |
| `tests/trust/vectors.json` | `4e44ab8597ff73f39a7e18f7917932d699f3411d6804e0e16a314011e8e6b491` |
| `tests/d1_artifact/vectors.json` | `d4c235a18fbdddb826df678a5eff22d1e42d26d024a5fdcfe74e4aac7eb679d2` |
| `tests/d1_artifact/targets_vectors.json` | `2b0b29ab4d9c5dc624f73dc0578e0679ccb023f7002757932fb87978862d8e0c` |

What it is: the bytes of profile 1 are final — every earlier staging revision is superseded, its magics are refused.
The engineering basis: the production owner (`nova-agentd/src/phone/owner/{run,tls,pair,bus,keys,relay,start}`),
the root authority `nova-phone-authd` (`org.novaos.Phone1`, polkit `eu.novaos.phone.pair`, phone decoder in
`nova-polkit-agent`), reviews 569–587 with every known finding fixed. Not a claim: live pairing with a person,
the device's Face ID and the real network — those are the user's manual TestFlight acceptance.

Transport the client must implement (`nova_phone::transport`, in the export):
- TLS 1.3 only, full handshake, no resumption, **no 0-RTT**, ALPN `navision-connect/1`; the server certificate is
  self-signed **ECDSA P-256**; accept it only if SHA-256(SPKI DER) equals `TransportDeclaration::transport` (pairing:
  after O1 verified under the QR's root; later: the pinned declaration). Channel = RFC 9266 exporter
  (`EXPORTER-Channel-Binding`, empty context, 32 bytes).
- Frames: 4-byte big-endian length + body; pairing = first frame the bare `Commit` (64 bytes, no magic), application = a signed
  application document; one connection, one kind. Pairing order and review 587 items 5–7 per
  [b2-pairing-transport.md](b2-pairing-transport.md).
- Pairing QR: `navision-connect:pair/1?o=<offer hex>&e=<host:port>…` (`PairingCode::parse`, strict). The endpoints
  are hints; default port 47811; this computer is on DHCP — keep a manual address field.
- Pairing timing and bounds: `until = Receipt::issued + trust::CONFIRM_SECONDS` (120); offers live
  `trust::OFFER_SECONDS` (300); every pairing frame ≤ `trust::MAX_PAIRING_FRAME` (16 448) both ways.
- Budgets the owner enforces: 16 new connections/s (burst 32), 8 unauthenticated at once, 8 per registration, 4
  Watch streams per registration; pairing: 4 connections, one per offer (newest wins).

Not in profile 1 (closed in the UI until their revision, not stubs): decisions (answers/permissions/archive), media,
voice — plan R6–R8, each a later additive revision with its own signal.

## RELEASE — contract with decisions, media and the voice domain, 2026-11-17 (s544, plan R6–R8)

**Revision `9504af3bb788ce9fcf3959116742d762c2361dda`** — supersedes `c77d52ca4` for import (profile 1 bytes of
c77d52ca4 are unchanged; this revision is additive). Import with `scripts/phone-export 9504af3bb --out <empty dir>`:

| Field | Value |
|---|---|
| `release` / `cargo_feature` | `true` / `contract` |
| `signal_sha256` | `307338980872dd2aaefeebd8a685fbe1f6480c6c0ead407ebf53802c4cdc9ae5` |
| `tree_sha256` | `754fca24d90636bac7f7b3997d1f7927e8c5d9421536a109d8d6a69d4e6a7786` |
| exporter `scripts/phone-export` | `ef723e3de62d2edfe8ab4cfcea6c846e8028c644c00977046551d67299c70485` |
| `tests/trust/vectors.json` | `4e44ab8597ff73f39a7e18f7917932d699f3411d6804e0e16a314011e8e6b491` |
| `tests/d1_artifact/vectors.json` | `d4c235a18fbdddb826df678a5eff22d1e42d26d024a5fdcfe74e4aac7eb679d2` |
| `tests/d1_artifact/targets_vectors.json` | `2b0b29ab4d9c5dc624f73dc0578e0679ccb023f7002757932fb87978862d8e0c` |
| `tests/d1_artifact/decision_vectors.json` | `a577a9decf8db35d6f6320a1056cfbe42ee097124f2b578f6fc59adc129f680a` |
| `tests/d1_artifact/media_vectors.json` | `4d77df188362be3ad87f8f97e834bc2ff4f937e3e8ccc59362ab5adece46f0f0` |
| `tests/voice/vectors.json` | `646b4b01a8e6503e87bee5d1b35395270538feb20afcce05222d752a9bc6683f` |
| `tests/b2_research/vectors.json` | `dfdd7dfeac511813ceb8718dceff234a0bf673a080d83a0778a534fbf9255242` |

What changed after c77d52ca4 (new bytes, so a new import is required):
- **Decisions (R6, served by the owner).** `CardKind::Questions` (tag 4) beside `Question` (3). Rules the owner
  applies (`hub/phone_cards.rs`), the same consumers as the computer's window (`answer_by`, `reply`):
  - `Approval` / `ArchiveAsk`: `Answer::Allow` or `Answer::Deny`.
  - `Question` (one single-choice question): `Answer::Replies` with **exactly one** string — an option's label as shown, or the
    person's own words (any text ≤ `MAX_TEXT`). The card's `options` are the labels; `prompt` is the question.
  - `Questions` (several in one item, or one with `multi: true`): `options` empty; `input` = JSON
    `[{"question": str, "header": str, "multi": bool, "options": [label…]}, …]`; `Answer::Replies` with **one
    string per question, in that order** (option label or own words). A different count is refused, nothing applied.
  - `multi: true`: the phone may let the person pick several labels; send them in one string joined by `", "`
    (the Hub hands the reply text to the CLI as is, as the window does with typed text).
  - An item whose text does not fit a card is not offered at all (never shortened): answer it at the computer.
- **Media (R7, served by the owner).** Bytes as in c77d52ca4's media module; limits the owner returns in
  `MediaBody::Limits`: `max_chunk` 262 144, `max_blob` 52 428 800 (50 MiB), `max_message` 209 715 200 (200 MiB),
  `lifetime` 86 400 s (wall clock: survives an owner restart). `SayWith` = one message, `Accepted` only once durable.
- **Voice domain (R8, contract only).** `Intent::Talk { target }` (tag 20, needs `say`), then unsigned
  `voice::Up` / `voice::Down` frames (magic `NAVISION-CONNECT-VOICE-1`) in the same pinned connection; PCM16 mono,
  16 kHz up (320-sample frames), 24 kHz down. **Not served yet:** the owner answers Talk with an error until its
  adapter to the computer's «Разговор» lands; the phone keeps voice closed and says so.

## Answers to the client (541), 2026-11-17 — voice, computer → phone files, Settings «Телефон»

Contract unchanged by everything below unless a line says «new release».

1. **Voice (R8). Will do next after item 2, frames expected unchanged** → then one line «Talk is served from
   revision X»; a new release line only if the voice domain's bytes change. Already now (this commit): Talk is no
   longer a closed connection — after the proof the owner sends a **signed `Result { Error(Unsupported) }`** (APP
   magic) and the phone shows «голос пока не включён на компьютере», not «нет связи».
   How the phone reads the first frame after `voice::claim`: **VOICE magic → `Down::Lease`; APP magic → a signed
   `Result { Error(code) }`** (check it as any answer). There is **no «busy» refusal**: by b2-voice-port.md decision 1
   a Talk takes the session's single talk holder — the computer's window or another phone loses it, and the holder
   that lost gets `Down::LeaseLost { Replaced }`. So: «занято» never comes first; `Replaced` comes later, when
   someone else took the talk (say «Разговор перешёл на компьютер / другой телефон»). Unregistered / revoked /
   other grant are refused before a challenge (connection closed, as every intent); `say` missing or the session
   not in the grant → refused at admission/release, also a closed connection (owner logs the reason).
2. **Computer → phone files. Will do in the owner's next revision, contract unchanged** (`Files {target}` /
   `Download` as they are; the client works without changes). Published to a scope that sees the session: the
   pictures tools gave back in that session's journal (`Event::Shots` — screenshots, browser shots, written beside
   the journal by the Hub) and the files of its user messages (Hub `Stored`). **Not published:** paths an agent only
   names in its text (that would be a new policy of exposing arbitrary files). **Seq link:** not in this revision;
   `FileRef` has no `seq` — if the cards must sit in their message, that is an additive field and a new release line,
   asked separately.
   **«Запросить снимок экрана»:** the Hub has **no screenshot path of its own** (the screen is captured by the
   compositor through the agent's `screenshot` tool). Do not keep a button that pretends to be one. The real path is
   words to the agent («пришли снимок экрана»): its picture comes back as `Shots` and is offered by item 2. Either
   remove the item, or make it fill the composer with that request for the person to send explicitly.
3. **Settings «Телефон» (QR, devices, revoke, the switch). Will do after items 2 and 1**, in the same install
   revision as R8 if the user's install decision waits until then; until then `nova-agentd phone-pair --project …`
   is the real path, as the client shows. A line «Settings «Телефон» from revision X» comes with it.

R5 install stays the user's separate decision; nothing above installs anything.

### Voice details agreed with 541 (17.11, client `1c41fc9`), binding for the owner's Talk

- `Up::Cut.confirmed` = **count** of whole chunks heard (0 = none); `Up::Played.through` = **number** of the last
  whole chunk heard. The owner reads them so (b2-voice-port.md item 6); the client changes nothing.
- Pacing down: the owner keeps **≤ 30 s of speech ahead of `Played`**, one utterance after another — inside the
  phone's 120 s / 256 frames, no client budget change needed.
- `Ack {through}`: cumulative, in order of 20 ms frame `seq`; repeating it is harmless; the window advertised in
  `Lease` counts 20 ms frames and is below voxd's `IN_WINDOW` (50). A `through` beyond the window = owner bug.
- Revisions still owed by the owner as handoff lines: «files computer → phone from revision X», then «Talk is served
  from revision Y» (voxd's client audio is already merged into `nova/s544`, protocol `nova-voice` 10).

## Owner revisions for the client, 2026-11-17 (s544) — contract unchanged, the client stays on `9504af3bb`

Wire bytes and every vector file are identical to release `9504af3bb` (export of `e7d56d58d`: the same
`tests/*/vectors.json` hashes as the release table above). The export's `tree_sha256` differs
(`a0a4ca8d…daa68` vs `754fca24…7786`) **only** by `crates/nova-phone/src/scope.rs`: the «own networks» check of the
relay and of Settings → Телефон, moved there from `nova-phoned` (592); the client does not use it. No re-import.

- **files computer → phone from revision `267657e24`.** `Files {target}` now also lists, newest first (≤ 64 per
  session), the files of that session's messages: the Hub's copies of attachments of user messages
  (`Item::User.attachments`) and the pictures tools gave back (`Event::Shots`: screenshots, browser shots) — only files
  inside the session's own folder beside its journal, never a path an agent named in text. `MediaKind` by extension
  (png/jpg/jpeg/webp/gif/heic → Image, mp4/mov/webm/mkv → Video, m4a/mp3/wav/ogg/opus/flac → Audio, else File);
  `name` = the file's name (a hidden or invalid one → `file.<ext>`); `Download` verified by size and SHA-256 as before.
  A phone's own delivered upload is listed once. No `seq` link (that would be an additive field and a new release).
  Test: `run/media_tests.rs` (a shot appended to the journal is offered and downloads verified).
- **Talk is served from revision `e7d56d58d`.** Frames exactly as in `9504af3bb`; the agreed details hold:
  `Lease { window: 25, ingress_rate: 16000, egress_rate: 24000, codec: Pcm16 }` first; `Ack { through }` cumulative
  per 20 ms `seq` (a retried frame is re-acked, not heard twice; a gap → the phrase ends there); `Heard { done: false }`
  while recognising, `Heard { done: true }` when a phrase ended (it goes to the session as heard words, the Hub's
  «whom» judge included); the agent's answer is ONE utterance per message, `Says` per sentence before its chunks,
  `Speech` chunks numbered from 0, ≤ 30 s ahead of `Played`, `Spoken` after the last chunk went; `[молчу]` is never
  said; a quick phrase → `Quick { text }` always, spoken (its own utterance) only before the agent said anything;
  `Cut { confirmed = count }` → that message goes silent and its unheard text goes to the Hub (`Unheard`), `rest: true`
  silences the turn's rest; `Release` → `LeaseLost { Released }`; the window or another phone taking the talk →
  `LeaseLost { Replaced }`. A session that does not talk by voice (only a project's dispatcher or a companion does)
  → signed `Result { Error(Unsupported) }` instead of `Lease`. The voice is the one chosen in Settings → Голос; the
  ear is the default engine (Soniox). Tests: `run/talk/lease_tests.rs` (7) and `run/talk_tests.rs` end to end through
  TLS, the real Hub and a real `nova-voxd --fake`. **Not checked:** real Soniox/OpenAI over the network, a real iPhone.
- **Settings «Телефон» from revision `260218ef2`** (592's `7071716d1`… merged into `nova/s544`): access switch,
  pairing QR with the 5-minute countdown, phones list with «Отозвать». Checked headless and on a stand without the root
  authority; the QR and revoke against the installed `org.novaos.Phone1` only after R5.

**Install (R5) — one exact request for revision `e7d56d58d` or a later docs-only commit of `nova/s544`:**
b2-production-plan.md «Install request (R5)», updated today. Not executed.

### To 541's client `72b38f8` (17.11): Cut mid-lease, pairing again, new working keys — no contract change

- **Cut does not end the lease** (`e7d56d58d`, `run/talk/lease.rs`): after `Cut { utterance, confirmed, rest }` the
  owner hushes that speech, sends nothing more of it (late chunks from `nova-voxd` are dropped; no `Spoken` for it),
  tells the Hub what was unheard, and the lease and the ear go on. With `rest: true` (what the client always sends)
  the rest of the **current turn** stays silent too (the Hub takes it as unheard); the next turn — after the person's
  next phrase — is spoken again, with new utterance numbers. The edge the client named holds: an utterance with a NEW
  number sent before the Cut arrived is played.
- **Pairing the same phone again** is the authority's `replaces` (`nova-phone-authd/src/pairing.rs`, test
  `pairing_tests.rs`: same device id, the window says it replaces, grant revision grows). Nothing new on the owner.
- **New working keys (a new declaration generation), manual run:** with NovaOS installed (R5) — stop nothing, delete
  `/var/lib/novaos/phone-owner/1000/keys` (as demo), then restart `nova-agentd` when idle: the owner makes new keys,
  finds them undeclared and asks once in the protected window; on «yes» the authority signs generation + 1
  (`service/mod.rs` `declare`). Phones then see another transport key at the address. Not a separate feature of this
  candidate beyond that.

### Signal values, checked 2026-11-17 evening (for the installed TestFlight 0.1.0 (2), client pin `30733898…9ae5`)

- `f148ad5167bb…bcf0f62` is the signal of the **earlier** release `c77d52ca4` (profile 1 only), not of `9504af3bb`.
  `9504af3bb`'s signal is `307338980872dd2aaefeebd8a685fbe1f6480c6c0ead407ebf53802c4cdc9ae5` — what the client pins.
  A line in the client's `docs/RELEASE-CANDIDATE.md` that pairs `9504af3bb` with `f148ad51…` is a document error.
- The revision to install (`nova/s544` at `5cdd2ad2b` or a later docs-only commit; main `ee8a372f6` merged in) exports
  signal `7d38536d…a91bfd`. Against `9504af3bb` it differs ONLY by: `src/lib.rs` (+`pub mod scope;`), the new
  `src/scope.rs` (the relay's and Settings' «own networks» check, never on the wire), `Cargo.lock` (main's
  dependencies) and one plan document. Every protocol source file and every vector file is byte-identical: the wire is
  exactly `9504af3bb`; the installed client needs no new build and no re-import. The signal is the import's
  provenance, never sent or checked on the wire; no check was changed or weakened.
- Settings wording (5cdd2ad2b): section «Телефон», switch «Доступ с телефона», projects as switches, button «Подключить
  телефон» → QR «Действует ещё m:ss» (5 minutes), «Отозвать» per phone; the app is named «Navision Connect» (was
  «Пульт»). The protected window shows «Код: NNN NNN» and «Устройство: <name>». One order difference from the app's
  hint: the projects are chosen above the button (the button is disabled with «Выберите хотя бы один проект» until one
  is), not after pressing it.

## RELEASE — Dispatcher mode and task actions, 2026-11-19 (PR #1930, [b2-manage.md](b2-manage.md))

**Revision `052103264f8ce763dcf94d395d658d1c47c36f24`** (main, «Train: #1930») — supersedes `764ef7005` (the
streamed-voice revision of PR #1917, an ancestor of this one) for import; every earlier frame keeps its bytes, this
revision is additive. Import with `scripts/phone-export 052103264 --out <empty dir>` run from that revision; compare:

| Field | Value |
|---|---|
| `release` / `cargo_feature` | `true` / `contract` |
| magics | `NAVISION-CONNECT-TRUST-1`, `NAVISION-CONNECT-APP-1`, profile 1 |
| `signal_sha256` | `7505dcaef9d180f1b89b61a97828172a6433c576da6fb608b3e1708c4e33554d` |
| `tree_sha256` | `5411970acb114fe9552555a8378f8871d59936064a08f671985f88e48216e207` |
| exporter `scripts/phone-export` | `6a164166e3b4834ec4723d59f78d09a82ea58c91db03c436f2f343c8b90cfa86` (new: `docs/phone/b2-manage.md` joins the normative documents) |
| `tests/manage/vectors.json` | `c3866411f51ceee35ff75c23e2849e17cb8ebd29f9f2b25663a0d2d06d942c53` (new) |
| `tests/trust/vectors.json` | `4e44ab8597ff73f39a7e18f7917932d699f3411d6804e0e16a314011e8e6b491` |
| `tests/d1_artifact/vectors.json` | `d4c235a18fbdddb826df678a5eff22d1e42d26d024a5fdcfe74e4aac7eb679d2` |
| `tests/d1_artifact/targets_vectors.json` | `2b0b29ab4d9c5dc624f73dc0578e0679ccb023f7002757932fb87978862d8e0c` |
| `tests/d1_artifact/decision_vectors.json` | `a577a9decf8db35d6f6320a1056cfbe42ee097124f2b578f6fc59adc129f680a` |
| `tests/d1_artifact/media_vectors.json` | `4d77df188362be3ad87f8f97e834bc2ff4f937e3e8ccc59362ab5adece46f0f0` |
| `tests/d1_artifact/placement_vectors.json` | `4a6fa7ec65780cdf5b4cac5374575243669734dcdb9ca519ccc94aeeb4d24fa9` |
| `tests/d1_artifact/capture_vectors.json` | `2f0ff57933f355cd93f6cfb10fac17508fe1be0dcc3a4e80d08144bb1b95d25a` |
| `tests/voice/vectors.json` | `5ff9b76bfce42e3067547e41801406844348a477448312135ebe126d7f517bc4` |
| `tests/b2_research/vectors.json` | `dfdd7dfeac511813ceb8718dceff234a0bf673a080d83a0778a534fbf9255242` |

Exported twice from a clean worktree detached at the revision (once for the manifest, once with `--out`): the same
manifest; the exporter reports the revision in the local origin/main.

What changed after `764ef7005` (new bytes, so a new import is required):
- **Intents 21–29, results 21, 23–25** (table in [b2-manage.md](b2-manage.md) §1, allocation in
  [b2-app-candidate.md](b2-app-candidate.md#tag-allocation)): `Mode` / `SetMode` (the Dispatcher's permission mode:
  1 ask «Спрашивать», 2 auto «Автономно», 3 accept_edits «Принимать правки», 4 plan «План», 5 reviewed «Авто»;
  `offered` in the window's menu order `Autonomy::MENU`), the paged `TaskList` with `TaskRow::snoozed`, `Archived`,
  `Archive` (answered `Result::AtWork` while the tree is at work and `with_work` is false — nothing archived, nothing
  reserved), `Restore`, `Snooze { until }`, `Stop`, `Rename { title }`. The others answer with the existing `Receipt`.
- **Proof purpose 9, `ActionProof { challenge, action }`**, role Decision, `action` = SHA-256(`NAVISION-CONNECT-ACTION\0`
  ‖ the intent's bytes). `SetMode` and `Archive` need the `decide` right and a decision key that proved itself, proved
  only by `ActionProof`; `Restore`, `Snooze`, `Stop` and `Rename` need `say`; the reads need the project grant. The
  client adapter's `Signer::approve` signs it; its default refuses.
- `voice.rs` and `voice_direct.rs` differ from `764ef7005` in doc comments only (a streamed turn may be keyed again
  after its speech stream ended); `tests/voice/vectors.json` is byte-identical.
- **Older owners.** An owner of an earlier revision decodes none of the new tags and ends the connection before its
  challenge; the phone names that «the computer cannot do this yet — update NovaOS», not a generic failure.

Served by the production owner from this revision on (`owner/run/{mode,task_action}.rs`, `hub/phone_manage.rs`). Not a
claim: a switch or an archive from a real iPhone with Face ID — that is the user's manual TestFlight acceptance.

**Changed after this release by #1953** (not in `052103264`): the owner admits `SetMode` and `Archive` as the other task
actions, under `say` with the request key's `Proof` — the desktop switches the mode and archives with one click, so the
phone prompts for nothing. It still takes this release's `ActionProof` for those two (TestFlight 47, 48 keep working);
the client adapter of the next export sends the `Proof` and no longer calls `Signer::approve`
([b2-manage.md](b2-manage.md) §3).

## RELEASE — the activity of a conversation, 2026-11-20 (PR #1953, [b2-activity.md](b2-activity.md))

**Revision `da70868ca16a87189ffa56589c50e7caf54186b9`** (main, «Train: #1953») — supersedes `052103264` for import;
every earlier frame keeps its bytes (`scripts/check-phone-activity-compat`), this revision is additive. Import with
`scripts/phone-export da70868ca --out <empty dir>` run from that revision; compare:

| Field | Value |
|---|---|
| `release` / `cargo_feature` | `true` / `contract` |
| magics | `NAVISION-CONNECT-TRUST-1`, `NAVISION-CONNECT-APP-1`, profile 1 |
| `signal_sha256` | `1ad154cf3ebe1c7a5236145695adc8c0a2f7280ede35858389a6b2f15be9187d` |
| `tree_sha256` | `d12c290ac5b82a1141d8c3c2df2e8a6e8b75f508f3233f2e1295772c48f752a6` |
| exporter `scripts/phone-export` | `6a164166e3b4834ec4723d59f78d09a82ea58c91db03c436f2f343c8b90cfa86` (unchanged; `b2-activity.md` is not among its normative documents) |
| `tests/activity/vectors.json` | `f6a62c17d064918a91c47f9041f293a3bf47436b745de7dd7fb9be492ffd56c9` (new) |
| `tests/manage/vectors.json` | `e5b20d501e5369d3397813496fc699196ee27f2e2d418508441e02b66290ff89` (only the `unknown-operation` negative recorded again: its tag 30 is the activity's now, it uses 255) |
| `tests/trust/vectors.json` | `4e44ab8597ff73f39a7e18f7917932d699f3411d6804e0e16a314011e8e6b491` |
| `tests/d1_artifact/vectors.json` | `d4c235a18fbdddb826df678a5eff22d1e42d26d024a5fdcfe74e4aac7eb679d2` |
| `tests/d1_artifact/targets_vectors.json` | `2b0b29ab4d9c5dc624f73dc0578e0679ccb023f7002757932fb87978862d8e0c` |
| `tests/d1_artifact/decision_vectors.json` | `a577a9decf8db35d6f6320a1056cfbe42ee097124f2b578f6fc59adc129f680a` |
| `tests/d1_artifact/media_vectors.json` | `4d77df188362be3ad87f8f97e834bc2ff4f937e3e8ccc59362ab5adece46f0f0` |
| `tests/d1_artifact/placement_vectors.json` | `4a6fa7ec65780cdf5b4cac5374575243669734dcdb9ca519ccc94aeeb4d24fa9` |
| `tests/d1_artifact/capture_vectors.json` | `2f0ff57933f355cd93f6cfb10fac17508fe1be0dcc3a4e80d08144bb1b95d25a` |
| `tests/voice/vectors.json` | `5ff9b76bfce42e3067547e41801406844348a477448312135ebe126d7f517bc4` |
| `tests/b2_research/vectors.json` | `dfdd7dfeac511813ceb8718dceff234a0bf673a080d83a0778a534fbf9255242` |

Exported twice from a clean worktree detached at the revision (once for the manifest, once with `--out`): the same
manifest; the exporter reports the revision in the local origin/main.

What changed after `052103264` (new bytes, so a new import is required):
- **Intents 30–32, results 30 and 32, read kinds 7 and 8** ([b2-activity.md](b2-activity.md) §1, allocation in
  [b2-app-candidate.md](b2-app-candidate.md#tag-allocation)): `Activity { target, after, page }` (paged, the layout of
  `Entries`), `WatchActivity { target, after, budget }` (the stream of `Watch`, its entries with activity) and
  `DecisionsAt { project, page }` (`Dated { card, at }` in the order of `Decisions`; `at` Unix ms, 0 when the journal in
  memory no longer holds the entry; needs `decide` and the decision key, as `Decisions`).
- **Entry content 6–11**, only in answers to `Activity` and `WatchActivity`: `Step { call, kind, text }`, `StepEnded
  { call, ok }`, `Asked { item, kind, text, open }` (the entry's seq is the card's revision, its `at` when it was asked;
  `open` — still waiting for the person when the owner sent it), `Settled { item, how }`, `Note { Updates, text }`,
  `Stalled`. `Entries` and `Watch` stay text only; the verifier refuses activity there.
- **Proof of `SetMode` and `Archive`.** The request key's ordinary `Proof` under `say`, as `Restore`/`Stop`
  ([b2-manage.md](b2-manage.md) §3). The client adapter (`client::set_mode`, `client::act`) signs with the request key
  and never calls `Signer::approve`; the owner still takes the `ActionProof` of a 052103264 phone for those two.
- **Client adapter.** `Timeline::activity(target)` watches with `WatchActivity` (`Timeline::new` stays `Watch`);
  `walk(Activity)` → `Items::Entries`; `walk(DecisionsAt)` → `Items::DatedCards(Vec<(Offered, i64)>)`, cards
  `decide()` takes as before.
- **Older owners.** An owner of an earlier revision decodes none of the new intents and ends the connection before its
  challenge (`Error::Transport { after_proof: false, .. }`): the client falls back to `Timeline::new` / `Entries` /
  `Decisions`, as before this release. An owner of `052103264` refuses the request-key proof of `SetMode` and `Archive`
  (`Purpose`); the computer this release is meant for already runs #1953.

Served by the production owner from this revision on (`phone/serve/{activity,redact}.rs`, `owner/run/{consume,exchange}.rs`,
`hub/phone_activity.rs`). Not a claim: the activity and a switch or archive without Face ID from a real iPhone — that is
the user's manual TestFlight acceptance.

## RELEASE — a task's voice, 2026-11-21 (PR #1991, [b2-companion.md](b2-companion.md))

**Revision `0274bd1656b32d0ecb73c96bb235e53ac6536a47`** (main, «Train: #1991») — supersedes `da70868ca` for import;
every earlier frame keeps its bytes (`scripts/check-phone-companion-compat`), this revision is additive. Import with
`scripts/phone-export 0274bd165 --out <empty dir>` run from that revision; compare:

| Field | Value |
|---|---|
| `release` / `cargo_feature` | `true` / `contract` |
| magics | `NAVISION-CONNECT-TRUST-1`, `NAVISION-CONNECT-APP-1`, profile 1 |
| `signal_sha256` | `8a565abdf37db13115e82fb8302f6c093ec4dc5f4d1c4f792e148cd2e238d64b` |
| `tree_sha256` | `2f6b82e63b7e82c50ba0d656ad39ac0e88743d081cecb352f8cc584a528dc6cb` |
| exporter `scripts/phone-export` | `6a164166e3b4834ec4723d59f78d09a82ea58c91db03c436f2f343c8b90cfa86` (unchanged; `b2-companion.md` is not among its normative documents) |
| `tests/companion/vectors.json` | `c01783d3de5c1454438f2c52f09e3f113430a1a7273d851d158da3687197e0a7` (new) |
| `tests/activity/vectors.json` | `0a45a07726d346ac7118bf958cbca7ecc38c96addfbddad425430165bd9d7a4d` (only the `unknown-operation` negative recorded again: its tag 33 is the voice's now, it uses 255) |
| `tests/manage/vectors.json` | `e5b20d501e5369d3397813496fc699196ee27f2e2d418508441e02b66290ff89` |
| `tests/trust/vectors.json` | `4e44ab8597ff73f39a7e18f7917932d699f3411d6804e0e16a314011e8e6b491` |
| `tests/d1_artifact/vectors.json` | `d4c235a18fbdddb826df678a5eff22d1e42d26d024a5fdcfe74e4aac7eb679d2` |
| `tests/d1_artifact/targets_vectors.json` | `2b0b29ab4d9c5dc624f73dc0578e0679ccb023f7002757932fb87978862d8e0c` |
| `tests/d1_artifact/decision_vectors.json` | `a577a9decf8db35d6f6320a1056cfbe42ee097124f2b578f6fc59adc129f680a` |
| `tests/d1_artifact/media_vectors.json` | `4d77df188362be3ad87f8f97e834bc2ff4f937e3e8ccc59362ab5adece46f0f0` |
| `tests/d1_artifact/placement_vectors.json` | `4a6fa7ec65780cdf5b4cac5374575243669734dcdb9ca519ccc94aeeb4d24fa9` |
| `tests/d1_artifact/capture_vectors.json` | `2f0ff57933f355cd93f6cfb10fac17508fe1be0dcc3a4e80d08144bb1b95d25a` |
| `tests/voice/vectors.json` | `5ff9b76bfce42e3067547e41801406844348a477448312135ebe126d7f517bc4` |
| `tests/b2_research/vectors.json` | `dfdd7dfeac511813ceb8718dceff234a0bf673a080d83a0778a534fbf9255242` |

Exported twice from a clean worktree detached at the revision (once for the manifest, once with `--out`): the same
manifest; the exporter reports the revision in the local origin/main.

What changed after `da70868ca` (new bytes, so a new import is required):
- **Intent 33 `Companion { target }`, result 33 `Companion { of, companion }`** ([b2-companion.md](b2-companion.md) §1,
  allocation in [b2-app-candidate.md](b2-app-candidate.md#tag-allocation)): `target` is a task; the answer is its voice
  («голос этого чата», `Role::Companion`), the same session the computer's window talks with, as a `Target` of the task's
  project with its own incarnation. Needs `say` (as `Talk`), proven by the request key; no message id. Refusals:
  `InvalidRequest` (a Dispatcher or a voice), `Forbidden`, `Unavailable`.
- **Client adapter.** `client::companion(device, signer, fresh, conn, &task) -> Done<Result<Target, ErrorCode>>`; the
  target it returns goes to `client::voice::claim` (or the direct voice) as any `Talk` target.
- **Lists.** `Overview` and `Targets` no longer name voices; only this answer does.
- **Older owners.** An owner of an earlier revision ends the connection before its challenge (`Error::Transport {
  after_proof: false, .. }`): that computer has no task voices; offer the project's Dispatcher instead.

Served by the production owner from this revision on (`owner/run/companion.rs`, `hub/phone_manage.rs`). Not a claim: a
voice talk about a task from a real iPhone — that is the user's manual TestFlight acceptance.

## RELEASE — file links, 2026-11-21 (PR #1994, [b2-media-links.md](b2-media-links.md))

**Revision `30e16e87c5e60757930af795ef73fa061da40d32`** (main, «Train: #1994») — supersedes `0274bd165` for import (it
holds the task's voice of #1991 too); every earlier frame keeps its bytes (`scripts/check-phone-links-compat` against
`da70868ca`), this revision is additive. Import with `scripts/phone-export 30e16e87c --out <empty dir>` run from that
revision; compare:

| Field | Value |
|---|---|
| `release` / `cargo_feature` | `true` / `contract` |
| magics | `NAVISION-CONNECT-TRUST-1`, `NAVISION-CONNECT-APP-1`, profile 1 |
| `signal_sha256` | `01b343e0b39a30487bfd4b2aba45fdcdffa1e025837616faba025acfea7112f4` |
| `tree_sha256` | `e16e84c09282054765e9a1d64b85879ae1433586a607eaec53ed3a343c48296e` |
| exporter `scripts/phone-export` | `7e354860074b3a00e83755f425d2fabfbeb9467785aafe5ccc8d0ec68e48b447` (changed: `b2-media-links.md` is among its normative documents now) |
| `docs/phone/b2-media-links.md` | `ed1b0a4a9d86dbd87e8b0ebb1a36aad55383278e9d80a5e11d561a7257d763f8` (new normative document) |
| `tests/d1_artifact/links_vectors.json` | `f5bc6f8ae8e7649b947f0ef91baa489aa3c057431858c2870f14666f4b0d76ee` (new) |
| `tests/companion/vectors.json` | `c01783d3de5c1454438f2c52f09e3f113430a1a7273d851d158da3687197e0a7` |
| `tests/activity/vectors.json` | `0a45a07726d346ac7118bf958cbca7ecc38c96addfbddad425430165bd9d7a4d` |
| `tests/manage/vectors.json` | `e5b20d501e5369d3397813496fc699196ee27f2e2d418508441e02b66290ff89` |
| `tests/trust/vectors.json` | `4e44ab8597ff73f39a7e18f7917932d699f3411d6804e0e16a314011e8e6b491` |
| `tests/d1_artifact/vectors.json` | `d4c235a18fbdddb826df678a5eff22d1e42d26d024a5fdcfe74e4aac7eb679d2` |
| `tests/d1_artifact/targets_vectors.json` | `2b0b29ab4d9c5dc624f73dc0578e0679ccb023f7002757932fb87978862d8e0c` |
| `tests/d1_artifact/decision_vectors.json` | `a577a9decf8db35d6f6320a1056cfbe42ee097124f2b578f6fc59adc129f680a` |
| `tests/d1_artifact/media_vectors.json` | `4d77df188362be3ad87f8f97e834bc2ff4f937e3e8ccc59362ab5adece46f0f0` |
| `tests/d1_artifact/placement_vectors.json` | `4a6fa7ec65780cdf5b4cac5374575243669734dcdb9ca519ccc94aeeb4d24fa9` |
| `tests/d1_artifact/capture_vectors.json` | `2f0ff57933f355cd93f6cfb10fac17508fe1be0dcc3a4e80d08144bb1b95d25a` |
| `tests/voice/vectors.json` | `5ff9b76bfce42e3067547e41801406844348a477448312135ebe126d7f517bc4` |
| `tests/b2_research/vectors.json` | `dfdd7dfeac511813ceb8718dceff234a0bf673a080d83a0778a534fbf9255242` |

Exported twice from a clean worktree detached at the revision (once for the manifest, once with `--out`): the same
manifest; the exporter reports the revision in the local origin/main.

What changed after `0274bd165` (new bytes, so a new import is required):
- **Media intent 14 `Links { target }` → body 11 `Links { links: Vec<FileLink> }`**, `FileLink { entry: u64, text:
  String }`: the spans of the session's agent words the computer opens as files, newest entries first, at most
  `MAX_LINKS` (128), `text` at most `MAX_LINK_TEXT` (512) bytes, one line. A reading device may ask.
- **Media intent 15 `Open { target, entry: u64, text: String }` → body 12 `Opened { file: FileRef }`**, or `Refused`
  (`NotFound`, `TooLarge`, `Storage`; no new error tag): a copy of the file taken at `Open`, a capability of the target
  that `Download` and `Preview` serve as any other. Needs `say`. The owner finds the span in its own journal entry and
  applies the policy of [b2-media-links.md](b2-media-links.md) (session folder or home, no hidden component, no secret's
  name, a regular file ≤ 50 MiB).
- **Client adapter.** `client::media::Media::links(&target) -> Done<Links>` (`List`, `Unsupported`, `Refused`, `Owner`)
  and `Media::open(&target, &link) -> Done<Result<FileRef, MediaError>>`, then `Media::download` as before.
- **Older owners.** An owner of an earlier revision ends the connection before its challenge; `links` reads that as
  `Links::Unsupported` once `Files` answers on a fresh connection: show the spans as plain text.

Served by the production owner from this revision on (`phone/serve/links.rs`, `owner/run/media.rs`). Not a claim: a
file opened from a real iPhone — that is the user's manual TestFlight acceptance once the client underlines the spans.
