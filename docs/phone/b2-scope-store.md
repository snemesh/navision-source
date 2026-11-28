# Actual scope invalidation and durable synthetic owner store

Subsequent isolated TLS-only adapter evidence:
[b2-tls-owner-prototype.md](b2-tls-owner-prototype.md). Scope/store gates below are
unchanged; unsigned TLS probes do not integrate application/Hub proof.

2026-11-16. Continues `c82a8f108` inside the explicit isolated backend only.
**Production HOLD, Vendor `4b454aa79`, H4 unsupported. No canonical freeze.**
R0/wire and Dispatcher policy are unchanged. This is actual agentd/Hub integration,
not a new reference state machine. H1 semantic design is separately reviewed in
[b2-h1-owner-channel-design.md](b2-h1-owner-channel-design.md); it is not implemented
TLS/provisioning. Physical seat, services, PAM, installation and public listeners
are outside this increment.

## Membership and release serialization

Hub now tracks permits for session-bound requests before Attach/Say, including
Attach deferred by journal loading. Ordinary Tasks/Questions and Overview reads
also record conservative project/global scope sentinels before returning bodies.
Before a membership mutation, Hub invalidates affected socket capabilities under
the SAME mutex used by every nonblocking send, then removes subscribers/waiters.
An already serialized frame cannot acquire that capability for a later syscall.
The action linearizes at capability removal; all earlier sends may have released
bytes. The previous ACK/nonretraction/admitted-Say semantics continue to apply.

Covered mutation paths:

| Hub path | Invalidation before mutation |
|---|---|
| `join_project` / actual `Request::JoinProject` | Target session and descendants inheriting its scope; old-project ordinary reads and global Overview |
| `refresh` / committed catalog reload/edit/delete/folder changes | Compare each bound session's effective membership using the NEW catalog before publication; conservative ordinary readers also close |
| `change` / configure including relocation | Compare effective membership and parent change before assigning SessionInfo; invalidate target/descendants when relevant |
| Worktree creation/failed restore changing cwd | Compare proposed cwd using the existing project membership rule before assigning it |
| Close/reopen | Invalidate target/descendants before parent removal/reappearance can change inherited membership |

The adapter calls the existing `member::project_of` rule; it does not change it.
Unrelated session/project permits stay active on JoinProject. Catalog changes may
conservatively close ordinary reads even when their own project is unchanged;
reconnect reauthorizes them. A connection binds its most recent serialized request,
not an indefinitely reusable saved scope. A Watch exclusively owns its connection.

`Permit::invalidate` removes capability even if shutdown reports an error. Thus
scope release denial is guaranteed by the gate; a successful kernel shutdown/EOF
is observed in tests, not promised in an exceptional shutdown-error path. Revoke
continues its stricter successful-ACK shutdown handling and retained cleanup IDs.
Hub lifecycle cleanup was moved unchanged into `hub/lifecycle.rs` to keep the Hub
module below the repository's 600-line limit.

## Permission reduction and persistence ordering

Only the trusted isolated control sidecar gains a JSON reduction command:
`{device, projects, allow_say}`. This is NOT the phone wire and is NOT an exposed
management API. Plain device-id lines still request revoke. Reductions cannot add
a project or turn false Say into true. All old connections for that device close;
new ones use the durable narrower record. Other registrations remain unaffected.
The legacy fixture importer cannot expand an existing owner registration.

Production grants/rekey still need protected local authority. No real registration
or key is created here. Registration device ids/capabilities are public synthetic
fixture data. The store identity is a random local database namespace, not a
computer root identity, key epoch or hardware anchor.

