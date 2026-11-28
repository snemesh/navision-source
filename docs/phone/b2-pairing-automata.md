# Pairing automata of both sides (P4, first slice) — candidate, runs nowhere

2026-11-17, s544. Closes in code the residual medium of review 570 (second pass): «one guess per offer» is a
property of the message sequence, so both sides are automata with negative tests, not only checking functions.
Text alone (commit `011cf2425`) was never the fix. Revised after the independent review 572 (§ Review 572 below).

| Side | Code | Tests |
|---|---|---|
| Device | `crates/nova-phone/src/trust/device.rs` (exported to the client's Rust core by `scripts/phone-export`) | `crates/nova-phone/tests/trust/device.rs` |
| Authority | `crates/nova-phone-authd/src/{pairing,pending,ports}.rs` — a library; no service, key store, D-Bus door or polkit question yet | `src/pairing_tests.rs` (both automata against each other), `src/recovery_tests.rs` (ports going wrong); doubles in `src/testing.rs` |

Nothing here is installed, started or linked into a released build. Production HOLD stays; C1/C2 close only
with P5–P7 evidence.

## Device automaton

```text
offer (QR) ──Draft::new──▶ Draft ──sign(signature)──▶ Attempt ──nonce(N)──▶ code + reveal ──receipt(R)──▶ Paired
              │ marks the offer used                   │ commit(): same bytes      │ first N stays        │ first R stays
              ▼ durably, BEFORE signing                ▼ every call                ▼ other N refused      ▼ confirmations to sign
```

| Rule | Where it is enforced | Negative test |
|---|---|---|
| One intent and one signature per offer | `Draft::new` calls `Burnt::burn(offer id)` before returning; `Draft::sign` takes the draft by value | `an_offer_gives_one_intent_and_one_signature` |
| A resend is the same bytes | `Attempt::commit`, the reveal of `Attempt::nonce` and `Paired` only read stored bytes | `a_resend_carries_the_same_bytes` |
| The first nonce is immutable | `Attempt::nonce`: the same nonce repeats the answer; another is refused | `the_first_nonce_stays_and_any_other_ends_the_attempt` |
| Every error is terminal | `Attempt::step`: after any error every call gives `PairError::Ended` | same test, `a_receipt_is_taken_once_after_the_nonce_and_only_about_this_run` |
| New offer after doubt | `Attempt` has no stored form; a failed signature, a failed durable mark or a restart leaves the offer used | `a_failed_signature_or_a_restart_costs_the_offer`, `nothing_is_signed_when_the_mark_cannot_be_stored_or_the_offer_is_bad` |
| The reveal exists only after the nonce | no accessor gives the signed intent before `nonce` succeeded; `Debug` of `Draft`/`Attempt` prints only 4 bytes of the offer id and the stage | `nothing_secret_is_printable` |
| The reviewer's sequence | 50 rounds of new nonce / new attempt on one offer give one code | `a_relay_gets_one_comparison_per_offer` |

The mark is keyed by the offer's one-use id, so the same id under another expiry or declaration is the same
offer, and it is **never dropped**: the offer is unsigned, so its `expires` cannot say when the authority forgot
it (review 572, high 1). `Burnt::burn` takes the id only. Cost: 32 bytes per pairing ever made.

## Authority automaton

```text
offer(wanted) ─▶ Offered ─commit(C)─▶ Committed ─reveal(bytes)─▶ Asked(Pending) ─decide(digest, yes)─▶ Registered ─confirm×2..3─▶ serving
                    one C per offer;     only the committed          one immutable object;                 inactive until link+request
                    same C → same N      bytes open it               every non-signing answer to it        confirm; dead past its durable `until`
                                                                     spends the offer; CAS on the registry
```

- Offers live in memory only: after a restart every offer is unknown; a registration a dead process left
  unactivated is dropped by `Registry::expire` at the next start
  (`a_restart_forgets_every_offer_and_the_registry_drops_what_was_never_activated`).
- `Pending` is built by the authority from values it verified (code, signed device name, key ids, grants as they
  **will** be signed, device id, registry state, expiry). Its digest is what the question names; `decide` signs
  only for «yes» + that digest + not expired + unchanged registry state and declaration (one `View`), and builds the receipt
  from that object alone (`only_a_yes_about_the_object_shown_signs_and_only_once`: 8 ways of «shown A — signed
  B», each spends the offer). What the root key port returns is verified to be that receipt
  (`the_key_port_cannot_sign_another_receipt_than_the_one_shown`). The signed receipt is released only after
  `Registry::register` stored it by compare-and-set against the state the object was built under: a change by
  another process between the question and the write leaves a signature that nobody receives
  (`a_change_while_the_root_key_signs_loses_the_compare_and_set_and_releases_nothing`,
  `a_change_by_another_process_between_the_question_and_the_answer_signs_nothing`).
- An answer when nothing was asked yet («nothing was asked») changes nothing; every answer **to a question** that
  does not sign spends the offer.
- Activation: the slot remembers what the registry **stored**, not what the keys proved; a failed `confirmed` is
  retried by the same confirmation, a never-stored one is abandoned at the end
  (`a_failed_activation_is_retried_by_the_same_confirmation_and_abandoned_at_the_end`); a finished one frees its
  slot at once (`a_finished_registration_frees_its_slot_at_once`).
- Time never goes back inside the automaton (`the_clock_going_back_revives_nothing`); randomness that fails or
  gives zeros starts and signs nothing (`broken_randomness_starts_nothing_and_signs_nothing`); grants are bounded
  before an offer exists: ≤ 128 projects of 1–96 bytes (`grants_are_bounded_before_an_offer_exists`).
- Budgets (`Limits`): 4 pairings under way (offers a device committed to, up to their end); 300 s per offer (scan,
  compare, answer — bounds a slot's hold, costs a new QR); 120 s for the device's confirmations (automatic
  signatures, one Face ID prompt for the decision key).
- A new offer takes the place of every earlier one no device committed to: the person sees one QR, and a QR that
  left the screen pairs nobody (#1887, `a_new_offer_takes_the_place_of_the_ones_no_device_answered`). An offer a
  device answered is never replaced — its one guess is spent whatever is pressed — and four of those refuse a new
  one, on the bus with the seconds until the first of them ends: `too many offers: free in N s`
  (`nova_phone_feed::bus::offers`, `pairings_under_way_are_few_are_never_replaced_and_end`).
- Whole relay sequence of the review: `a_relay_in_the_middle_gets_one_blind_guess`.

Ports (`ports.rs`; each trait's comment lists the adapter's duties the automaton relies on without checking):

| Port | Shape | Adapter duties |
|---|---|---|
| `RootKey` | `public`, `sign(Body)` | identity stable for the process; signs `Receipt`/`Declaration` only; logs and signs nothing else |
| `Registry` | `view(link) -> View {state, declaration, known}`, `register(reg, expected_state)` (CAS), `confirmed` (idempotent), `abandon`, `expire(now)` | one lock for every writer; durable before return; `state` grows on every change, never repeats; a late or unknown activation is refused; a registration past its `until` is never served |
| `Fresh` | `fresh() -> Result<Id>` | kernel CSPRNG, no repeats across restarts, `Err` instead of a weaker fallback |
| time | an argument | the automaton keeps it monotonic itself |

Their root-owned adapters, the polkit question about `Pending`, the phone-specific decoder of the polkit agent and
the registry feed of plan D-C are done (R1): [b2-authd-adapters.md](b2-authd-adapters.md).

## Contract for the client (541): ports, not bytes

The client does **not** reimplement this automaton and copies no wire layout into Swift. The Rust core holds
`Draft`/`Attempt`/`Paired`; Swift moves opaque byte values and implements three ports.

| Port (Swift side) | Signature (domain level) | Requirement |
|---|---|---|
| Used offers | `burn(offerId: 32 bytes) throws BurnError { used, store }` | Atomic test-and-set, durable before return (survives a kill right after return), no race between the app's processes. `used` if already marked, `store` if it cannot be stored. Marks are **never** dropped, expired or rolled back (changed after review 572: no `expires` argument) |
| Signer | `sign(role: link \| request \| decision, preimage: opaque) throws -> 64 bytes r‖s` | Role = key use (K1); the core normalises low-S. One call per `Draft`; a failure is final for that offer |
| Fresh | `fresh() -> 32 bytes` | CSPRNG; the secret nonce of the attempt |

Calls of the core, in order; every value is opaque bytes unless said otherwise:

| Step | Core call | UI state |
|---|---|---|
| 1 | `draft(offer: QR bytes, keys: 3 public keys (decision optional), name, nonce, now, usedOffers) -> Draft` | scanning → «подтвердите на телефоне» |
| 2 | `draft.preimage()` → Signer(link) → `draft.sign(signature) -> Attempt` (the draft is consumed) | signing |
| 3 | `attempt.commit()` → transport; may be re-sent as is | connecting |
| 4 | `attempt.nonce(nonce bytes, now) -> (code: 6 digits, reveal)`; send `reveal`; may be re-sent as is | **show the code** until the receipt |
| 5 | `attempt.receipt(receipt bytes) -> Paired` | «проверяем ключи» |
| 6 | for each `paired.confirmations` `(role, preimage)`: Signer(role) → `paired.confirmation(role, signature)` → transport | Face ID once for `decision` |
| any error, app restart, timeout | drop the attempt | **«отсканируйте новый код»** — never a retry button on the old QR |

The client persists from `Paired`: root key, declaration digest, the signed receipt. Persisting an `Attempt` is
impossible by design. A code is shown only from step 4's return value; the UI never computes or caches it
elsewhere. Demo/Preview pairing stays a separate fake behind the same domain port, labelled as demo.

### Answers to 541's questions (2026-11-17)

1. **Prompt text of a person-gated signature.** Pairing: a fixed, localised string of the application (link key:
   «Привязать этот iPhone к компьютеру»; decision key's confirmation: «Подтвердить ключ решений»). It is not signed
   data and the core does not supply it. Decide: from the verified card the core returns (`Offered`), as designed.
2. **Fresh.** The exported automaton takes the nonce as an argument and has no randomness of its own. The Swift
   port (`SecRandomCopyBytes`, 32 bytes) is the agreed source; the core never falls back to anything weaker.
3. **Key records and context.** After `Paired` the core gives three raw 32-byte values from the receipt:
   `receipt.computer` (key id of the root key), `receipt.device`, `receipt.epoch`. Temporary context = the offer's
   one-use id (`offer.offer`, raw 32 bytes), moved to `{computer, device, epoch}` after `Paired`, deleted on
   failure — accepted. One addition: when the phone already holds a live pairing with this root (same
   `computer`) and pairs again, it **reuses its three keys** instead of creating new ones: the authority then
   shows «replaces» and keeps the device id, and never lets the decision key be dropped. New keys = a new device
   beside the old registration, which stays until revoked at the computer.
4. **Manual entry.** No short form of the offer exists or is planned for profile 1: the QR is the only carrier
   (root key + declaration digest + one-use id). No manual entry on the scan screen. The six digits are compared
   by eye and are never typed anywhere.
5. **Errors.** Typed in the exported `device.rs`: `PairError { Offer, Expired, Used, Store, Input, Signature,
   Nonce, Receipt, Ended }` and `BurnError { Used, Store }`. «The person cancelled / phone locked / key
   unavailable» and «the computer closed the connection» are the adapter's and the transport's own classes,
   mapped in the client's wrapper. The terminal policy is in Rust (after review 572): any error of an `Attempt`
   ends it and every later call gives `Ended`; the UI shows «отсканируйте новый код». `Input`, `Expired` and
   `Offer` fail before the mark: nothing is spent, but the QR is the same — `Input` lets the person fix the name
   and draft again from that QR.
6. **Device name.** 1–64 **bytes** of UTF-8 (32 Cyrillic letters), no control characters, no NUL. The person
   confirms or types it; the computer shows it in the protected window exactly as signed.
7. **Timeouts.** The client keeps no timers of its own. The only end it knows is `offer.expires` (the core refuses
   a first nonce after it by the device's clock); the 300 s and 120 s are the authority's. That the client learns
   them as a closed connection is a requirement on the P5 transport, not a property of these automata. A countdown is not required; if shown, it is a hint from `offer.expires`, and the
   computer stays the judge.

Transport framing of these five messages (which connection, which envelope) is P5: candidate design in
[b2-pairing-transport.md](b2-pairing-transport.md).

## Review 572 (independent, Codex, read-only, on `e87f6ead9`) — dispositions

| # | Finding | Disposition |
|---|---|---|
| 1 | High: the device's mark could be dropped after an unsigned `expires`; the same id with a later end started a second attempt | Fixed: marks are permanent, `burn(offer)` has no `expires`; test with earlier, later and maximal ends |
| 2 | Medium: derived `Debug` printed the signed intent and its secret nonce before the nonce | Fixed: hand-written `Debug` (4 bytes of the offer id + stage); `nothing_secret_is_printable` |
| 3 | Medium: registry reads and the write were not one transaction | Fixed: one `View` per decision, `register` is a compare-and-set against the object's state, the receipt is released only after it; two-process and mid-signature tests |
| 4 | Medium: a durable registration outlived a restart or a write of unknown outcome | Fixed: `until` is stored with it, `expire` at start, `abandon` on a failed write, the registry refuses a late activation |
| 5 | Medium: local possession was taken for a stored activation | Fixed: the slot tracks what the registry stored; retry and abandonment tested |
| low | «every non-signing answer spends the offer» vs «nothing was asked» | Wording: «every answer to a question» |
| low | unbounded `Wanted`, unchecked casts | Fixed: ≤ 128 projects of 1–96 bytes before an offer exists; revision `checked_add` |
| ports | duties not written | Written per trait (`ports.rs`) and in the table above; `Fresh` is fallible; time is monotonic inside |
| 7 | Terminal policy only in the text for the client | In Rust: `PairError::Ended` |

Not changed: the offer stays unsigned (the QR on the computer's screen is the anchor, plan D-A); the person's
comparison of six digits is what a relay that shows the phone a forged QR has to beat, once per id.

## Still open (gates)

- P4: root-owned adapters, polkit question bound to `Pending::digest`, agent decoder, registry feed D-C, same-UID
  enrollment negatives. P5: transport of the pairing messages, relay confinement, verified-peer fixture.
- P2: Secure Enclave vectors over the candidate preimages (541, device in hand).
- A second look at the 572 fixes (P6 covers it); P7 live matrix with a person at the seat.
