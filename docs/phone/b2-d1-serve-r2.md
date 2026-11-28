# D1 simulator fixture, revision 2 — NOT production, NOT canonical

2026-11-17, s544. Answers the blockers 541 recorded in its A6 evidence
(`iOS-компаньона NovaOS/docs/evidence/a6-d1/README.md`, client `b0fd4c2`). Production **HOLD**;
C1/C2 open; isolated loopback fixture, public test keys, fake agent, no service.

Revision 1 is **not rewritten**: commit `01d671331`, [b2-d1-serve.md](b2-d1-serve.md) and
the run’s logs (not kept in the public tree) stay as published, and a client pinned to that archive keeps
working. Revision 2 is a new immutable export: commit **`b7010b6a4`** (`source` in
the run’s logs (not kept in the public tree)), taken by `git archive` as before.

## What revision 2 adds

| 541's blocker | Revision 2 |
|---|---|
| No incarnation of the Dispatcher session, no signed way to learn it | New signed read **`Targets`** (Intent tag 17, ResultBody tag 17) and `projects[].dispatcher` in `fixture.json` |
| Revoke during Watch cannot be provoked | **`control`** listener of the served fixture: `revoke` |
| Foreign scope = closed socket, no signed denial | **Not changed, on purpose** — see «Signed denial» |

Bytes of every existing document are unchanged: `vectors.json` sha256 `019d3b89…` and
`media_vectors.json` `d0c36320…` are byte-identical; the new vectors are a separate file,
`crates/nova-phone/tests/d1_artifact/targets_vectors.json` (3 positive, 9 negative, OpenSSL-verified by
`scripts/check-phone-d1`).

### `Targets { project }` → `Targets { project, targets: [Addressed { target, dispatcher }] }`

- One signed intent on one fresh connection like every read; proof consume, project scope and the
  projection are one Hub actor turn (`nova-agentd/src/phone/d1_fixture/targets.rs`). Not paged, nothing retained.
- Answer: the sessions of that granted project as the Hub holds them at proof time — the dispatcher
  (`dispatcher = true`, exactly one per project in the fixture) and the tasks — ordered by session,
  each a full `Target {project, session, incarnation}`, at most 128.
- Client-side rules (`validate.rs`): every target is in the asked project, sessions strictly ascending,
  no zero incarnation; `validate_answer` binds the answer to the asked project. A signed
  `Result::Error` stays a valid answer, as for the other reads.
- Wire: `Intent` = tag 17, project string. `ResultBody` = tag 17, project string, `u16` count, then per item
  project string, `u64` session, 32-byte incarnation, one byte dispatcher (0/1 only).
- The dispatcher is an ordinary target afterwards: `Say`, `Watch`, `Entries` and media take it unchanged.
  `Overview` still tells which session is the dispatcher (`Session.dispatcher`); `Targets` adds the incarnation.
- `fixture.json` `projects[].dispatcher` repeats the same target for convenience. The signed read is the
  source of truth; the probe asserts they agree.

### `control`: revoke during a live Watch

`fixture.json`: `"control": {"host": "127.0.0.1", "port": N, …}` — a second loopback listener of the served
fixture. One text line per TCP connection, one JSON line back:

| Line | Effect | Answer |
|---|---|---|
| `status` | none | `{"ok":true,"live":true,"grant":1}` |
| `revoke` | The owner's real revoke path (`Gateway::revoke`: persisted authority, one Hub actor turn that shuts the device's sockets and closes its write gate). Idempotent. | `{"ok":true,"live":false,"grant":1}` |
| anything else | none | `{"ok":false,"error":"unknown command","commands":[…]}` |

What a client then observes (asserted by the probe and by `targets_tests.rs`):
1. A live `Watch` ends with **transport end and no signed terminal frame** (`Ended::Interrupted` in the Rust
   adapter). Nothing journaled after the revoke ACK is released ([b2-d1-watch.md](b2-d1-watch.md), unchanged semantics).
2. Every later connection of that device is refused before a Challenge (closed socket).
3. `revoke` is **terminal for the run**: start a fresh fixture for the next test. `scripts/check-phone-d1 --serve`
   pulls the lever in its own probe only without `--keep`; with `--keep` the device is left live for the client.

The lever is a fixture fault injector, not a protocol: no keys, no signed frames, nothing a production
owner exposes. Only `revoke` exists; grant-revision change stays covered in-process (`watch_tests.rs`).

## Signed denial — open, for the canonical owner

Refusals (foreign project/target, stale incarnation, revoked device, wrong grant) are still a closed
connection without a signed frame. Whether the owner should instead sign a denial — and what it may
reveal to a device that is not allowed to know a project exists, or to a revoked key — is a decision of
the canonical contract (s544 as owner of security/canonical, with the user), not of the client. Until
then a client must not present «access denied» as an authenticated fact: the honest state is «the
owner ended the connection». `StreamEvent::Revoked` stays reserved in the codec and is not emitted.

## Fake agent

The served fixture's agent now answers «echo: <text>» **from the first message**, so the dispatcher
(woken by the setup's own task news) is idle when a client talks to it. In revision 1 it was left in a
never-ending turn and a `Say` to it would be accepted but queued forever.

## How to run

`scripts/check-phone-d1 --serve [--keep] [--port N] [--evidence DIR]` as in revision 1.
`fixture.json` keeps every revision 1 key and gains `revision: 2`, `operations` + `"Media"`, `"Targets"`,
`media`, `targets`, `control`, `projects[].dispatcher`.

## Evidence

- nova-agentd: 789 passed, 9 ignored (3 new in `targets_tests.rs`: the read and its scope, Say+Watch on
  the dispatcher from the read, control revoke cutting a live Watch).
- nova-phone (d1-fixture): 45 passed (3 new in `targets_vectors.rs`).
- Cross-process: the run’s logs (not kept in the public tree) — `fixture.json`, `serve.log`, `probe.log`,
  `serve-manifest.json` (source `b7010b6a4`, probe incl. revoke during Watch). Backend + OpenSSL run, 175 checks
  (115 text + 45 media + 15 Targets), 2 actual process crashes recovered: the run’s logs (not kept in the public tree)
- Strict clippy for nova-agentd and nova-phone `--all-targets`, `check-hygiene` clean.

## Limits

- Isolated fixture only; no physical device, pairing, Secure Enclave or real network property is claimed.
- The control port is unauthenticated loopback: anything local can revoke the fixture's public test device.
- `Targets` lists only sessions whose incarnation this owner pinned at start; the fixture creates none later.
- No anti-rollback anchor (unchanged, [b2-d1-integration.md](b2-d1-integration.md)).
