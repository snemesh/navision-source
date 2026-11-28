# B2 media M1: typed D1 media domain and isolated owner — NOT production, NOT canonical

2026-11-17, s544. Input: 552's request `iOS-компаньона NovaOS/docs/media/CONTRACT.md` (read-only).
Production **HOLD**; C1/C2 open; all keys are public fixture vectors. Test plan and baseline:
[b2-media-test-plan.md](b2-media-test-plan.md).

## Prior art

Only the semantics of [tus 1.0](https://tus.io/protocols/resumable-upload/1-0-x) are taken, as 552 asked:
the server's offset is authoritative (HEAD → our `Prepare`), an append applies only at exactly that offset
(409 Conflict → our `OffsetMismatch{durable}`), the checksum is verified before the upload is usable
(Checksum extension → our `Finish`), termination (→ `Cancel`) and expiration (→ `Expired`). Not its HTTP
wire, URLs or auth: every step here is one signed D1 intent on one fresh pinned TLS connection, so the
existing proof, grant, revoke and project/incarnation guard covers each chunk. Content addressing by
SHA-256 + size follows the existing journal/ledger digests.

## Contract mapping (552's points)

| # | Request | Typed operation (Intent tag 16, ResultBody tag 16) |
|---|---|---|
| — | Scope computer + registration + epoch + project + session | `Context.binding` (computer, device, epoch) + `Target {project, session, incarnation}`; store scope = digest of both |
| 1 | Idempotent prepare/lookup by manifest identity → durable offset | `Prepare {target, manifest{name,kind,size,sha256}}` → `Upload {upload, manifest, offset, state}`; `upload = upload_id(binding, target, manifest)` computed by both sides |
| 2 | Append with expected offset → durable ack; conflict does not change blob | `Append {target, upload, offset, chunk ≤ 256 KiB}`: data `fsync`, then snapshot `fsync` + folder `fsync`, then the answer. Wrong offset → `Refused(OffsetMismatch{durable})`, bytes untouched |
| 3 | Finish → verified size/SHA-256, scoped capability, no path | `Finish` → `Complete {blob}`: 32 random bytes, valid only for this scope; mismatch → `HashMismatch`, offset reset to 0 |
| 4 | Cancel, expired/revoked/resumable/not-found; no silent new upload | `Cancel` → tombstone `Cancelled`; open uploads expire after `LIFETIME` and answer `Expired` (Prepare too); revoke/grant/membership refuse at proof; unknown/foreign → `NotFound`. A new upload of the same manifest needs an explicit Cancel first (rollback: see limits) |
| 5 | Atomic send comment + blob refs, full-binding/payload dedup, receipt query | `SayWith {target, message, text, blobs}` → signed `Receipt` (`Accepted` only with the exact delivery identity durable in the journal), `Status {target, message}` → `Accepted` / `Absent` / `Unknown`. Same 16-byte id namespace as text Say; the digest covers comment and the ordered blob list |
| 6 | Download via scoped capability, immutable size/hash/range, revoke cutoff | `Files {target}` → capabilities with manifests; `Download {target, blob, offset, length ≤ 256 KiB}` → `Chunk {blob, size, sha256, offset, bytes}`; each range is its own proof, so revoke cuts the next one; writes pass the permit gate |
| 7 | Negotiated chunk/storage policy | `Limits {target}` → `max_chunk` (256 KiB: half the signed body budget), `max_blob` = Hub `files::FILE_MAX` (50 MiB), `max_message` = Hub `files::MESSAGE_MAX` (200 MiB, also staged bytes per scope), `lifetime` (24 h fixture clock) |

## Owner (thin adapter, no own policy)

`nova-agentd/src/phone/d1_fixture/{media,media_store}.rs`, test executable only.
- Every media intent goes through the same `Gateway::serve_any`: Intent → Challenge → Proof, proof
  consumed in the Hub actor turn that rechecks grant, revoke, project membership and incarnation,
  then the store step.
- `SayWith` reuses the Hub's own file path exactly as the user's window does (`server::say_with`):
  `files::store` copies the staged blobs into `<state>/<id>/files/`, then `Hub::say_with` with those
  `Stored` files and the owner-generated delivery identity (`Hub::phone_files`, a test-only twin of
  `Hub::phone` that keeps its scope check). Copies are removed when the message is known, uncertain or refused.
  After `Accepted` the capability points at the Hub's copy and the staged bytes are deleted.
- The phone never sends a path: a name is one validated component (no `/`, `\`, NUL/control, leading
  dot, ≤ 255 bytes); files are opened `O_NOFOLLOW`.
- Recovery: bytes past the snapshot offset (written, never acknowledged) are cut on reopen.

## Client helper (for A6 later)

`nova-phone::d1_fixture::client::media::Media` over the existing ports (`Signer`, `Fresh`, `Connection`):
`ask`, `upload` (Prepare → Append from the owner's offset, moving only forward on `OffsetMismatch`,
→ Finish), `say` (Receipt or a refusal before reservation), `download` (ranges checked against the
immutable size/hash, whole SHA-256 at the end). Transport failures return to the caller; calling
`upload` again resumes from the durable offset and never resends confirmed bytes.

## Compatibility for 541

The text fixture is unchanged: existing tags/bytes, `vectors.json` sha256 `019d3b89…` and its tests;
tag 7 stays the H4 negative. `fixture.json` gains `"Media"` in `operations` and a new `media` object
with the limits; no key changed. Media vectors are separate: `tests/d1_artifact/media_vectors.json`.

## Evidence

- nova-agentd: 786 passed, 9 ignored (5 new media tests over actual TLS + Hub + disk; M1–M15, M17).
- nova-phone (d1-fixture): 42 passed (3 new media vector/codec tests; M9, M16).
- `scripts/check-phone-d1 --backend`: 160 OpenSSL checks at M1 (115 text + 45 media: 17 positive, 11 negative),
  crash/recovery helpers as before. `--serve`: a separate client process does upload + SayWith +
  verified download over loopback TCP. Retained runs were recorded one commit later, at fixture revision 2
  (`b7010b6a4`, 175 checks with the 15 Targets ones): the run’s logs (not kept in the public tree) (backend) and
  the run’s logs (not kept in the public tree) (serve probe with media).
- Strict clippy for nova-agentd and nova-phone `--all-targets`, `check-hygiene` clean.

## Limits and what stays open

- Rollback: like the delivery ledger, the media snapshot has no independent anchor; an old snapshot
  makes `Prepare` answer a lower offset or `Absent`. The client must treat an offset lower than one it
  saw confirmed as a rollback and stop (not re-upload silently); exactly-once is never inferred from
  `Absent` (552's point 5). Detection in the helper is not implemented yet.
- One store lock serialises media steps per owner (fixture simplicity); production needs per-upload
  locks, quota per registration, and garbage collection of expired staging.
- `Follow` policy for SayWith is the Hub default (queue); a canonical field is not invented (552's note).
- Agent → phone files: the session's attachments and shots are offered from the journal (`serve/session_files.rs`);
  which message each file belongs to, and previews, are placement v1: [b2-media-placement.md](b2-media-placement.md).
- A file the agent only named in its words (`` `docs/SPEC-OLD.md` ``, `[x](/home/…)`) opens through file links v1, with its
  own policy: [b2-media-links.md](b2-media-links.md).
- No production listener, no canonical freeze, no physical device; C1/C2 unchanged.
