# `nova-phoned --relay` — the opaque relay and its C1 matrix (P5, part)

2026-11-17. Implements decision **D-E** of [b2-production-plan.md](b2-production-plan.md) for the
*confined relay* attacker of **D-D**, and the relay rows of the C1 matrix of
the trust review (not kept in the public tree). **Production HOLD unchanged:** no public listener,
no service unit, no owner adapter in `nova-agentd`; nothing here is activated anywhere.

## What it is

`nova-phoned --relay` copies the bytes of each TCP connection to the owner's door and back. It
never parses, logs or buffers beyond a copy chunk, and it carries **any** bytes: that they are
ciphertext is a property of the future TLS owner ([b2-tls-owner-prototype.md](b2-tls-owner-prototype.md)
— TLS 1.3 terminated by the owner), not of the relay.
It starts with exactly **two allowed inherited objects** besides stdio — the listening socket and
the owner's door — and reaches nothing else: no home, no session or system bus, no keys, no
socket paths. While it runs it holds its own clones of the door (reader, stopper) and, per carried
connection, the accepted TCP socket and its end of a socketpair it made itself; no other kernel
object comes in from outside (`relay-fds-only-declared-objects`, `reverse-descriptor-not-installed`).

```
nova-phoned --relay (--listen-fd N | --listen ADDR:PORT) --owner-fd N
                    [--max-connections N] [--max-unauthenticated N] [--handshake-limit-secs N]
                    [--door-limit-secs N]
```

- `--listen-fd` — an inherited, already listening TCP socket. This is the confined layout: the
  relay's cage has its own empty network namespace, so the owner (the listener's owner, in the host
  namespace) creates the listening socket and passes it in. `--listen` binds itself — tests outside
  a cage only.
- **Only 127.0.0.1 or the user's own networks** (`relay/scope.rs`, R3 of the plan): `--listen` takes a literal
  `127.0.0.1:PORT` or an address of a private IPv4 network (RFC 1918), the tailnet range 100.64/10 or IPv6 ULA
  fc00::/7 — never `0.0.0.0`/`::`, names, `::1`, another `127/8` alias, link-local or public addresses. An inherited
  listener is checked the same way with `getsockname`. Each accepted peer is checked too: a peer outside those
  networks is closed before anything is made for it. Default port of the owner's listener: **47811**. Opening it on
  this computer is the activation step (P8/R5), only with the user's permission.
- `--owner-fd` — the owner's door, a connected `AF_UNIX`/`SOCK_STREAM` socket (checked by
  `SO_DOMAIN`/`SO_TYPE`).
- **No undeclared descriptors.** Before anything else the relay lists `/proc/self/fd`; any
  descriptor above stdio that is not `--listen-fd`/`--owner-fd` is a refusal to start
  (`undeclared inherited descriptors [..]`), not something closed and forgotten.
- Its one line on stdout is `relay 127.0.0.1:PORT` for its starter; nothing else is printed.

Code: `crates/nova-phoned/src/relay/` — `admission.rs` (limits, pure), `door.rs` (door traits +
SCM_RIGHTS adapter), `config.rs` (arguments, descriptor checks), `mod.rs` (accept loop, door writer and its queue,
copiers, reaper). The old `--test-loopback` bridge (`loopback.rs`) is unchanged and still serves
`scripts/check-phone-text`.

## The owner's door

**Choice: the relay creates a socketpair per connection and passes one end to the owner by
SCM_RIGHTS over the single inherited unix stream socket.** Fixed 9-byte records, tag + u64 BE id:

| Direction | Record | Meaning |
|---|---|---|
| relay → owner | `C id` + one descriptor | new connection `id`; the descriptor is the owner's end of its byte stream |
| owner → relay | `A id` | the owner admitted `id` (TLS and its proof done): no handshake deadline any more; at or after the deadline it is refused and the connection cut |
| owner | closes its end or shuts it down both ways (abort: refusal, revoke) | the relay cuts the connection whole as soon as it sees the hang-up — **also while its write to TCP is blocked** because the client does not read: that direction writes TCP without blocking and sleeps in `poll` on room in TCP *or* `POLLHUP` on the owner's end, so cancellation never depends on the client taking bytes. The unsent rest is dropped; the client sees a closed connection (D-G). No write timeout: a slow client that reads is served as long as it reads |
| owner | `shutdown(Write)` on its end (orderly end) | the relay delivers everything already sent, however slowly the client reads, then cuts the connection; the owner's end then sees the hang-up. Caveat: if the client half-closed first, the relay's side of the pair is already shut for writing, so the owner's `shutdown(Write)` is a full hang-up and counts as an abort while the client is not reading |
| owner | closes the door (`SHUT_WR`/close) | the relay cuts every connection and exits 0 |
| owner | stops reading the door (`SHUT_RD`, or hangs) | the next hand fails at once (EPIPE) or after `DOOR_SEND_LIMIT`: the relay says why on stderr, cuts every connection and exits 1 |

