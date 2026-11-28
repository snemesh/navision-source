# D1 typed artifact A1 — NOT CANONICAL / NOT RELEASED

2026-11-16. Explicit `nova-phone/d1-fixture` only; default text v1 and Vendor
`4b454aa79` unchanged. R0 is not imported, extended or modified. This is a separate
reviewed codec/crypto/consumer artifact, not a production freeze or client export.
There are no key factories, trust bootstrap, transport, Dispatcher policy or
Apple dependencies in the artifact. Signing keys exist only in public test support.

## Typed schema and encoding

The implementation source is `src/d1_fixture/{types,wire,codec,crypto,validate}.rs`.
Encoding is positional binary: literal `NOVA-PHONE-D1-ARTIFACT-NOT-RELEASED\0`,
profile u16=1, algorithm u8, key ID32, Context, typed Payload, raw signature64.
Integers are fixed width big endian; strings u32 byte length + exact UTF-8 (no
normalization, NUL rejected); sequences u16 count; optional/boolean tags exactly
0/1. Unknown tags/profile, trailing bytes, invalid UTF-8, H4 and duplicate positional
fields fail closed. There are no maps/floats/JSON canonicalization. Signature
preimage covers all preceding bytes except signature itself. Re-encoding decoded
frames must give identical signed bytes.

Context order: Binding{computer32,device32,epoch32}, grant u64, attempt32,
channel32, boot32, client_nonce32, server_nonce32, challenge32, deadline u64.
Binding fields/grant are nonzero. Initial Intent has nonzero attempt/channel/client
nonce and zero server-owned fields; Challenge/Proof/Result/Receipt/Stream require
full nonzero context. Cursor is stationary binding/grant/boot with other fields zero.
These distinctions prevent one purpose from gaining another's freshness semantics.

| Payload/purpose tag | Role/algorithm | Body |
|---|---|---|
| 1 Intent | Device/P256 | Typed operation (six variants below) |
| 2 Challenge | Owner/Ed25519 | Exact signed Intent preimage digest32 |
| 3 Proof | Device/P256 | Exact signed Challenge preimage digest32 |
| 4 Result | Owner/Ed25519 | Active proof digest32 + typed result body |
| 5 Receipt | Owner/Ed25519 | Active proof digest32 + stable delivery value digest32 + Accepted/Uncertain/Conflict |
| 6 Cursor | Owner/Ed25519 | Read operation, scope, snapshot32, selection32, next u32, expiry u64 |
| 7 Stream | Owner/Ed25519 | Proof32, subscription32, sequence u64, previous32, cutoff u64, typed event |

Key ID is SHA256(domain `D1-FIXTURE-KEY-ID\0` + algorithm byte + public encoding).
Verification requires independently pinned key ID/algorithm/public/role and the
purpose's required role/algorithm. Owner is Ed25519 public32/signature64. Device is
P-256/SHA-256 SEC1 uncompressed65/raw r||s64 with r in1..n-1 and s in1..n/2.
High-S, DER/raw confusion, zero/out-of-range scalars and double hashing are denied.
Public test signers use RFC8032 root seed and P256 scalar1; these are not identities.
SHA256 is used for document/key/delivery digests; digest input is never an arbitrary
caller hash substituted for a typed preimage. Crypto verify alone grants no authority.

Operation tags: Overview1{Page}; Tasks2{project,Page}; Questions3{project,Page};
Entries4{Target,after,Page}; Watch5{Target,after,budget}; Say6{Target,message16,text}.
Target={project string,session u64,incarnation32}. Project is nonempty <=96 bytes,
no controls; text <=64 KiB; IDs/session/message are nonzero. Attachment/decision
fields are structurally absent. Selection profile is the one fixed typed operation;
unknown operation has no fallback. Page={limit u16 1..128, optional opaque cursor
bytes <=4096}. Cursor bytes are separately decoded/verified as Cursor, not trusted
because they were present in an Intent.

