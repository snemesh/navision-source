# Transport of the pairing messages (P5) — candidate design, not implemented

2026-11-17, s544. Fixes what [b2-pairing-automata.md](b2-pairing-automata.md) left open («Transport framing of these
five messages is P5»). **Design for review; no code yet**, and the served stand cannot carry pairing until the
root-owned adapters of `nova-phone-authd` (P4, next slice) exist. Written now so the client (541) can shape its
transport adapter; bytes of each message are already fixed by the exported trust layer.

## Route

```
phone ──TLS 1.3──▶ nova-phoned --relay (opaque, 127.0.0.1 / later P8 listener)
                      │ door: C id + socketpair end
                      ▼
               owner (nova-agentd): TLS termination, frame budget, kind of connection
                      │ local call (D-Bus, on demand)
                      ▼
               nova-phone-authd (root): Pairings::{commit, reveal, decide via polkit, receipt, confirm}
```

The owner never decides pairing: it carries the frames to the authority and back. The relay sees ciphertext only.
The person's «yes» is the polkit window at the computer (plan D-A), not anything on the connection.

## Framing

Same as application connections: every frame is a 4-byte big-endian length, then the body; the owner refuses the
header before reading the body (`owner/frame.rs`), a pre-authentication budget smaller than the authenticated one.
**One connection, one kind:** the first frame decides it — a signed application document begins with
`NAVISION-CONNECT-APP-1\0` and makes it an application connection; the bare `Commit` of P1 (64 bytes,
`offer ‖ commitment`, **no magic**: `trust::MAGIC` is only in the preimage of signed trust documents, never in an
unsigned body) makes it a pairing connection (`owner/run/exchange.rs`, `pairing`). Each kind is then decoded strictly by
its own grammar; a frame that is neither stays on the application path and is refused by `app::decode`. Nothing
switches later.

Until 18.11 the owner looked for `trust::MAGIC` at the start of the first frame, as an earlier wording of this section
said, so every contract-conforming pairing connection fell to `app::decode` and ended `Failed("profile/magic")` (the
first live attempt with TestFlight 0.1.0 (2), client 3259421, on 82e33da4f). The unit tests of `owner/pair.rs` call
`pair::serve` directly and never met that choice; `scripts/check-phone-pair-client` (`NOVA_PHONE_IOS_REPO`, `NOVA_PHONE_IOS_REV`) now runs the
phone's own client core of a given build through the real relay, TLS, the production owner and the real
`nova-phone-authd` (`--session --fake-allow` on a private bus) to a verified Overview.

## Order on one pairing connection

| # | Direction | Body (exported trust codec) | What the receiver checks |
|---|---|---|---|
| P1 | phone → | `Commit { offer, commitment }` (`attempt.commit()`) | authority: offer live, one commitment per offer |
| O1 | ← owner | root-signed `TransportDeclaration` bytes | phone: `accept_declaration(root from QR, …)`, its digest = the QR's declaration digest, **the TLS peer's SPKI SHA-256 = `declaration.transport`**; else close |
| O2 | ← owner | `Nonce { commitment, nonce }` | phone: `attempt.nonce(…)` → shows the 6-digit code |
| P2 | phone → | the reveal: the signed `PairIntent` | authority: opens the commitment, builds the pending transcript, asks the person through polkit |
| O3 | ← owner | root-signed `RegistrationReceipt` | phone: `attempt.receipt(…)` → `Paired` |
| P3… | phone → | one `PairConfirm` per `paired.confirmations` (link, request, decision if registered) | authority: `confirm` each (idempotent) |
| end | ← owner | TLS `close_notify` after the last confirmation was handed to the authority | phone: **nothing proved** — see «Terminal success» |

- **Denial is the end of the connection** (D-G), at any step: a refused commit, a «no» in the window, an expired
  offer (300 s) or person (120 s), a failed confirmation. The phone shows «отсканируйте новый код». No error frame
  tells a stranger why.