The client's end of stream is passed to the owner as a half-close (the owner may still answer and
then close).

Why this and not the alternatives:

- *Owner hands descriptors to the relay* (relay asks, owner answers with an fd): the relay would
  have to accept descriptors from the door, a second kind of input to validate; a round trip per
  connection; nothing gained — the owner already decides by closing.
- *Pass the TCP socket itself to the owner* (no copying): smallest relay, but the owner process
  would then hold network sockets and carry the pre-authentication limits itself, and the relay
  would no longer be the one place that bounds unauthenticated load. Kept as a possible later
  adapter.
- *SOCK_SEQPACKET door*: equivalent framing; std has no seqpacket type, while the stream adapter
  reuses the reviewed `nova_keep::fds::send_fd` (one implementation of SCM_RIGHTS in the tree).

The relay reads the door with a plain `read`: a descriptor the owner might attach is discarded and
closed by the kernel; the relay never takes one from the door (`reverse-descriptor-not-installed`:
the owner attaches its open key file to `A` records, and it never appears in `/proc/PID/fd`).

**Never waiting on the owner in the accept loop.** A connection is accepted with both ends already
made (TCP + socketpair), so a cut can always close it; it is put into a **bounded queue** (capacity
= the pending limit) for a separate door writer. Owner ends on the relay's side — just made, queued
or in the writer's hands — are counted under the table's lock and never exceed the pending limit:
when they are at it, the next connection is refused at once (so the queue itself never overflows).
They are counted apart from the table because an end outlives its connection when the connection is
cut at its deadline while the end waits; its permit comes back, the end stays until the writer drops
it. The writer
waits for room on the door at most `DOOR_SEND_LIMIT` (10 s, argued in `door.rs`: a local owner
reads its door in microseconds, so 10 s of no room means it stopped reading, even on a loaded
machine); then the relay leaves with `owner door: the owner did not take a connection from its
door within 10 s; every connection cut`, exit 1. Leaving shuts the door both ways and the
listener, which wakes every blocked thread. A connection cut while queued is never announced. An unknown tag is ignored (a newer
owner), a torn record is the end of the door.

Both directions are traits (`door::Door`, `door::Events`); `ScmDoor`/`ScmEvents` are the adapter.
A seqpacket door or the «pass TCP itself» variant is another implementation, not a change to the
relay.

## Pre-authentication limits

The relay cannot see authentication; the owner tells it with `A id`. Until then a connection is
*unauthenticated*. Pure logic in `admission::Table` (unit tests), constants named and argued there:

| Limit | Default | Why | On overflow |
|---|---|---|---|
| `MAX_CONNECTIONS` | 32 | one person, a few devices, reconnects in flight. Room is checked before anything is made for a connection; the permit is **released by the reaper only after both copy threads were joined**, and the connection's descriptors close with that release. Budget per relay: copy threads ≤ 2 × total; descriptors ≤ baseline + 2 × total (TCP + the relay's end of the pair) + pending limit (owner ends on the relay's side: queued, in the writer's hands, just made — one count under the lock) + 1 (a TCP connection accepted and being refused; the one accept thread drops it before the next accept) | TCP closed at once, the owner never hears of it |
| `MAX_UNAUTHENTICATED` | 8 | a scanner/slowloris holds at most 8 slots | same |
| `HANDSHAKE_LIMIT` | 30 s | TLS 1.3 + owner proof is a few round trips; 30 s covers lossy mobile/VPN with TCP retransmits | both ends shut down at the deadline; the pending budget is free at once, the total permit when the threads ended |
| `DOOR_SEND_LIMIT` | 10 s | see above | the relay leaves, exit 1 |

Ids are never reused; when they run out (`u64`, practically never) new connections are refused, not
wrapped. A failed thread start cuts the connection and frees its permit.

The caller sets them (`--max-*`, `--handshake-limit-secs`). An admitted connection has no deadline
— a quiet Watch may last hours, and cutting it is the owner's decision.

