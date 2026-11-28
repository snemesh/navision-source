# Production owner adapter (P3): ports, admission, budgets, registry feed, cutoff, ledger, guard — linked into nothing

2026-11-17, s544. Code: `crates/nova-agentd/src/phone/owner` — compiled for its tests and under the cargo
feature `phone-owner` (off; no released build has it, the default daemon does not even link `ring`).
Nothing constructs it: there is no key store, feed transport or listener yet. The Dispatcher is untouched.

## Ports (`owner/ports.rs`)

| Port | What the owner asks | Adapter comes with |
|---|---|---|
| `Registry` | One `Entry` of exactly this (computer, device, key epoch) **now**: registration, digest of the declaration in force and the view's revision, from ONE reading (one hold of the view's lock). `None` whenever the view is not known to be fresh or a cut of this binding is still owed | `feed::View` (P3), fed by `nova-phone-authd` (P4, plan D-C) |
| `Respond` | Sign this document with the response key | P5: key store of the owner process |
| `Clock` | Seconds that only grow while the owner runs | P5 |
| `Fresh` | Unpredictable 32-byte values | P5 |

`Registration` carries the request key, the decision key **only if registered and confirmed**, the grant
revision, the projects and the rights `say`, `decide`.

## Admission (`owner/admission.rs`)

`challenge(signed intent, channel)` → one-use challenge; `prove(proof, channel)` → `Admitted` once.
- Keys and rights are read from the registry at **both** steps, never from the frame: a revoke, a reduced
  grant or another declaration between the two refuses the proof (tests).
- The proof's purpose is fixed by the intent: a `Decide` only by `DecisionProof` under the registered decision
  key over the exact card and answer digests; every other intent by the request key's `Proof`, a `SetMode` and an
  `Archive` too (one click on the desktop, the right `say`). A request-key proof of a decision, or a decision key's
  proof of anything else, is refused — except the `ActionProof` of a `SetMode` or an `Archive` that phones of
  contract 052103264 send: still taken under the decision key over the intent's action digest, for that intent
  only ([b2-manage.md](b2-manage.md) §3).
- `Profile::ONE` serves no `Decisions`/`Decide` whatever the registration grants. `Profile::DECISIONS` exists
  for tests only (`#[cfg(test)]`): no build can select it before PD2 and its review.
- Budgets (`Limits`): 4 unanswered challenges per registration, 64 in total, 60 s to prove — the last bounds
  an unauthenticated hold on a slot and the age of a proof, never the work an intent starts.
- A challenge is spent by the first proof that names it, whatever the outcome. Every refusal is a closed
  connection for the peer (D-G); `Refusal` is for the owner's log and the tests.

## P3, second slice (2026-11-17, s574; review 578 fixed the same day)

All pure logic behind ports, tests in the same folder, no socket, key, timer or file outside a test's scratch
directory. Still under the feature `phone-owner` (off) and `#[cfg(test)]`. Production activation and HOLD are
unchanged.

**What the tests do not prove.** `Streams::cut` and `Acknowledge::done` are **contracts of ports**; the tests drive them
with stubs. The real cutoff of a writer (the write gate, as `Permit::write`/revoke in `phone/authority.rs` does for the
test door) and the durable commit of a revoke in the root registry are proved only by the P5 (`Streams`) and P4
(`Acknowledge`, feed) adapters and their end-to-end checks. Until then nothing here claims «cutoff done» for a real
connection. What IS tested on real code is the `Gate` (below): a send under a release token is refused once the view
cut its binding, including against a concurrent writer thread.

### Budgets before authentication (H5): `owner/budget.rs`, `owner/frame.rs`

`Budget` counts connections through three stages — **handshake** (anonymous), **claimed** (its intent verified under a
registration), **live** (proof admitted) — with time only as an argument (`accept`, `frame`, `claim`, `authenticate`,
`idle` all take `now`), so nothing ticks: the listener sleeps until `next_deadline()`, a peer or a cut.

