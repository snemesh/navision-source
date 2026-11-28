# Phone authority: root adapters, service and feed (P4 → R1)

Subtask 588, 2026-11-17. Plan: [b2-production-plan.md](b2-production-plan.md) D-A, D-C and §3a R1; the automaton:
[b2-pairing-automata.md](b2-pairing-automata.md); the wire: [b2-pairing-transport.md](b2-pairing-transport.md) and its
«Review 587 — dispositions». Per the user's decision of 17.11 this step is proven by builds and targeted tests only;
wide negative matrices and stands are replaced by the user's TestFlight acceptance.

## What is in the code

| Part | Where | What it does |
|---|---|---|
| Review 587 item 3 | `Pairings::again(offer, reveal)` (`crates/nova-phone-authd/src/pairing.rs`) | `Registered` keeps the digest of the accepted reveal; only byte-identical reveal bytes get the **stored** receipt, and only before activation. `receipt(offer)` is gone: there is no «reveal failed → receipt of the offer» path |
| Review 587 item 4 | `Activation {Waiting, Active, Decides}` from `Pairings::confirm` | Active (link + request stored) and decision-confirmed are two states. Once active, only the decision key's confirmation is taken; `PairConfirm`/`RequestKey` again → «already active» (end). The feed says it too (`Live::awaiting_decision`, `decide`) |
| Randomness | `Kernel` (`fresh.rs`) | `getrandom(2)` without flags; `Err` when unavailable, no fallback |
| Root key | `FileKey` (`root_key.rs`) | Ed25519 seed in `root.key` (0600 in the 0700 directory, owner = euid), made once at init from the kernel; signs `Receipt` and `Declaration` only; `Debug` shows the public key; seed buffers wiped |
| Private directory | new shared crate `nova-private-dir` | Path walked from `/` with `O_NOFOLLOW`, ancestors root/ours and not writable by others (sticky excepted), directory ours and ≤ 0700, pinned by its fd, `flock` on its inode for the owner's life, files read only if regular, ours, ≤ 0600; `replace` = marker → `.new` → fsync → rename → fsync dir → unmark, a marker left → next open refuses |
| Registry | `DiskRegistry` (`registry/`) | The whole registry in one JSON file, rewritten durably per change; CAS on `state` (persisted, grows on every change, so no ABA); `confirmed` checks `until` by its own clock and is idempotent; activation ends the device's other registrations (active ones become tombstones); `abandon`, `expire`; `revoke(device)`; `declare(signed)` (signed by this root, generation strictly higher). Every receipt and the declaration are verified again under the root key on load. A failed write **poisons** the value until a restart (the outcome may be unknown) |
| Feed D-C (producer) | `DiskRegistry::snapshot/since`, types in new crate `nova-phone-feed` | Snapshot = generation, declaration, ACTIVE registrations only, every tombstone; updates numbered +1 (`Live`, `Tombstone`, `Declaration`), the last 1024 kept; `since(g)` → `None` = take a snapshot, a future `g` → error. Registered-but-unconfirmed never appears (b2-pairing-transport «Terminal success») |
| Service | `nova-phone-authd` binary (`main.rs`, `service/`) | `org.novaos.Phone1` on the system bus, D-Bus activated, ends 10 s idle with no call, open question or subscriber. Answers only the owner uid stored at init (uid from the bus, not the caller). Work runs on its own thread; the automaton lock is never held across a question |
| polkit question | `service/ask.rs`, `session/eu.novaos.phone.policy` | `CheckAuthorization(eu.novaos.phone.pair)` for the caller's bus name, `auth_admin`, never kept; details built from `Pending` (digest, code, device, replaces, projects, say, decide) packed into polkit's message as `nova-rootd` does; an error asking counts as «no» (the offer is spent); the window is taken back at the offer's end (`CancelCheckAuthorization`) |
| Agent decoder | `crates/nova-polkit/src/phone.rs` | Unpacks the question for this action only; any field missing or malformed → no window (`refusal`); shows code «042 137», device (invisible characters spelled out), projects, rights and «replaces» in the protected window's command box. Keys shared through `nova_phone_feed::bus::question` |

