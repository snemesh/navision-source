# B2 → production: residual gap by the actual tree, decisions, order — HOLD until evidence

2026-11-17, s544 (owner of security, canonical and the backend phone adapter). Client and the
rename to «Navision Connect»: 541, in `iOS-компаньона NovaOS` — one writer per repository.
Basis: [b2-release-criteria.md](b2-release-criteria.md), the trust review (not kept in the public tree),
[b2-h1-owner-channel-design.md](b2-h1-owner-channel-design.md), [b2-provisioning.md](b2-provisioning.md),
`docs/ROOT.md` (the root broker — the in-repo prior art this plan reuses).
Nothing here is released; **production HOLD stays** until every row of «Closure» has its evidence.
The Dispatcher's functions and policy are not changed anywhere in this plan.

## 1. What the tree actually contains (branch `nova/s544`, merged with main `345797397`)

| Piece | State in the tree | Production value |
|---|---|---|
| `nova-phone` v1 text/lists (`4b454aa79`, client Vendor) | Test wire, bearer capability | None: test only |
| D1 codec, vectors, client adapter (`nova-phone/src/d1_fixture`, feature `d1-fixture`) | NOT-RELEASED magic; reviewed once (text); media M1 and `Targets` unreviewed | Becomes the canonical after P1 |
| D1 owner (`nova-agentd/src/phone/d1_fixture`) | `#[cfg(test)]` only; public fixture keys; TLS adapter lives under `nova-phone/tests/` | Logic is right, placement is not: no production module, key store or listener |
| Authority/store/ledger (`nova-agentd/src/phone/{authority,store,ledger}.rs`) | Real code, reachable only by `--test-phone-*` flags | Reusable as the owner's live registry cache and delivery ledger |
| `nova-phoned` | 46-line loopback bridge that parses v1 JSON | To be replaced by an opaque relay (H1 design) |
| Pairing | Design only; no typed domains, no code | Missing |
| Human gate | Python supervisor fixture; the headless native Prompt fixture (55 assertions) was removed from the branch, kept in history `155b2e731..96b770948` | Not a production path |
| Root key / computer identity | Public fixture seed | Missing |
| Network path phone → computer | `transport.md` proposal only | Missing |
| Main | **None of the phone code is in main** (docs only): 24 commits on this branch, never reviewed by the train | Blocks anything installed |

## 2. Decisions (owner: s544; each is reviewable, none asks the user to accept a risk)

**D-A. The registration authority is a root-owned on-demand service on the pattern of `nova-rootd`**
(`docs/ROOT.md`: same threat model — agent code and prompt injection as the adversary, the kernel
separating only users). New crate `nova-phone-authd`:
- holds the **root key** (computer identity, Ed25519) and the **registry** under `/var/lib/novaos/phone`
  (root, 0700); nothing of the user's UID can read the key or write a registration;
- signs only two domains: `TransportDeclaration` and `RegistrationReceipt`;
- a registration (and any broadening of grants, any key rotation) is signed only after polkit
  authorizes action `eu.novaos.phone.pair` for the caller — the existing human gate of NovaOS: the
  protected `nova-polkit-agent` window, which agents' hands, AT-SPI and injected input cannot press
  and which the root side, not the client, fills with the transcript (comparison code, device name,
  projects, Say right). No new Prompt mechanism, no PAM change: polkit's own helper as today;
- **binding of the approval to what is signed** (review 569, blocker 1): the authority itself builds one
  immutable *pending transcript* object, computes its digest, the comparison code and the whole text of
  the window; candidate data from the caller are validated and shown, never trusted. The polkit
  question is asked about exactly that object; after «yes» the authority, in one step, rechecks expiry,
  the pending generation and the current key/grant state and consumes the same object once. Any change
  means a new question. The polkit agent gets a phone-specific decoder that refuses a question with a
  missing field (today it decodes only `org.novaos.root.run`). Test: «shown A — signed B» race;
- the action is `auth_admin`, never kept, no non-interactive or cached authorization, no rule that
  bypasses the window; an authorization without a window actually shown is a refusal;
