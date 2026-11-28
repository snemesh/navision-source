# Actual isolated owner/Hub cutoff — 2026-11-16

Historical evidence for `c82a8f108`. Subsequent executable scope invalidation and
durable-store work: [b2-scope-store.md](b2-scope-store.md). Its updated matrix
supersedes the volatile-store/live-membership limitations below; production HOLD
is unchanged.

**Production HOLD. Client Vendor remains `4b454aa79`; R0 bytes remain research only.**
This implementation changes the existing explicit test-only agentd phone door,
not Dispatcher policy. It does not implement production authentication or claim
that a bearer registry is safe behind a hostile bridge. No service, physical seat,
PAM, real identity, approval or public listener is used.

## Dependency decision

Independent source review found that missing H1 provisioning/canonical does NOT
block an actual isolated enforcement test. A private in-process permit can carry
synthetic registration into the existing Hub actor. Therefore no design-only
substitute or new phone wire was necessary. H1 remains a dependency for replacing
the synthetic importer with a reviewed authenticated production adapter.

## Actual implementation boundary

`phone/authority.rs` pins the first synthetic registration imported from the
explicit test registry. The device id, projects, capability and `allow_say` are
immutable within this process; changed records cannot silently replace a pinned
registration. `allow_say` defaults to false. This is a fixture registration, not
pairing/provisioning. The existing fixture explicitly grants Say to its own device.

A permit has private fields, owns its socket and binds its client id. `Msg::Phone`
and `PhoneList` require the permit; actor checks the active registration, project,
client identity and, for Say, explicit operation grant before calling the existing
Hub handler. Hub still checks current session membership. `PhoneOverview` uses the
permit's allowed projects. No R0 preimage, signature or production wire is added.

The test-only sidecar `<phone socket stem>.control` accepts a bounded device-id
line from the trusted harness. It is deliberately NOT an authenticated management
API. It exists only alongside explicit `--test-phone-socket`/registry options.
The harness sends the victim registration id and gets `cutoff\n` or `failed\n`.
Agent/bridge/phone input must never be granted access to this authority surface in
any deployment. File permissions or same UID are not a C1 proof.

Control sends a typed `PhoneRevoke` into the actual Hub actor. Revoke and admission
are ordered by that actor. A shared authority mutex orders revoke against each
kernel send. Revoke marks the registration permanently revoked for this process,
shuts down all tracked socket handles, then the actor calls `Hub::drop_client` for
all affected clients. This removes subscribers AND deferred journal Attach waiters.
Only then does the actor reply; the separate control socket carries the ACK.
Unexpected socket shutdown failure produces `failed`, never a successful ACK.
Already disconnected sockets need no further shutdown. On unexpected failure, client
IDs stay tracked until a successful retry (or actor disconnect cleanup), so a retry
cannot ACK while orphaned Hub waiters remain.

Every authenticated output (ordinary reply, acknowledgement, replay and live Watch)
uses `Permit::write`. Serialization happens before the gate; each `send` uses
`MSG_DONTWAIT | MSG_NOSIGNAL` while holding the gate. EAGAIN waits in `poll` outside
the mutex, indefinitely until socket readiness/shutdown, then rechecks authority.
Thus a nonreading peer cannot hold revoke behind a blocking write. Idle sockets
are shut down directly by revoke; no journal event, timer or registry polling is
needed. Reader cleanup uses `PhoneGone`: the actor removes subscriptions/waiters
before dropping authority tracking. This ordering fixes a disconnect/revoke race
found during independent review.

## Exact ACK semantics

A successful `cutoff` ACK means, for this process and registration:

1. Revoke is ordered against all phone admissions already handled by the Hub.
2. No later phone admission for that registration can invoke the existing consumer.
3. All registered owner sockets have been shut down and Hub subscribers/deferred
   waiters removed. Already queued/serialized frames cannot perform another send.
4. Every send syscall precedes the cutoff or is denied. An active nonblocking send
   may release a prefix before revoke acquires the gate; ACK waits for that syscall.

ACK does NOT mean that the peer has observed EOF, a worker has exited, or all
previously released bytes have disappeared. Kernel/bridge/client buffers can still
be drained after ACK. A partial JSON frame is a terminal connection failure, never
a complete verified result. Bytes already copied into `nova-phoned` are outside
this owner cutoff; a hostile bridge may retain or replay them. Production consumer
freshness and stream proof remain H1/H3 dependencies.

