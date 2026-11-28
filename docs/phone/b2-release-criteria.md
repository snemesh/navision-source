# B2: release criteria for the versioned canonical adapter contract

2026-11-17, per the user's governance clarification. A versioned canonical of the
agreed adapter (replacing the NOT-RELEASED D1 domains) is released when ALL
engineering criteria hold; no separate user decision is required for that release.
Stricter than the client import signal in `b2-authority-prototype.md`, which this
supersedes for canonical release.

1. C1 and C2 closed with evidence; every required finding (H1–H5 in the current
   matrix) closed, excluded by the operation allowlist, or recorded as an
   **accepted documented limitation** (e.g. H5 rollback without an independent
   anchor) with who accepted it and why.
2. Independent review of codec/vectors, backend and client adapter with no open
   blocker; every open high has a written disposition.
3. Provisioning: typed pairing domains with vectors, and negatives for comparison
   mismatch, pending collision, retry idempotence, rotation atomicity,
   downgrade/profile binding.
4. Apple interop: client normalises ECDSA s to low-S; real Secure Enclave/CryptoKit
   signatures verified as vectors; key access-control policy (device auth) stated.
5. Immutable source and exporter SHA (commit + generated client exports).
6. A verified isolated client fixture: the client adapter against the owner over
   the agreed transport, with negatives.
7. An explicit operation allowlist (H4 decisions excluded until reviewed).

Separate agreement of the user remains required only for: system changes or
restarts (incl. a separate UID/service for C1, the C2 promote), the real human
ceremony on the physical seat, and publication (App Store/TestFlight, public
listener, APNs).
