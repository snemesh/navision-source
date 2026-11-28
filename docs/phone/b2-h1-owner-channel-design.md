# H1 owner-channel design decision D1 — HOLD, not canonical

Subsequent actual TLS-only mechanics and reviewed certificate/exporter choice:
[b2-tls-owner-prototype.md](b2-tls-owner-prototype.md). No typed wire is released.

2026-11-16. Client Vendor `4b454aa79` stays unchanged. This document settles the
semantic design direction for independent review, NOT production bytes, a public
API, canonical freeze or deployment permission. R0 remains research-only; no new
operation or byte is assigned here. Implementation evidence for this increment is
[b2-scope-store.md](b2-scope-store.md), not a claim of implemented TLS/provisioning.

## Trust and transport termination

Select one end-to-end TLS 1.3 stream terminating in the trusted owner process.
`phoned` is an opaque byte relay, without TLS private keys, owner signing keys or
application decryption. It must not parse and reserialize application requests as
the current synthetic v1 bridge does. A future transport adapter must therefore
replace that test relay path, not label it secure. QUIC, application 0-RTT, TLS
resumption/PSK and application-session reuse are unsupported in the first profile.
Each reconnect performs a full handshake and fresh application proof. Exactly ONE
pairing mechanism instance OR ONE authenticated application intent uses a fresh TLS
connection; no multiplexing of independent auth instances. Watch keeps that single
intent/instance for its subscription, then closes TLS at terminal/disconnect. Every
other operation, rejection or retry closes TLS and uses a fresh connection for the
next intent. This conservative choice follows RFC 9266 §4.1 and avoids exporter
reuse across independent mechanisms; connection pooling is unsupported.

TLS peer authentication requires exact root-endorsed transport SPKI plus its
registered purpose/profile/epoch. No TOFU, hostname-only identity, accept-any-cert,
forwarded exporter or `peer_verified` bool. A certificate with the same endorsed
SPKI may be renewed under the reviewed certificate policy without changing key
identity; a changed key requires new endorsement and epochs. Route/IP/relay change
never changes identity. Generic Web PKI alone cannot enroll a computer.