- revoke and grant reduction need no authorization (fail-safe denial, as stated in provisioning);
- starts on a D-Bus call and exits when idle (rule 2), like `nova-rootd`.

This is the basis for closing **C1** (root identity and registry outside the network process *and* outside
the user's UID) and **C2** (the approval is the one mechanism of the system that a same-UID agent cannot
reproduce). Neither is closed by the design: closure is the evidence of §5. The earlier one-off Udev Prompt fixture is retired and its code removed (no fixture hooks in
the compositor); its recorded negatives stay as evidence about the protected window.

**D-B. Key split.** The root key never signs per-request frames. The owner adapter in `nova-agentd`
holds two working keys of its own — TLS transport key and a **response key** (Ed25519) for
Challenge/Result/Receipt/Cursor/Stream — both endorsed by the root in the `TransportDeclaration`
`{profile, epoch, transport SPKI, response key}`. The device pins the root at pairing and accepts
working keys only through a declaration with an epoch not lower than the highest it has seen.
The declaration carries a **monotonic generation** (distinct from the random registration `key_epoch`);
one generation has exactly one digest — a second, different declaration of a seen generation is an
attack signal, not an update. The codec binds root identity, purpose/version/profile, algorithms, key
ids and roles, TLS SPKI, response key, generation and scope; the registration transcript, the receipt
and every application context name the exact declaration digest. Rotating any working key goes
through the protected flow and invalidates old channels and outbox (H1 design). Stated limit: a client
that was offline cannot know a newer generation exists until it sees it — a stolen old working key
works against that client until then; its high-water mark lives with the pairing record and is lost
only with the pairing.
Codec consequence: key roles become `Root`, `Owner` (response), `Link`, `Device`; a signature of one
role is never valid in another purpose.

**D-C. The owner's view of the registry is fresh, not merely signed** (review 569, blocker 2). A valid
old registration proves nothing about a later revoke. `nova-agentd` takes the **whole current
snapshot** from the authenticated root authority at start — never from a cache in the user's files —
and then ordered updates carrying a generation, tombstones and grant revisions. A gap, a replay or a
lost connection to the authority blocks phone admission and releases until a fresh snapshot. A revoke
is acknowledged only after the durable root commit **and** the confirmed actor cutoff in `nova-agentd`.
Negatives: replay, omission, restart. If snapshots are signed for transport, that is a third root
domain (`RegistrySnapshot`), separate from the two of D-A.

**D-D. Four different attackers, four different statements** (review 569, high 4):
- *Confined relay* (`nova-phoned`): reaches nothing but its one FD — full C1 matrix (aliases, symlinks,
  abstract sockets, ptrace, inherited FDs, no Full door, end-to-end proofs).
- *Same-UID code outside the cage*: is **not** root (`docs/ROOT.md`). It must be unable to enroll a
  device through the root API — verified by negatives from an unrestricted same-UID process. It can
  still read the user's journals and drive the Hub; that is outside the phone's findings.
- *Captured owner process*: can misuse the working keys until rotation; cannot sign a registration.
- *Root* («Полный доступ» on, as on build-node): equivalent to the machine's owner; nothing here is
  claimed against it, and the live evidence is collected with full access off.

**D-E. `nova-phoned` becomes an opaque relay** in the `bwrap` recipe already proven by
`check-phone-authority`: one inherited FD to the owner's TLS door, no home, no session bus, no keys, no
parsing. It is started on demand by the listener's owner and has no authority at all.