| Budget (proposed values of contract §7, not frozen) | Outcome |
|---|---|
| Handshake admission 4/s, burst 8 (token bucket by whole seconds) | `Rate` |
| Pre-auth pool 8 (handshake + claimed) | `PreAuth` |
| Claims of one registration 2 — one registration cannot fill the pre-auth pool | `Registration` |
| Live 8 per registration, 32 in total | `Registration`, `Total` |
| Fairness: once free slots ≤ `reserve` (8), a registration at or above `total / (others + 2)` gets none | `Fair` |
| Live Watch 4 per registration | `Watches` |
| Idle frame budget 10 s before authentication, renewed by frames — never past the window below | `Expired`; `idle()` sweeps |
| Authentication window `AUTHENTICATE_WITHIN` = 60 s from `accept`, **never renewed**; = the challenge's life, so a connection still unauthenticated then could not prove anything anyway. It bounds an unauthenticated hold on a pre-auth slot, not a user's work; a live stream is never closed by it or by idleness | `Expired` |
| Frame length header ≤ `MAX_ENCODED` = `MAX_FRAME + 64` = 525 376 bytes, checked before allocation (`frame::length`) | `FrameRefusal` |

Every step (`frame`, `claim`, `authenticate`) checks expiry first, so a step after a deadline is refused even before
`idle()` swept it. Every `Overflow` releases the slot and is a closed connection (D-G).

**Frame limit — decision.** §7 of the minimal contract names 256 KiB for a *JSON* frame of the earlier design. The
candidate wire is binary, and one Media `Append` intent legitimately carries a chunk of up to `MAX_CHUNK` = 256 KiB
plus its signed envelope, so a 256 KiB frame cap would refuse valid uploads. The owner therefore keeps the codec's own
bound (`MAX_FRAME + 64`, `nova_phone::app::decode` refuses anything larger too); `length(header, max)` takes a smaller
`max` where a stage needs one (test: `the_header_is_refused_before_the_body_is_read`). §7's figure is to be updated
with the frozen profile. Nesting: the binary codec has no recursive value type, so depth is fixed by its grammar.

