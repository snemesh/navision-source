# Actual owner-terminated TLS prototype — isolated, not canonical

2026-11-16. Follows `d84a19bec` and reviewed semantic D1. **Production HOLD;
client Vendor `4b454aa79`; H4 unsupported. No canonical freeze/release signal.**
The implementation is entirely `nova-phone/tests/tls_owner*` with dev-dependencies.
It performs actual TLS handshakes and kernel-socket IO; it is not a TLS state
reference model. It does NOT connect TLS to Hub admission, registration, Say or
owner/device application signatures. Those integrations remain open.

## Reviewed library and certificate policy

Select the already-locked `rustls =0.23.46`, explicit ring provider, std and no
default provider features. `rcgen =0.13.2` creates certificate fixtures from fixed
publicly disclosed Ed25519 seeds, never generates identity keys. No dependency
versions were upgraded. The `tls12` dev feature exists ONLY to construct an actual
TLS1.2 downgrade peer; every adapter config explicitly selects TLS1.3 only.
Normal `nova-phone` dependencies/API remain serde only; Rustls/rcgen are not a
production/client factory or new Vendor wire. `default-dependencies.log` retains
the normal dependency graph.

Client wraps `WebPkiServerVerifier` using ONLY the explicit public fixture CA.
Standard chain signature, serverAuth EKU, SAN name and certificate validity checks
remain in place. Both TLS signature-verification methods and supported schemes
are delegated unchanged to WebPki. After standard certificate acceptance, parsed
full DER leaf SPKI must exactly equal the independently pinned public SPKI. There
is no accept-any cert/signature assertion, system Web PKI fallback or trust based
on hostname/address alone. A renewed leaf with the same SPKI still must pass all
standard policy; a valid leaf under the same CA with another SPKI fails.

Before client config creation, a separate signed fixture declaration must match
the pinned RFC8032 owner root, exact NOT-CANONICAL header and exactly one ordered
purpose/profile/epoch/SPKI set. Root signature is checked first; expected purpose,
profile, epoch AND SPKI come from independent fixture context, not from the supplied
document itself. Extra/duplicate fields and altered signature/root are rejected.
The declaration is generated and deterministically signed during each test run;
it is NOT a retained production preimage/vector. Only its public checksum/signature
checksum are retained as evidence. No R0 code or bytes are imported/extended.

Certificates use disclosed RFC8032 test seeds (and another explicit public test
seed for an adversary), fixed serials/dates and a test-only fixed validation clock.
The certificate issuer and owner endorsement root are distinct roles. There are
no real machine/device identities, live private keys, keychain access, client
certificates or hardware-backing claims. TLS ephemeral randomness/session secrets
are naturally needed for real TLS and discarded; key logging and secret extraction
are explicitly disabled. No secrets/exporter values are printed by the checks.
No CRL/OCSP service, production wall-clock policy or transport-key provisioning is
established by these fixtures.

