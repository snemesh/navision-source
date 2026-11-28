# Candidate application documents, decision domains, client adapter and exporter — P1, second slice

2026-11-17, s544. Code: `crates/nova-phone/src/app` (feature `candidate`; it was the D1 fixture
`src/d1_fixture`, feature `d1-fixture`, which no longer exist). Vectors: `crates/nova-phone/tests/d1_artifact/*.json`.
Check: `scripts/check-phone-d1` (`--backend`, `--serve`). **Candidate**, not released: magic
`NAVISION-CONNECT-APP-CANDIDATE`, profile 1. The documents `b2-d1-*.md` describe fixture revision 2 at
`b7010b6a4`, which the client still pins; they are history, not this contract.

## What changed against fixture revision 2

| Item | Before | Candidate |
|---|---|---|
| Preimage | `magic ‖ profile ‖ algorithm ‖ key ‖ document` | `magic ‖ profile ‖ **role** ‖ algorithm ‖ key ‖ document` — the layout of the trust layer |
| Context | binding, grant, … | binding, **declaration digest**, grant, …: every exchange and every cursor names the declaration it runs under |
| Keys | fixture `Role {Owner, Device}`, id without role | `trust::Role`, `trust::PublicKey`, key id with the role inside |
| Role of a purpose | two cases in `verify` | `Payload::role()`: `Intent`, `Proof` → `Device`; `DecisionProof` → `Decision`; everything else → `Owner`. A frame whose role byte differs from its purpose is refused at decoding |
| Domain strings | `D1-FIXTURE-…` | `NAVISION-CONNECT-…` (delivery key and value, media upload) |
| Operations | tags 1–6, 16, 17 | the same bytes after the context, plus tags 18 `Decisions`, 19 `Decide` and purpose 8 `DecisionProof` |

All vectors were recorded again; none of the earlier bytes is valid under the new magic.

## Decision domains (values only; the owner of profile 1 refuses them)

`Card` (target, kind `Approval | Question | ArchiveAsk`, item id, revision, prompt, tool and whole input,
options in order), `Answer` (`Allow | Deny | Replies`), `Card::digest`, `Answer::digest(card)`.
`Intent::Decide { target, card, answer, message }` is signed by the request key and has no effect;
`DecisionProof { challenge, card, answer digest }` only verifies under the registered decision key.
The receipt is bound to the exact card and answer through the delivery digest; `message` shares the
dedup namespace of Say. Negative vectors: the request key in the decision purpose (three ways), the decision
key in an ordinary purpose, malformed cards and answers — each with the reason this implementation refuses it.

**HOLD is kept in code, not only in words:** the owner's allowlist of profile 1
(`nova-agentd/src/phone/d1_fixture/gateway.rs`) has neither operation; a signed `Decisions` or `Decide`
gets no challenge and the connection ends (D-G: a refusal is a closed connection). Test
`profile_one_takes_no_decisions_and_no_other_declaration`: the pending question stays pending. The owner
side of the profile (card snapshots, atomic compare/consume before `Hub::answer`/`Hub::reply`) is PD2.

## Tag allocation

The one list of the application layer's tags (`crates/nova-phone/src/app/codec.rs`, `manage.rs`, `decide.rs`, `activity.rs`, `voices.rs`). A tag
once given keeps its meaning and its fields' order for good; new operations take new tags, a result takes the number of
the intent it answers. Check here before allocating.

