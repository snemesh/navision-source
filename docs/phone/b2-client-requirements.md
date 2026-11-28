# Canonical requirements for the client (541) and review of its device-key policy — HOLD

2026-11-17, s544. Reviewed read-only: `iOS-компаньона NovaOS` `898534c`
(`Sources/PultAdapters/SecureEnclaveDeviceKeys.swift`, `docs/evidence/device-keys/README.md`).
Companion of [b2-production-plan.md](b2-production-plan.md). This is the handoff 541 works from until
the canonical export exists; it assigns no bytes. One writer per repository: s544 does not edit the
client, 541 does not edit NovaOS.

## 1. Key policy — decision of the canonical owner

| Key | Role in the contract | Apple policy | Verdict |
|---|---|---|---|
| Request-auth | `Device`: Intent and Proof only | Secure Enclave P-256, `WhenUnlockedThisDeviceOnly`, `.privateKeyUsage` | **Accepted** as proposed. A locked phone cannot prove anything: a Watch that drops while locked stays down until unlock. The client shows that state; it never retries in a loop and never falls back to `AfterFirstUnlock` or a software key |
| Link (pairing) | `Link`: PairIntent and PairConfirm only | Secure Enclave P-256, `WhenPasscodeSetThisDeviceOnly` (the client's stricter choice, accepted 2026-11-17), `.privateKeyUsage` + `.userPresence` | **Required addition** (a third `DeviceKeyUse`). `.userPresence`, not biometry-only: pairing must work on a phone without enrolled biometry; the grant is given by the person at the computer, the phone only confirms its keys |
| Human proof | `Decision`: reserved | Secure Enclave P-256, `.privateKeyUsage` + `.biometryCurrentSet`, a prompt at **every** signature | **Accepted as the policy for H4, not active.** No passcode fallback; a changed Face ID enrollment invalidates the key and needs the protected flow at the computer again |

What the owner can and cannot enforce — stated so nobody relies on the wrong thing:
- The owner **cannot verify that Face ID happened**. A Secure Enclave key carries no attestation of its
  access control. Biometry per signature is a property of the device, checked on the device.
- The owner **does enforce role separation independently of the client**: every signed frame names its
  purpose; a purpose is verified only against the registered key of its role; a request-auth
  signature is never a decision, a link signature is never an intent. This is in the codec and in the
  owner's verification, with negative vectors (wrong role, wrong purpose, wrong key id).
- Human answers (H4) are **outside the first canonical profile as a HOLD, not forever**: the design of the
  profile that brings them is [b2-decisions.md](b2-decisions.md). In profile 1 the owner's allowlist has
  no such operation. Its contract must
  carry, and the owner must check in one actor turn before the existing Answer/Reply consumer:
  the `Decision` key role, a one-use owner challenge, the owner-issued immutable snapshot of the
  exact card (session incarnation, kind, id, revision, digest of prompt/tool/arguments/options), the
  exact answer digest, and an explicit allowlist of answerable kinds. Voice or text «да» through Say
  is never converted into such a proof. Until that contract is reviewed the client keeps answers,
  permissions, archive and autopilot closed outside demo.
- The decision key's public half is registered at pairing as a reserved slot of the transcript, so
  enabling H4 later does not need a second ceremony; in profile 1 no purpose accepts it.

## 2. Findings on `898534c` (for 541; none blocks its Mac tests)

| # | Severity | Finding | Required change |
|---|---|---|---|
| K1 | High | `sign(_:handle:binding:)` does not know the purpose: a key created for `.intents` signs any bytes, including a future human-proof preimage, and the reverse | `sign` takes the purpose the Rust core states for the preimage and refuses when `record.use` differs; the three uses map 1:1 to the roles above |
| K2 | High | No link key: one `.intents` key would have to sign pairing documents | Add the pairing use with its own key and policy (table above) |
| K3 | Medium | `SigningPreimage` is a public value any Swift code can build | Only the UniFFI core may produce it (opaque type returned by the core, no public initializer from `Data` in release assemblies) |
| K4 | Medium | Human proof must prompt each time | Never pass a reused `LAContext`; keep `touchIDAuthenticationAllowableReuseDuration` at 0; assert it in the device test |
| K5 | Low | Low-S: correct against the Rust verifier (`s ≤ ⌊n/2⌋` kept, else `n − s`; raw r‖s 64 bytes; SHA-256 by CryptoKit; public key X9.63 65 bytes) | None. The canonical still normalises in the Rust core too; Swift's pass stays as defence in depth, vectors must show both agree |
| K6 | Low | `delete` removes only the record | Fine (the enclave blob is unusable without it); say so in the revoke UI: server-side revoke is the authority |

## 3. Vectors the backend needs from the device (P2)

When the iPhone is unlocked: the 32-vector export 541 prepared is enough for the interop property now
(real Secure Enclave signatures verify under `ring` and OpenSSL and are low-S). Format per vector:
public key X9.63 hex, message hex, raw r‖s hex, plus the access-control flags used. After P1 the same
export runs over the published canonical preimages (one per purpose of `Device` and `Link`). No private
key or enclave blob leaves the phone. s544 adds them to `scripts/check-phone-d1` as retained vectors.

## 4. Canonical requirements, concrete

1. Swift never assembles, parses or normalises a signed document; it moves opaque values between the
   UniFFI core, the key adapter and the transport.
2. Trust anchor: root public key from the pairing QR; owner working keys (TLS SPKI, response key) only
   from a root-signed `TransportDeclaration` whose epoch is not lower than the highest seen.
3. One intent per fresh TLS 1.3 connection, no resumption, no 0-RTT; the client derives the exporter
   itself and refuses a challenge that names another.
4. Outbox bound to `{computer, device, key epoch}`; mismatch quarantines before any signature.
5. Denial is a closed connection: present it as «the computer ended the connection», not as a verified
   «access denied».
6. `Targets` is the only source of session incarnations.
7. Release and device assemblies contain no fixture key, endpoint or signer (541's T9 guard stays).

## 5. Ownership after the release signal

Nobody drops the integration at P9. Step **P10, end-to-end**: s544 owns the isolated backend stand, the
evidence and any backend defect; 541 owns importing the export, the Path adapter, wiring the three
keys, and the simulator and device runs. P10 closes only with one recorded run of pairing → Overview →
Say → Watch → revoke on that stand from the real client, and the negatives of both sides.

## 6. Answer to the handoffs `KEY-POLICY-541.md` and `SCOPE-DECISIONS-541.md` (client `0e45163`)

| Asked by 541 | Disposition |
|---|---|
| Separate role / key id for a person's decisions | Done in the candidate: `Role::Decision`, role inside the key id and every preimage; a request-key signature is refused in a decision purpose (vectors) |
| Kind of key registered at pairing, never lowered at re-binding | `PairIntent` has one slot per kind, `Receipt` names the key ids per role; `trust::check_rebind` refuses dropping the decision key or moving a key between roles |
| key id → (computer, device, key epoch) checked by the owner | Requirement of P3/P4: resolved from the root's registry at every verification, never from the frame |
| Decision key refused outside the decision domain | `verify` accepts a key only in the role of the purpose; in profile 1 the only purpose of the decision key is `DecisionKey` (possession at pairing) |
| «Person» rests on the client build | Agreed and written in b2-decisions.md §3: no attestation; the owner claims role separation and exact binding only |
| Request key `WhenPasscodeSetThisDeviceOnly` does not sign on a locked phone | Accepted (replaces `WhenUnlockedThisDeviceOnly` in §1). Consequences fixed for the owner: a Watch needs the key once, at its start, and runs on while the connection lives; reconnecting needs an unlocked phone. A multi-step media transfer signs every step: it pauses on lock and resumes by its ids; the owner's budgets must not treat that pause as a failure of the transfer |
| H4 named a HOLD of profile 1, a Decisions profile planned | Done: plan D-F, §4.5, closure table; design b2-decisions.md. Archive: in that profile (table §1 there). Autopilot: not planned |
| Pairing types with the key-kind field, immutable SHA + exporter, isolated fixture | Types: `crates/nova-phone/src/trust` (candidate, may still change in review). SHA + exporter and the verified-peer fixture come with the application slice and P5; nothing is importable before that signal |
| Secure Enclave vectors | Still owed by 541 when the phone is unlocked; they will be taken over the candidate preimages of the three device roles (`pair-intent`, `request-key`, `decision-key` in `tests/trust/vectors.json` are the reference messages) |

## 7. Client revision `824d7b4` (key adapter) and the vectors still owed — 2026-11-17

Read: `Sources/PultAdapters/SecureEnclaveDeviceKeys.swift` SHA-256 `af2c8622…2c32b`, evidence
`docs/evidence/device-keys/README.md` (`6353b3c`), as reported by 541. Dispositions:

- K1–K4 are taken as closed on the client's evidence (simulator/host; no hardware yet). Mapping accepted:
  `intents` = `Device`, `link` = `Link`, `humanProof` = `Decision`; all three `WhenPasscodeSetThisDeviceOnly`.
- The core now states the role of every preimage (`Payload::role()`, `trust::Body::role()`): the UniFFI
  callback passes it to the adapter, which refuses a key of another kind — no table of purposes in Swift.
- Hardware vectors: the proposed format `sets[{use, access_control, accessible, public_x963, vectors[{message,
  signature}]}]` is accepted as is. Messages after the release signal: the retained positive frames without
  their last 64 bytes — `tests/trust/vectors.json` `pair-intent`, `pair-confirm` (Link), `request-key` (Device),
  `decision-key` (Decision) and `tests/d1_artifact/decision_vectors.json` cases 1 (Device) and 4 (Decision).
  The keys differ from the test keys, so the check is: the signature verifies under the exported public key
  with `ring` and OpenSSL and is low-S; the key id inside the message is not compared.
- After review 570 the core's ports changed, for the UniFFI bridge: the signer has two calls — `sign(document)`
  for the request key and `decide(document, card, answer)` for the decision key, where the prompt shows that card
  and that answer; cards reach `decide` only as `Offered` items of a verified answer; `Device` is built only by
  `Device::pinned` from the root of the QR and a signed declaration. Pairing: the phone uses a fresh random
  32-byte nonce in every `PairIntent`, takes exactly one `Nonce` per commitment and reveals only after it.
- Import starts only after the release signal: revision in main + `signal_sha256` of `scripts/phone-export` +
  the isolated verified-peer stand (P5). The candidate may still change in review before that.
