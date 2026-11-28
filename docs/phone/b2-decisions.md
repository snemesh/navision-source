# Profile «Decisions»: a person's answers and permissions from the phone — design, not released

2026-11-17, s544. Answers the handoffs of 541 `KEY-POLICY-541.md` and `SCOPE-DECISIONS-541.md`
(`iOS-компаньона NovaOS` `0e45163`). Basis: [b2-minimal-contract.md](b2-minimal-contract.md) §6
(exact decision binding), the trust review (not kept in the public tree) H4, the key roles of the candidate
trust layer (`crates/nova-phone/src/trust`).

**Scope statement.** A person's decisions from the phone are part of the product's goal. They are absent
from canonical profile 1 as a *fail-closed HOLD*, not as a property of the product: nothing in the
approved architecture forbids them — the trust review's H4 names the closure («owner-generated immutable
decision snapshot and atomic compare/consume before the existing Answer/Reply»), and this document is that
closure's design. Nothing here is enabled until its own review; until then the client shows questions read-only.

The Dispatcher's functions and policy do not change: which questions exist, who else may answer them,
what an answer does and what autopilot does stay as they are. The phone becomes one more place the
person's answer comes from, applied by the existing consumer (`Hub::answer`, `Hub::reply`,
`crates/nova-agentd/src/hub/reply.rs`), journaled as the person's answer with the phone's delivery identity.

## 1. What is decided

| Kind | Existing consumer | In the first Decisions profile |
|---|---|---|
| Approval of a tool call: allow once / deny | `Hub::answer` | Yes |
| Question with options or the person's own words | `Hub::reply` | Yes |
| The Dispatcher's ask to archive a task | `Hub::answer` (archive ask) | Yes: it is a question like the others |
| Archiving a task on the person's own initiative | the Hub's existing archive request | Not a decision: one click on the desktop, so a task action of the same profile under `say` and the request key ([b2-manage.md](b2-manage.md) §3); a 052103264 phone's `ActionProof` for it is still taken |
| «For this command / always» grants, autopilot on or off | — | No: a standing permission is not one decision; autopilot from the phone was not asked for |

Whose cards: those of the project's chats **and of its Dispatcher** — the sessions whose cards the computer's window
lets the person answer, the same roles as the person's list of decisions (`Hub::decisions`, B4). A chat's voice
companion is in neither; the system's Dispatcher belongs to no project and is never offered. Until 2026-11-20 the
cards were taken from chats alone: a project Dispatcher's turn stopped on its CLI's approval (`git push … && gh pr
create`) while the phone showed no question, and its asks to archive could never reach the phone.

## 2. Exchange (one decision = one fresh TLS connection, as every intent)

1. **Card.** `Decisions { project, page }` (read; request key) returns owner-signed cards. A card is the
   immutable snapshot of one pending item: target (project, session, incarnation), kind, the item's id,
   the owner's durable revision, and everything the person must see — prompt, tool/command/arguments,
   options in order, scope of the permission, effect. `card = digest(card bytes)`.
2. **Intent.** `Decide { card, answer, message }` signed by the **request** key. It opens the exchange and
   has no effect. `answer` is the exact enum (`Allow`, `Deny`), the ordered options, or the words.
3. **Challenge** (owner response key): one use, bound to this intent's digest, the TLS channel and a deadline.
4. **Proof.** `DecisionProof { challenge, card, answer digest }` signed by the **decision** key
   (`Role::Decision`). On the phone that signature is the Face ID prompt; its text comes from the
   owner-signed card, never from the client's own state.
5. **Apply.** In one actor turn the owner checks: the registration is active and its decision key
   confirmed, the grant has `decide` and covers the project, the proof is under the registered decision
   key in the decision purpose, the challenge is unused and in time, the card digest equals the *live*
   snapshot of that pending item (same incarnation, id, revision), the kind is in the allowlist. Then it
   consumes the challenge, records the intent in the delivery ledger and calls the existing consumer.
6. **Receipt** (owner): `Accepted`, `Conflict` (answered elsewhere, changed, gone, restarted with a reused
   id) or `Uncertain`. A lost connection leaves the client at «unknown»; asking again with the same
   `message` returns the recorded outcome and never applies twice.

## 3. What makes it a person's decision, and what does not

- **Enforced by the owner, independently of the client:** a decision is accepted only under the key
  registered in the `Decision` role; a request-key or link-key signature is never a decision (role is in
  the key id and in every preimage; negative vectors `request-signature-under-decision-key`,
  `role-of-another-purpose`); the key's role is fixed at pairing in the transcript the person at the
  computer approved, and a re-binding cannot drop the decision key or move a key into another role
  (`trust::check_rebind`); key id → (computer, device, key epoch) is resolved from the root's registry at
  every verification; exact card, exact answer, one use.
- **Enforced by the phone's hardware:** the decision key lives in the Secure Enclave with
  `biometryCurrentSet`; no code on the phone, including a modified app, signs with it without the
  biometric match. A changed Face ID enrollment kills the key: a new binding at the computer is needed.
- **Not provable to the owner — stated, not hidden:** that the key really has that access policy (no
  attestation), and that the screen showed the card that was signed. Both rest on the client build.
  Therefore: Swift passes the owner-signed card to the prompt as is; the client's release criteria carry
  the device test «one prompt per signature, no reuse».
- **Never a decision:** voice or text «да» through Say, UI state, a Face ID check not tied to this signature.

## 4. Codec consequences (slice of P1, no behaviour yet)

Key roles `Root, Owner, Link, Device, Decision` and the registration of the decision key with its own
possession proof are in the candidate trust layer already. The application codec gains, in the slice that
moves it out of the fixture: `Intent::Decisions`, `Intent::Decide`, `Payload::DecisionProof`,
`ResultBody::Decisions`, and `verify` choosing the role by purpose (`DecisionProof` → `Decision` only).
**Done** in the second slice of P1 ([b2-app-candidate.md](b2-app-candidate.md)). The owner's allowlist of
profile 1 does not contain `Decisions`/`Decide`: a signed one gets no challenge and the connection ends
(D-G), until this profile is reviewed and switched on by configuration of the reviewed build.

## 5. Order

| # | Step | Depends on |
|---|---|---|
| PD1 | Codec domains and vectors (with the application slice of P1) — **done, unreviewed** | P1 |
| PD2 | **Done 2026-11-17 (R6)**: `hub/phone_cards.rs` (cards from `pending` + the approval's journal entry, `seq` = durable revision; apply by `answer_by`/`reply`), `owner/run/decide.rs` (live-card check, ledger reserve, compare-and-apply in one turn, accept after the journal holds `Answered`), `Profile::DECISIONS` in the production owner; test `run/decide_tests.rs`. Owner: card snapshots with durable revisions, atomic compare/consume before the existing consumers, ledger outcomes; tests of stale card, parallel local answer, id reuse after restart, double proof, wrong role, crash between consume and apply | P3 |
| PD3 | Independent review of the binding and of the consumer path; dispositions | PD1, PD2, P6 |
| PD4 | End-to-end on the isolated stand from the real client; then the device run with Face ID | PD3, P10; device: 541's side with the user |

Decisions rely on the registry and the protected pairing, so they are released only after C1/C2 close (P7).
