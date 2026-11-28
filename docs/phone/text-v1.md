# Text v1 — isolated test transport

Canonical Rust types: `crates/nova-phone/src/lib.rs`; request examples:
`crates/nova-phone/samples/v1/requests.jsonl`. Swift consumes Rust via UniFFI, not JSON.
JSON-lines, UTF-8; every response echoes the request's string `request_id`.

1. hello(protocol=1) → welcome(protocol=1); mismatch → protocol.
2. auth(device_id, capability) → authenticated; absent/revoked/mismatch → unauthorized.
   Synthetic capabilities only; registry is owned by the server, never authority from a request.
3. overview → overview(projects[{id,name,sessions[{id,title,dispatcher,state}]}]).
   Existing sessions only; never call Dispatcher just to read.
4. entries(project,session,after) → entries(project,session,entries,last_seq).
5. watch(project,session,after) on a dedicated connection → watching then entry events,
   all with the watch request_id. Replay and live events; replace entries by seq, do not
   concatenate repeated text snapshots. Close the connection to cancel/detach.
6. say(project,session,text,client_msg_id) → accepted(project,session,client_msg_id).
   Accepted means journal/queue admission, not completion. Watch receives the actual answer.
   Retry the SAME client_msg_id and payload; changed payload → conflict.
   An uncertain crash boundary → uncertain, never automatically launch another turn.

Entry: {seq,at,type}; at is Unix milliseconds. Types: user{text}, text{text},
turn_started, turn_finished{ok}, withheld. Tool arguments, paths, approvals, files and
unknown journal items are withheld. Text is the user's/agent's own content and can of
course contain paths written in prose; structural PC paths and credentials are omitted.
Unknown operations → unsupported; malformed request → invalid_request. Other errors:
forbidden (scope), unavailable (backend). Unknown response/error types must fail closed.

No production door, TLS, internet listener, pairing, approval proof, files or voice.
Only explicit --test-loopback, 127.0.0.1, explicitly supplied isolated agent socket.
SSH reverse forwarding must bind loopback on both machines. No service installation.

Design reference: Matrix client-server transaction identifiers scope idempotency by
sender and destination and return the original result on retransmission:
https://spec.matrix.org/latest/client-server-api/#transaction-identifiers .
We keep the deduplication at the agentd queue owner, never in the TCP proxy.

## Implementation and reproducible checks

`cargo build -j 4 -p nova-agentd -p nova-phoned`

`scripts/check-phone-text` creates a private temporary HOME, cwd, runtime, config
and agent state, registers only `scripts/fake-acp-agent`, and removes all real
CLI programs from PATH. It creates two synthetic projects through the existing
local API; the phone overview only reads those existing Dispatchers. The phone
never calls Dispatcher/Configure/Create. Real models and desktop tools are unused.

For a simulator: `scripts/check-phone-text --serve`. It announces a fixture.json
with endpoint/device/capability/project/session/message/expected_response and
synthetic_device=true. Keep that process alive until the client completes.
SIGTERM cleans up only its child processes. `--keep` first runs the checks,
including isolated service restarts, then retains the same fixture.
Use a fresh client_msg_id for each new test message; retain it across retries.

Only agentd validates the synthetic registry, on requests and before each outgoing
journal frame. No active frame is sent to a revoked device. Idle connections are
not proactively disconnected on registry edits; their next request/frame fails.
The registry is test-only plaintext, has no production cryptographic guarantee.
The proxy canonicalizes nova-phone Request values, preventing arbitrary local
agent wire operations from being forwarded even if misconfigured.

Agentd receives typed nova-agent Request/Message through its actor, checks project
membership there using the existing projects::member rule, and invokes existing
Attach/Detach/Say(Follow::Queue). A phone subscriber gets full text snapshots;
local window clients keep the original delta contract. Cancellation shuts down
both directions and removes the actor subscriber. Queue bytes are released as
the phone reader drains them; the existing agentd backpressure budget applies.

Dedup lives with the agentd journal/queue owner: compatible journal envelopes
`{phone_delivery:{device,project,session,client_msg_id,text,accepted,bound}}`.
Older readers skip these, like existing `held` envelopes. New receipt fields use
serde(default). The session's existing writer serializes intent fsync before Say,
queue metadata before acceptance, and receipt fsync after admission. A durable
pending intent is never retried into a second turn. Before accepted, the worker
checks that the exact delivery identity reached disk in Item::User.delivery or
Queued.delivery (not just the writer's error retry memory). Identity is assigned
by the authenticated server door and carried atomically with the existing Say
path, through queue/steer/profile hold/journal; local messages default to None.
Matching text, seq or queue position never proves phone admission. Receipts from
the earlier text-matching implementation lack bound=true and return uncertain
on retry, even if they previously said accepted. Historical after_seq/after_queue
fields remain readable but have no authority. Keys persist as long as the session journal; no
arbitrary key expiry window. Lookup streams the journal on the connection thread,
so CPU/disk work grows with journal size and does not block the hub actor. An
index can be added later without changing the admission semantics.

Unsupported approval/file operations are rejected before any agent handler. This
is fail-closed coverage, **not** implementation of signature/stale approval proof,
blob transfer, or production replay protection. Capability replay is intentionally
possible on trusted isolated loopback; security review must replace this registry
and transport before any production door or internet listener exists.

## Revocation scope verified in the test transport

The check opens an idle Watch after the last journal seq, revokes its registry
record and confirms a control request is denied. A nonblocking socket peek then
confirms the idle Watch has neither data nor EOF: there is **no immediate idle
socket revocation**. Once a local journal event arrives, Watch responds unauthorized
and closes without exposing that entry. This is event-time authority enforcement
for the isolated synthetic transport, not production instantaneous revocation.
