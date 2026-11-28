# Media capture v1: a picture of the computer, asked by the phone

Status: contract, client steps and owner adapter on branch `nova/mac-phone-shots` (placement v1 of #1899 and capture on
top of main). Built and checked on Linux (19.11): `cargo clippy -p nova-agentd -p nova-phone --all-targets -D warnings`
clean, `cargo test -p nova-agentd` 1007 passed, `scripts/check-phone-stand` 17 passed with the new end-to-end
`capture_tests` (relay → TLS → owner: sources, a window's picture, verified download, another conversation refused),
`scripts/check-hygiene` clean. Not merged, not installed, **not run against a real compositor**.

Asked by the user: the phone's «Снимок с компьютера» tiles only put words into the message («пришли снимок экрана»),
so a picture depends on the agent understanding them. The phone must ask the computer itself: what can be taken a
picture of, and a picture of one of those things, taken by the compositor. Asking the agent in words or by voice stays.

## Operations

Additive, as placement v1 was: every earlier tag keeps its bytes (`tests/d1_artifact/capture_vectors.rs`).

| | tag | fields | answer |
|---|---|---|---|
| `MediaIntent::Sources` | 12 | `target` | `MediaBody::Sources { sources }` (tag 9) |
| `MediaIntent::Capture` | 13 | `target`, `kind`, `id` | `MediaBody::Captured { kind, id, file }` (tag 10) |

`CaptureSource { kind, id, title, app, active }`; `SourceKind`: `Screen` (1), `Window` (2), `Desk` (3) — the agent's own
desk. `id` is the compositor's number of a window, never 0, and 0 for the screen and the desk. At most `MAX_SOURCES`
(64) sources, `title` and `app` at most `MAX_SOURCE_TEXT` (160) bytes, one line. The screen comes first, then the desk
when it is open, then the windows, the active one first. New refusals: `MediaError::Locked` (8), `Unavailable` (9).

`Captured.file` is a capability of the asked target, like a session's shot: `Preview` draws it small, `Download` gives
its bytes, `SayWith` puts it into the conversation as one message. `Capture` itself says nothing to anyone.
The answer is bound to the source asked (`validate::answer`).

An owner before capture v1 refuses tag 12 before its challenge; `client::media::Media::sources` then reads
`Unsupported` (after `Files` answers on a fresh connection, as `placed` does) and the phone keeps asking in words.

## The owner (`nova-agentd`, `phone/serve/capture.rs`)

- One port, `Desktop` (windows, whether the desk is open, a PNG of a source), and its adapter `Compositor` over the
  control socket (`nova_ipc::Client`: `Windows`, `Screenshot` without a path, the desk's own socket). One short
  connection a request, on the connection's thread, after the release guard's turn — never in the Hub's turn.
- The picture's longer side is at most 2560 px (`EDGE`); the screen is the active monitor, with the pointer.
- Kept in `<media>/shots/` by `MediaStore::shot`, the 24 newest of all scopes together (`SHOTS_KEPT`); an older one
  goes with its capability. Staged uploads and their limits are untouched.

## Policy — what is new and what is not

- **Right.** `Sources` and `Capture` need the registration's `say`: a device that may speak to the Dispatcher could
  already ask it for a picture in words. A reading device gets `Forbidden`. A right of its own («снимки») in the root
  authority is a possible later step; it was not added here (it changes pairing and the authority's store).
- **Locked session.** The compositor's rule is kept as it is: locked, it lists no windows and its screenshot shows the
  locker alone, so the screen and the windows answer `Locked`. The agent's desk is still offered: its pictures already
  reach the conversation through the agent's own shots. Whether a phone that proved itself should see the user's
  desktop while it is locked is the user's decision and a change of the compositor, not made here.
- **Window titles** leave the computer in the `Sources` answer, to the paired device only, inside the same channel.

## Not done

- No run against a real compositor: the `Compositor` adapter's error mapping (the words of a locked refusal, a
  minimised window, the desk's agents' socket taking `Screenshot`) is read from the code of `nova-ipc` and
  `nova-comp`, not observed. The stand uses a staged desktop.
- One monitor only (the active one); a choice between monitors needs a source per output.
- Human names of programs (`app` is the window's `app_id`).