- **TLS before the declaration.** At pairing the phone has only the root key and the declaration digest (QR). It
  completes the handshake without a pin, then refuses to continue unless O1 verifies under the QR's root, matches the
  QR's digest and names the SPKI of the very peer it is talking to. Nothing secret is sent before that check: P1 is a
  hash; the reveal (P2) goes only after O1 and O2 passed.
- **Retries.** One pairing per connection. «May be re-sent as is» (b2-pairing-automata step 3–4) means a NEW
  connection with the same bytes; the authority answers a repeated commit or reveal of the same attempt with the
  same nonce or the same pending object, never a second one.
- **The relay's handshake deadline** (30 s before the owner says `A id`) would cut a person who takes longer than that
  at the window. The owner sends `A id` once the authority accepted P1 for a live offer: from then on only the
  authority's own ends (300 s offer, 120 s person) apply. A connection that never sends a valid P1 stays under the
  relay's deadline.
- **Budget.** Pairing connections count against the relay's unauthenticated slots until `A id` and against the
  authority's per-offer limits (one commitment, one nonce, one pending object per offer) after it.

## Semantics fixed before code (reconnect, identical bytes, first nonce, terminal success)

**Reconnect.** A pairing connection may break at any point. The phone retries only within the life of its
`Attempt` (in memory; an app restart ends it — b2-pairing-automata), on a NEW connection, sending **byte-identical**
frames it already sent: the same `Commit` (P1), the same reveal (P2), the same confirmations (P3). It never builds a
second intent, commitment or signature for the same offer. The authority's answers are byte-identical too:

| Authority stage of the offer | Repeated P1 (same `Commit`) | Repeated P2 (same reveal) | Different bytes |
|---|---|---|---|
| Committed | the same `Nonce` (`Pairings::commit`) | opens it as the first time | P1: «a second commitment» → end; P2: wrong reveal leaves the slot, end |
| Asked (the window is up) | the same `Nonce` | the same pending object; the window is not asked twice | «pairing mismatch» → end |
| Registered, not yet active | the same `Nonce` | **the same receipt** (`Pairings::receipt(offer)`; the owner answers P2 with O3) | end |
| Active (slot freed) or spent | end of the connection | end | end |

The «Registered → same receipt on a repeated reveal» row is a change to the owner's handling, not to the automaton:
`reveal` answers «already answered», the owner then asks `receipt(offer)` and sends it if the reveal bytes equal the
stored one. **First nonce:** the device keeps the first accepted `Nonce` for good (`Attempt::take_nonce`); a second,
different one on a reconnect is `PairError::Nonce` and ends the attempt — the authority never makes one, so it can
only come from an attacker. The first receipt stays the same way.

**Terminal success is authenticated, never a connection event.** Neither TLS `close_notify`, nor a TCP FIN without
it (truncation), nor a reset, nor silence proves that the registration is active: `close_notify` is authenticated but
says only «no more data», and a FIN or reset is unauthenticated. The phone's state after its last P3 is
**«paired, not yet confirmed»**. Success is proven only by the **first application exchange**: a fresh application
connection whose TLS peer is pinned by the declaration from O1, an `Overview` signed by the request key, a challenge
and a `Result` that verify under that declaration's response key (`app::client::call`). The owner admits only
registrations the authority holds as **active** (a requirement on the D-C registry feed of P4: it carries nothing registered but
unconfirmed), so a verified `Result` is the root authority's statement, carried by the owner, that the confirmations
were stored. Until then:
- a connection that ends after P3 for any reason, orderly or not, leaves the phone «not yet confirmed»;
- the phone may resend its confirmations (identical bytes) on a new pairing connection while its `Attempt` lives —
  `confirm` is idempotent;
- the app persists the `Paired` record marked unconfirmed; a refused or failing first `Overview` is shown as
  «привязка не подтверждена» with «отсканируйте новый код», never as paired. A registration not activated by its
  `until` is dead at the computer (`Registry::expire`), so a stale unconfirmed record cannot become live later.