### D-Bus surface (`org.novaos.Phone1`, `/org/novaos/Phone1`)

| Method / signal | Arguments → answer | Notes |
|---|---|---|
| `Offer` | `as projects, b say, b decide` → `ay` encoded `Offer` | for the QR |
| `Commit` | `ay` encoded `Commit` → `ay` encoded `Nonce` | same commitment → same nonce |
| `Reveal` | `ay offer id, ay signed intent` → `ay` signed receipt | asks the person; one open question per offer (`Busy` otherwise), at most 4 |
| `Again` | `ay offer id, ay signed intent` → `ay` stored receipt | review 587 item 3 |
| `Confirm` | `ay` signed confirmation → `u` 0 waiting / 1 active / 2 decides | emits `Changed` when the feed moved; a decision key confirms after a restart until `until` |
| `Declaration` | → `ay` signed declaration in force (empty if none) | |
| `Declare` | `q application, ay transport SPKI digest, ay response key` → `ay` signed declaration | asks the person about its digest (kind `declare`); signed in memory, stored and released only after «yes» |
| `Revoke` | `ay device` → `t` generation carrying it | no question (D-A: a revoke only takes away) |
| `Snapshot` | → `s` JSON `Message::Snapshot` | |
| `Since` | `t generation` → `(b, s)` JSON list of `Message::Update`; `false` = take a snapshot | |
| `Acknowledge` | `t generation` | the owner applied and cut off up to it; stored durably; a generation never issued is refused |
| `Subscribe` | — | keeps the service up while the caller's name lives |
| signal `Changed` | `t generation` | after every feed update |
| signal `Acknowledged` | `t generation` | for whoever waits to tell the person a revoke is done |

### Mapping onto the owner's model (`crates/nova-agentd/src/phone/owner/feed.rs`, not changed here)

| `nova_phone_feed` | owner `feed::Event` |
|---|---|
| `Message::Snapshot{generation, declaration: Some(d), registrations, tombstones}` | `Event::Snapshot{generation, declaration: d, registrations, tombstones}`; `declaration: None` → stay stale (nothing to serve) |
| `Message::Update{generation, Change::Live(l)}` | `Change::Live(Registration{binding, request: PublicKey{Device, l.request}, decision: l.decision as PublicKey{Decision}, grant, projects, say, decide})` |
| `Change::Tombstone(b)` / `Change::Declaration(d)` | `Change::Tombstone(b)` / `Change::Declaration(d)` |
| owner lost the name (`NameOwnerChanged`), a `Since` error, a call failure | `Event::Lost` → resync by `Snapshot` |
| after applying + the `Streams` cut | `Acknowledge(generation)` |

`Binding` has the same three ids (computer key id, device, epoch). The thin adapter in `nova-agentd` (R2, its owner's
writer) subscribes, takes `Snapshot`, then follows `Changed` with `Since`.

## What proves what

