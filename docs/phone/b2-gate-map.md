# B2: remaining gates to a D1 simulator client fixture and to physical checks

2026-11-17. Scope split: s544 owns security, pairing, canonical and the backend
phone/Hub adapter; 541 integrates client UI/manifests on the accepted text v1 fixture
and Vendor `4b454aa79`; 551 (voice) and 552 (media) build independent modules in their
own worktrees — ports, gates and integration order in
[b2-extension-ports.md](b2-extension-ports.md). Production **HOLD**; nothing here is a production claim.

## A. To a safe D1 simulator client fixture (engineering only, no permission needed)

| # | Gate | State |
|---|---|---|
| A1 | Typed codec/vectors, independently reviewed | Done (`e270bb9b2`) |
| A2 | Owner side over actual TLS + Hub for all six operations (Overview/Tasks/Questions/Entries reads with cursors, Watch, Say) with cutoff, durability, negatives | Done/in review: Watch+Tasks `44f5644b4`; Overview/Questions/Entries this increment |
| A3 | Rust client adapter (`nova-phone::d1_fixture::client`): challenge check before proof, verified answers, one-capture walk, Timeline with proven boundary; negatives | This increment, in independent review |
| A4 | Long-running owner fixture process: feature-only binary, loopback `127.0.0.1`, private HOME/state, public fixture keys, fake agent, `--serve` like `check-phone-text` | Done (`2216ad9ea`, [b2-d1-serve.md](b2-d1-serve.md)) |
| A5 | Immutable fixture handoff to 541: source SHA, fixture JSON (endpoint, root pin, binding, grant, projects/sessions, public test device key), explicit "NOT production / NOT canonical" | Done: [b2-d1-serve.md](b2-d1-serve.md) + the run’s logs (not kept in the public tree); 541 may integrate |
| M1 | Media domain (552's CONTRACT.md 1–7): typed intents + vectors + isolated owner over TLS/Hub + client helper | Implemented, in independent review: [b2-media.md](b2-media.md); client integration = 541 after A6 |
| R2 | Fixture revision 2 for A6's blockers: signed `Targets` read (dispatcher incarnation), `control` revoke lever for a live Watch, new immutable export; revision 1 untouched | Done: [b2-d1-serve-r2.md](b2-d1-serve-r2.md) + the run’s logs (not kept in the public tree); signed denial left to the canonical contract |
| A6 | UniFFI export of the client adapter (simulator uses a software test signer through the same `Signer` port) | Client side (541) after A5; backend supplies only the immutable source |

## B. Engineering gates still open before canonical (no permission needed)

- B1 Provisioning/pairing implemented isolated (SAS ceremony, durable registration,
  rotation of device key and transport SPKI) on the synthetic Prompt —
  design in [b2-provisioning.md](b2-provisioning.md), in review.
- B2 C1 next isolated step: the real phoned cannot reach root key, registry or Full
  door; the authority sets `PR_SET_DUMPABLE=0` (same-UID ptrace/mem negatives).
- B4 Typed pairing domains (PairOffer/PairIntent/PairConfirm/RegistrationReceipt/
  TransportDeclaration) with vectors before any pairing code.
- B3 Release profile: rename the NOT-RELEASED domains, re-record vectors, review
  ([release criteria](b2-release-criteria.md)).

## C. Gates that need the user's permission, a person or a device

| Gate | Needs | Why it cannot be engineered away |
|---|---|---|
| C1 closure | System change: separate UID or system service holding the root key (TPM if present) — user agreement | Same-UID agents can signal/inspect; only an OS boundary closes it |
| C2 closure | Promote of a feature build + session restart (Udev one-shot) + physical seat scenario (prepared in b2-provisioning.md) — user agreement and presence; only after C1 excludes agents | Only a person at the seat proves human provenance |
| Device properties | Physical iPhone, Apple account (deferred by the user) | Secure Enclave non-exportability, Face ID gating, real network behaviour |
| Publication | Explicit permission | TestFlight/App Store, public listener, APNs — out of scope now |

Simulator testing of D1 needs only A1–A6. Physical checks need C2 and the device.
Canonical release needs A, B and the C1/C2 closures per the release criteria.
