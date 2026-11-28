# The Dispatcher's mode and the task actions from the phone — additive to profile 1

2026-11-19. Code: `crates/nova-phone/src/app/manage.rs` (values), `types.rs`/`codec.rs`/`validate.rs` (tags),
`app/client/{mode,task}.rs` (client adapter); owner `crates/nova-agentd/src/phone/owner/run/{mode,task_action}.rs`,
Hub `crates/nova-agentd/src/hub/phone_manage.rs`. Vectors: `crates/nova-phone/tests/manage/vectors.json`. Served by the
owner of profile «Decisions» (the production owner); the owner of canonical profile 1 refuses all of it before a
challenge. Nothing here is released to the phone until an export names a revision of main (see the last section).

Before this the phone could neither switch the Dispatcher's permission mode nor act on a task: the contract had no such
intents, `Hub::phone` takes only Attach, Detach, Say without files, Talk, Unheard and QuickSaid, and it still does —
every action below goes through its own narrow Hub method, never a wider request allowlist.

## 1. Tags (allocation in [`b2-app-candidate.md`](b2-app-candidate.md#tag-allocation))

Every earlier frame keeps its bytes. Records are positional: fields in the order below, nothing optional at the end
of an existing record (lessons, «Агенты»: placement v1). An owner of an earlier revision decodes none of the new tags
(`unknown operation`, `result tag`, `purpose`) and ends the connection before its challenge; a phone of an earlier
revision never sends them.

