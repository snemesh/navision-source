# The activity of a conversation on the phone — additive to profile «Decisions»

2026-11-20. Code: `crates/nova-phone/src/activity.rs` (values), `src/app/activity.rs` (their encoding and bounds),
`types.rs`/`codec.rs`/`validate.rs` (tags), `app/client/{timeline,pages}.rs` (client adapter); owner
`crates/nova-agentd/src/phone/serve/{activity,redact}.rs` (the projection), `owner/run/{consume,exchange}.rs`,
`hub/phone_activity.rs`; the words of a step `crates/nova-agent/src/step.rs` (moved out of the Помощник's transcript, which
now uses it from there). Vectors: `crates/nova-phone/tests/activity/vectors.json`. Served by the owner of profile
«Decisions» (the production owner); the owner of canonical profile 1 refuses all of it before a challenge.

The person's requirement: «the phone should show what is happening on the computer. It is a second pair of eyes.»
Until now the conversation on the phone was text only (`phone/projection.rs`): while the window said «$ git push … && gh pr
create …» and waited for an approval, the phone said «Идёт ответ», and the person had no way to know the Dispatcher was
waiting for them.

## 1. Tags (allocation in [`b2-app-candidate.md`](b2-app-candidate.md#tag-allocation))

Every earlier frame keeps its bytes (`scripts/check-phone-activity-compat`). The text projection, `Entries` (4) and
`Watch` (5) are unchanged and stay text only: an owner never puts activity there, and the codec refuses it there
(`validate`: an `Entries` answer or a `Watch` stream with activity is no answer). A phone of an earlier revision never
asks for activity and never sees a new tag; an owner of an earlier revision decodes none of the new intents (`unknown
operation`) and ends such a connection before its challenge — the client then falls back to `Entries`/`Watch`.

| Tag | Intent | Fields | Answer | Right |
|---|---|---|---|---|
| 30 | `Activity` | target, after, page | `Result::Activity` (30): the layout of `Entries`, paged (read kind 7) | read |
| 31 | `WatchActivity` | target, after, budget | the stream of `Watch`, its entries with activity | read |
| 32 | `DecisionsAt` | project, page | `Result::DecisionsAt` (32): `Dated { card, at }` in the order of `Decisions`, paged (read kind 8) | decide + decision key (as `Decisions`) |

Content (inside an `Entry`; tags 1–5 are the text projection's and unchanged):

| Tag | Content | Fields | Bounds |
|---|---|---|---|
| 6 | `Step` | call, kind `StepKind`, text | call 1–256 bytes, no control characters; text one line, 1–512 bytes |
| 7 | `StepEnded` | call, ok | |
| 8 | `Asked` | item, kind `AskKind`, text, open | item as a card's item; text 1–512 bytes |
| 9 | `Settled` | item, how `Settlement` | |
| 10 | `Note` | kind `NoteKind`, text | text 1–4096 bytes |
| 11 | `Stalled` | — | |

| Value | Encoding |
|---|---|
| `StepKind` | u8: 1 command, 2 read, 3 edit, 4 search, 5 web, 6 tasks (a tool of the Dispatcher or of subtasks), 7 NovaOS, 8 subagent, 9 other |
| `AskKind` | u8, the card kind's numbering: 1 approval, 2 question, 3 archive ask, 4 questions |
| `Settlement` | u8: 1 allowed (a question: answered), 2 allowed for the session, 3 denied, 4 withdrawn |
| `NoteKind` | u8: 1 updates (what the service or another session told the agent) |
| `Dated` | card (the `Card` of `Decisions`, unchanged), at i64 (Unix ms, ≥ 0; 0 when the journal in memory no longer holds the entry) |

## 2. What the phone sees, and where it comes from

One phone entry per journal entry, as the text projection: an entry with nothing to show is `Withheld`, so every seq
exists and the stream's boundary can be proven. Order is the journal's.

| Journal | Window (`nova-brain-app`) | Activity |
|---|---|---|
| a tool call starts | its card with `steps::label` | `Step { call, kind, text }`: the same `nova_agent::step::label` («$ git push …», «Прочитать ~/x», «Найти «q»», «Поставить задачу «…»»), a subagent by what it was asked to do |
| the agent's bookkeeping (`ToolSearch`, `TodoWrite`…) | hidden (`steps::hidden`) | `Withheld` (the same `step::hidden`) |
| a tool call ends | ✓ or ✗ on its card; output a click away | `StepEnded { call, ok }`, no output |
| an approval or a question (`Event::Approval`) | its card where it was asked | `Asked { item, kind, text, open }` — the card's item; the entry's seq is the card's revision, its `at` when it was asked. `open`: still pending when the owner sent it |
| `Item::Answered`, `Event::Withdrawn` | the card with its answer | `Settled { item, how }` |
| the service's or another session's message (`source`: updates, train, peer…) | the compact note | `Note { Updates, text }` |
| `Event::Stalled` | live line «Нет вестей от агента» | `Stalled` |
| the person's words, the agent's words, turn started/finished | as now | as the text projection (`User`, `Text`, `TurnStarted`, `TurnFinished`); the Dispatcher's «[молчу]» is withheld, as the window hides it |

`open` is decided by the owner: an approval recorded after the Attach that serves the read or the stream was asked live
and waits; one recorded before waits only if the Hub's `Attached` reply still names it pending. So an approval settled
while the phone was away, or one a restart dropped without an `Answered` entry, does not show as waiting.

### Turn states

| State | Activity |
|---|---|
| working | `TurnStarted`, then steps and words |
| **waiting for the person** | `Asked { open: true }` — an explicit event at the point it was asked, until `Settled` of the same item or the turn's end |
| no news | `Stalled`, until the next step or words |
| ended | `TurnFinished { ok }` |

The phone keeps the set of items asked and not settled since the turn began: non-empty means «waits for you». It needs
no polling of `Decisions` for this: the stream says when it begins and when it ends.

## 3. What is masked and what is never sent, and why

The text-only rule came from the text transport (`text-v1.md`): «Tool arguments, paths, approvals, files and unknown
journal items are withheld… structural PC paths and credentials are omitted», and from H4 of the trust review: a read-only
question must not turn into an answer capability. Its reasons, one by one:

- **Approvals.** H4 is about *answering*. `Asked` is a read: it names the item, it answers nothing. An answer is still
  only `Decide` over the owner's live card under the decision key (`b2-decisions.md`); the activity carries no card digest
  and no option to sign. H4 is untouched.
- **Credentials in command lines** are a real reason, and they are masked. Every line of activity goes through
  `phone/serve/redact.rs`: first the desktop's own redaction of what leaves the journal (`hub::masked`, «Охрана»'s gitleaks
  patterns, as the handoff and the summary mask it: «ghp_…abcd»), then the forms a command line passes a secret in that
  the table misses — `Authorization: Bearer …`, a password in a URL (`https://u:p@host`), `--password`/`--token`/`--api-key`
  flags, `…TOKEN=`/`…PASSWORD=`/`…API_KEY=` assignments, masked the same way. A variable (`$GH_TOKEN`) names no secret and
  stays. A command is shown by its first line only, as the window shows it; a heredoc's body is never sent.
