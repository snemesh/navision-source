# D1 client adapter and all reads — isolated, not canonical

2026-11-17. Production **HOLD**; client Vendor **4b454aa79**; d1-fixture bytes not for
client import. Builds on `44f5644b4` ([b2-d1-watch.md](b2-d1-watch.md)). R0, the
typed artifact and the text v1 wire are unchanged. Release follows
[b2-release-criteria.md](b2-release-criteria.md); the remaining gate map is
[b2-gate-map.md](b2-gate-map.md); provisioning design [b2-provisioning.md](b2-provisioning.md).

## Client adapter (`nova-phone`, feature `d1-fixture`, `src/d1_fixture/client/`)

Transport- and Apple-independent Rust: ports `Signer` (device key; Secure Enclave
later), `Fresh` (nonces), `Connection` (one fresh channel; exporter derived locally).
- `call`: Intent → owner Challenge verified (signature, channel = own exporter,
  binding, grant, attempt, client nonce, intent digest) **before** any Proof →
  answer verified against the bound context/proof/intent → orderly end. A lost
  answer after the proof is `Transport { after_proof: true }`: Say outcome unknown,
  retry with the same message id.
- `walk`: continuation pages joined only while each page verifies against its
  signed cursor and the same snapshot; owner error → `Walk::Resync`, partial pages
  discarded; bounded to 128 pages.
- `Timeline`: cache of a watched session. after = 0 replay replaces the cache;
  reconnect asks after = newest cached seq and requires the owner to prove that
  boundary (everything above it is dropped and re-sent); Gap → next watch replays
  everything; a rejected frame leaves the cache as it was; transport end without
  terminal → `Interrupted`, re-prove. Invariant: only the newest seq is mutable
  across a disconnect. The adapter has no owner clock (cursor expiry is the
  owner's).

## Backend reads (`nova-agentd/src/phone/d1_fixture/reads.rs`, `cursor.rs`)

All six typed operations are now in the explicit allowlist and served against the
actual Hub. Overview, Tasks, Questions: permit, proof consume, read-scope
registration and projection in ONE actor turn (`Msg::PhoneD1Read`). Overview lists
only granted projects, each with only its own sessions. Entries: actual Hub Attach
(proof, target incarnation and membership in the same turn), replay drained,
Detach. Larger results are captured (≤128 items, ≤4 captures, TTL, purge on
revoke/grant) and continued by signed cursors with per-item membership re-check at
release. Entries capture past 128: last_seq is lowered to the last captured seq —
"complete through last_seq"; the client continues with after = last_seq. The Hub
replay that feeds Entries is still proportional to the journal (no bounded Hub
replay request yet). Questions: owner capture order; ordinal = position.

## Tests and evidence

`scripts/check-phone-d1 --backend --evidence DIR`
(own HOME/runtime/state/cwd): manifest.
- Client adapter vs scripted owner: 5 tests — 7 challenge substitutions rejected
  with no proof sent; answers bound to another proof/operation/receipt, tampered
  signature, page over limit; lost answer = unknown outcome; walk join, resync
  discard, switched snapshot, non-advancing cursor; Timeline replace/boundary,
  unproven boundary, Gap → replay, 5 chain corruptions.
- Backend D1 suite 41 passed (+2 real crash/recovery processes), now entirely
  through the client adapter over actual TLS: Overview/Tasks/Questions/Entries
  walks, foreign project X refused for every read, Entries after/tail, Detach,
  140-entry bound, membership move refused at proof, Timeline across a grant
  revision (Interrupted → boundary re-proven → Gap on budget → replay required).
- Full affected nova-agentd + nova-phone: 820 passed, 7 ignored; 20 stress runs
  at 16 threads, 0 failures; strict clippy, hygiene, default build.

Independent reviews: code — no blocker, mediums
fixed; provisioning design — conditionally acceptable as the basis for next
isolated steps, its blocker (physical
C2 scenario preconditions) and highs fixed in the document.

## Gate matrix

| Finding | Status |
|---|---|
| C1 | **OPEN critical**: isolated next step = phoned-vs-key + `PR_SET_DUMPABLE`; agents-vs-key needs a separate UID/service (user agreement) |
| C2 | **OPEN critical**: synthetic Prompt only; physical scenario prepared (promote + restart + seat), not executed; meaningful only after C1 |
| H1 | **PARTIAL / HOLD**: all six operations owner+client verified isolated; pairing typed domains, provisioning implementation, release profile, Apple interop remain |
| H2 | **PARTIAL**: actor-serialized for all reads/Watch/Say; production registration/revision lifecycle remains |
| H3 | **PARTIAL**: owner stream + client Timeline verified; no signed Revoked; two-turn deferred Attach |
| H4 | **UNSUPPORTED** |
| H5 | **PARTIAL**: no independent rollback anchor |
