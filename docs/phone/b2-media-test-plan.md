# B2 media (M1): test plan and baseline — isolated, NOT canonical

2026-11-17, s544. Input: 552's read-only request `iOS-компаньона NovaOS/docs/media/CONTRACT.md`
(points 1–7). Production **HOLD**, C1/C2 open; nothing here is a release.

## Baseline before the change (commit `01d671331`)

| Suite | Result |
|---|---|
| `cargo test -p nova-phone --features d1-fixture` | 39 passed (unit 2, b2_research 10, d1_artifact 7, d1_client 5, tls_owner 15) |
| `cargo test -p nova-agentd` | 781 passed, 9 ignored |
| `scripts/check-phone-d1 --serve` | probe passed (A4) |
| `crates/nova-phone/tests/d1_artifact/vectors.json` | sha256 `019d3b89c2badf70...` — must stay byte-identical |

## Compatibility invariants (541 keeps the published text fixture)

- Existing tags and bytes unchanged: media uses NEW tags (Intent 16, ResultBody 16);
  tag 7 stays the reserved H4/decision negative. `vectors.json` is untouched and its tests pass.
- Media lives in new files (`nova-phone/src/d1_fixture/media/`, owner
  `nova-agentd/src/phone/d1_fixture/media*.rs`); the A4 `fixture.json` keys stay; the
  operation list only grows.

## Cases (each must fail without the code that serves it)

| # | Contract point | Case |
|---|---|---|
| M1 | 7 | `Limits` answers chunk/blob/message limits taken from the owner (`files::FILE_MAX`, `MESSAGE_MAX`, frame budget) |
| M2 | 1 | `Prepare` twice with one manifest → same upload, same durable offset; differing manifest → different upload |
| M3 | 2 | `Append` at the durable offset → durable ack (offset advanced, fsynced before answer) |
| M4 | 2 | `Append` at a wrong offset → `OffsetMismatch{durable}`; blob bytes unchanged |
| M5 | 2/4 | Lost ACK: retry of an applied chunk → mismatch with the new offset; resume continues without resending confirmed bytes |
| M6 | 1/4 | Owner restart mid-upload → `Prepare` returns the durable offset; bytes past it are discarded |
| M7 | 3 | `Finish` with size/hash right → opaque capability (no path); wrong hash → `HashMismatch`, offset reset, no capability |
| M8 | 4 | `Cancel` → later `Append`/`Finish` `Cancelled`; `Expired` after the fixture clock passes the upload lifetime |
| M9 | — | Name with `/`, `..`, NUL, leading `.` or over budget refused by the typed codec; oversize manifest → `TooLarge` |
| M10 | scope | Foreign project/target refused at proof; capability of target A used for target B → `NotFound` |
| M11 | revoke | Revoke/grant change → every media op refused; download after revoke refused (cutoff) |
| M12 | 5 | `SayWith` comment+capabilities → Receipt `Accepted` only after the exact delivery identity is durable in the journal; files land in the session's `files/` folder through the existing Hub path |
| M13 | 5 | Same message id again → `Accepted`, one admission; changed blobs/comment → `Conflict` |
| M14 | 5 | `Status`: `Absent` before, `Accepted` after, `Unknown` after an uncertain boundary |
| M15 | 6 | `Download` bounded range: bytes, size and hash immutable; out-of-range refused; reassembled hash equals manifest |
| M16 | vectors | Retained positive/negative media vectors, OpenSSL-verified by `check-phone-d1` |
| M17 | client | nova-phone client helper `upload`/`download` against the actual owner over TLS, resuming after an injected lost ACK |
