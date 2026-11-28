# B2: ports and gates for parallel voice (551) and media (552) work

2026-11-17. Ownership: **s544** — security, pairing, canonical, backend phone/Hub
adapter, D1 typed domains and allowlist. **551** — voice, **552** — media: own
worktrees, new independent modules/ports and isolated tests; they do not edit s544
files or canonical. **541** — client UI and manifests integrator. Production
**HOLD** stays; no new Dispatcher policy. Contract needs go to s544 as requirements;
s544 adds the typed operation, vectors, allowlist entry and owner side.

## What exists now (usable without waiting)

| Port | Where | Status |
|---|---|---|
| D1 `Say {target, message, text}` | `nova-phone::d1_fixture` + owner `phone/d1_fixture` | Isolated, verified; attachments are structurally absent |
| D1 `Watch` → signed journal Entry stream; client `Timeline` | same | Isolated, verified |
| Client ports `Signer`, `Fresh`, `Connection`, `call`/`walk`/`Timeline` | `nova-phone/src/d1_fixture/client/` | Isolated, verified; NOT canonical |
| Hub voice machine: `Request::Talk {id,on,paused}`, `QuickSaid`, `Unheard`, `Message::Quick` | `nova-agent::wire`, `nova-agentd` hub | Existing, used by «Разговор»; not exposed to the phone |
| Hub attachments: `Request::Say { attachments: Vec<abs path> }`, copied into `<state>/<id>/files/` | `nova-agent::wire`, hub | Existing; phone door refuses non-empty attachments |

## Voice (551)

- **V1 now, no contract change:** on-device recognition → text through the existing
  `Say` (text v1 today, D1 Say in the fixture); spoken replies from `Watch` text.
  551 builds the client voice module behind its own ports (capture, recogniser,
  speaker) with isolated tests.
- **V2, needs s544:** the phone as a client of the EXISTING talk machine. Planned
  typed D1 intents mirroring the Hub requests exactly: `Talk {target, on, paused}`,
  `QuickSaid {target, turn, text}`, `Unheard {target, text, cut, rest}`, and a
  `Quick` stream event carrying `Message::Quick`. No new policy: the Hub's own
  rules decide. 551 codes against a `TalkPort` trait with these four calls; s544
  provides the owner side and vectors.
- Voice port decisions (lease = existing single talk holder, formats, window, played/cut
  → existing Unheard): [b2-voice-port.md](b2-voice-port.md).
- **V3 later:** server-side recognition (audio to `nova-voxd`) needs an audio
  stream design (budget, cancellation, privacy); not planned before V2.

## Media (552)

- **Now:** 552 builds an independent, bounded, content-addressed blob module:
  scoped by recipient `Target {project, session, incarnation}`, capability = the
  device's current grant for that project, identity = SHA-256 + size + media type,
  chunked with resume by (binding, recipient, sha256, offset), size limits, isolated
  tests (truncation, hash mismatch, resume after loss, wrong recipient, oversize).
- **Needs s544:** planned typed D1 intents `BlobPut {target, sha256, size, media_type,
  offset, chunk}` (idempotent per offset, durable before receipt) and
  `SayWith {target, message, text, blobs: [sha256]}` (explicit attachment to ONE
  recipient; owner materialises verified blobs into the session folder and uses the
  existing Hub `Say { attachments }`), and `BlobGet {target, blob, offset}` only for
  files referenced by that session's journal. Delivery dedup extends to include the
  blob digests. Sizes/timeouts are the caller's budgets, not product timeouts.

## Gates for parallel work

| Step | Who | Gate |
|---|---|---|
| Independent modules, ports, isolated tests | 551/552 | None — start now |
| Contract requirements | 551/552 → s544 | Written fields + error cases |
| Typed domains, vectors, allowlist, owner side | s544 | Independent review |
| Client integration (UI, manifests) | 541 | Immutable s544 fixture SHA |
| Device properties (mic, speaker, Face ID, network) | user + iPhone | Physical device |
| Production | — | Release criteria + HOLD lifted with evidence |

## Integration order

1. s544: D1 simulator owner fixture (A4/A5 in [b2-gate-map.md](b2-gate-map.md)) →
   immutable fixture to 541 — **done**, [b2-d1-serve.md](b2-d1-serve.md). Voice V1 works on it with no change.
2. s544: media intents from 552's requirements — **done as M1** (`Prepare/Append/Finish/Cancel/SayWith/Status/Files/Download/Limits`), [b2-media.md](b2-media.md).
3. s544: voice V2 intents and `Quick` stream event from 551's requirements.
4. s544: pairing typed domains and provisioning implementation (isolated).
5. Release per [b2-release-criteria.md](b2-release-criteria.md).