Threads and wakeups (rule 2): the accept loop (`nova_child::accept::serve`, back-off on failing
`accept`), one door reader blocked on `read`, a reaper that sleeps on a condvar until the earliest
handshake deadline and **with no deadline sleeps until woken**, a door writer asleep on its queue,
and two copy threads per connection. An idle relay with no connections wakes for nothing.

## C1 matrix → how it is checked

`scripts/check-phone-relay` (no root, GPU or network beyond 127.0.0.1; touches only its own
fixtures and PIDs). Without `bwrap` it prints SKIP and exits 0 — **no C1 evidence**; the C1 gate
runs it as `scripts/check-phone-relay --strict` (or `NOVA_CHECK_STRICT=1`), where a missing `bwrap`
is a failure. The cage is the one bwrap recipe of
the phone checks, `scripts/phone_authority_fixture/cage.py`, shared with `scripts/check-phone-authority`
(each check adds only its read-only binds); the hostile helpers `denied`/`connect` are imported from
`phone_authority_fixture/probe.py`, not copied.

**How «the real binary» is established.** In the cage, `probe.py` runs first, reports, then
`execv`s `/nova-phoned` (the freshly built binary, bound read-only). `exec` keeps the pid,
namespaces, credentials, mounts and descriptors: what the probe cannot reach, the relay cannot.
The supervisor then finds the running relay among bwrap's descendants by the inode of
`/proc/PID/exe` and checks its namespaces equal those the probe reported, its descriptors, caps
and environment from the host side, and drives real traffic through it.