Disk work runs on control/connection threads, never under Hub/authority mutexes.
A store mutex serializes all snapshot transactions; an exclusive `flock` excludes
another store writer process. Enrollment commits before any socket permit is
created. Reduction/revoke commits before sending the corresponding typed Hub
command. Hub then invalidates live capability/subscriptions/deferred waiters and
returns ACK. Old authority can operate UNTIL actor cutoff (before ACK); persistence
alone is not live cutoff. A racing enrollment either precedes cutoff and is closed,
or is denied by the durable/pinned narrowed record or tombstone. Repeated control
requests finish interrupted live cutoff without broadening grants.

`phone/store.rs` is used by the actual explicit test door at
`<isolated --state>/phone-authority`. Required first initialization is explicit
`--test-phone-init yes`; existing directories cannot be reinitialized, and absence
of an established snapshot/store refuses startup. `check-phone-text` passes init
only for its first launch, never by checking whether a restored store is missing.
No auto-reset/corrupt-to-empty path exists.

Snapshot is bounded to 1 MiB, versioned, duplicate registrations/tombstones rejected,
and has a SHA-256 checksum of its exact local payload. This local disk format is
not H1 canonical wire, and checksum is accidental-corruption detection, NOT a MAC
or proof against an attacker who can rewrite state. `Device`/envelopes reject
unknown fields. Startup rejects any `pending` inode, malformed/truncated/missing
snapshot, unsupported format or supplied checkpoint mismatch.

Each transaction uses existing `nova_paths::file::write_private`, with explicit
directory fsync added by this store:

1. Create `pending` exclusively, containing target database identity/generation/
   snapshot checksum; fsync marker and store directory.
2. Write/fsync temporary private snapshot, rename over snapshot, fsync directory.
3. If configured, write/fsync caller checkpoint, rename and fsync its directory.
4. Remove `pending`, fsync store directory. Only then publish new in-memory store
   snapshot; only after subsequent Hub cutoff can control return successful ACK.

Any persistence error freezes further registration/admission/release via store
health, shuts active owner sockets and preserves pending evidence when present.
Crash before success never fabricates ACK. Unacknowledged operation may be durable
or incomplete; caller must not infer rollback from missing ACK. Tests use actual
process `_exit(86)` at durability boundaries, not a simulated restart flag. They
exercise process death/reopen on this filesystem; power-loss/storage-controller
behavior is not physically proven. Filesystem/anchor dishonesty is outside the
checksum and process-lock guarantees.

## Checkpoint, rollback and explicit recovery

Optional `--test-phone-checkpoint ABSOLUTE_PATH` stores a caller checkpoint outside
the resolved store directory. Parent is canonicalized to reject `../`/symlink
aliases back into store. Anchor policy is in the snapshot; restart cannot silently
drop a configured anchor. Checkpoint includes database identity, generation and
snapshot checksum; any mismatch freezes startup. It is meaningful against rollback
ONLY if independently retained/protected from the same restore/adversary.

The test checkpoint is an ordinary fixture file updated by this process. It is
NOT a production independent anchor. Snapshot-only rollback with the newer
checkpoint retained is detected. With no anchor, or when BOTH snapshot and
checkpoint are restored together, rollback is demonstrably UNDETECTABLE. Tests
explicitly show successful old synthetic enrollment in those cases. There is no
claim to know the latest owner state from its restored bytes alone.

Explicit fixture operator recovery is `--test-phone-recover-checkpoint yes` on an
existing pending store, with the same checkpoint path and without init. It holds
the exclusive lock, validates snapshot/checksum/schema/anchor policy, and requires
pending TARGET == current snapshot checkpoint == retained external checkpoint.
It then fsyncs those files/directories and durably removes pending before serving.
A crash after checkpoint publication can be completed this way. Crash before
snapshot replacement or before checkpoint publication is refused; an old matching
snapshot/anchor pair cannot satisfy the newer pending target. No missing/corrupt
state, lost anchor, unknown newer outcome or unanchored pending transaction is
automatically recovered. Recovery that would need abandoning identities requires
a separate reviewed trust-generation/ceremony design; no production reset command
is added. An attacker restoring pending/snapshot/checkpoint together still defeats
this fixture recovery unless the checkpoint is truly independently retained.

