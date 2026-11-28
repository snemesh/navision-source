# Candidate trust layer: declaration, pairing, key roles — P1, first slice

2026-11-17, s544. Code: `crates/nova-phone/src/trust` (feature `candidate`), vectors
`crates/nova-phone/tests/trust/vectors.json`, check `scripts/check-phone-d1` (Rust tests and an independent
OpenSSL pass over every vector). **Candidate**: the magic is `NAVISION-CONNECT-TRUST-CANDIDATE`, profile 1;
«canonical» only at the release signal (P9). No keys, service, listener or storage are added.

## Signed domains

Preimage: `MAGIC ‖ profile u16 ‖ role u8 ‖ algorithm u8 ‖ key id ‖ purpose u8 ‖ fields`; signature raw 64
bytes (Ed25519, or P-256 r‖s low-S). `key id = SHA-256("NAVISION-CONNECT-KEY-ID\0" ‖ role ‖ algorithm ‖
public)`: one public key has a different id in every role.

| Purpose (tag) | Role (tag) | Fields |
|---|---|---|
| Declaration (1) | Root (1), Ed25519 | computer, generation, application profile, TLS SPKI digest, response key |
| PairIntent (2) | Link (3), P-256 | offer digest, declaration digest, name, **link key, request key, decision key (optional)** — one slot per kind — device nonce |
| Receipt (3) | Root (1) | computer, device, key epoch, declaration, transcript, key ids of link / request / decision, grants `{revision, projects, say, decide}`, issued |
| PairConfirm (4) | Link (3) | receipt digest |
| RequestKey (5) | Device (4), P-256 | receipt digest |
| DecisionKey (6) | Decision (5), P-256 | receipt digest |

`Owner` (2) is the response key a declaration endorses; it signs application answers only.
The kind of a device key is its slot in `PairIntent` and its key id in `Receipt` — the field 541 asked for.
The three keys are different keys; `decide` cannot be granted without a decision key; a registration serves
nothing before `PairConfirm` + `RequestKey`, and decides nothing before `DecisionKey`
(`trust::Possession`, which owns one registration's keys and receipt: confirmations of two never add up). A re-binding of a known device never drops the decision key and never moves a key
into another role (`trust::check_rebind`).

## Pairing

`Offer` (QR, unsigned: root key, declaration digest, one-use id, expiry) → `Commit` (hash of the signed
intent) → `Nonce` (authority) → reveal `PairIntent` → both sides show `code(transcript)`, six digits →
the person at the computer compares and grants in the protected window → `Receipt` → confirmations.
The phone's confirmations are key confirmation, never a grant.

Why a relay cannot make two different pairings show one code (corrected after review 570, high 1 — the first
version derived the code from public values and a relay could search for a nonce): `transcript` hashes the
offer, the commitment, the authority's nonce **and the revealed intent under a domain of its own**, and the
intent carries the device's secret 32-byte nonce. Whoever hands the device a nonce does so before the reveal
and cannot know the device's code; whoever commits to the authority does so before its nonce and cannot
steer that code. What is left is one blind guess per offer, 10⁻⁶. Rules that carry this, for both sides:
the device's nonce is fresh and unpredictable; the device takes **one** nonce per commitment and reveals
only after it; the authority gives one nonce per commitment and takes one commitment per offer (P4:
reservation, immutable pending transcript, atomic consumption, refusal after a restart in doubt).

«One guess per offer» also needs a rule for the device (review 570, second pass, medium): the rules above bound
nonces per commitment, not the device's commitments per offer. A relay holding one fixed code at the authority
could otherwise feed the phone a nonce, see its code, and make it try again with the same offer: `q` tries give
`q / 10⁶`. So the device binds **one signed intent, signature bytes included, to an offer**: a resend carries the
same bytes, never a new signature; the first nonce it took is kept irreversibly; an error, or a recovery that
cannot tell what was sent, needs a new offer, never a new try with the old one. Enforced by the automata of both
sides and their negative tests: [b2-pairing-automata.md](b2-pairing-automata.md) (`trust::Draft`/`Attempt`, `nova-phone-authd`).

A device accepts working keys only from a declaration of the pinned root with a generation not lower than
the newest it has seen; the same generation with another digest is refused as a fork
(`trust::accept_declaration`).

## Not in this slice

The application documents, the decision domains, the client adapter and the exporter are the second
slice: [b2-app-candidate.md](b2-app-candidate.md).