Not done: preemption (a full pool refuses newcomers, it does not close someone else's stream); anonymous handshakes
cannot be attributed to a registration (only rate, pool, idle and window bound them).

### Registry feed, release gate and cutoff (D-C, H2, H3): `owner/feed.rs`, `owner/gate.rs`, `owner/cutoff.rs`

`View` is the `Registry` adapter fed by `Event`s: `Snapshot {generation, declaration, registrations, tombstones}`,
`Update {generation, change: Live | Tombstone | Declaration}`, `Lost`. Shared as `Arc<Mutex<View>>`: one `entry()` is
one hold of the lock (a poisoned lock reads as a stale view).
- Fresh only after a snapshot. An update out of order (replay, omission), before a snapshot, a `Lost`, a rollback
  snapshot, a tombstoned binding coming back — each makes the view **stale**: no entry for anyone until a snapshot.
- **High water.** The view keeps the highest generation the (authenticated, hence trusted) feed ever named, including
  an update refused for its gap and a snapshot refused as a rollback or a resurrection (raised before the refusal,
  review 582). A snapshot below it is a rollback and leaves the view stale; a resync at the same
  generation as the held state must be the same registry.
- Each applied event names its `Cut`: the tombstoned binding; a registration whose state changed **in any way**; `All`
  for another declaration and for staleness. **Accepted policy:** any change of a registration (grant revision,
  projects, rights, keys — even an enlarged grant) ends its streams and challenges; the phone re-admits under the new
  revision, which its contexts must name anyway. Simpler and never too permissive; the cost is a reconnect.
- **The owed cut lives in the view.** A cut is recorded under the view's lock: it bumps the view's revision, marks
  the binding (or everything), and stays **owed** until the `Streams` port confirms it (`View::settled`). While owed,
  the view gives no entry for that binding — even after a resync made the view fresh again.
- **Release gate (finding 2 of review 578).** `guard::release` reads the registry once and returns a `Release` token
  naming the binding and the revision of that reading. Every effect of an admitted intent — the consumer's call and
  each send — goes through `Gate::send(token, effect)`, which takes the view's lock, checks that the binding was not
  cut since the token's revision (nor everything, nor is it owed, nor is the view stale) and runs the effect **while
  holding the lock**. The feed applies events under the same lock, so a revoke is ordered strictly before or after
  each effect; no effect starts after `apply` returned. Effects must not block: a send is a nonblocking write; on EAGAIN
  the caller waits outside the gate and asks again with the same token (checked again), continuing a partial write
  from its offset. The Hub consumer is a message to its actor.
- **Gate effect contract (review 582, P5 acceptance).** `FnOnce` cannot enforce it, so integration must: (1) never
  block inside the gate — no blocking send, no wait on a full actor queue (a bounded `try_send`; full → refuse or wait
  outside like EAGAIN); (2) never re-enter the gate or read the same view from the effect (deadlock); (3) treat a
  message to the Hub's actor as ordering only the **enqueue**: the session/project incarnation check stays in the
  actor turn that applies it — `guard::release` is not moved to the producer. The mutex promises order, not a bounded
  wait for a revoke under constant contention. P5 needs a backpressure test with a revoke between EAGAIN and the retry.
- `Cutoff` is the feed's one writer: it applies an event (refusal starts at once), drops unanswered challenges of the
  owed cut (`Forget`, implemented by `Admission`), calls `Streams::cut` outside the lock, marks the cut settled, and only
  then `Acknowledge::done(generation)`. A failed cut stays owed: nothing later is acknowledged until `settle` succeeds;
  a refused (stale) event is never acknowledged. `Budget::cut` releases the cut registrations' connections.

### Delivery ledger (D-F, H5): `owner/delivery.rs`, `owner/delivery_store.rs`

`Ledger<S: Store>` keyed by `delivery_key(binding, message id)` with `delivery_digest` as its value — the same keys
as the test owner's ledger. `reserve` before the Hub (`New` | `Known(Accepted | Uncertain | Conflict)`), `accept` after
the Hub's durable admission, `status` read only. Same id + other intent → `Conflict`; reserved but never accepted →
`Uncertain` for good, never replayed by itself. Decide is a delivery of its own message id; the profile gate stays in
admission. Fail closed: a failed save freezes the ledger until a restart; a damaged, duplicated, oversized or missing
snapshot is refused, not emptied; the quota (1024 rows) refuses new deliveries without eviction.

`Dir` (finding 4 of reviews 578 and 582): the absolute path is **walked from `/`** one component at a time with
`openat(O_DIRECTORY | O_NOFOLLOW)` — no component may be a symlink or `..` (`Path::components` drops an inner `.`, harmless) — and every ancestor must belong to
root or euid and be writable by others only if sticky (`/tmp`); `init` creates the last component with `mkdirat` under
the walked parent. The directory must be ours (euid) and not wider than 0700; every later operation is
`openat`/`fstatat`/`renameat`/`unlinkat` relative to its descriptor with `O_NOFOLLOW` — renaming the path or swapping it
after the open does not redirect writes. The exclusive lock is `flock` on **the directory's own descriptor** for the
store's life (there is no lock file whose name could be swapped between a check and a write). Our own uid is trusted:
it can copy or restore the files anyway (see the documented limit). A write: `pending` marker (`O_EXCL`) → `snapshot.new` → fsync → `renameat`
→ fsync dir → remove marker → fsync dir; a crash or failure with the marker present is refused at the next open (a
person's decision). `Memory` is the test store.

**Documented limit:** the ledger lives in the user's state; restoring an older copy makes a delivered id look unused,
so a retried Say can be delivered twice (test `a_restored_older_ledger_cannot_be_detected_without_an_anchor`). Accepted
by the canonical owner per plan D-F; there is no independent anchor without a system change.

**Deployment choice (P5, `owner/layout.rs`):** the ledger is `/var/lib/novaos/phone-owner/<uid>/delivery`, beside the
root authority's `/var/lib/novaos/phone`, not under `~/.local/state`. Reason: Ubuntu's user private groups and umask
002 leave `~/.local`, `~/.local/state` and `~/.local/state/nova` group-writable (0775) here; the walk refuses them, and
neither relaxing the walk nor changing the user's permissions is acceptable. The **installation** (P7, sudo, agreed
separately) makes `/var/lib/novaos/phone-owner` root:root 0755 and `<uid>` owned by the user, 0700; the owner creates
only `delivery` inside and never creates or repairs ancestors — missing or unsafe is a refusal to start. Tests use an
isolated temporary root of the same shape (`layout::tests`). Nothing is installed or migrated by this change.

### Release guard (H2): `owner/guard.rs`

`release(registry, profile, sessions, incarnations, admitted) -> Release` re-checks at the actor turn what admission
checked — through the same `admission::permitted`, from one reading — and, for a targeted intent, `guard::target`: the
session exists, is the incarnation the phone named, and is a member of the project now (an `Archive` and a `Restore`
name a session closed after or before them: their consumer checks it in its own turn, b2-manage.md §3). Profile 1
releases no `Decide`, mode or task action whatever the grant. The Hub half is one implementation: `d1_fixture/gateway.rs` calls `owner::guard::target` (its
incarnation formula is an `Incarnations` adapter), so the existing actor-turn tests over real TLS run it.

## Review 578 — dispositions

| # | Finding | What was done | Files | Tests |
|---|---|---|---|---|
| 1 | HIGH: resync to an older snapshot after a gap made the view fresh again | High-water `seen` = highest generation the feed named, raised by refused updates too; a snapshot below it is `Rollback` | `feed.rs` | `feed_tests::a_resync_below_the_high_water_mark_stays_stale`, `a_revoke_in_the_missed_update_keeps_the_device_out` (g2 → refused g4 with the device's tombstone → g2 again refused → g4 with tombstone: fresh, device still refused → only ≥ the mark restores), `replay_and_omission_block_until_a_fresh_snapshot` |
| 2 | HIGH: registry check not atomic with revoke and release | `Registry::entry` = one reading (registration + declaration + revision); `Release` token + `Gate::send` run the effect under the lock the feed applies under; owed cut kept in the view refuses admission until confirmed, even after a resync | `ports.rs`, `admission.rs`, `feed.rs`, `gate.rs`, `guard.rs`, `cutoff.rs` | `guard_tests::a_revoke_right_after_the_registry_was_read_is_caught_at_the_send` (feed applies inside the reading call; one reading asserted), `a_revoke_between_the_guard_and_the_consumer_refuses_the_consumer`; `gate_tests::a_send_after_its_binding_is_cut_is_refused_and_does_not_run`, `no_send_completes_after_the_revoke_was_applied` (real threads, 32 trials), `an_effect_that_panics_poisons_the_gate_closed`; `cutoff_tests::a_resync_before_the_owed_cut_is_done_admits_no_one`; `feed_tests::an_owed_cut_refuses_its_binding_even_after_a_resync`, `a_release_token_holds_until_its_binding_is_cut` |
| 3 | MEDIUM: pre-auth slot renewable forever; late frame/claim accepted | `AUTHENTICATE_WITHIN` (60 s, never renewed); idle budget clipped to it; expiry checked at `frame`, `claim`, `authenticate` | `budget.rs` | `budget_tests::frames_never_extend_the_authentication_window`, `every_step_after_expiry_is_refused_even_before_the_sweep`, `unauthenticated_connections_expire_and_authenticated_ones_never_idle_out` |
| 4 | MEDIUM: ledger directory not checked private, not pinned | 0700, owner and mode checked, directory FD + `openat`/`O_NOFOLLOW`, lock (superseded in review 582: `flock` on the directory itself), failure injected at every step | `delivery_store.rs`, `delivery.rs` | `delivery_store_tests::a_directory_wider_than_0700_or_not_ours_is_refused` (foreign owner only as root, otherwise skipped with the reason printed), `symlinks_are_refused_and_the_open_directory_stays_pinned`, `a_failure_at_every_step_freezes_and_reopens_honestly` (Marker, Write, Rename, Unmark, AfterAll = written and still `Err`), `the_store_survives_a_restart_with_one_owner_at_a_time` |
| 5 | LOW: frame 525 376 bytes vs 256 KiB of §7 | **Decision: keep the codec's bound** — a binary `Append` carries up to 256 KiB of chunk plus envelope; §7's 256 KiB was the JSON design's figure (see «Frame limit — decision») | `frame.rs`, this document | `frame::tests::the_header_is_refused_before_the_body_is_read`, `the_codec_bound_matches_the_owner_bound` |
| 6 | Missing test: concurrent fresh proofs of one message id | 8 copies of one Say, each admitted by its own challenge and proof, race on threads through `guard::release` → `Ledger` on a real `Dir` → `Gate::send`; the consumer is counted | `delivery_store_tests.rs` | `delivery_store_tests::concurrent_fresh_proofs_of_one_message_id_reach_the_consumer_once` (16 trials, exactly 1 call each) |
| — | Policy from the first slice: any registration change cuts its streams | **Accepted policy** (see the feed section) | `feed.rs` | `feed_tests::a_reduced_or_changed_grant_cuts_and_a_new_registration_does_not` |

## P5: cutoff on real sockets (`owner/streams.rs`, `owner/queue.rs`)

`Sockets` is the production `Streams` port: each admitted connection's stream (the owner's end of the relay's
socketpair) is registered under its binding **through the gate** (a token from before a cut is refused, so no socket
escapes the shutdown); `Writer::write` sends one `MSG_DONTWAIT` chunk per gate effect, continues partial sends from
their offset, and waits for room in `poll` outside the gate with no deadline (the reader's progress or a cut's
shutdown wakes it). `Sockets::cut` shuts the covered sockets down; a failed shutdown keeps the socket and the cut owed.
The bounded queue in `owner/queue.rs` is a test fixture for the gate contract. Its
`try_send` returns the item when the queue is full. The live actor path is
`owner/run/consume.rs::turn`, which checks the release on the Hub's turn.

| Criterion (review 582 gate contract) | Test (real kernel sockets / real channel, production `Sockets`) |
|---|---|
| Writer blocked on EAGAIN, revoke → refused, acknowledged after the shutdown, peer gets a prefix then EOF | `streams_tests::a_revoke_ends_a_writer_blocked_on_a_full_socket_and_is_acknowledged_after` |
| Revoke between EAGAIN and the retry, before any shutdown: the gate alone refuses; peer gets exactly the bytes queued at the revoke (FIONREAD) | `streams_tests::the_gate_alone_refuses_the_retry_after_eagain_even_before_any_shutdown` |
| Late registration with an old token | `streams_tests::a_stream_registered_with_a_token_from_before_the_cut_is_refused` |
| Partial sends continue from the offset; another binding's cut leaves the stream | `streams_tests::a_cut_of_another_binding_leaves_the_stream_and_a_partial_write_continues_from_its_offset` (4 MiB, byte-exact) |
| Queue overflow is an answer; revoke before the retry queues nothing | `queue::tests::a_full_queue_is_an_answer_and_a_revoke_before_the_retry_queues_nothing`, `a_full_queue_does_not_hold_the_gate_against_a_revoke` |

| **Composed path:** TCP client → real `nova-phoned --relay` → door (`owner/door.rs`) → `Sockets`/`Writer` → `Cutoff`: the revoked phone's writer, blocked on a full path, is refused, the client gets a prefix then an orderly end, the other phone's stream works both ways through the same relay (owner → client `still here`, client → owner `and back`) | `composed_tests::a_revoke_through_the_real_relay_ends_the_blocked_stream_and_leaves_the_other` (`#[ignore]`, run by `scripts/check-phone-cutoff`; e.g. 2.8 MB of 256 MiB reached the client) |

`Door` (owner's end of the relay's door) treats the relay as the confined attacker of D-D: a `C id` without exactly
one descriptor (none, several, or a control part truncated by the kernel — `nova_keep::fds::recv_fds` reports all and
`MSG_CTRUNC`; every descriptor that arrived is closed), with a descriptor that is not a connected `AF_UNIX`/`SOCK_STREAM` socket (datagram, listening), or an
unknown tag is dropped; a torn record ends the door (`door::tests`). `nova-keep` (the tree's one SCM_RIGHTS helper)
is an optional dependency of `nova-agentd`, enabled only by `phone-owner`.

Still not proved: TLS termination in this path (the owner's listener with rustls over the door's streams), the actor
turn of the real Hub, and the relay inside its cage in the composed run (the cage's own C1 rows are relay 575's
`check-phone-relay`). Relay 575's fixes up to aec70950c are merged here. Owner-side regression check:
`composed_tests::a_revoke_frees_the_relays_slot_even_when_the_client_never_reads` — one slot, a client that never
reads, the owner's writer blocked; after the revoke (production `Sockets` shutdown) the relay has no copier thread
(`relay-in`/`relay-out` by name in /proc) and its idle descriptors, and the next phone gets the slot. **It does not
discriminate the relay before the fix:** 4fe692637 passes it too (an earlier claim that it failed there came from a
baseline sampled before the relay's threads started; corrected). The evidence that review 579's HIGH is closed is
relay 575's `backpressure-*` scenario, which fails on 4fe692637; the strict descriptor peak is relay 575's
`relay::peak_tests`. Sampling /proc proves the return to idle, not a peak bound.

## Review 584 (P5 slice) — dispositions

| # | Finding | What was done | Tests |
|---|---|---|---|
| 1 | MEDIUM: a repeated connection id replaced the registered socket; the old writer escaped the cut's shutdown, a late `gone` could remove the replacement | `Sockets::register` refuses an id already live; `gone(&Writer)` removes only that writer's own socket (`Arc::ptr_eq`) | `streams_tests::a_repeated_connection_id_is_refused_and_cannot_hide_a_socket_from_the_cut`, `gone_removes_only_its_own_socket` |
| 2 | LOW: `Door` took the first of several descriptors, truncation hidden | `nova_keep::fds::recv_fds` (all descriptors + `MSG_CTRUNC`; `recv_fd` now delegates, unchanged for its callers); `Door` requires exactly one, untruncated, over **all fragments** of the record (each fragment is read with `recv_fds`; re-review: a second descriptor on the tail fragment was dropped unseen) | `door::tests::only_a_connection_record_with_a_unix_stream_is_taken` (2 descriptors; 32 → truncated; one record in two fragments with a descriptor each) |
| 3 | LOW: «both ways» claimed, only owner → client checked | client → owner added | `composed_tests` |
| — | Noted, not a defect: registration may wait for the sockets mutex under the gate, so a revoke's wait is not bounded in time (as for the gate itself); bytes the kernel or relay already took before the cut may still arrive | Documented | — |

## Review 582 — dispositions

| # | Residual finding | What was done | Tests |
|---|---|---|---|
| 1 | HIGH: a refused **snapshot** did not raise the high-water mark | `seen` is raised to the snapshot's generation before any refusal (rollback or resurrection) | `feed_tests::a_refused_snapshot_still_raises_the_high_water_mark` (g2 → g4 forgetting a tombstone, refused → g2 again: stale, A refused; same for a refused resurrection) |
| 2 | MEDIUM: parent symlink/swap before the open | Walk from `/` with `O_NOFOLLOW` per component; ancestors root/euid and not writable by others unless sticky; `mkdirat` under the walked parent | `delivery_store_tests::an_unsafe_ancestor_is_refused_before_the_directory_is_opened` (symlinked parent for open and init, `..`, 0777 parent refused, 1777 and 0755 accepted) |
| 3 | MEDIUM: lock inode check was TOCTOU | No lock file: `flock` on the directory descriptor; the per-write check is gone | `delivery_store_tests::the_lock_is_the_directory_itself_so_no_name_inside_can_let_a_second_owner_in` (a `lock` name created/removed, the directory moved: a second store is refused until the first drops) |
| — | Gate effect contract | Written above as P5 acceptance criteria (non-blocking, no re-entry, incarnation in the actor turn, backpressure test) | P5 |

## Next in P3

1. Rebuild the test owner's challenge/proof on `Admission`, its registry on `View` and its sends on `Gate` (it keeps
   its own `State` now), so the whole guard and gate run over real TLS; then its ledger on `delivery::Ledger`.
   **Done as a separate stand (s586, 17.11):** `phone/stand` composes `Admission`, `guard::release` in the real Hub turn,
   `Gate`/`Sockets`/`Writer`, `View`/`Cutoff` and `Ledger<Dir>` behind the real relay and TLS with the real client
   adapter (`scripts/check-phone-stand`, docs/phone/b2-stand.md). The D1 owner keeps its own `State`; not installed.
2. `Hub::phone_created` is `#[cfg(test)]` in `hub/phone.rs`: the production `Sessions for Hub` (test-only in
   `guard.rs`) needs it unconditioned — a one-line change outside this module, with the activation step.
3. P5: the `Streams` adapter over the writer's gate (port of `authority.rs`'s `Permit::write`/revoke) with an end-to-end
   check of a blocked writer; P4: the feed's transport and `Acknowledge` to `nova-phone-authd` with the durable commit of
   the revoke. Only these prove a real cutoff.
4. Frozen values of the budgets (and §7's frame figure) and isolated boundary tests on the listener (P5).