| Claim | Proof |
|---|---|
| Items 3 and 4 of review 587 | `pairing_tests::only_a_yes_about_the_object_shown_signs_and_only_once` (other bytes, another offer's reveal, unregistered → refused), `recovery_tests::a_failed_activation_is_retried…` (repeat of link/request once active → «already active»; decision key after a failed store → `Decides`) |
| Production adapters end to end, restarts between steps, feed has only active registrations, re-pair → tombstone, revoke | `registry::tests::a_pairing_through_the_production_adapters_survives_restarts_and_feeds_only_active_registrations` (FileKey + DiskRegistry + Kernel, the person's «yes» a plain call) |
| Unconfirmed registration dies at its `until` after a restart | `registry::tests::a_registration_left_unconfirmed_by_a_restart_dies_at_its_end` |
| Failed write: poisoned, marker refuses the next open; durable-but-reported-failed is seen waiting and out of the feed | `registry::tests::a_failed_write_poisons_the_registry_until_a_restart` |
| Declarations only go up, only under this root | `registry::tests::declarations_only_go_up_and_only_under_this_root` |
| Directory: 0700, one owner, symlinks/wide/foreign/others-writable ancestors refused, each write step | `nova-private-dir` tests (5) |
| Root key: once, 0600, only two documents, no seed in `Debug`, 0640 refused | `root_key::tests` |
| The agent shows exactly what the service packs; incomplete questions get no window | `service::ask::tests` (bin), `nova_polkit::phone::tests` |
| The binary serves | smoke on an isolated bus: `dbus-run-session`, `init --owner $(id -u) --state <tmp>`, `--session --fake-allow`: `Snapshot`, `Declare`, `Offer`, `Subscribe`, `Acknowledge` (a future generation refused) |

Checks run: `cargo test -p nova-phone-authd -p nova-phone-feed -p nova-private-dir -p nova-polkit`, `cargo clippy …
--all-targets -D warnings`, `scripts/check-hygiene`, `scripts/check-docs` for these crates, `scripts/check-deps` (no new
third-party crates), `scripts/check-apply`.

## Defects of the first cut, fixed (2026-11-17, all of them by the user's decision)

| Defect | Fix | Proof |
|---|---|---|
| (a) A poisoned registry was silent; failures of `abandon`/`expire` swallowed | `tracing::error!` when a write fails (with the I/O error) and poisons; `warn!` on every refused change; `abandon`/`expire` log their failure (the port has no answer; the registry is poisoned and refuses every later change). The service refuses to serve a registry poisoned at start | `registry::tests::a_failed_write_poisons_the_registry_until_a_restart` (`broken()`, every change refused) |
| (b) A decision key not confirmed before a restart could never confirm | **Chosen outcome:** the decision window is on disk. After a restart the decision key of an ACTIVE registration still confirms until the registration's `until` (`Pairings::late_decision`, verified against the key the registry holds; only a `DecisionKey` body verifies under a `Decision` key). Past `until` the registration is **active without decisions for good** (`closed`, persisted), and a `Live` update with `awaiting_decision: false` says so; while open the feed carries `decision_until`. This is review 587 item 4: «active» admits, «decision-confirmed» is a separate state the feed reports; a late decision key changes nothing past its end | `registry::tests::a_decision_key_confirms_after_a_restart_until_its_end_and_then_the_feed_closes_it` (both sides of `until`) |
| (c) `Acknowledge` lived in memory | Stored in the registry file (`acknowledged`), so an idle stop keeps it; `Acknowledged` is signalled only when it grows | `registry::tests::an_acknowledgement_is_durable` |
| (d) A question stayed open when its caller left | `Reveal` and `Declare` race the answer against `NameOwnerChanged` of the caller's unique name (`while_caller_lives`): when it goes, `CancelCheckAuthorization` takes the window back at once, the answer is «no» and the offer is spent | smoke on an isolated bus (`dbus-run-session`, `--session --fake-hold`): the caller of a held `Declare` killed → log «the caller left during the question: its window is taken back», the fake person sees the question taken back, nothing declared |
| (e) A thread per call without a bound | At most 16 calls in progress (`Busy` before a thread is made), 4 open questions, 4 subscribed owners | the same smoke: 16 held calls, the 17th → `Busy: 16 calls are in progress` |

`--fake-hold` (a person who never answers until the question is taken back) exists only with `--session`, like
`--fake-allow`/`--fake-deny`.

### The unit (`session/nova-phone-authd.service`), checked against the code

- Writes: only through `nova-private-dir` under the state directory (`registry`, `registry.new`, `pending`); the
  directory and `root.key`/`owner` are made by `init` at install, never by the service. Logs go to stderr (journald).
  So `ProtectSystem=strict` + `ReadWritePaths=/var/lib/novaos/phone` suffice; the directory must exist (it does after
  install; without it the service fails closed).
- Sockets: zbus to the system bus (a path socket in `/run/dbus`) and polkit through it: `RestrictAddressFamilies=AF_UNIX`
  and `PrivateNetwork=yes` hold.
- Memory: no generated code (ring, serde, zbus), so `MemoryDenyWriteExecute=yes` holds.
- Added: `CapabilityBoundingSet=` (as root it owns its 0700/0600 files and needs no capability), `UMask=0077`,
  `PrivateDevices`, `ProtectClock`, `ProtectHostname`, `ProtectKernelLogs`, `RestrictNamespaces`, `RestrictRealtime`,
  `SystemCallArchitectures=native`, `SystemCallFilter=@system-service` (`getrandom`, `flock`, `fsync`, `renameat` and
  the `execve` of nova-envguard's one re-exec are in it). `systemd-analyze verify` accepts the file. Starting it under
  systemd is part of the integrated install, not done here.

## Known limits (stated, not hidden)

- Revoke and the feed answer the owner uid only. Another local user cannot call; the owner user's own code can (D-D:
  same-UID code is not root, and enrolment still needs the person in the protected window).
- The owner's delivery ledger (`nova-agentd/src/phone/owner/delivery_store.rs`) has its own copy of the safe walk; it
  moves onto `nova-private-dir` in the owner's slice.
- Not checked live: the system bus, activation, the `.conf` policy, the hardened unit under systemd, polkit mapping
  `nova-agentd` (a user service outside the session) to the session of the agent, the window with a person.

## What needs a system install (not done; R5, with the user's consent)

`scripts/install-phone` (in the repository, never run here) does, as root:

| What | Where | Mode |
|---|---|---|
| binary | `/usr/local/libexec/nova-phone-authd` | root 0755 |
| systemd unit (`Type=dbus`, `ProtectSystem=strict`, `ReadWritePaths=/var/lib/novaos/phone`, `PrivateNetwork`, `NoNewPrivileges`) | `/etc/systemd/system/nova-phone-authd.service` | 0644 |
| D-Bus activation | `/usr/share/dbus-1/system-services/org.novaos.Phone1.service` | 0644 |
| D-Bus policy (only root owns the name) | `/usr/share/dbus-1/system.d/org.novaos.Phone1.conf` | 0644 |
| polkit action `eu.novaos.phone.pair` (`auth_admin`, never kept) | `/usr/share/polkit-1/actions/eu.novaos.phone.policy` | 0644 |
| state: root key, registry, owner uid | `/var/lib/novaos/phone` (`nova-phone-authd init --owner UID`: the user who ran sudo, or `install-phone --owner UID`) | root 0700, files 0600 |

What it interrupts: `systemctl daemon-reload` and a D-Bus `ReloadConfig` (nothing restarts; no running service of the
user stops). The polkit agent's decoder reaches the session with the next release of NovaOS (merge → promote →
restart of the polkit agent with the session), not with this script. Nothing else needs root.

**Updates.** Once installed, the authority follows the release: `scripts/promote` replaces its files by a rename
(`scripts/refresh-root-services`, `docs/ROOT.md` step 6, #2450) and does not stop the running service. That one would
run on for as long as the owner follows its feed, so the refresh asks it to make way (`install-phone --make-way` →
`Retire`, answered only to the user the service runs as). It ends with status 75 once nothing is in progress — no
call, no open question, no pairing: an offer shown and a registration waiting for the device are waited out to their
own end, one timer — and the unit starts the installed program at once (`RestartForceExitStatus=75`), so the owner in
`nova-agentd` sees a new name owner and takes a fresh snapshot by itself. A service older than `Retire` stays until it
is stopped; the install says so.

## Not here

- The owner adapter in `nova-agentd` (R2): TLS, relaying pairing frames to `Reveal`/`Again`/`Confirm`, the feed client.
- The live check of the protected window with a person (now the user's TestFlight acceptance).
- A `RegistrySnapshot` signature: the feed is authenticated by the bus name only root may own (D-C allows it).