Say admitted BEFORE revoke is not cancelled, undone or repeated by revoke; its
existing Dispatcher/queue behavior continues. An in-flight durable intent whose
Say reaches the actor AFTER revoke cannot be admitted. Its local receipt may stay
uncertain. Revoke does not promise to stop or roll back existing disk work.

## Reproduction and evidence

Use at most four build jobs:

```
cargo build -j 4 -p nova-agentd -p nova-phoned
cargo test -j 4 -p nova-agentd -p nova-phone -p nova-phoned
cargo clippy -j 4 -p nova-agentd -p nova-phone -p nova-phoned --all-targets -- -D warnings
scripts/check-phone-text
scripts/check-hygiene
```

`phone/authority_tests.rs` uses actual Unix socket pairs and the actual writer:
idle EOF; retained pre-cutoff bytes; unaffected registration; saturation until a
real send returns EAGAIN, with a test notification at that branch; revoke wakes the
blocked writer without reading the peer; 32 concurrent staged-frame/send/revoke
trials; denied post-ACK writes and revoked reconnect. The EAGAIN notification is
compiled only in tests. These are bounded scheduling trials, not a formal proof.

`hub/phone_tests.rs` exercises the actual actor and existing Hub consumer: one
admission before revoke; refusal after revoke; actual Attach forced into pending
journal load, removal before ACK, late Loaded completion cannot reattach; both
normal and disconnect-before-revoke cleanup orders; injected shutdown failure
followed by successful retry retains cleanup identities until the ACK boundary. The delayed disk completion is
controlled in the test, while socket cutoff uses real kernel sockets.

`scripts/phone_owner_checks.py`, invoked by `check-phone-text`, runs against the
actual isolated agentd binary with fake ACP CLI. Synthetic read-only registration
cannot Say; idle Watch and ordinary socket reach EOF after owner ACK without a
new journal event; reconnect is denied; the original independent registration can
still read tasks. Existing scope/dedup/lost-ACK/restart/list tests continue to run.
All spawned services belong to the script's private HOME/runtime/state/cwd and are
terminated by its cleanup. No long-lived client fixture is left running by this run.

Logs, binary hashes and independent review record: the run’s logs (not kept in the public tree).
Workspace strict clippy is not claimed; this step checks the three affected crates.

## Remaining gates and next observable path

| Finding | Actual evidence now | Remaining blocker |
|---|---|---|
| C1 | No new confinement claim | Actual phoned/owner deployment and authority surfaces must be confined and reviewed |
| C2 | No seat/system action | Physical human provenance remains unproved; separate concrete scenario/authorization |
| H1 | R0 unchanged; no wire invention | Reviewed provisioning, pinned peer lifecycle, typed payloads and full handshake/stream codec |
| H2 | Actual Hub registration/project/Say grant checks and actor admission/revoke ordering | Synthetic bearer importer is not production proof; live project reassignment/grant update vs staged release not atomic |
| H3 | Actual idle socket shutdown, EAGAIN writer cancellation, deferred/queued/staged cutoff and explicit ACK boundary | End-to-end authenticated stream/cutoff proof, bridge retention and production adapter not established |
| H4 | No operation added | Unsupported pending exact reviewed decision binding |
| H5 | Existing durable dedup tests retained | Revoke tombstones and registrations here are volatile; no durable recovery/rollback/DoS claim |

Registry-file edits are legacy fixture behavior, not owner revoke events and not
ACKs. Revoke tombstones survive reconnect but NOT backend restart. Fresh fixture
startup may import that synthetic id again. A production owner must durably revoke
and detect rollback before accepting new admissions; this implementation is not
eligible for production use. Partial live grant reduction is not implemented:
revoke the whole synthetic registration. Session project changes are checked at
Hub admission, but an external Watch membership check can race a later project
move before send. Do not label H2 fully closed.

Next executable increment: serialize project-move/permission-reduction invalidation
with the same release gate, then test a staged Watch frame across a real Hub
`JoinProject`; separately supply durable registration/revoke state with crash and
rollback tests. These internal steps need no R0 expansion. In parallel, finalize
H1 provisioning/key-purpose/transport and typed payload design with independent
review; C1/C2 still gate production trust and canonical freeze.

Only after the prior full review conditions are met may an immutable canonical SHA,
codec/vector SHA + exporter, backend SHA and explicit operation allowlist be issued.
Then rebuild the loopback-only isolated fixture (`check-phone-text --serve`) for
client integration using those reviewed types. Its `fixture.json` and binary hashes
must identify that exact backend; simulator evidence cannot substitute for physical
human provenance. None of this document is a canonical release signal or deployment
permission. Client541 stays HOLD/Vendor `4b454aa79`.
