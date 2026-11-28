# B2: provisioning and key lifecycle — reviewed design basis, NOT canonical

2026-11-17. Production **HOLD**; client Vendor **4b454aa79**. Fixes the
provisioning/key-lifecycle model, what isolated engineering can prove about
C1/C2, and the physical C2 scenario prepared for the user's agreement. Nothing is
implemented in production; no keys, services, PAM, seat or listener were touched.
Release criteria: [b2-release-criteria.md](b2-release-criteria.md). Consistent
with [b2-h1-owner-channel-design.md](b2-h1-owner-channel-design.md); where they
differed, the H1 design wins and this document was aligned (review 2026-11-17).

**Dependency:** C2 evidence is meaningful only once C1 also excludes the agents:
while same-UID agents can read the root key at rest or write the registration
store, they can sign registrations directly and no Prompt proves anything.

## Identities and keys

| Item | Holder / algorithm | Purpose domain | Rotation / end |
|---|---|---|---|
| Owner root = `computer_identity` | Owner authority only; Ed25519 | Challenge, Result, SayReceipt, Cursor, Stream, RegistrationReceipt, TransportDeclaration | New computer identity; all devices re-pair. Compromise: no phone-side revocation channel — recovery is the user deleting the pairing on the phone (stated limitation) |
| Transport SPKI | Owner TLS endpoint, separate key | TLS 1.3 server auth only, pinned via root-signed declaration {purpose, profile, epoch} | As in H1: rotation changes the registered key set and goes through the protected flow with a new epoch; client rejects any declaration epoch older than the highest seen |
| Device link (pairing) key | Secure Enclave P-256, non-exportable | PairIntent, PairConfirm only — never reads or Say | New link key = new pairing |
| Device request-auth key | Secure Enclave P-256, non-exportable, access control gated by device auth | Intent and Proof only | Rotation = full protected flow, new key_epoch |
| `key_epoch` | Owner, 256-bit random | Dedup/outbox namespace (D7) | Rotation registers the new epoch and revokes the old in ONE actor turn; device id kept; old-epoch uncertain Says stay uncertain, never re-executed under the new epoch |
| Grant revision | Owner, monotonic per registration | Current projects + allow_say | Reduction: actor-turn cutoff (proven). Broadening — any added project or turning allow_say on — needs the protected Prompt |
| Boot id | Fresh random per authority start | Invalidates challenges/cursors/snapshots | Deadlines on a monotonic owner clock |

Pairing needs **new typed purpose domains with vectors** before any code:
PairOffer (QR content), PairIntent, PairConfirm, RegistrationReceipt,
TransportDeclaration. They are distinct tags from the seven D1 purposes; pairing
values are never signed under the Intent purpose. Pre-registration context has
its own shape (no device id / epoch yet).

## Pairing ceremony

1. Owner protected Prompt shows a QR: PairOffer {one-use 256-bit pair id, root
   fingerprint, transport declaration epoch, profile, expiry}. One pending
   candidate per pair id; a second candidate aborts both with a warning;
   Prompts are rate-limited.
2. Phone creates the link and request-auth keys, opens a fresh TLS 1.3 connection,
   and sends a **commitment** H(device nonce ‖ link pub ‖ request-auth pub) with the
   pair id (commit-then-reveal, as Bluetooth SSP numeric comparison / ZRTP).
3. Owner answers with its nonce; phone then reveals nonce and keys in a PairIntent
   signed by the link key. Owner checks the commitment.
4. Both compute the comparison code = 6 decimal digits (≈20 bits) truncated from
   SHA256 over the **full typed transcript**: pair id, profile/version, root, transport
   SPKI + declaration epoch, both nonces, both device keys, the owner-issued device
   id and key_epoch, exact grants (projects, allow_say), both exporters. Because each
   side fixes its values before seeing the other's nonce, a man in the middle gets
   one ~2⁻²⁰ guess per attempt instead of grinding. The code is an aid for the
   human, not the only proof: the authority decision is bound to the same digest.