| Tag | Intent | Fields | Answer | Proof | Right |
|---|---|---|---|---|---|
| 21 | `Mode` | target | `Result::Mode` (21) | request key | read |
| 22 | `SetMode` | target, from `Mode`, to `Mode`, message `[u8;16]` | `Receipt` | request key (an older phone's `ActionProof` is still taken, §3) | say |
| 23 | `TaskList` | project, page | `Result::TaskList` (23), paged (read kind 6) | request key | read |
| 24 | `Archived` | project | `Result::Archived` (24) | request key | read |
| 25 | `Archive` | target, message, with_work `bool` | `Receipt`, or `Result::AtWork` (25) | request key (an older phone's `ActionProof` is still taken, §3) | say |
| 26 | `Restore` | target, message | `Receipt` | request key | say |
| 27 | `Snooze` | target, message, until `Option<u64>` (Unix ms) | `Receipt` | request key | say |
| 28 | `Stop` | target, message | `Receipt` | request key | say |
| 29 | `Rename` | target, message, title (1–1024 bytes, not blank, no control characters) | `Receipt` | request key | say |

| Value | Encoding |
|---|---|
| `Mode` | u8: 1 `ask` «Спрашивать», 2 `auto` «Автономно», 3 `accept_edits` «Принимать правки», 4 `plan` «План», 5 `reviewed` «Авто» — the order of `nova_agent::Autonomy` |
| `Result::Mode` | target, mode, offered `Vec<Mode>` (non-empty, each once, in the window's menu order `Autonomy::MENU`: reviewed, ask, accept_edits, plan, auto, filtered by the CLI's `modes()`; ACP has no `reviewed`) |
| `TaskRow` | task (the `Task` record of `Tasks`, unchanged), snoozed `Option<u64>` (Unix ms, > 0). `Result::TaskList`: project, rows ordered by task, page info |
| `ArchivedTask` | target (the closed session's incarnation, computed as `Targets` computes an open one), title, closed_at u64 (Unix ms). `Result::Archived`: project, tasks the latest first, then by session, at most 100 |
| `Working` | session u64, title, why u8 (1 turn, 2 waits for the person, 3 repeats, 4 resumes after a limit). `Result::AtWork`: target, going u32 (sessions in the tree, the task included), working (1..=going, each once) |
| `ActionProof` (purpose 9, role Decision) | challenge, action = SHA-256(`NAVISION-CONNECT-ACTION\0` ‖ the intent's bytes). Sent by phones of contract 052103264 for `SetMode` and `Archive`; still taken for those two (§3), sent by no later client |

`SetMode`, `Archive`, `Restore`, `Snooze`, `Stop` and `Rename` carry a delivery id in the dedup namespace of `Say` and
`Decide` (one id names one row of the owner's ledger whatever the intent). Their receipt is bound to the exact intent
through the delivery digest; `Result::AtWork` answers only an `Archive` without `with_work`.

## 2. The Dispatcher's mode

- **Read.** `Mode { target }` of a Dispatcher session of the target's project (`phone_member`, the incarnation guard)
  answers the mode in force and what its CLI offers. Any other session is a signed `Forbidden`.
- **Switch.** `SetMode { target, from, to }` is what the person's one click in the window's mode menu does: the desktop
  switches it at once and asks nothing more, so the phone asks nothing more either — it is proven by the request key and
  needs the right to write, as a message or a task action (§3). The owner: (1) in an actor turn under the release
  guard reads the mode (a repeat of a switch made answers from the ledger here); not a Dispatcher → `Forbidden`; `to`
  not offered → `InvalidRequest`; **a stale `from` → `Conflict`** (the freshness rule of cards); (2) reserves the
  delivery durably; (3) checks again and switches in one turn through `Hub::phone_mode` → `configure(id, None, Some(to))`,
  the window's own path: crossing «Без вопросов» stops an idle agent so that the next message starts it with its new
  hands (`dispatch_access::restarts`), any other switch the running CLI takes; (4) accepts only after the session's
  description on disk names the new mode (`serve::hub::persisted`), else `Uncertain`.
- Not opened: `Configure` stays outside `Hub::phone`; a model, an effort or another session's mode cannot be set from here.

## 3. Task actions

The desktop task menu (`nova-brain-app/src/ui/chat_menu.rs`, `window/chat_menu.rs`) through the window's own requests:

| Phone | Hub | Note |
|---|---|---|
| `Archive { with_work }` | `CloseTree { id, with_work }` | a tree at work without `with_work`: `Result::AtWork`, nothing archived **and nothing reserved** — the phone asks the person and sends `with_work: true`, with the same message id if it likes |
| `Restore` | `Reopen { id, report: false }` | the task comes from `Archived`; an archived task of another project is `Forbidden` |
| `Snooze { until }` | `Snooze` | `None` brings it back; a time not ahead is refused by the Hub (`Conflict`, nothing done); the list shows it in `TaskRow::snoozed` |
| `Stop` | `Interrupt` | |
| `Rename { title }` | `Rename` | the Hub collapses spaces as for the window |

Left out on purpose: «Проверить и закрыть» and its review subtask (the wire says only the user's own windows may ask
them, `Request::CloseCheck`), «Удалить навсегда» (a Dispatcher's tasks are archived, never erased from a phone).

Only a task (a chat session) of the target's project: another project's task is refused at admission (not granted)
or by the guard (not a member), a Dispatcher or a voice is a signed `Forbidden`. Admission order of each action, as for
`Decide`: check in a guarded turn → the ledger's earlier outcome of this intent → reserve → check again and act in one
turn (the user's door, `Hub::phone_task`/`phone_restore`) → accept once the stored description holds the change
(archived, open, snoozed, renamed; a stop changes nothing stored). `Archive` and `Restore` name a session that is closed
after or before them: the release guard does not demand it open (`guard::open`), their consumer checks it in its own
turn as the guard would, so a repeat of an archive done is answered from the ledger. Outcomes: `Accepted`; `Conflict`
— gone, archived or brought back elsewhere, or refused by the Hub with nothing done; `Uncertain` — unknown, repeat with
the same id.

Rights (`owner/admission.rs` `permitted`): `SetMode`, `Archive`, `Restore`, `Snooze`, `Stop` and `Rename` need `say`
(the person's ordinary word to their work, as a message is) and are proven by the request key's ordinary `Proof`; the
reads need the project only. No new right and no change of the authority (`nova-phone-authd`) or of pairing.

**Why no decision key here.** The phone mirrors what the computer asks and invents no prompt of its own. On the desktop
the Dispatcher's permission mode and «В архив» are one click each, with no confirmation and no further proof; the only
question an archive asks is the window's own when work runs in the tree (`window/archive_work.rs`), and the phone asks
it too (`Result::AtWork`, then `with_work`). #1930 proved both by the decision key over the intent, which on the phone
is a Face ID prompt the desktop never shows; #1953 drops that. What protects them is unchanged: the stale-`from`
`Conflict` of a switch, the AtWork answer and its resend of an archive, the ledger's one row per delivery id (a repeat
never acts twice), the project grant and the release guard (another project's Dispatcher or task is refused), profile
1 serving none of it.

**Phones of contract 052103264.** TestFlight builds 47 and 48 vendor that release and prove `SetMode` and `Archive`
only by `ActionProof` under the decision key. The owner keeps taking that proof for exactly these two intents
(`Intent::approved`), for exactly the intent of the challenge (`action` = the intent's digest) and only under the
registered, confirmed decision key; any other intent's `ActionProof` stays a `Purpose` refusal, and a `DecisionProof`
stays the proof of a `Decide` only. Chosen over the alternatives:

- *Refuse `ActionProof` now:* breaks builds 47 and 48 — every switch and archive from them ends the connection.
- *A separate «old phone» flag in the registration or the profile:* a second admission path for the same intent, and
  something new to keep in sync with the authority, for a proof that is strictly stronger than the one now required.
- *Keep accepting it:* one match arm in `Admission::prove`. It widens nothing — the right is the intent's whichever
  key proves it (`say`; a device without it gets no challenge), the proof is still bound to this challenge and this
  intent, and a decision key exists only for a registration granted `decide` (`owner/bus.rs`), so it opens nothing a
  request-key proof would not. Codec, purpose tag 9 and the `action` digest stay as they are.

The `ActionProof` arm can go once no phone runs 052103264: its removal is a contract change of its own (the purpose
then refused as `Purpose`), not part of this one.

## 4. Client adapter

`client::mode(target) → Current` (only from a verified answer), `client::set_mode(current, to, message) → Decided`
(refuses before sending a `to` that is not offered or not a change), `client::act(target, Action, message) → Acted`
(`Receipt`, `AtWork { going, working }` or the owner's `Owner(code)`), `walk(TaskList)` → `Items::TaskRows`.
`call()` refuses an approved intent (they go through `set_mode()` and `act()`, which check what was read). Both prove
the intent with the request key's `Proof`, as every other action. `Signer::approve(document, intent)` is no longer
called: it stays in the trait, with its refusing default, only so that a signer written for 052103264 still builds.

## 5. Checks

- `cargo test -p nova-phone --features contract`: `tests/manage` (18 positive documents, 18 negatives each refused for its
  stated reason, tags, answer binding; the retained `ActionProof` frame of 052103264 still verifies under the decision
  key and names this tree's `Intent::action`), `tests/d1_client/manage.rs` (a switch and an archive proven by the
  request key, no signer asked to approve, refusals that send nothing).
- `cargo test -p nova-agentd`: `hub::phone_manage` (scope, stale `from`, restart across «Без вопросов», persistence over
  a restart; task scope, AtWork, archive and restore per project), `phone::owner::admission` (a switch and an archive
  by the request key with `say` alone, refused without `say`; an older phone's `ActionProof` still taken for the exact
  intent under the decision key only; rights, profile 1), the ledger's `release`.
- `scripts/check-phone-stand` (relay, TLS, production owner, real Hub): `run::mode_tests`, `run::task_action_tests` —
  switched once and stored, `Conflict` on a stale mode, a task session, another project and a device without the right
  to write refused, a device without decisions switches and archives; each action once, AtWork then `with_work`.
  `run::older_phone_tests`: the frames of a 052103264 phone (`ActionProof`) switch once, conflict on a stale `from`,
  answer AtWork and archive with the work, a repeat from the ledger.
- `scripts/check-phone-manage-compat`: the released contract the phone vendors decodes every earlier frame as before
  and refuses each new tag. `scripts/check-phone-activity-compat`: contract 052103264 decodes and re-encodes all
  earlier frames byte for byte, the `ActionProof` frame among them.

## 6. Release to the phone

After the merge: the revision of main that holds this change is exported (`scripts/phone-export REV`), its
`signal_sha256` written in a RELEASE section of [`b2-staging-handoff.md`](b2-staging-handoff.md), and the client imports
it (`scripts/import-contract.py`). Until then the phone keeps its vendored contract and offers none of this.

The request-key proof of `SetMode` and `Archive` reaches the phone the same way. Its owner side comes first: an owner
from before it refuses that proof (`Purpose`), so the export that carries the client change is made from a main that
already holds the owner change — they are one commit here, so any later export does.