**D-F. Operation allowlist of the first canonical:** Overview, Tasks, Questions, Entries, Watch, Say,
Targets; Media M1 enters only if its independent review closes in time, otherwise it is the next
profile. H4 (a person's answers and permissions, archive) is **outside profile 1 as a fail-closed HOLD,
not a property of the product**: it is the next profile, designed in [b2-decisions.md](b2-decisions.md)
(separate decision key role, exact card binding, one use, applied by the existing consumers).
Autopilot from the phone is not planned: the user did not ask for it.
H5 rollback without an independent anchor is recorded as a documented limitation (root-owned state
narrows it for the registry: only root can roll it back). The **delivery ledger** stays in the user's
state: its rollback can make an old message id look unused; the limitation is recorded per criterion 1
with its consequence (a duplicate Say after a restored old state) and who accepted it — the canonical
owner, because no independent anchor exists on this hardware without a system change.
In profile 1 no remote Answer/Reply/archive endpoint exists; the invariant that holds in every profile is
narrower: a decision is applied only with a proof under the registered decision key bound to the exact
card and answer. The existing Say keeps its ordinary effects and is neither a proof of a human decision
nor a filter on the Dispatcher's behaviour.

**D-G. Signed denial:** not added to the first canonical. A refusal stays a closed connection; the
client presents it as «соединение прервано» — it cannot tell the owner's refusal from a relay or a man in
the middle — and changes no trust or outbox state as it would for a verified revoke.

## 3. Residual gap → ordered work (each step ends in a PR through the train, never a manual merge)

| # | Step | Depends on | Needs the user |
|---|---|---|---|
| P0 | This branch through review into main (inert) — PR #1835, **merged 2026-11-17** (`5f72953f2`) | — | No |
| P1 | **Candidate** canonical codec: pairing domains, declaration with generation, key roles, `Targets`, renamed magic, vectors, client adapter out of the fixture feature. «Canonical» only at P9 | P0 | No |
| P2 | Apple interop vectors (CryptoKit, Secure Enclave) over P1 preimages | P1 + 541 | Device in hand: 541's side |
| P3 | Production owner adapter in `nova-agentd` behind ports (key store, registry feed, clock); H5 budgets incl. pre-auth TLS/pairing/connection limits, fairness, overflow outcomes; off unless configured | P1 | No |
| P4 | `nova-phone-authd`: pending-transcript binding, pairing state machine, root↔agentd registry feed (D-C), negatives of criterion 3 and of D-D; fake polkit proves the state machine only | P1 | No |
| P5 | Production transport, isolated: `nova-phoned` relay + listener code, TLS termination/exporter in the owner, full C1 matrix on the real binary; the verified-peer fixture for the client (criterion 6) | P3, P4 | No |
| P6 | Independent review of codec/vectors, owner, authority, **transport/listener** and client adapter; every high gets a written disposition | P1–P5 | No |
| P7 | Install on build-node and the live matrix on the **new polkit action**: window actually shown, comparison code compared with the phone, injection/look-alike/in-flight click, lock, cancel, expiry, collision, replay, physical input origin; same-UID enrollment negatives on the installed layout | P4–P6 | **Yes: sudo install + a person at the seat; «Полный доступ» off for the run** |
| P8 | Activation of the already reviewed listener | P6, P7 | **Yes: opening a listener** |
| P9 | Release signal to 541 listing criteria 1–7 one by one: immutable commit, generated-export SHA, vector SHA-256, exporter command, review revision with no blocker, verified-peer fixture, client negatives, allowlist | P1–P7 | No |
| P10 | End-to-end on the isolated stand from the real client (pairing → Overview → Say → Watch → revoke, negatives of both sides): s544 owns stand, evidence and backend defects; 541 owns import, Path adapter, key wiring, simulator and device runs | P9 | Device runs: 541's side |

The card to the user is raised at P7 with the exact commands, not earlier: before P4–P6 exist there is
nothing concrete to authorize.

**Network path (P8), recommendation.** TLS 1.3 over plain TCP to `nova-phoned`, reachable first on the
local network and over the user's own VPN/tailnet; no relay service of ours, no public port by
default. Cellular without a VPN needs a rendezvous/relay and is a separate, later decision with its
own review — TestFlight builds do not depend on it for the first usable version.

## 3a. Short path to an installable TestFlight candidate (2026-11-17, user's decision)

Complex stands, wide negative matrices, mutation/stress runs and new independent review rounds move to the user's
manual acceptance of the integrated TestFlight build. Accepted reviews (569–587) stay in force; **every known defect of any severity is fixed**, fail-closed stays.
The real pairing ceremony with a person is never emulated or approved by agents: it is the user's manual step. Each step below ends with a build and a targeted smoke, nothing wider.

| Step | What is missing in code today | Replaces |
|---|---|---|
| R1 | `nova-phone-authd` as a root service: root key and registry on disk (`/var/lib/novaos/phone`, 0700), D-Bus system name on demand, polkit action `eu.novaos.phone.pair` (`auth_admin`, never kept), phone decoder in `nova-polkit-agent`, feed + acknowledge to the owner (subtask 588 + me) | P4 |
| R2 | Production owner in `nova-agentd` (`phone-owner` on): TLS termination with the owner keys (nova-keep), declaration from authd, pairing connection relayed to authd (b2-pairing-transport.md), profile-1 reads/Watch/Say moved from `d1_fixture` onto `Admission`/`View`/`Gate`/`delivery::Ledger` over the real Hub | P3 «Next», P5 |
| R3 | Listener: relay `--listen` accepts configured LAN/tailnet addresses (default TCP 47811), started by the owner only when phone access is on; QR carries endpoint hints outside the signed `Offer` | P8 code |
| R4 | Release contract: magics `NAVISION-CONNECT-TRUST-1\0` / `NAVISION-CONNECT-APP-1\0`, vectors regenerated, `candidate` feature renamed `contract`, `scripts/phone-export REV` → release handoff with `signal_sha256` | P9 |
| R5 | `scripts/install-phone` (one root command: binaries, polkit action, D-Bus files, state dirs) and the listener switch; run only after the user's consent | P7 install |

| R6 | **In code 2026-11-17** (PD2 of b2-decisions.md; no contract change — PD1 bytes are in release `c77d52ca4`). Profile «Decisions» (b2-decisions.md): PD2 owner — card snapshots with durable revisions, atomic compare/consume before the existing consumers, ledger outcomes; `DecisionProof` under the registered decision key; `decision-confirmed` state from R1. PD3 = dispositions already in the doc, no new review round | R1, R2 |
| R7 | **In code 2026-11-17**: `serve/media_store.rs` (moved from the fixture), `owner/run/media.rs`, store at `/var/lib/novaos/phone-owner/<uid>/media`, test `run/media_tests.rs`; contract unchanged (media domain is in release `c77d52ca4`). Media M1 (b2-media.md) on the production owner: typed media domain moved from the fixture to `Admission`/`Gate`/ledger, both directions (screenshots/files), explicit target | R2 |
| R8 | **In code 2026-11-17** (`e7d56d58d`: `owner/run/talk/`, nova-voxd client audio of 593; contract unchanged). Voice port (b2-voice-port.md): owner maps to the existing talk machine (`Request::Talk/QuickSaid/Unheard`, `Message::Quick`) and nova-voxd; wire domain added to the contract | R2 |

**Scope (clarified 2026-11-17).** The user asked for the **full** version; only the way of testing changed. Profile 1
(R1–R5) is an intermediate delivery step, not the end: R6–R8 are mandatory parts of the final candidate and are not
cut from it. The release revision of R4 may be cut first for profile 1 (the app keeps the later parts closed until
their revision arrives); each of R6–R8 then comes as a new immutable revision with its own signal, the contract
extended additively (new domains, old bytes unchanged).

**State 2026-11-17 (late).** R1 (588, merged into `nova/s544`), R2 (owner `run`/`tls`/`pair`/`bus`/`keys`), R3 (relay
listens on own networks, caged start per address, `~/.config/nova/phone.json`), R4 (release `c77d52ca4`, signal
`f148ad51…`, b2-staging-handoff.md) are in code with builds and targeted tests; the person's commands at the computer
are `nova-agentd phone-pair --project NAME… [--say]`, `phone-devices`, `phone-revoke DEVICE`. Settings section «Телефон»
(QR, devices, the switch) is the next UI step; until then the commands are the real path, not a stub.

**Install request (R5) — one consent, not executed (re-checked 2026-11-17 evening: installed NovaOS is main
`ee8a372f6`, which has none of this; `nova/s544` at `5cdd2ad2b` = main `ee8a372f6` merged + R1–R8 + Settings
«Телефон»; workspace build, clippy, `cargo test -p nova-agentd` 941, phone stand 13 green; PR #1857 still a draft at
the old `9504af3bb`, not pushed since).** Order chosen for the least interruption — one NovaOS restart, one
`nova-agentd` restart, and the key question only after the new polkit agent runs:
1. `cargo build --release -p nova-phone-authd` at that revision, then `sudo scripts/install-phone`: root-owned
   `/usr/local/libexec/nova-phone-authd` (0755), `/etc/systemd/system/nova-phone-authd.service`,
   `/usr/share/dbus-1/system-services/org.novaos.Phone1.service`, `/usr/share/dbus-1/system.d/org.novaos.Phone1.conf`,
   `/usr/share/polkit-1/actions/eu.novaos.phone.policy` (0644 each); `/var/lib/novaos/phone` (root 0700: `root.key`,
   `registry`, `owner` = uid 1000) and `/var/lib/novaos/phone-owner/1000` (demo 0700); `systemctl daemon-reload`;
   D-Bus `ReloadConfig`. Nothing restarts; the service sleeps until its first call. Safe before step 2.
2. Push `nova/s544` to PR #1857, mark it ready, label `train`. After green CI `scripts/auto-install` promotes it:
   `nova-agentd` restarted when idle (drain, no turn cut; the owner stays idle — no `phone.json` yet), and because
   `nova-comp` and `nova-polkit-agent` (the phone decoder of the protected window) changed, **NovaOS must restart**:
   in `update` mode it waits for the agents, a voice talk and the user being away, shows «Обновление ждёт
   перезапуска» in the power menu (call off there, or «Перезапустить NovaOS» to do it at once). Programs restarted by
   it: the compositor and session programs; windows reopen. Without this restart the key and pairing questions would
   come without the phone's code.
3. After that restart: Settings → Телефон → «Доступ с телефона» (writes `~/.config/nova/phone.json`, now
   `192.0.2.36:47811`; ufw inactive, no rule). Then **one** `nova-agentd` restart when idle (drain) — the section
   says it, it restarts nothing itself.
4. On that start the owner asks once in the protected window to declare its keys (the person's «yes»). Then «Подключить
   телефон» with a project chosen → QR → the phone scans it → the window shows «Код» and «Устройство» → the person
   allows. Undo: `sudo scripts/install-phone remove`, the switch off, PR revert.

Dropped from the critical path: P6 as a new review round, P7's live matrix with a person (now the user's TestFlight
acceptance), C1 matrix extensions on the relay, stand 586's harness beyond what is committed, P10 stand runs, PD4's
isolated stand. Every known defect of any severity is fixed anyway, each with a build and a targeted test.
HOLD C1/C2 is lifted by: R1–R2 code with the accepted reviews' fixes, the install on this computer (R5, run only with the
user's separate permission), and the user's TestFlight run of pairing → Overview → Say → Watch → revoke.

## 4. Contract and dependencies for 541 (client)

Concrete requirements and the review of the client's key policy: [b2-client-requirements.md](b2-client-requirements.md).

1. Until P9 the client stays on Vendor `4b454aa79` + the D1 fixture revision 2 (`b7010b6a4`) in the
   DEBUG simulator. Nothing in this document is importable yet.
2. What will change for the client at P1, so its ports can be shaped now without bytes:
   - trust anchor = root public key from the pairing QR; working keys only via `TransportDeclaration`;
   - two device keys: link (pairing only) and request-auth (Intent/Proof only), both Secure Enclave
     P-256; signatures normalised to low-S by the Rust core, never by Swift;
   - pairing ports: scan `PairOffer` → commit → reveal `PairIntent` → show the 6-digit comparison code
     → verify `RegistrationReceipt` → sign `PairConfirm`. The phone's confirmation is key
     confirmation, never a grant;
   - `Targets` replaces any handoff knowledge of incarnations; denial = connection end (D-G).
3. What 541 supplies to the backend (P2): CryptoKit and Secure Enclave signatures over the published
   P1 preimages as vector files, with the key access-control policy stated. No private key leaves
   the device.
4. Files: 541 does not edit NovaOS; s544 does not edit the iOS repository. Exchange is by immutable
   commits and the exporter, through the Dispatcher.
5. Not in the first canonical, so the UI keeps them closed outside demo **until their profile is
   released**: answers to questions and permissions, archive (profile «Decisions», b2-decisions.md), voice
   (order, not a refusal); media only if D-F admits it. Autopilot from the phone is not planned.

## 5. Closure (what evidence lifts HOLD)

| Finding | Closes with |
|---|---|
| C1 | P4 + P5 + P7: the full matrix of the trust review (aliases, symlinks, abstract sockets, ptrace, inherited FDs, no Full door, end-to-end proofs) on the real relay; key and registry unreachable for the user's UID on the installed layout |
| C2 | P4 + P7: «shown A — signed B» impossible; same-UID enrollment refused; the live matrix of P7 with a person. Evidence of the retired Prompt fixture is not carried over |
| H1 | P1 + P2 + P4 + P6 |
| H2, H3 | P3 with the existing actor-turn tests moved to the production module; signed `Revoked` stays unemitted (documented) |
| H4 | Profile 1: excluded by the allowlist (HOLD). Closed for the product by the profile «Decisions»: PD1–PD4 of b2-decisions.md |
| H5 | P3 budgets (incl. pre-auth) + rollback limitation documented separately for registry and ledger |

## 5a. Progress

- 2026-11-17 P0 merged. P1, first slice: the candidate trust layer ([b2-trust-candidate.md](b2-trust-candidate.md)) —
  declaration with generation, pairing domains with a key slot per kind, roles Root/Owner/Link/Device/Decision,
  30 retained vectors verified by OpenSSL.
- 2026-11-17 P1, second slice ([b2-app-candidate.md](b2-app-candidate.md)): application documents under the candidate
  (role in the preimage, declaration digest in the context), decision domains with vectors (PD1), client adapter
  without the fixture feature incl. `decide`, `scripts/phone-export`. The owner of profile 1 still refuses decisions.
- 2026-11-17 Independent review 570 of the candidate: one high (pairing code computable before the reveal) and three
  medium, all fixed with tests; dispositions in b2-app-candidate.md. Next: P3 (owner adapter behind ports), P4 (authority).
- 2026-11-17 Review 570, second pass: items 2–6 closed, pairing left one medium (commitments per offer). Closed in
  code by the automata of both sides ([b2-pairing-automata.md](b2-pairing-automata.md)): `trust::Draft`/`Attempt` on the
  device, the new library crate `nova-phone-authd` (P4, first slice: offer → commitment → pending object → answer →
  receipt → confirmations, behind ports). No service, nothing installed.
- 2026-11-18 R5 installed: `sudo scripts/install-phone` (authd, sleeps until D-Bus calls it), PR #1857 by train
  (`763d3d3b6`), NovaOS restarted by `restart update`; `nova-agentd` reached a release with #1857 (`553e636c3`) only by
  the user's explicit forced restart — the idle wait never came while tasks kept working. Access stays off until the
  person turns it on.
- 2026-11-18 Gap found by 541 in the installed build: both pairing entries passed `decide=false`, so a phone could
  never answer questions. Decision (user): an explicit right «Может отвечать на вопросы» in Settings → Телефон, off by
  default, and `phone-pair --decide`; authd grants it only when asked for, the phone brings a decision key and the
  person says yes in the protected window (shown there as «отвечать на вопросы»). Already paired devices are not
  changed. PR #1880; applying it needs a NovaOS restart (`nova-shell-ui`) and an `nova-agentd` restart — a new consent.

## 6. Independent review of this plan

Subtask 569 (Codex, read-only), 2026-11-17: verdict «HOLD justified; D-A a suitable basis, not yet a
closure». Dispositions — all accepted and written into the text above: blocker 1 → D-A pending-transcript
binding; blocker 2 → D-C fresh registry feed; high 3 → D-B declaration generation; high 4 → D-D split;
high 5 → P7 live matrix on the new action, no carried-over evidence; high 6 → transport before P6,
P8 = activation only, P9 lists criteria 1–7; medium 7 → closure table and ledger rollback; low 8 → D-G
wording and the Dispatcher invariant. No finding claims a change to the Dispatcher's functions.