5. Human approves on the owner seat with physical input (authoritative). Owner
   stores the registration as **pending-until-confirmation**, signs a
   RegistrationReceipt over the transcript digest.
6. Phone verifies the receipt, and only then signs PairConfirm (link key, device
   auth gate) over the final transcript incl. device id and epoch. Owner activates
   the registration on PairConfirm. Phone confirmation is key confirmation, never a
   grant. Pending registrations are visible in the owner's device list and expire.
7. Lost receipt: retry over a fresh TLS connection, authenticated by the same link
   key over a fresh challenge, within the pending window; the owner returns the
   identical stored signed receipt, never a second registration.

## Lifecycle operations

| Operation | Effect | Isolated status |
|---|---|---|
| Use | One intent per fresh challenge/connection | **Done** for all six operations |
| Reduce grant | Revision+1, cutoff, captures purged | **Done** |
| Broaden grant | Protected Prompt + human | Prompt synthetic only (C2) |
| Revoke / device lost | Durable tombstone before cutoff ACK | **Done**; "forever" only absent rollback: a restored old snapshot can revive it (H5) |
| Rotate request-auth key | Full flow, new epoch, atomic old revoke | Design |
| Rotate transport SPKI | As H1: new epoch via protected flow | Declaration verifier done (TLS prototype) |
| Rotate root | Re-pair all | Design |
| Owner reinstall/restore | New boot; restored snapshot undetectable without an independent anchor (H5) | Limitation |

Agents on the owner host can reduce grants or revoke via the owner UI: fail-safe
denial of service, accepted and stated.

## C1/C2: what isolated engineering can and cannot prove

**C1.** Isolated and meaningful next: (1) the real phoned (network-facing process)
cannot reach the root key, registry or Full door — the original C1; (2) the
authority sets `PR_SET_DUMPABLE=0`, which blocks same-UID `/proc/pid/mem` and ptrace
independent of Yama. Not closable isolated: agents vs the key. While the key at rest
is a same-UID file (0600 is no boundary) and agents may edit user units or the
session environment (full access by policy), only a separate UID or a root service
(TPM sealing if present) closes it — a system change that needs the user's agreement.

**C2.** Isolated, already: native protected Prompt routing, AT-SPI/agent gesture
refusal, PID/app-ID spoof refusal, lifecycle (55 assertions, synthetic). Not
provable isolated: a human at the physical seat produced the approval.

### Physical C2 scenario — prepared for the user's agreement, NOT executed

This IS a system change: a promote of a non-default build with the
`phone-prompt-fixture` feature into `/usr/lib/novaos` and a session restart under a
one-shot Udev launch that passes the fixture FD (a nested stand cannot run the
fixture: Winit/Remote/Headless are refused, and it is not the physical seat).
Requires C1 agents-exclusion first, otherwise it proves nothing (see Dependency).

1. Preconditions: user agreement for the promote + restart; public fixture keys;
   no real device registration; PAM untouched.
2. While the Prompt is open the agent tries every injection path and each must be
   refused, Prompt staying pending: `ui_act` / AT-SPI, synthetic click/press_keys,
   virtual-keyboard and input-method protocols, Xwayland xdotool, uinput via
   nova-sudo, nova-ctl, SIGSTOP of the helper.
3. Spoof/clickjack: an agent look-alike window must not carry the protected
   indicator; a Prompt mapped under an in-flight click ignores input for a short
   period after map.
4. The person approves with the physical mouse/keyboard: exactly one completion
   bound to the transcript digest, consumed once; the routing log records the
   approving event's real evdev/libinput device and the Udev backend.
5. Repeat with Cancel and with lock during the Prompt.
6. Not tested here: the comparison code (the agent writes the chat, so comparing
   with it checks nothing) and Secure Enclave/Face ID (needs the iPhone).
Rollback: reinstall the previous release via `scripts/promote` and restart the
session — named explicitly; no other persistent change.
