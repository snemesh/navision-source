# D1 signed Watch and Tasks continuation — isolated, not canonical

2026-11-17. Production **HOLD**; client Vendor **4b454aa79**; d1-fixture bytes are not
for client import. Builds on [b2-d1-integration.md](b2-d1-integration.md) (commit
`1229a83f9`) and the reviewed typed artifact `e270bb9b2`. R0 and the artifact are
unchanged; no wire, ErrorCode or Dispatcher policy change. All code is
`#[cfg(test)]` in `nova-agentd/src/phone/d1_fixture/`; normal daemon builds have no
entry point. Signing keys are disclosed public test fixtures.

## Executed boundary

Actual rustls TLS 1.3 over private Unix sockets (relayed, or direct for the
blocked-writer case), local RFC9266 exporter on both ends, one intent per fresh
connection. Allowlist is now **Tasks (first page + continuation), Say, Watch**.

### Watch (`watch.rs`)

- Proof consume, live grant/boot/exporter/incarnation/membership checks and the
  actual Hub `Request::Attach { after: after-1 }` run in the Hub actor turn of
  `Msg::PhoneD1`; `hub.phone` registers the session scope first, so a later
  project move (direct or inherited) invalidates this permit. If the journal is
  not in memory the Attach is deferred to `on_loaded` (a second actor turn); a
  cutoff in between removes the waiter (`drop_client`) and the watch fails closed.
- Frames are owner-signed `Stream` documents over the challenge context:
  fresh subscription id, sequence from 0, previous = digest of the prior signed
  frame, `cutoff` = grant revision at subscription. Client side is the artifact's
  `StreamVerifier`; every test frame passes it.
- `after = 0`: Ack{last_seq, no boundary}, then replay and live entries.
  `after = N`: Ack carries the **newest** replayed snapshot of N as boundary;
  older versions of N are superseded, later live updates of N are streamed.
  N not present → initial signed **Gap**, terminal. Live updates below `after`
  are outside the window and not sent.
- A data frame larger than the intent's budget becomes terminal **Gap**; nothing
  is truncated.
- Cancellation: any client input after the proof (including close_notify or a
  KeyUpdate) cancels. Already-decrypted input is checked before going idle; a
  helper thread waits in `poll(POLLIN|POLLRDHUP, -1)` and wakes the stream with a
  sentinel. Every exit shuts the socket, drops the queue, then joins the helper;
  the Hub subscription is removed via `PhoneGone`. Idle Watch wakes nothing.

### Cutoff and ACK semantics

Revoke, grant revision and project move are decided in one Hub actor turn that
removes the connection from the authority, shuts its socket and drops the Hub
client. **After that ACK no ciphertext passes the permit write gate**
(`Permit::write` checks under the authority lock per kernel send). The ACK does
not wait for a writer blocked in `poll(POLLOUT)`. Bytes the kernel accepted
before ACK are not retracted. **No signed Revoked frame is promised**: the client
sees transport end without a terminal and must re-prove (and is then refused or
gets the new scope). Hub slow-consumer cut-off and session deletion also end
without a terminal frame (deleted-session idle watch stays until client hangup).

### Tasks continuation (`cursor.rs`, `reads.rs`)

First page: proof consume + actual projection in one actor turn (as before). A
result larger than the page limit is captured immutably: ≤128 items, ≤4
snapshots per gateway (expired first, then oldest evicted), TTL 120 s on the
owner's clock. Cursor = owner-signed `Cursor` over binding/grant/boot with scope,
selection (includes limit), snapshot, next, expiry. Continuation verifies the
token (signature, binding, op, scope, selection) before anything; then in ONE
actor turn consumes the proof, compares cursor-signed, captured and live
grant/boot, and checks current project membership of every item to release;
read scope is registered in that turn. Stale → signed `Error(Unavailable)`
(lost/expired/revision/position/moved). Revoke and grant revision purge all
captures. Limits: a cursor may be reused with fresh proofs until TTL; released
items carry title/status as captured (only membership is re-checked).

## Tests and evidence

`scripts/check-phone-d1 --backend --evidence DIR` in its
own HOME/runtime/state/cwd: manifest.

- Backend D1 suite **37 passed** (+2 crash helpers run as real subprocess deaths
  and recoveries); full affected `nova-agentd` + `nova-phone` **811 passed, 7
  ignored**; 30 stress runs at 16 threads, 0 failures; strict clippy for both
  crates, hygiene, default build of `nova-agentd`/`nova-phoned`.
- Watch: replay + proven boundary + live; cancel removes the Hub subscription;
  missing boundary → initial Gap; budget → terminal Gap; client input cancels.
- Idle cutoff for revoke / grant / project move: nothing journaled after ACK
  reaches the client, subscription removed; on move an unaffected registration
  (other project) keeps streaming, the old scope is refused, the new scope works;
  after grant revision a fresh proof streams again; revoked device is refused.
- Blocked writer (4 KiB buffers, 288 KiB replay): ACK returns while the writer
  is blocked; with sockets shut, and separately with **sockets kept open** so the
  permit gate alone must refuse — owner ends with `revoked release`, queued replay
  is cut, nothing after ACK is released.
- Cursor: full walk equals the 128-limit projection; tampered, transplanted
  (other project) and re-selected (other limit) tokens refused; grant purge,
  expiry, eviction and a captured item moved out of the project give signed
  resync; revoked device refused.

Independent read-only review (the run’s logs (not kept in the public tree)): no blocker for this
cfg(test) increment; its three medium findings (boundary newest version, live
filter below `after`, gate-only test) and snapshot purge were fixed before the
evidence run; the low findings are stated as limits above.

## Gate matrix

| Finding | Status and remaining blocker |
|---|---|
| C1 | **OPEN critical**: actual deployment confinement / owner authority isolation unproven. |
| C2 | **OPEN critical**: protected physical human provenance unproven; nothing physical done. |
| H1 | **PARTIAL / HOLD**: typed artifact + pinned TLS exporter + actual signed Tasks/Say/Watch; production provisioning/key lifecycle, Overview/Questions/Entries integration and final codec/client review remain. |
| H2 | **PARTIAL**: actor-serialized admission/reduction/revoke/move now also for Watch and cursors; production registration/revision/incarnation lifecycle remains. |
| H3 | **PARTIAL** (was OPEN): actual signed Watch, idle and blocked-writer cutoff, gate-only refusal, bounded cursor ownership; no signed Revoked terminal, deferred-Attach two-turn path, slow-consumer/session-delete ends unsigned, verified client adapter missing. |
| H4 | **UNSUPPORTED**: no decision route. |
| H5 | **PARTIAL**: unchanged; no independent rollback anchor. |

Next: verified isolated client path over the same TLS (StreamVerifier + cursor
continuation in the client adapter), Overview/Questions/Entries, then
provisioning/key-lifecycle review. C1/C2 need separate evidence; if C2 requires a
physical seat check, a concrete scenario goes to the user first. Canonical freeze
is not authorized by this increment.
