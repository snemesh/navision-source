# P5 verified-peer stand (criterion 6): production owner parts behind the real relay and TLS

> **2026-11-17, R2 (s544):** the stand's composition is now the production owner `crates/nova-agentd/src/phone/owner/run/`
> (feature `phone-owner`): TLS is `owner/tls.rs` (ECDSA P-256 transport key, SPKI-digest pin, ALPN `navision-connect/1`,
> `frame::length` before every body), the Hub turn is `Msg::PhoneTurn`, the connection `Budget` is wired (counts; time
> before `A id` is the relay's), the response key is a port (`run::Key`). The tests below are that module's tests
> (`scripts/check-phone-stand`), the client a rustls phone that pins only the SPKI digest (`owner/tls_client.rs`).
> Shared consumers moved to `phone/serve/` (cursors, Watch stream, Entries capture, durable Say). Budget defaults:
> 16 handshakes/s, burst 32 (a paged walk opens one connection per page). Still missing for the installable owner:
> key store, authority feed/declaration (R1), pairing connections (R2b), listener start and the relay's cage (R3).

2026-11-17, s586 (branch of s544). Code: `crates/nova-agentd/src/phone/stand/` — **test executable only**
(`#[cfg(test)]`); nothing of it is in any daemon or release. Run: `scripts/check-phone-stand` (builds `nova-phoned`,
runs the `#[ignore]` tests with `NOVA_PHONED`). 127.0.0.1 only, isolated temporary state, no user service touched.

## What it composes

The real client adapter `nova_phone::app::client` (`walk`, `call`, `Timeline::watch`) → TCP → the real
`nova-phoned --relay` process → its door → **owner**:

| Step | Production part (unchanged) | Stand glue (test-only) |
|---|---|---|
| Door: `C id` + one stream; `A id` after TLS **and** proof | `owner/door.rs` | door thread; a second `Door` on a clone of the socket writes `A id` |
| TLS 1.3, pinned transport key, exporter RFC 9266 | — | `tls_owner` adapter of the D1 prototype (public test certificates) |
| Challenge / proof, channel = exporter, profile 1, budgets | `owner/admission.rs` | ports: `Respond` = public test response key, `Clock` = monotonic seconds, `Fresh` = system RNG |
| Release in the **real Hub actor turn** (registry, profile, project, incarnation) | `owner/guard.rs` (`Sessions for Hub`) | turn delivered by the test-only `Msg::PhoneD1Control`; `Incarnations` = digest of ledger namespace, session, creation stamp |
| Consumer call as the effect of `Gate::send` under that release | `owner/gate.rs` | the D1 consumers' answers (projection, bounded capture + signed cursors, Targets), shared, not copied |
| Every byte after admission (answer, Watch frames, close_notify) | `owner/streams.rs` `Sockets::register` + `Writer::write` | TLS write hook → `Writer` |
| Registry, revoke, cut, acknowledgement | `owner/feed.rs` `View`, `owner/cutoff.rs` `Cutoff` (Forget = `Admission`, Streams = `Sockets`) | the feed is driven by the test (no `nova-phone-authd`) |
| Say: reserve before the Hub, accept after durable admission | `owner/delivery.rs` `Ledger<Dir>`, `layout::ledger` | isolated root shaped as the installation (0755 / 0755 / 0700) |
| Hub, journals, agent | real `Hub` actor and journals | World fake agent («echo»); public test device (scalar-one key), already registered |

## What the tests prove (`stand/tests.rs`, `stand/negative_tests.rs`)

Positive: Overview, Tasks, Questions, Entries (walks with continuations over fresh connections), Targets
(incarnations the guard then accepts), Say Accepted / repeat Accepted with **one** consumer call / same id other
text Conflict without the Hub, Watch receiving the fake agent's echo.

Negative — each asserts the refusal reason the production part logged (the peer sees only the end, D-G) and has a
control differing in one fact: unregistered binding (`Unregistered`), other grant / other declaration (`Stale`),
changed grant (old refused, new served), tombstone; `Decisions` with `decide` granted and a decision key —
`Forbidden` before any challenge (control: test-only profile «Decisions» admits it); intent naming another exporter
(`Stale`); a proof of another channel's challenge, a spent challenge, a replayed proof (`Challenge`); revoke between
challenge and proof (challenge forgotten → `Challenge`); revoke during Watch — the stream ends, the post-cut entry
never reaches the client, the acknowledgement comes with no live stream left, the owner logs `Cut`; stale
incarnation refused at release and spends no message id; a client pinning another transport key never reaches
admission.

**Mutation check (17.11, by hand, reverted):** removing each of these production checks turns its test red — challenge
channel, proof channel, profile allowlist, incarnation in `guard::target`, `Forget` in `Cutoff`, acknowledgement,
the ledger's known row, the gate's `holds`. Not discriminated here: removing the view's owed-cut refusal (`Forget` and a
synchronous settle close the window; covered by `feed_tests`) and removing only the shutdown in `Sockets::cut` (the gate
alone already refuses every frame after the cut; the shutdown of a writer blocked on EAGAIN is `streams_tests`').

## What it does NOT prove

- **Installation**: no `/var/lib/novaos/phone-owner`, no service, no `nova-phone-authd` feed, no key store — the response
  key, transport certificate and device are public test vectors.
- **Real network, device, Face ID, H4**: loopback only; decisions are outside profile 1.
- **The relay's cage** in this run (its C1 rows are relay 575's `check-phone-relay`).
- **Owner `Budget`** (`budget.rs`) and `frame::length` are not wired: pre-auth time and counts are bounded by the relay;
  the frame bound is the D1 `receive` (same value, `MAX_FRAME + 64`).
- **Media** is not composed (its staging store is the D1 owner's); Hub-initiated scope cuts of a live Watch (session moved
  to another project) are not wired — the stand's Hub clients carry no test-door `Permit`.
- **Pairing transport** (commit → nonce → reveal → receipt → confirmations) is out of scope (owner of s544, 17.11):
  its framing is not designed yet (`b2-pairing-automata.md`).

## Stopped by decision (17.11)

The user moved complex tests, new stands and wide matrices to manual acceptance in TestFlight. Not done, by that
decision: the long-running `--serve` mode of the stand for a simulator/host client (fixture JSON, control lever, probe
process — requested earlier by s544), and any further negatives. What is committed builds and passes:
`scripts/check-phone-stand` 15 runs green, `cargo test phone::` ×3, clippy `-D warnings` with and without `phone-owner`,
`check-hygiene`, `check-docs`. No production `owner/*` code was changed (only test-only visibility of
`composed_tests::relay`).