The owner and client independently obtain `tls-exporter` on their own completed
TLS connection using RFC 9266 §2. Its inputs/length are defined by that RFC, not by
R0. The application challenge binds that channel-binding value, selected security
profile, root/registration/epoch, grant revision, boot, challenge id, client/server
nonces, attempt id, deadline and full typed intent digest. The client verifies root
signature, exact locally prepared intent and equality to its own exporter BEFORE
signing the challenge. A bridge cannot substitute its own exporter. The channel
binding is public context, never a secret MAC/session key. Standards basis:
[RFC 9266 §§2,4](https://www.rfc-editor.org/rfc/rfc9266.html#section-2),
[TLS 1.3 exporters](https://www.rfc-editor.org/rfc/rfc8446.html#section-7.5).

TLS provides confidentiality/integrity on this owner channel. Application owner
signatures additionally bind receipts and stream outcomes to exact request context
for canonical verification before UI/outbox transitions. They do not make an old
response fresh, nor replace TLS peer verification.

## Provisioning and key-purpose lifecycle

Candidate QR carries root public material, root-endorsed transport SPKI, protocol
profile, one-use pair id/token and routing hints. It is NOT TrustedIdentity. A
candidate TLS connection is pinned to those candidate bytes but cannot read
projects, journal, receipts or registration metadata. It can only exchange bounded
pairing material. Device proves possession of candidate pairing and request keys;
owner proves possession of candidate root and transport key. An attacker supplying
another candidate QR is not stopped until the protected out-of-band ceremony.

Both endpoints build the same transcript: candidate owner/device identities, every
key's purpose/algorithm/fingerprint, endorsed transport SPKI/profile, fresh nonces,
pair id, owner-issued device id and epoch, exact projects/operation grants. The
protected owner adapter displays the transcript and confirms its digest plus grants;
client compares the derived confirmation code. The code is an aid, not a MAC or
sole proof. Owner atomically consumes the one-use pending pairing and durably
registers that exact transcript before returning a root-signed registration receipt.
No bridge, model, existing phone or forwarded approval bool can authorize enrollment.
C1/C2 remain prerequisites to implementing this factory for production.

Key roles for the selected first design:

| Key | Location/purpose | Separation and lifecycle |
|---|---|---|
| Owner root | Trusted owner signing registration, challenge, response, receipt and stream domains | Role-specific typed signature domains; never held by relay; replacement is a new computer identity and ceremony |
| Owner transport | Trusted TLS endpoint, root-endorsed SPKI | No application signing authority; rotation changes registered peer key set and thus device epochs |
| Device pairing/link | Proves possession of candidate device during enrollment | Never accepted for read/Say proofs or remote grant changes |
| Device request-auth | Per-intent read/Say proof in registered epoch | Never accepted as pairing authorization; no bearer session authority |
| Decision | Absent | H4 unsupported; no inferred Face ID/approval semantics |

Cryptographic design choice is owner Ed25519 and separate device P-256/SHA-256
keys; the reviewed canonical codec must still fix key IDs, signature/preimage
representations, low-S handling and complete vectors. Those choices do not adopt
R0 encodings. A device public key is not evidence of hardware backing. Apple
adapter signing/key policy remains an independent implementation/device check;
no hardware/Face ID capability is inferred or required from a synthetic fixture.

New pairing always issues a fresh device registration; revoked IDs are not reused.
Changing any registered key set, including endorsed owner transport key, issues a
new nonrepeating epoch through the protected owner flow. All old-epoch outbox is
quarantined before sign/network; no automatic migration. Grant reduction increments
a durable grant revision and invalidates old channels without changing key epoch.
Grant expansion/rekey/recovery require protected local authority, not a request-auth
signature from a phone. Lost owner state or root replacement cannot silently restore
old registrations. A store checkpoint alone is not a new trust ceremony.

## Typed application intent and result semantics

Every operation requires a fresh owner challenge and request-auth proof. No TLS
login grants subsequent requests to the relay. The common intent includes exact
security profile, computer/device/epoch, grant revision, attempt id, operation and
all operation fields below. Owner challenge adds its boot/channel/nonces/deadline
and digest of that complete intent. Owner consumes challenge and rechecks current
registry, operation, project and session incarnation at admission/release gates.
Unknown/missing critical fields, duplicates, invalid UTF-8, noncanonical optional
forms, algorithm/purpose/profile mismatch, unsupported version or oversize fail
closed without test-v1 downgrade. Numeric tags and byte layout are deliberately
unassigned pending codec review and the release criteria (b2-release-criteria.md).

The first design has no user-selectable filters/order defaults. Requests carry an
explicit fixed selection profile plus page limit/cursor where relevant; anything
else is unsupported. Bounds selected for future tests: page limit 1..128, result
body <=512 KiB, text <=64 KiB exact UTF-8, no normalization. These are design test
budgets, not new wire constants. An indivisible oversized item returns typed
`result_too_large`, never a successful truncated object. Large snapshots require a
new reviewed chunking design; it is not silently introduced here.

| Operation | Exact operation fields | Body and ordering |
|---|---|---|
| Overview | Explicit allowed-project selection profile, page limit, cursor-or-absent | Existing Project{id,name,sessions} records, projects sorted by id; sessions sorted by id; whole project record indivisible |
| Tasks | Project id, fixed chat-task selection profile, page limit, cursor-or-absent | Existing Task{id,session,project,title,status}; session id ascending; same current Hub projection |
| Questions | Project id, fixed ordinary-question-only selection profile, page limit, cursor-or-absent | Existing Question{id?,task,project,prompt,options=null,revision=null}; stable snapshot ordinal by (task, source journal/card identity) assigned by owner |
| Entries | Project/session/incarnation, after journal seq, page limit, cursor-or-absent | Full entry snapshots sorted by journal seq; last_seq and complete/resync outcome signed |
| Watch | Project/session/incarnation, after journal seq, replay profile, explicit frame budget | Ack then full replay/live entry snapshots; independent subscription sequence/hash chain, owner cutoff generation and terminal state |
| Say | Project/session/incarnation, client_msg_id, exact text, explicitly empty attachments | Durable receipt outcome; no hidden commands/flags/attachments or decision operation |

Question ordering uses an opaque owner-assigned ordinal within one captured
snapshot; unavailable card id/revision stays null and never becomes decision
authority. This does not invent a durable question revision. Fixed selection omits
permission/command approvals as the existing projection does. If the projection
cannot expose stable source ordering, first-page capture orders its returned
records once and assigns ordinals; subsequent pages use that immutable capture.

Pagination captures one bounded immutable owner snapshot. All typed items plus
ordering/profile, scope and snapshot id are retained within an explicit resource
budget. Cursor authenticates binding, op/project/incarnation, selection profile,
snapshot id, next position and snapshot lifetime. A changed scope/revision or lost/
expired snapshot returns typed stale/resync; it never resumes a different snapshot.
The first capture itself is bounded (512 KiB total serialized result); paging does
not justify allocating unbounded history. Exhaustion is an explicit error. Cursor
is opaque to Swift and cannot be transplanted across epochs/projects/operations.

Result envelope signs active attempt/challenge/channel context, status/result type,
complete typed body digest (including pagination/last_seq/completeness metadata)
and current grant revision. Consumer compares to its outstanding intent before
changing UI/outbox. Watch ack binds the proof and allocates one subscription id;
every subsequent frame signs that id, stream sequence, previous frame digest,
cutoff generation and complete body. Journal seq identifies the replaceable entry;
stream seq identifies the unique envelope. Repeated updates of a journal seq are
allowed only as new authenticated stream frames. Bare journal `after=N` does NOT establish continuity for mutable seq N. First
profile reconnect replays the latest full snapshot at N inclusively (when N exists)
and all later snapshots, replacing the cached boundary entry even if no new journal
seq was allocated. The new subscription has a fresh stream chain. If the owner
cannot retain/prove the boundary or complete continuation, it returns Gap/resync;
a full fresh snapshot replaces the cache. Bare after is never a signed resume token
or permission to retain unverified older cached state. Terminal revoked/gap is irreversible for that stream.

## Attempts, delivery identity and durable outcome

Attempt digest includes fresh challenge, channel/exporter, attempt id, boot and
nonces. Stable Say delivery digest excludes those freshness fields and includes
computer/device/epoch, operation, exact recipient/incarnation, client_msg_id, exact
text and empty attachments. Grant revision is checked live but is not stable
message identity: a fresh proof under narrower current grants can recover only an
otherwise authorized old outcome. The dedup PRIMARY key is (computer_identity, device_identity, key_epoch,
client_msg_id), independent of project/session/recipient. Full stable digest is
the compared value, not another primary-key component. Same primary key plus changed recipient,
payload or incarnation conflicts; uncertain never executes a second time. Read
proof replay is rejected independently of delivery dedup. Receipt history cannot
be read by an unauthorized/revoked registration for convenience of recovery.

Owner signs a receipt only for a verified durable admission identity or a durable
uncertain/conflict outcome, tied to the stable delivery digest AND active attempt.
`accepted` is admission, not task completion. Durable intent before effect and
receipt/tombstone retention across recovery remain required. A crash where outcome
is not proven is uncertain. New proof or reconnect does not erase that ambiguity.
Owner rollback cannot be detected from the restored data alone; without an
independent trusted anchor the old epoch must not be advertised as safely recovered.

## Review/implementation boundary

This is a completed semantic design choice for the first profile, subject to
independent review; it is not an implemented secure channel. Next steps are a
concrete TLS adapter/exporter verification in isolation, typed codec and full
negative vectors for this design (NOT extension/import of R0), cursor/snapshot
budget tests, real owner challenge/consume/receipt integration and client exporter.
Library selection, certificate-validation code and byte-level compatibility still
require implementation review. The earlier full canonical release conditions and
the engineering release criteria (b2-release-criteria.md) remain mandatory. C1/C2, physical Apple properties
and independent rollback anchor are not resolved by this document.

Current synthetic v1 is not this future canonical protocol: its bearer importer,
bridge JSON parsing and device/session-based receipt lookup remain test-only. The
new full binding namespace, target-independent delivery lookup and signed attempts
require actual codec/owner/client implementation and negative tests before release.