| Space | Allocated | Next |
|---|---|---|
| Purpose (`Payload`) | 1 Intent, 2 Challenge, 3 Proof, 4 Result, 5 Receipt, 6 Cursor, 7 Stream, 8 DecisionProof, 9 ActionProof ([b2-manage.md](b2-manage.md)) | 10 |
| Intent | 1 Overview, 2 Tasks, 3 Questions, 4 Entries, 5 Watch, 6 Say, 16 Media, 17 Targets, 18 Decisions, 19 Decide, 20 Talk, 21 Mode, 22 SetMode, 23 TaskList, 24 Archived, 25 Archive, 26 Restore, 27 Snooze, 28 Stop, 29 Rename, 30 Activity, 31 WatchActivity, 32 DecisionsAt ([b2-activity.md](b2-activity.md)), 33 Companion ([b2-companion.md](b2-companion.md)), 34 Voices ([b2-voices.md](b2-voices.md)); 7–15 never allocated | 35 |
| Result body | 1 Overview, 2 Tasks, 3 Questions, 4 Entries, 5 Error, 16 Media, 17 Targets, 18 Decisions, 21 Mode, 23 TaskList, 24 Archived, 25 AtWork (answers an Archive), 30 Activity, 32 DecisionsAt (WatchActivity answers with the stream of Watch), 33 Companion, 34 Voices | the intent's number |
| Read kind (cursor) | 1 Overview, 2 Tasks, 3 Questions, 4 Entries, 5 Decisions, 6 TaskList, 7 Activity, 8 DecisionsAt | 9 |
| Content (entry) | 1 User, 2 Text, 3 TurnStarted, 4 TurnFinished, 5 Withheld — the text projection; 6 Step, 7 StepEnded, 8 Asked, 9 Settled, 10 Note, 11 Stalled — activity, only in answers to Activity and WatchActivity | 12 |
| Step kind | 1 command, 2 read, 3 edit, 4 search, 5 web, 6 tasks, 7 NovaOS, 8 subagent, 9 other | 10 |
| Ask kind | 1 Approval, 2 Question, 3 ArchiveAsk, 4 Questions (the card kind's numbering) | with Card kind |
| Settlement | 1 allowed, 2 allowed for the session, 3 denied, 4 withdrawn | 5 |
| Note kind | 1 updates | 2 |
| Card kind | 1 Approval, 2 Question, 3 ArchiveAsk, 4 Questions | 5 |
| Answer | 1 Allow, 2 Deny, 3 Replies | 4 |
| Mode | 1 ask, 2 auto, 3 accept_edits, 4 plan, 5 reviewed (`nova_agent::Autonomy` order) | — |
| Work reason | 1 turn, 2 waits, 3 repeats, 4 resumes | 5 |
| Outcome | 1 Accepted, 2 Uncertain, 3 Conflict | 4 |

The media domain (`MediaIntent`, `MediaBody`) and the voice frames (`voice::Up`/`Down`, magic `NAVISION-CONNECT-VOICE-1`)
keep their own tag spaces inside tag 16 and the Talk connection.

## Client adapter (`app::client`)

No fixture key, endpoint or signer inside; ports `Signer`, `Connection`, `Fresh`.
- `Device::pinned(binding, grant, root, signed declaration, seen)` is the only way to get a `Device`: the
  declaration must be the pinned root's, for this computer and this application profile, not older than
  the newest seen; the response key and the TLS SPKI digest come out of it. No caller can pair a
  declaration digest with another key (review 570, medium 2).
- `Signer::sign(document)` — the request key, `Intent` and `Proof`. `Signer::decide(document, card, answer)`
  — the decision key, `DecisionProof` only; the adapter has checked that the document names exactly this
  card and answer, and what the prompt shows is these two values (review 570, medium 4). An implementation
  refuses a purpose of another role (`document.payload.role()`): requirement K1 seen from the core.
- `call`, `walk` (now also `Decisions` → `Items::Cards`), `Timeline::watch`, media — as before.
- `decide(device, signer, fresh, connection, offered, answer, message)`: `Offered` is a card that exists only
  as an item of a verified `Decisions` answer (`walk` → `Items::Cards`); the ordinary `call` refuses a
  `Decide`. It checks that the card takes this kind of answer before anything is sent, signs the intent with the request key and the proof with the decision
  key (the prompt to the person; its text is the card), returns the owner's receipt, the owner's typed
  refusal, or a transport error that leaves the outcome unknown (repeat with the same `message`).

## Exporter

`scripts/phone-export REV [--out DIR]` reads the commit through git only and prints the manifest:
revision, magic and profile of both layers, every exported file with its SHA-256 and their `tree_sha256`,
the normative documents and the dependency pins with theirs, and `signal_sha256` over all of it. It refuses
unless it is run from the revision it describes. With `--out` it writes the files byte for byte and
`UPSTREAM.json`. A release signal quotes revision + `signal_sha256`.
Until P9 the manifest says `candidate: true, canonical_release: false`.

## Independent review 570 (Codex, read-only, on `bde7f7294`) — dispositions

Verdict: «fit to continue P3/P4 only with the fixes and preconditions below; pairing not to be frozen yet».
Role separation, canonical decoding, bounds, declaration order and the HOLD of profile 1 were confirmed.

| # | Finding | Disposition |
|---|---|---|
| 1 high | The code was computable from public values: a relay could search for a nonce that reproduces the authority's code | **Fixed**: the transcript includes the revealed intent (see b2-trust-candidate.md); tests `the_code_cannot_be_known_before_the_reveal`; one-nonce rules written for both sides |
| 2 medium | `Device` let a caller pair any response key with a declaration digest | **Fixed**: `Device::pinned` only; test `a_device_is_pinned_only_to_the_declaration_of_its_root_computer_and_profile` |
| 3 medium | `Possession` was three flags, not bound to one registration | **Fixed**: it owns the registration; test `confirmations_of_two_registrations_never_add_up` |
| 4 medium | The decision signer saw only digests; `decide` took any `Card` | **Fixed**: `Signer::decide(document, card, answer)`, `Offered`; test `the_person_is_shown_the_card_and_the_answer_that_are_signed` |
| 5 low | One negative vector failed on trailing bytes, not on the role | **Fixed**: vector `ordinary-proof-by-decision-key`; decision negatives keep their refusal reason |
| 6 low | Exporter manifest depended on local refs and did not vouch for itself | **Fixed**: refuses unless run from the described revision, no replace refs, documents and dependency pins hashed, `signal_sha256`; `origin/main` membership only on stderr |

Carried as obligations, not defects of the codec: one-use offer and nonce and the pending transcript (P4);
keys resolved from the current registry and declaration, never from the request (P3); the whole admission
order of a decision before the existing consumer (PD2); the card must carry scope, risk class and effect in
a defined way before PD2 — today it has prompt, tool, input and options only (PD2 decides the fields; the
card digest covers whatever the card holds). Vectors are byte fixtures; an export of their expected parsed
values for a Swift implementation is offered to 541 if it decides to verify outside the Rust core.

## Still open in P1

A second look by the reviewer at the fixes above (asked). Apple vectors over these preimages (P2, 541). No registry, key store or listener
exists: an isolated verified-peer fixture for the client comes with P3–P5.
