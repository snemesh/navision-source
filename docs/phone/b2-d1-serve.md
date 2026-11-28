# A4/A5: the D1 simulator owner fixture as a process — NOT production, NOT canonical

2026-11-17. Source commit `2216ad9ea`. Production **HOLD** unchanged; Vendor `4b454aa79`.

This is **revision 1** as handed off at `01d671331`, kept as published. Later additions (signed `Targets`,
the `control` revoke lever, media) are revision 2: [b2-d1-serve-r2.md](b2-d1-serve-r2.md).

## What runs

`scripts/check-phone-d1 --serve [--keep] [--port N] [--evidence DIR]` builds the
nova-agentd **unit-test executable** and runs its ignored helper
`phone::d1_fixture::serve::serve_fixture` in a private HOME/runtime/state/cwd.
Normal daemon builds have no D1 entry point; there is no factory, no system
listener, no service and no user state.

- Listens on `127.0.0.1` only (port 0 = any free; the actual port is in `fixture.json`).
- Each TCP connection is copied opaquely (no keys, no parsing) into the same
  reviewed owner path the backend suite uses: `Gateway::serve_any` — TLS 1.3 with
  the pinned transport SPKI and local RFC9266 exporter, signed Intent → Challenge →
  Proof → signed Result/Receipt/Stream, actual Hub actor, journal, delivery ledger.
- Allowlist: Overview, Tasks, Questions, Entries, Watch, Say. No decisions, no
  attachments (media intents come next, from 552's contract).
- Agent: World's trait fake; every Say is answered «echo: <text>» with a finished turn.
- One connection = one operation; at most 16 concurrent connections. The owner end
  of a connection must deliver handshake/Intent/Proof within 10 s (an idle Watch
  never reads through that timeout; it waits in `poll`).
- Lifetime: the fixture holds the runner's stdin; when the runner exits or gets
  SIGTERM/SIGINT it stops, and the disposable state folder is removed.

Without `--keep` the runner starts the fixture, runs `serve_probe` as a **separate
client process** that knows only `fixture.json`, records evidence and stops.

## `fixture.json` (the handoff to 541)

| Field | Meaning |
|---|---|
| `production`, `canonical`, `warning` | Always `false`, `false`, «NOT production / NOT canonical» |
| `source` | Git commit of the runner's tree (`-dirty` if uncommitted) |
| `endpoint` | `{host: "127.0.0.1", port}` — port changes per run |
| `tls` | TLS1.3, ALPN, server name, epoch, exporter label/length, fixture clock (unix 1800000000 for certificate validity), CA DER, transport SPKI DER, Ed25519 root public key, signed transport declaration |
| `owner_key` | Ed25519 owner signing key (verify Challenge/Result/Receipt/Stream) |
| `device_key` | P-256 device key incl. the PUBLIC scalar-one test private key — a software `Signer` for the simulator only |
| `binding`, `grant` | Computer/device/epoch ids and the current grant revision |
| `framing` | u32 big-endian length prefix, `MAX_FRAME` |
| `projects` | Granted projects with targets `{session, project, incarnation}`; the session with a pending question |
| `refused` | A foreign project and target the device must be refused |

Retained run: the run’s logs (not kept in the public tree) — `fixture.json`,
`serve.log`, `probe.log`, `serve-manifest.json` (source SHA, test-binary SHA-256).
The binary hash is of this build machine's test executable, for traceability only.

## Probe evidence (separate process over TCP)

Overview lists exactly the two granted projects; Tasks of project A = 3; Questions = 1;
Entries of the foreign target refused at proof; Say → signed Receipt `Accepted`; the
same delivery ID again → `Accepted` with no second admission; Watch on a signed
Timeline receives the fake agent's echo. Owner log shows each connection's outcome.
Full nova-agentd suite: 781 passed, 9 ignored (incl. the two serve helpers); strict
clippy for nova-agentd `--all-targets` clean.

## What it is not

- Not a client: A6 (UniFFI export of `nova-phone::d1_fixture::client`, simulator
  software signer through the same `Signer` port) is 541's next step on this fixture.
- No pairing/provisioning: keys and binding are fixed public vectors (B1/B4 open).
- C1/C2 unchanged and open; no physical-device property is claimed.
- The ledger has no anti-rollback anchor (see [b2-d1-integration.md](b2-d1-integration.md)).