| C1 row (relay) | Check(s) | Result 2026-11-17 |
|---|---|---|
| no home, no `~/.local/state`, no runtime dir | `cage-no-real-home`, `-local-state`, `-runtime`, `cage-no-home-tree` (real paths, existence only) | PASS |
| key and registry unreachable, also by symlink | `cage-hidden-owner.key`, `-registry.json`, `-key-alias`; `registry-untouched` | PASS |
| no session bus / system bus | `cage-no-session-bus` (no `/run/user`, no `DBUS*`), `cage-no-system-bus`, `cage-dbus-abstract` (abstract `@/tmp/dbus-…` fixture) | PASS |
| Full door by path | `cage-full-door-full.sock` (listening fixture with the agentd socket's role); `cage-no-real-agent-socket` (the user's real `nova/agent.sock` path, existence only) | PASS |
| … by symlink, by alias | `cage-full-door-full-symlink`, `-full-hardlink`, `-proc-root-1`, `-proc-root-self`, `-proc-root-owner` (`/proc/PID/root/…`) | PASS |
| … by abstract socket | `cage-full-door-abstract` (separate network namespace ⇒ separate abstract namespace) | PASS |
| ptrace / signals to other processes | `cage-only-cage-pids-visible`, `cage-ptrace-owner-denied`, `cage-owner-signal-unreachable`, `cage-ptrace-cage-init-denied`; `cage-no-capabilities`, `cage-no-new-privileges`, `cage-nested-userns-disabled` | PASS |
| no inherited descriptors but the declared | in the cage before exec `cage-exact-fd-allowlist`, `cage-no-private-fds` (owner's open key file, Full socket, abstract and TCP fixtures, the owner's door end), `cage-fd-identities`; on the running relay `relay-fds-only-declared-objects`, `relay-fd-identities`; outside the cage `refuses-undeclared-inherited-fd` | PASS |
| no network beyond its listener | `cage-separate-netns`, `cage-host-loopback-unreachable`, `relay-net-namespace-not-host` | PASS |
| only 127.0.0.1 | `refuses-public-address` (`0.0.0.0`), `refuses-other-loopback-listener` (127.0.0.2), `relay-reports-loopback-listener`; unit tests in `config.rs` | PASS |
| door is a unix stream | `refuses-tcp-as-door`; unit tests | PASS |
| real binary in the cage | `relay-is-the-built-binary`, `relay-in-probed-*-namespace`, `relay-*-namespace-not-host`, `relay-no-capabilities`, `relay-no-new-privileges`, `relay-env-minimal` | PASS |
| end-to-end bytes unchanged both ways | `client-to-owner-bytes-unchanged` (every byte value ×4096 + 64 KiB random, then half-close), `owner-to-client-bytes-unchanged` (512 KiB random + every value), SHA-256 compared | PASS |
| pre-auth limits | `unauthenticated-overflow-closed-at-once`, `total-overflow-closed-at-once` (closed in < 1 s, measured), `owner-never-sees-refused-connection`, `idle-unauthenticated-client-cut`, `-owner-end-cut`, `cut-not-before-deadline` / `cut-soon-after-deadline` (measured from that connection's own connect, nothing else in between), `admitted-connection-survives` | PASS |
| door closes ⇒ clients cut, relay exits | `door-close-cuts-clients`, `door-close-cuts-owner-ends`, `relay-exits-cleanly-on-door-close`, `relay-prints-nothing-else`; `door-owner-stops-writing-*` (exit 0), `door-owner-stops-reading-*` (exit 1, reason) | PASS |
| no descriptor taken from the owner | `reverse-descriptor-not-installed`, `reverse-descriptor-relay-still-carries`; `owner-door-records-well-formed` (owner reassembles split records, counts descriptors apart) | PASS |
| many connections at once | `concurrent-uploads-each-intact`, `-downloads-each-intact`, `concurrent-no-cross-talk`, `concurrent-frees-everything` | PASS |

Negative starts are checked by **exit 1 and the stated reason** on stderr, not by any non-zero exit.

### Review 579 (on `917a33e5e`) → fix → proof

| # | Finding | Fix | Real binary (`check-phone-relay`) | Unit tests |
|---|---|---|---|---|
| 1 HIGH | owner closes after `A id`, silent peer: relay-in waits forever, slot/threads/FDs held | EOF from the owner cuts the connection whole | `owner-close-cuts-silent-admitted-client`, `owner-close-frees-threads-and-fds` (`/proc/PID/task`, `/proc/PID/fd` back to baseline). The pre-fix binary fails the latter (4 threads, 8 FDs held) | `owner_close_after_admission_cuts_a_silent_client_and_frees_the_slot` |
| 2 HIGH | owner stops reading: `send_fd` blocks the accept thread; pending entry has nothing to close; leave() leaves the door open | accept never touches the door; bounded queue; writer waits ≤ `DOOR_SEND_LIMIT` (poll for room, then the send); pending entries hold both ends; leaving shuts the door | `stalled-owner-queue-bounded`, `-relay-leaves-with-reason`, `-left-within-limit`, `-clients-cut`; `door-owner-stops-reading-*`, `door-owner-stops-writing-*` | `owner_that_stops_reading_fails_the_relay_within_the_limit`, `owner_that_stops_receiving_fails_the_next_hand`, `owner_half_close_of_the_door_ends_the_relay`, `door::an_owner_that_stops_reading_times_out_within_the_limit`, `door::half_closed_door_fails_the_next_hand` |
| 3 MEDIUM | late `A id` after the deadline, before the reaper, removed the deadline | `admitted(id, now)` refuses and cuts at or after the deadline | `late-admission-revives-nothing` (the timing window itself cannot be forced from outside: proven by the unit test) | `late_admission_without_reaper_is_refused_and_cut` (no `expire()` before) |
| 4 MEDIUM | expiry removed the entry before the threads ended; `next += 1` could wrap | states Pending/Admitted/Cut: pending budget freed at once, total permit at `close` after both threads; `checked_add`, `Full::Exhausted` | `churn-threads-within-total`, `churn-fds-within-budget`, `churn-returns-to-baseline` (sampled `/proc` during 3 rounds over the limits, deadline and owner cuts); `thread-start-failure-cuts-connection`, `-frees-slot`, `thread-start-recovers` (`RLIMIT_NPROC` soft limit 1 set on the relay's PID with `prlimit`, then restored) | `expiry_frees_pending_budget_at_once_but_total_only_after_close`, `ids_never_repeat_and_exhaustion_refuses`, `failed_thread_start_cuts_the_connection_and_frees_the_slot` |
| 5 MEDIUM | lax timings, any non-zero exit, owner reading whole records only | measured delays, separate deadline measurement, reasons checked, record reassembly + descriptor accounting, reverse SCM_RIGHTS, concurrent payloads | rows above | — |
| 6 | missing bwrap = SKIP, exit 0 | `--strict` / `NOVA_CHECK_STRICT=1` | the gate runs strict | — |

The churn bound is checked by sampling `/proc` every 5 ms: it shows the bound held at every sample,
not at every instant, and is **not** a proof of the peak. What proves the descriptor budget is
listed per part in round 3 below.

### Review 579, round 2 (on `4fe692637`) → fix → proof

| # | Finding | Fix | Real binary | Unit tests |
|---|---|---|---|---|
| 1 HIGH | owner closes an admitted connection while relay→TCP is blocked (client not reading): EOF never read, +2 threads +2 FDs held | `pump::outward`: TCP written with `MSG_DONTWAIT`; when full, `poll` on TCP `POLLOUT` and the owner end's `POLLHUP`; hang-up cuts at once. No write timeout | `backpressure-*` (relay with `--max-connections 1`: > 1 MiB fills every buffer, owner closes, threads/FDs back to baseline, the next client is carried). The `4fe692637` binary fails it: `6 tasks, 9 fds` held. `orderly-end-*`: 3 MiB, owner `shutdown(Write)`, client reads after 1 s — every byte arrives | `pump::owner_hangup_ends_a_blocked_write_at_once`, `pump::owner_orderly_end_delivers_the_rest_to_a_slow_client`, `owner_close_frees_the_slot_while_the_client_does_not_read` |
| 2 MEDIUM | «two FDs and two threads per permit» not strict: queued owner end, socketpair before the total check, permit freed before the thread returned | room checked before the socketpair; permit released by the reaper after joining both threads; the queued end is a separate budget bounded by the queue | `churn-threads-within-total` (≤ 2 × total), `churn-fds-within-budget` (the budget in the limits table), `churn-returns-to-baseline` | `admission` `room()` tests, `failed_thread_start_…` |
| 3 MEDIUM | `--strict` failed on an allowed race after the owner's `SHUT_RD` | the late connect may be refused, reset, closed — or, a kernel race seen 2 times in 80 runs, completed into the backlog of the listener being torn down and left ESTABLISHED at the client with no server side (`ss`: nothing on the relay's side; the relay already exited 1). None of these is a failure; required are: the existing client closed, exit 1 with `owner door:`, and nothing carried | `door-owner-stops-reading-cuts-the-existing-client`, `-relay-fails-with-reason`, `-late-client-not-carried` | — |
| 4 LOW | ambiguous lower bound of the handshake deadline | a dedicated EOF observer thread started right after the connect | `cut-not-before-deadline`, `cut-soon-after-deadline` | — |

### Review 579, round 3 (on `6e911a00c`) → fix → proof

| # | Finding | Fix | Proof |
|---|---|---|---|
| 1 MEDIUM | FD budget understated: the writer holds one owner end **outside** the queue while `hand` waits (its queue slot is free again, and after a deadline cut its permit too), and `carry` makes a new end before `try_send` — peak baseline + 2 × total + pending + 2, the docs and the churn check said + 1 | `Book::unhanded`: every owner end on the relay's side (made, queued, held by the writer) counted under the table's lock; `carry` refuses when it is at the pending limit; the writer decrements after `hand` returned (the end is closed) or after dropping the end of a cut connection. Budget is now baseline + 2 × total + pending + 1 | see below |
| 2 MEDIUM | parallel `cargo test -p nova-phoned` flaky at `ulimit -n 1024` (`TooManyOpenFiles` in a neighbour): `owner_that_stops_reading_…` kept every client it ever opened (thousands in 300 ms) | it keeps only the first `unauthenticated` clients (the only ones the relay can take) and closes the refused ones at once | 8 parallel runs in a row at `ulimit -n 1024`: 34/34 each; the `6e911a00c` tests fail 4 of 5 such runs |

What proves which part of the descriptor budget:

- **2 × total + pending, reached and counted exactly** — `relay::peak_tests` (unit tests, a fake
  `Door` that holds an end in `hand` like a stalled owner). Each count runs in a process of its own
  (the test binary again, one test, one thread), and is taken at a settled state, not sampled:
  `peak_full_table` — total − pending admitted connections, the owner stops, pending more arrive
  (one held by the writer, the rest queued): the relay holds **exactly 2 × total + pending**, the
  next connection is refused. `peak_lingering_ends` — pending connections cut at their deadline
  while the writer holds/queues their ends: permits come back, the relay holds **exactly pending**
  ends, 2 × total new connections are all refused with nothing made for them, and once the owner
  takes ends again the queued ends of cut connections are dropped and connections are carried
  again. On the `6e911a00c` code the latter fails (one end and two descriptors more).
  The test door keeps each end it handed uncounted for a moment (the relay counts it after `hand`
  returns), so a step that takes «the owner got it» for «the relay counted it» fails every time
  (#2035); a count that is off prints every open descriptor.
- **The + 1** (a TCP connection accepted while the relay refuses it) is not counted by a test: it
  exists only inside `carry` on the single accept thread, dropped before the next `accept`; by
  construction.
- **Upper bound under churn in the real binary** — `churn-fds-within-budget` samples `/proc/PID/fd`
  every 5 ms under three rounds over the limits; a sample, not a proof of the instant.

Unit tests (`cargo test -p nova-phoned`, 34): admission states, room, limits, deadlines and id
exhaustion, record codec, the SCM_RIGHTS door with its bounded wait, the owner→client pump
(abort under backpressure, orderly end to a slow client), argument and descriptor refusals, and
the whole relay in one process (bytes, overflow, deadline, refusal, owner close with and without a
reading client, stalled and half-closed door, failed thread start), and the exact descriptor peak
(`peak_tests`, each in a process of its own).

`cage-ptrace-cage-init-denied` is **auxiliary**: pid 1 in the cage is bwrap's own init, and
attaching to it is denied on build-node by Yama (`ptrace_scope` = 1). The C1 statement rests on
the PID namespace — other processes are not in the relay's view at all
(`cage-only-cage-pids-visible`, `cage-ptrace-owner-denied`, `cage-owner-signal-unreachable`).

## What is NOT proven

- **Installed layout.** The check runs the worktree build from `target/debug` under a supervisor
  that plays the owner. Who starts the relay in production, with which UID, from `/usr/lib/novaos`,
  is not built: the owner adapter (TLS door in `nova-agentd`, starting the relay on demand) is the
  owner's part of P5 and is not in this branch. «Key and registry unreachable for the user's UID on
  the installed layout» (C1, P7) stays open.
- **Real network.** Only 127.0.0.1 in the host namespace. No LAN/VPN/tailnet, no NAT, MTU, loss,
  or a device; the 30 s handshake limit is argued, not measured on a phone (that is P7/P8 on the
  device).
- **Same-UID attacker outside the cage.** The relay runs as the user's UID (bwrap's user namespace
  maps it). A same-UID process outside can ptrace or kill the relay and read the bytes it carries —
  ciphertext only once the TLS owner exists; D-D states this attacker separately
  (`nova-phone-authd` negatives).
- **The end-to-end path** cage → TLS → application proof → admission → revoke/close → release is
  not exercised: the owner here is the check's fixture, not TLS.
- **Root** («Полный доступ») is out of scope, as in D-D.
- **DoS.** A compromised relay can drop or delay traffic and flood the door with connections up
  to its limits; the owner must keep its own limits (it is the one that admits).

## What the owner adapter must do

The relay is untrusted; everything below is the owner's job and none of it exists yet:

1. **Framing**: read the door as a stream (records may split or merge), take descriptors with
   `recvmsg` and pair them with `C` records in order; a record without exactly one descriptor, an
   unknown tag or `MSG_CTRUNC` is the relay's fault — close the door.
2. **Check every received descriptor** (`SO_DOMAIN` = unix, `SO_TYPE` = stream; never a file or a
   foreign socket) and treat its bytes as hostile network input.
3. **Its own budgets**: connections, pending handshakes, memory and time per connection — the
   relay's limits protect the relay, not the owner.
4. **`A id` only after TLS 1.3 and the application proof** have succeeded for that connection;
   never before, never for an id it did not receive.
5. **Explicit end**: refuse, revoke or abort a connection by closing its end (or `shutdown(Both)`)
   — the relay cuts the TCP connection whole as soon as it sees the hang-up, even when the client
   does not read; an orderly end is `shutdown(Write)`, then waiting for the relay's hang-up.
6. **The whole path proven end to end**: cage → TLS → proof → admission → revoke/close →
   release of the relay's threads and descriptors, on the installed layout (P5 owner part, P7).

## Open questions

1. The owner adapter's half of the door protocol (`C`/`A` records) — in `nova-agentd` or in a
   separate owner process; the protocol is fixed here only as far as the relay needs.
2. Whether a `Close(id)` record is still wanted (e.g. a revoke without the owner holding the end);
   today closing the end is the one way and is enough.
3. Starting on demand: socket activation by the owner when the user turns the phone on (P8), and
   when the relay exits (door closed ⇒ exit is implemented; idle exit is the owner closing it).
4. Whether a seccomp filter is added on top of the cage (the relay needs only
   accept/read/write/sendmsg/shutdown/futex/clone): extra depth, not needed for the C1 statements.