## Review 587 — dispositions (all accepted; binding for the code of R2)

Review 587 (Codex, read-only, on `9b3eebe63`): no high; 4 medium, 3 low. Every item is fixed in the design here and is a
requirement for the implementation; where this section contradicts the text above, this section wins.

1. **Medium — connections after `A id` are unbounded.** The owner keeps its own pairing-connection budget: at most
   **4 pairing connections in total and 1 per offer**; a new connection for an offer that already has one closes the
   older one (newest wins, the authority state is not touched). Pairing connections never take the application share:
   the owner refuses a pairing connection beyond its budget before calling the authority. A repeated P1 never extends
   any deadline: deadlines are absolute and belong to the offer.
2. **Medium — no deadline after `A id`.** The owner holds an independent absolute deadline per pairing connection and
   on expiry shuts both directions of the socket down (a blocked write included), whatever the authority does:
   until registration — the offer's `expires` (≤ 300 s from the offer, the person's window included); after
   registration — the registration's `until`. The 120 s figure is the **confirmation window after registration**,
   not the person's; the text above («person (120 s)») is corrected by this item. Frames after `A id` keep the
   pre-authentication frame limit and a per-frame read bound of the same deadline.
3. **Medium — repeated reveal in Registered.** No fallback «reveal error → receipt(offer)». The authority gets one
   atomic operation `Pairings::again(offer, reveal)`: it keeps the digest of the accepted reveal in `Registered`, and
   only byte-identical reveal returns the **stored** receipt; anything else is a refusal. The owner keeps no cache.
4. **Medium — «Active (slot freed)» is two states.** `active` = link + request confirmed (admission works);
   `decision-confirmed` = also the decision key, when one was registered. The reconnect table gets the row
   «Active, decision key unconfirmed: repeated P3 of the decision key → `confirm`; everything else → end». A verified
   Overview proves admission of link + request only; readiness of decisions is the D-C state, not the Overview.
5. **Low — what counts as success.** Only a successful `ResultBody::Overview` from a complete `app::client::call`, bound
   to the exact binding, epoch and declaration, with a fresh context and proof. Any `ResultBody::Error` leaves the
   record unconfirmed.
6. **Low — late activation.** Until `until` the outcome is undetermined: a failed first Overview does not cancel the
   approval or confirmations already sent, and they may still activate the record. The phone therefore shows
   «привязка не подтверждена» and retries Overview until `until`; it asks to scan a new code only after `until` passed.
   No cancel operation is added: revoke at the computer is the way to end a record at once.
7. **Low — strict grammar.** The first frame of a pairing connection is only `Commit`; after it the order of the table
   is the only one accepted. Zero length, a length over the limit, a truncated body, an unknown magic, an unexpected
   kind or a frame after the end close the connection with no fallback. The phone applies the same numeric limits.
   TLS 0-RTT (early data) is off for pairing and application connections. P1 is not secret, but it identifies the
   attempt and costs resources — hence item 1.

Accepted as stated (no change): a copied O1 does not help a MITM, because its SPKI must equal the key of the TLS peer
that proved possession in this handshake; pairing is not bound to the exporter (it would break the identical-bytes
retry); a verified `Result` is the owner's statement under the D-C feed, not a root signature of activation — the D-D
boundary for a captured owner.

## For the client (541)

- The transport adapter moves opaque byte values between the core and the connection; it adds only the 4-byte
  length. It never parses a frame.
- It needs one more port value than the application connection: the TLS peer's SPKI SHA-256, read after the
  handshake, handed to the core together with O1 (the core compares; Swift does not).
- Local end-to-end of pairing becomes possible with the served stand once P4's adapters exist; until then the host
  tests against the exported `trust` API (open_intent, Possession), as 541 already runs, are the right level.

## Open (review before code)

- Exact D-Bus surface between the owner and `nova-phone-authd` (P4).
- Whether O1 should also be offered on application connections for declaration rotation (H1 design), or stays
  pairing-only.