## Actual checks and evidence

```
cargo build -j 4 -p nova-agentd -p nova-phoned
cargo test -j 4 -p nova-agentd -p nova-phone -p nova-phoned
cargo clippy -j 4 -p nova-agentd -p nova-phone -p nova-phoned --all-targets -- -D warnings
scripts/check-phone-text
scripts/check-phone-store
scripts/check-hygiene
```

`hub/phone_scope_tests.rs` stages actual replay from Hub Attach, performs real Hub
JoinProject and then attempts socket release: old Watch/list/Overview permits fail;
old subscriber is removed; unaffected registration/project reader still writes.
`phone/authority_tests.rs` additionally fills a real socket to EAGAIN, durably
reduces its grant, processes actual Hub reduction ACK, observes blocked-writer
cancellation and confirms another registration still writes.
`phone/store_tests.rs` uses the integrated store implementation with actual files,
fsync/reopen/lock, narrowing, tombstones, corruption/missing/pending/duplicate/alias
negatives and anchored vs unanchored rollback.

`check-phone-text` extends actual fake-CLI e2e with idle Watch across JoinProject,
old scope refusal, new scope read, reduction ACK/EOF, broad-importer refusal and an
unaffected registration. Its previous dedup/lost-ACK/restart tests still run.
`check-phone-store` runs actual agentd subprocesses: 8 process-crash points across
enroll/revoke, normal vs explicit recovery, ACK/restart/reduction/tombstones,
second-process lock, actual runtime rename failure freezing idle/new auth,
corruption/missing/lost-directory/pending and three rollback
modes. All runtime/state/HOME/cwd are private; only these children are terminated.
No simulator/client integration claim follows from these server tests.

Retained execution logs, binary/source hashes and independent review:
the run’s logs (not kept in the public tree). Scoped strict clippy is checked; no workspace-wide green
claim is made.

## Updated gates and next executable boundary

| Gate | Evidence now | Remaining blocker |
|---|---|---|
| C1 | No new confinement claim | Actual deployment isolates relay, owner data/keys, importer/control/recovery authority; same UID/file mode insufficient |
| C2 | No physical/system work | Protected human provenance remains open; separate concrete physical scenario and authorization |
| H1 | D1 semantic provisioning/key-purpose/owner-terminated TLS/typed payload design independently reviewed | No implemented TLS/exporter, canonical codec/bytes, full signed payload/stream/cursor/client adapter |
| H2 | Actual Hub membership-change and grant-reduction release gate; durable registration authority | Synthetic bearer importer is not production auth; canonical epochs/grant revisions and exact signed admission still absent |
| H3 | Actual idle/staged/blocked/revoked writer cutoff and scope invalidation | End-to-end authenticated stream freshness/cutoff/continuity must be implemented and client verified; already released bytes never retract |
| H4 | No mutation/decision operation | Unsupported |
| H5 | Actual durable tombstones/recovery/process-crash/corruption and bounded local store | Independent rollback anchor, durable full-binding delivery ledger, storage quotas/fairness/compaction/DoS and physical power-loss not proven |

Next observable step: review and implement an isolated owner-terminated TLS adapter
with a public fixture key set and explicit one-intent-per-connection/exporter tests,
then a separately reviewed typed codec/negative-vector artifact for D1. Do not
extend R0 or import bytes into client541. Actual v1 receipt namespace remains
legacy device/session-based; target-independent full binding dedup is a future
actual integration requirement, not an effect of the design document.

Immutable canonical/exporter/backend/allowlist release signal still requires the
previous critical-gate closure and code/vector reviews ([release criteria](b2-release-criteria.md)).
Only then can a reviewed typed isolated `--serve` fixture be handed to the client.
This increment neither issues that signal nor changes HOLD/Vendor `4b454aa79`.
