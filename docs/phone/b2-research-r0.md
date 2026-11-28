# B2 R0 research mechanics — NOT canonical

Revision R0, 2026-11-16. Gate: **production HOLD**, client Vendor **4b454aa79**.
This step is permitted by the engineering review: investigate codec/crypto and
isolated enforcement without exporting production bytes while critical design
findings remain open. Nothing here adds a public library API, production key
factory, listener, service or Dispatcher policy. `ring` is a dev-dependency only.
The bytes below have an explicit RESEARCH magic and must not be imported by client
adapters. This document is not a canonical release signal.

## Candidate trust/crypto model

Root owner identity is distinct from an address. Device identity is a registration;
owner-issued, nonrepeating epoch binds its key and outbox. Reconnect/IP changes
never migrate an epoch. A registry pins the device public key; consumers pin the
owner public key independently. Hash(public) matching a claimed owner identity is
internal consistency, not a trust bootstrap.

Research candidate: owner Ed25519, device P-256/SHA-256 raw r||s, low-S required;
P-256 public keys are uncompressed SEC1. Sign the complete typed encoding, not a
caller-supplied digest. Ring hashes ECDSA messages internally. Fixed RFC 8032 test
seed and P-256 scalar one are publicly disclosed fixtures, not real identities.
ECDSA uses random signing nonces only. No live key is generated or persisted.
Sources: [ring signature encodings](https://docs.rs/ring/0.17.14/ring/signature/index.html),
[RFC 8032 test vectors](https://datatracker.ietf.org/doc/html/rfc8032#section-7.1).
These are candidates, not an algorithm/key-purpose compatibility commitment.

Every action, including reads, requires device proof. Signed Hello carries the
intent/client nonce. Owner challenge binds its digest, registry revision, epoch,
owner boot, fresh challenge/server nonce, deadline and application session.
Device proof binds the entire challenge. Owner must recheck current registry,
operation/project/session incarnation and body digest under the same admission
serialization gate as revoke. A valid signature alone grants nothing.

Application session is NOT a TLS/QUIC channel binding. A hostile bridge can relay
legitimate handshakes. No authority derives from its connection. Any future
transport-key endorsement must refer to an owner-provisioned record, never a
fingerprint chosen by phoned and blindly signed. Provisioning, trusted ceremony,
rotation and transport peer proof remain unresolved production dependencies.

## Research encoding

Only `tests/b2_research/codec.rs` defines these bytes. No JSON canonicalization.
All integers are unsigned big endian, IDs/digests exactly 32 bytes, optional tags
exactly 0/1, strings exact UTF-8 with no normalization. Trailing bytes, unknown
operations/purposes/statuses, control characters and noncanonical optional tags
are rejected. Max frame 2048 bytes, project 96 bytes (fixture limits).

Order: literal `NOVA-PHONE-B2-RESEARCH-R0\0`; purpose u8; algorithm u8;
computer/device/epoch; grant revision u64; transport-key ID; operation u8;
project length u16 + bytes; session u64; incarnation; message presence + optional
16 bytes; payload digest; client/server nonce, boot, application session,
challenge; deadline u64; parent digest; status u8; result digest; stream presence
+ optional {subscription ID, sequence u64, previous digest}.

Purpose values 1..7: Hello, Challenge, ReadProof, SayProof, Response, Receipt,
Stream. Algorithm 2 only for device purposes Hello/ReadProof/SayProof; 1 for owner.
Operations 1..6: Overview, Tasks, Questions, Entries, Watch, Say. **H4 has no value**.
Status values 0..8: None, Result, Watching, Accepted, Uncertain, Conflict, Entry,
Revoked, Gap. Typed constraints in `Frame::validate` prohibit cross-purpose fields.

Payload/result digest covers supplied bytes; their typed schema, cursor/limit,
request ID and key ID lifecycle are NOT defined by R0. Therefore R0 cannot be
frozen as canonical. Consumer reference checks active proof/context, result body,
subscription sequence/hash chain and irreversible terminal state. It is not a
client adapter or complete handshake.

## Evidence and limits

Run `cargo test -j 4 -p nova-phone`, then `scripts/check-phone-b2-research`.
Retained `tests/b2_research/vectors.json`: 17 positive, 3 negative vectors.
Explicit recorder requires `NOVA_B2_RESEARCH_RECORD=1`; normal tests never rewrite
it. Every encoded byte is tampered, every truncation rejected, wrong key/purpose,
DER/raw confusion, high-S, zero scalar, double hashing and signed illegal H4/status
are tested. OpenSSL independently verifies 17 signatures, rejects 17 mutations,
confirms signed semantic-invalid messages have valid crypto signatures, rejects
double hashing: **37 checks**. It does not independently verify the binary codec
or enforce low-S. Rust consumer tests reject correctly signed stale context,
body substitution, foreign subscription, replay and post-terminal input.

Owner reference uses pinned registry key, exact pending proof, current grants
(including Say permission), target incarnation and body binding. Tests cover
consumed proof, revoked epoch/context, deadline, fresh-proof same-ID retry,
changed intent conflict and uncertain intent surviving simulated restart.
No second effect follows uncertain retry. This is an in-memory state machine;
there is no fsync, real crash recovery, journal integration or full Hub admission.

H3 model closes an empty idle channel synchronously on revoke under a mutex,
without journal events/timers. Already queued/released values may remain readable;
no claim of retracting bytes. Subscriptions in owner model are not authenticated
Watch admissions; signed stream consumer tests are separate. Actual socket buffers,
blocked writers and revoke acknowledgement semantics remain open.

Fixture quotas bound pending challenges, receipts, streams, body and channel
capacity. Saturation fails closed without dedup eviction. Expired pending/closed
streams are not reclaimed; partial fanout is possible. Restart/corruption uses
explicit test flags, not detection of on-disk corruption. Network DoS and recovery
policy are unproven.

Independent read-only review by b2_architecture_review found no blocker to this
research-only commit. It identified the preceding limitations. Say-specific grant
checks and retained phase/algorithm metadata checks were added after review;
consumer checks were subsequently included in the final test run. Final independent
read-only review of this delta found no research-only commit blocker; Watch
consumer remains narrower than a complete handshake/read/receipt adapter. This is not an
independently executed test report. Scoped nova-phone strict clippy is checked;
workspace strict clippy remains unclaimed (existing nova-comp large_enum_variant
baseline, documented in native prototype evidence).

## Updated gate matrix

| Finding | Evidence now | Production status/blocker |
|---|---|---|
| C1 | Previous isolated bwrap authority recipe | OPEN: actual phoned/owner confinement not established |
| C2 | Previous native protected Prompt lifecycle/routing fixture | OPEN: physical human provenance not established |
| H1 | Research codec, actual crypto, negative vectors, independent OpenSSL and design review | HOLD: provisioning/pinned peer lifecycle, typed payload and full handshake/transport review |
| H2 | Signed reference admission/current scope/body/pending and operation grant tests | OPEN: production owner/Hub atomic enforcement absent |
| H3 | Reference idle channel revoke + signed consumer replay/terminal tests | OPEN: authenticated stream registration, real writers/queues/cutoff acknowledgement |
| H4 | Unknown operation rejected even when signed | UNSUPPORTED until exact reviewed decision/revision/hash/answer binding |
| H5 | Reference quotas, uncertain/dedup and simulated recovery | OPEN: durable store, actual corruption/recovery/DoS and resource reclamation |

No physical/system action is necessary to reproduce this research. No permission
for seat/service changes is requested. A physical provenance experiment cannot
be replaced by this fixture; its concrete scenario remains a separate gate.

Client541 handoff: keep HOLD/Vendor4b454aa79. Do not adopt R0 bytes or key methods.
Full release still requires immutable canonical SHA, review revision with critical
findings closed, reviewed codec/vector SHA and exporter, backend revision plus
verified isolated fixture and explicit operation allowlist. None is issued here.