Primary API/RFC references supporting this selection:
[rustls 0.23.46](https://docs.rs/rustls/0.23.46/rustls/),
[WebPki verifier](https://docs.rs/rustls/0.23.46/rustls/client/struct.WebPkiServerVerifier.html),
[exporter API](https://docs.rs/rustls/0.23.46/rustls/struct.ConnectionCommon.html#method.export_keying_material),
[RFC 9266 §§2,4.1](https://www.rfc-editor.org/rfc/rfc9266.html#section-2).
Independent source review covers the selected API/configuration and delegation;
it is not a repository-wide vulnerability scan or proof that the dependency has
no undiscovered defects.

## Actual transport, local exporter and lifecycle

Two Unix socket pairs connect client — opaque relay — trusted-owner TLS endpoint.
No TCP/Unix listener is created. Relay functions get only sockets and a bounded
wire capture, never TLS configs/keys/decryption or application parsers. Both relay
directions copy bytes on blocking reads and half-close on EOF; endpoint Drop shuts
its socket on every success/error path. Relay runs in threads of the test process,
NOT a separate security-confined process. C1/process isolation remains unproved.
Wire capture contains TLS records, including visible handshake metadata; the
fixture payload marker does not occur in that capture.

Strict endpoint configs disable client session caching/resumption, server stateful
session storage, stateless tickets, TLS1.3 ticket issuance, early data, key logging
and secret extraction. No PSK/pooling/session-reuse API is offered. Before deriving
any binding, both endpoints require completed handshake, negotiated TLS1.3, exact
fixture ALPN profile and `HandshakeKind::Full`; accepted early data is rejected.
Both call their OWN rustls `export_keying_material` with exactly 32 output bytes,
label `EXPORTER-Channel-Binding` without NUL and `Some(empty)` context. Export before
Finished fails. Different label/context or fresh connection produces another
binding in the actual tests. A forwarded value is never used as the local source.

Exactly one consuming `client_probe(self)` / `owner_probe(self)` owns a fresh
connection for Intent OR Ceremony fixture mode; the latter is NOT real pairing
or human confirmation. Owner first sends its locally derived exporter as a small
TLS-protected probe. Client compares it to its own exporter before sending one
bounded fixture payload containing mode/local exporter/marker. Owner compares to
its own context before increasing a fixture acceptance counter and replying.
After the result both peers exchange close_notify and close physical sockets.
Missing close_notify/abrupt EOF cannot count as successful completion. A pipelined
second probe never creates a second acceptance; ordinary retry uses a fresh TLS.

These probes are deliberately unsigned transport diagnostics, NOT D1 application
messages, owner challenges, device proofs, registrations or a new codec/vector
artifact. Counter `effects` means accepted fixture probe, never Dispatcher/Say
admission. Low-level access in attack tests deliberately bypasses normal consuming
methods; it is not a public production API.

Rustls can buffer plaintext via `writer()` before handshake. Adapter send refuses
that operation before readiness and closes the socket WITHOUT invoking that writer.
A separate adversarial test deliberately bypasses the adapter and shows buffered
unbound plaintext cannot reach the fixture consumer. Library 0-RTT settings alone
are not presented as an application-readiness gate.

## Actual negative cases and retained limitation

| Boundary | Actual test evidence |
|---|---|
| Root endorsement | Correctly signed wrong purpose/profile/epoch/SPKI, wrong expected epoch, wrong root/signature, duplicate/extra fields rejected before channel creation |
| TLS identity | Same CA/wrong SPKI; matching SPKI with wrong SAN, expired/future leaf, client-only EKU or untrusted CA rejected before consumer |
| Proof of transport key | Forged TLS CertificateVerify rejected despite valid chain and endorsed SPKI |
| Protocol | TLS1.2-only peer and wrong ALPN rejected; no fallback |
| Binding | Local client/owner exporters equal; fresh reconnect differs; old/zero exporter, wrong label/context and forwarded substitution rejected |
| Early app data | Pre-Finished exporter/readiness refusal; raw plaintext before TLS and adversarial rustls pre-handshake buffer rejected |
| Real PSK/0-RTT attempt | Hostile peer obtains real ticket from permissive fixture server; next captured ClientHello actually offers PSK (41) and early_data (42); strict owner uses full handshake, does not accept/deliver early data; only subsequent fresh probe accepted |
| Lifecycle | Normal close_notify on both ends, abrupt owner EOF fails even after OK payload, pipelined second intent never accepted twice |
| Relay termination | Two actual TLS sessions have distinct exporters; forwarding owner probe or replacing only one side fails with zero probe acceptance |

Important counterexample is RETAINED AS A PASSING LIMITATION TEST: a terminating
relay deliberately given the publicly known pinned fixture transport private key
can rewrite BOTH unsigned probes and make one fixture probe pass. Exporter equality
alone cannot authenticate device/application intent against such a key-owning
terminator. A terminating relay without that key fails the SPKI/key proof;
full signed owner/device integration is still required. Do not label these tests
as protection of Hub/Say against a compromised owner/transport key. No confidential
project data or operation is exposed by this probe.

## Reproduction and evidence

```
scripts/check-phone-tls --evidence target/check-phone-tls
cargo test -j 4 -p nova-phone
cargo clippy -j 4 -p nova-phone --all-targets -- -D warnings
cargo build -j 4 -p nova-phone --lib
cargo tree -p nova-phone --edges normal
scripts/check-hygiene
```

Runner builds the test artifact with at most four jobs, then executes that exact
binary in private HOME/runtime/config/state/tmp/cwd. It retains test output,
public fixture checksums, binary/source hashes and an explicit non-release manifest.
Read/write watchdog is test-only (10 seconds for immediate local synthetic TLS),
not a production handshake/task deadline. Capture is bounded at 128 KiB. Every
relay thread is joined and every unnamed socket dies with its owner/test process;
no background fixture/listener/service remains. No production service, PAM,
physical seat, install or user desktop is touched.

the run’s logs (not kept in the public tree) holds execution and independent review. Checks use rustls on
both ends; OpenSSL/Apple interoperability is not claimed. Existing contract and R0
research tests still pass. Workspace-wide strict clippy is not claimed.

## Updated matrix and next executable boundary

| Gate | Evidence now | Still open |
|---|---|---|
| C1 | Opaque socket relay gets no TLS config/key | Actual process/deployment confinement and owner/importer/control/key authority |
| C2 | No ceremony/system/physical work | Human provenance remains a separate protected-input scenario and decision |
| H1 transport | Reviewed library/certificate policy and actual pinned TLS13/local-exporter mechanics | Production certificate/key provisioning, registry epoch binding, complete typed codec and signed owner/device integration |
| H2 | Previous actual Hub scope/revoke/reduction gates unchanged | TLS proof-to-Hub binding and exact signed admission, full-binding dedup lookup remain absent |
| H3 | TLS connection lifecycle and exporter replay/termination negatives | Authenticated D1 stream frames/cutoff/resume continuity and verified client adapter |
| H4 | No operation added | Unsupported |
| H5 | Previous isolated durable store evidence unchanged | Independent rollback anchor, production budgets/recovery/compaction/fairness; TLS tests add no rollback detection |

Next step is a SEPARATE reviewed D1 typed codec/vector artifact with purpose/key-ID/
algorithm domains and complete typed intents/results/cursors/streams, then actual
signed owner/device proof integration against these local TLS exporters. It must
include target-independent full-binding delivery lookup and negatives that prevent
both-side rewrite, not promote unsigned probes or extend R0. No bytes are handed
to client541 in this step. A reviewed canonical/client fixture can follow only the
prior full gate/review conditions ([release criteria](b2-release-criteria.md)).

No physical gate blocks that next engineering step. If C2 testing later becomes
necessary, a concrete native physical scenario must be prepared separately; this
prototype neither runs it nor substitutes fixture mode Ceremony for a human.
HOLD/Vendor `4b454aa79` and the no-rollback-detection-without-independent-anchor
limitation remain unchanged.
