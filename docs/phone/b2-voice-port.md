# B2: voice port dependencies for 551 — semantic agreement, NOT wire/canonical

2026-11-17. Answers 551's semantic request (client `Modules/Voice` 66b65d3,
`docs/voice/INTEGRATION.md`). s544 owns only what the phone/Hub security boundary
needs; voice behaviour (VAD, Opus, resampling, jitter, segmentation, cursors) is
551's in the Rust core. No new conversation brain: the owner side maps everything
onto the EXISTING talk machine (`Request::Talk/QuickSaid/Unheard`, `Message::Quick`)
and nova-voxd's existing recognition/synthesis. Production HOLD; bytes come only
with the typed domains below, after review.

## Decisions (binding for both sides)

1. **Floor lease = the existing single talk holder.** The Hub already keeps one
   talk client per session (`slot.talk.client`); a later Talk replaces it, the
   desktop included. `Claim {target}` is a signed D1 intent (fresh challenge, as
   all others) → owner answers `Lease {lease: 256-bit random, target}` bound to
   binding + key_epoch + grant revision + this connection. The server is the only
   authority. The lease ends — and the phone learns it as a signed terminal
   `LeaseLost {lease, reason: released|replaced|revoked|cutoff}` on the same
   connection when the connection still exists — on: `Release {lease}`, takeover
   by another talk client (desktop or device), revoke/grant reduction/project move
   (same actor-turn cutoff as Watch, then the connection closes without promising
   the terminal), connection end. A lease is never resumed: reconnect = new Claim.
2. **Ingress format:** 16 kHz mono s16le (what voxd recognition consumes, `stt::RATE`),
   frames of 20 ms (320 samples). The phone core resamples. On the wire a frame is
   `Audio {lease, seq, codec, payload}`; codec tag 1 = raw s16le for the isolated
   fixture; Opus may be added later as another tag behind the same frame, decided
   with s544. A rejected/overflowed ingress is sent as `Discontinuity {lease, seq}`
   (never silently spliced); the owner ends the current utterance there.
3. **Backpressure:** bounded window of unacknowledged ingress frames per lease
   (owner advertises the window in `Lease`); exceeding it is a protocol error that
   ends the lease, not a queue that grows. Owner never blocks the Hub actor on audio.
4. **Egress:** 24 kHz mono s16 (the owner's existing synthesis rate). Chunks
   `Speech {lease, utterance, chunk, sample_offset, codec, payload}`, utterance ids
   unique per lease, chunk ids contiguous. The owner keeps the text ↔ sample map.
   **Pacing (17.11, with 541):** the owner sends speech at most **30 s of audio ahead** of what the phone confirmed
   by `Played` (counted from the utterance's start before the first `Played`), and one utterance after another; the
   phone's budget is 120 s unheard / 256 queued frames, so the owner stays well inside it.
   **Ingress ack (17.11):** `Ack {through}` is cumulative in order of 20 ms frame `seq`; a repeated `through` is
   harmless; the advertised window is in 20 ms frames and stays below voxd's `IN_WINDOW` (50).
5. **Played ACK:** the phone reports only whole chunks confirmed by `dataPlayedBack`:
   `Played {lease, utterance, through_chunk}`. Partial chunk = unconfirmed.
6. **Cut:** `Cut {lease, utterance, confirmed, rest: bool}` — `confirmed` is the COUNT of whole chunks heard
   (chunks from 0; none heard → 0; chunks 0..=2 heard → 3), as the contract's `Up::Cut` says; `Played.through` is
   the last whole chunk's NUMBER. The owner flushes
   what it had not sent and maps unconfirmed text to the EXISTING `Request::Unheard
   {text, cut, rest}`. Nothing infers heard words from enqueue.
7. Quick phrases: the existing `Message::Quick` reaches the phone as a stream event
   and, if spoken, the existing `QuickSaid`.

## What 551 can do now / gates

- Now, no s544 dependency: the core and adapters against fakes of exactly these
  messages (lease lifecycle, formats, window, discontinuity, played/cut).
- s544, in order (b2-extension-ports.md step 3): typed domains + vectors for
  Claim/Lease/LeaseLost/Release/Audio/Discontinuity/Speech/Played/Cut, owner side
  mapped onto Talk/voxd in the isolated fixture, independent review.
- Device/physical: mic/speaker/route behaviour, latency — iPhone only.
- Production: release criteria + HOLD lifted with evidence.

## nova-voxd side (R8, 2026-11-17, branch nova/s593)

nova-voxd now takes and gives sound over its own protocol (protocol 10,
`crates/nova-voice/src/audio.rs`, docs/VOICE.md «Звук через протокол»), so the owner maps
the phone's lease onto it with no new brain:

| Phone (decision) | nova-voxd (`nova_voice::Link`) |
|---|---|
| `Audio {seq, payload}` codec 1 | `Link::audio(seq, pcm)` → `Request::Audio {id, seq, pcm}` of a session started with `SessionOptions { source: Source::Client, utterances: true, .. }` |
| `Discontinuity {seq}` | `Link::discontinuity(seq)`: the phrase ends (`finalize`), a missing `seq` does the same |
| window (3) | nova-voxd holds ≤ `IN_WINDOW` = 50 frames; one more ends the session with `error` — the owner's window must stay below it |
| `Speech {utterance, chunk, sample_offset}` | `Link::say_within(text, voice, priority, more, Sink::Client, Some(GIVEN))` → `Event::Chunk {chunk, offset, pcm}` (24 kHz mono s16, 2400 samples); `Link::took(id, through)` for each chunk sent to the phone moves the window (protocol 11) |
| text ↔ sample map (4) | `Event::Spans [{chars, sample, exact}]` per speech |
| `Cut` (6) | `Link::hush(id)` stops the telling; unconfirmed text → existing `Request::Unheard` from the spans the phone confirmed |