- **Paths** are shown as the window shows them, `~/…` for the home folder. The paired device is the person's own,
  granted this project; the text projection already carries what the agent writes about these files, and the card of an
  approval already carries the whole command. Nothing in the trust review makes a path a secret; it was a property of the
  minimal text transport, not a finding.
- **The card stays whole** (`b2-decisions.md`): what the person signs must be exactly what the computer asks, unmasked.
  The activity's line is masked; the card of the same item is not. Both are owner-signed and go only to a registered device.

**Never sent**, by design: a step's output (`ToolOutput`, `ToolFinished.output`), a file's contents or an edit's diff (an
edit is «Изменить ~/path»), the agent's thoughts, a subagent's own steps and words, screenshots and pictures (they have
their own media path), the failure text of a step (it is read out of the raw output).

**Not projected in this revision** (the window shows them; each can come later as a new content tag): «Охрана»'s
findings, the autopilot's record (its words are built in `nova-brain`, which the service does not link), a handoff to
another CLI, a repeat's run mark and the mark «Лимит сбросился», an installed package's note, the plan, the error text of a
failed turn (the phone gets `TurnFinished { ok: false }`).

**The quick voice's fillers** («Так, сейчас гляну…», `Item::Quick`) are not sent: the window does not show them
(`ui/transcript/rows/entry.rs`: «heard, not written»); the phone in a talk hears them already.

## 4. Client adapter

`Timeline::activity(target)` watches with `WatchActivity` (`Timeline::new` stays `Watch`); `walk(Activity)` →
`Items::Entries`; `walk(DecisionsAt)` → `Items::DatedCards(Vec<(Offered, i64)>)`, cards `decide()` takes. The verifier
refuses activity on a text `Watch` and in an `Entries` answer.

## 5. Checks

- `cargo test -p nova-phone --features contract`: `tests/activity` (13 positive documents, 14 negatives each refused for its
  stated reason, tags, answer binding), `tests/d1_client/activity.rs` (the timeline asks `WatchActivity`, a text timeline
  refuses activity, dated cards come out with their time).
- `cargo test -p nova-agentd`: `phone::serve::activity` (a command approval with its line and pending state, an answer
  settles it, steps in order in the window's words, no output, a line's bound and its secrets), `phone::serve::redact`,
  `phone::owner::admission` (profile 1 serves none, activity is a read, dated cards need the right to decide).
- `scripts/check-phone-stand`: `run::activity_tests` — a command waits for approval on a task: read where it was asked,
  the card with the same seq and time, allowed from the phone, `Settled` on the watch of activity, the text read unchanged;
  profile 1 serves none.
- `scripts/check-phone-activity-compat`: the released contract the phone vendors (052103264) decodes every earlier frame as
  before and refuses each new tag.

## 6. Release to the phone

As [`b2-manage.md`](b2-manage.md) §6: after the merge the revision of main is exported (`scripts/phone-export REV`), its
`signal_sha256` written in a RELEASE section of [`b2-staging-handoff.md`](b2-staging-handoff.md), and the client imports it.
Then the phone: watches with `Timeline::activity` (falling back to `Timeline::new` when the owner ends the connection
before its challenge), draws `Step`/`StepEnded` as the window's step lines, places a card at the `Asked` of its item (the
entry's seq is the card's revision), keeps «ждёт вас» from `Asked { open }` until `Settled` or the turn's end instead of
polling `Decisions`, and orders «Вопросы» by `DecisionsAt`'s `at`.