Result body tags: Overview1{typed Projects,PageInfo}; Tasks2{project,typed Tasks,
PageInfo}; Questions3{project,typed Questions,PageInfo}; Entries4{Target,typed Entries,
last_seq,PageInfo}; Error5{known error code}. Existing v1 value structs have strict
binary adapters; `Unknown` content/error is forbidden. Session status uses the
existing finite states. Tasks/entries are strictly ordered with no duplicate IDs;
projects sorted by ID. Questions keep nullable id and MUST have options/revision
absent: they cannot become decision authority. Captured question vector position
is its stable snapshot ordinal, not an invented durable revision.

PageInfo={snapshot32,optional next bytes,complete bool}; complete iff next absent.
Result verification REQUIRES Signed + pinned PublicKey, then matches active full
context/proof and exact operation/scope. It enforces requested page limit, Entries
exclusive after/last_seq, continuation snapshot and signed cursor scope/operation/
selection/progress. Cursor selection hashes the typed read with cursor absent;
limit/after remain signed selection fields. Cursor verification also checks binding,
grant, boot, snapshot, lifetime and position against bounded snapshot count.
No snapshot cache is implemented here: the future owner must retain bounded immutable
snapshots and supply authoritative clock/count. This artifact bounds snapshots to
128 items AND bodies to512 KiB. All collections <=128; strings <=64 KiB; whole frame
<=512 KiB+1024 (signature adds64); body limit is checked separately.

Stream event tags: Ack1{last_seq,optional boundary Entry}; Entry2{Entry}; Gap3;
Revoked4. StreamVerifier requires expected Watch intent/budget/full context/proof,
then validates signature, unique subscription, monotonic stream sequence, previous
preimage hash, fixed cutoff for data and nondecreasing terminal cutoff. Updates of
the same journal seq are allowed, but entries below requested after are denied.
Ack at seq0/previous0 must supply exact mutable boundary N for after=N>0. If that
boundary is unavailable, initial signed Gap/Revoked at seq0/previous0 is allowed
and immediately irreversible. Ordinary Entry cannot be the first frame. Terminal
input never resumes. Reconnect uses a fresh proof/TLS chain; it does not trust bare
after as continuity evidence. Actual stream delivery is a later integration gate.

## Delivery namespace

Primary key is SHA256(`D1-FIXTURE-DELIVERY-PRIMARY\0` + full Binding + message16).
It excludes project/session/recipient so the same ID cannot select another journal
to evade lookup. Compared value is SHA256(`D1-FIXTURE-DELIVERY-VALUE\0` + Binding +
complete typed Say). It includes target/incarnation/text/message and excludes fresh
attempt/channel/nonces/challenge/grant revision. A new proof cannot change recipient
without conflict, and cannot turn uncertain into another execution. An actual durable
global owner ledger and exact existing Delivery identity proof are REQUIRED; this
artifact alone is not that ledger and does not modify legacy v1 dedup.

## Evidence/review and limits

`tests/d1_artifact/vectors.json` retains 48 positive codec/crypto fixtures and19
negative fixtures: version/algorithm/purpose/H4, optional tags, zero page/key/binding,
UTF8/length/trailing, invalid signature, high-S, zero/order scalars, DER signature
and double hash. Cases include all content/state/error variants and cursor presence.
Only explicit `NOVA_D1_RECORD=yes` rewrites vectors. Normal tests assert exact corpus
length/case/algorithm/public metadata, roundtrip and stable preimage; every byte is
mutated, every prefix truncated. Correctly signed wrong context/operation/page/
cursor/stream cases are exercised separately. Positive codec fixtures describe
shape+signature, not a complete authenticated transaction by themselves.

`scripts/check-phone-d1` runs Rust checks and independent OpenSSL verification of
all positive signatures/mutations and malformed-but-signed negatives (115 checks).
OpenSSL confirms crypto vs semantic rejection; it does not implement this binary
schema or its low-S policy. Independent read-only artifact review found/fixed unsigned
answer helper, pagination/stream boundary gaps and incomplete corpus checks; final
verdict allows this NOT-CANONICAL artifact before actual integration. No claim of
formal exhaustive crypto proof, Apple compatibility or production authority is made.

HOLD/Vendor4b454aa79, C1/C2 and the [release criteria](b2-release-criteria.md) remain. Next stage is
actual local-TLS signed owner/device proof → current Hub authorization → durable
full-binding global delivery ledger, with both-side relay rewrite negatives.
