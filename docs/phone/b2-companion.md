# A task's voice on the phone — additive to profile «Decisions»

2026-11-21. Code: `crates/nova-phone/src/app/{types,codec,validate}.rs` (tag 33), `app/client/companion.rs` (client
adapter); owner `crates/nova-agentd/src/phone/owner/run/companion.rs`, `owner/admission.rs`, Hub
`crates/nova-agentd/src/hub/phone_manage.rs` (`Hub::phone_companion`) and `hub/phone.rs` (`phone_overview`). Vectors:
`crates/nova-phone/tests/companion/vectors.json`. Served by the owner of profile «Decisions» (the production owner); the
owner of canonical profile 1 refuses it before a challenge.

The person's requirement: talk by voice with a task's chat from the phone, as System Brain does on the computer. There
the window talks about a chat through its **voice** («голос этого чата», `Role::Companion`): a session of its own, one per
chat, made on first use by `Request::Companion { of }`, closed with the chat, eyes only, whose hands are the tasks' door
to that one chat (`task_status`, `tell_task`, `answer_question`, `stop_task`; `hub/companion.rs`, `hub/task_door.rs`,
[`../system-brain/features.md`](../system-brain/features.md) «С кем говорит голос»). The phone's voice lease (`Talk`)
already took a Dispatcher or a voice (`Hub::talk`), but the phone could not get a voice: the contract had no intent for
it, and `Hub::phone` does not take `Request::Companion`. A voice the window had made leaked instead: `Overview` and
`Targets` listed «Голос · …» as an ordinary session of the project.

## 1. Tags (allocation in [`b2-app-candidate.md`](b2-app-candidate.md#tag-allocation))

Every earlier frame keeps its bytes (`scripts/check-phone-companion-compat`). Records are positional: the fields in the
order below, nothing optional. An owner of an earlier revision decodes no tag 33 (`unknown operation`) and ends the
connection before its challenge; a phone of an earlier revision never sends it.

| Tag | Intent | Fields | Answer | Proof | Right |
|---|---|---|---|---|---|
| 33 | `Companion` | target (the task) | `Result::Companion` (33): of, companion | request key | say (as `Talk`) |

On the wire, after the context (`Target` is the record every intent addressed to a session uses: project string —
u32 length and UTF-8 bytes —, session u64, incarnation 32 bytes):

```
Payload::Intent      1 ‖ 33 ‖ target:Target
Payload::Result      4 ‖ proof:Id ‖ 33 ‖ of:Target ‖ companion:Target
```

Bounds: both targets as any target (project 1–96 bytes without control characters, session > 0, incarnation not zero);
`companion.project == of.project` and `companion.session != of.session`. `validate_answer` binds the answer to the
intent: `of` is exactly the intent's target. A refusal is `Result::Error(code)`.

## 2. What the owner does

- **Admission** (`owner/admission.rs`): profile «Decisions», the project granted, and the right to write (`say`) — the
  voice is made to be talked to, so a device that may not `Talk` gets none. Proven by the request key.
- **Release guard**: the task's incarnation and project again, in the actor turn that makes the voice, as for every
  intent addressed to a session (`guard.rs`). A task of another project named under a granted one is refused there.
- **Hub** (`Hub::phone_companion`, one actor turn): a session not of the project → `Forbidden`; a session that is no
  task (`Role::Chat`) → `InvalidRequest` (a Dispatcher is talked to itself with `Talk`, a voice is one already);
  otherwise the desktop's own consumer, `Hub::companion` — the same as the window's `Request::Companion`, so the window
  and the phone talk with one voice. It fails only if the session cannot be made (`Unavailable`). No request allowlist
  is opened: `Hub::phone` still takes only what it took.
- **Answer**: the voice as a `Target` of the task's project, its incarnation from the voice's creation stamp, as
  `Targets` names a session. A voice is a member of its task's project (`project_of` follows its parent), so the release
  guard takes it for `Talk`, `Entries`, `Watch` and `Activity` like any session.
- **No message id, no ledger**: made twice it is the same voice, so a repeat after a lost answer is just asked again.
- **Lists**: `Overview` and `Targets` (both `Hub::phone_overview`) never name a voice, as the window keeps voices out
  of its lists; `Tasks`, `TaskList` and `Archived` list tasks (`Role::Chat`) only and never did. Only this answer names a
  voice.

## 3. How the phone uses it

1. The person opens a task (a target from `TaskList`, `Tasks` or `Targets`) and starts talking.
2. `client::companion(device, signer, fresh, conn, &task)` on one fresh connection → `Ok(Ok(voice))`, or the owner's
   typed refusal `Ok(Err(code))`.
3. `client::voice::claim(device, signer, fresh, conn, voice)` — the same `Talk` lease (tag 20) as with a Dispatcher;
   the direct voice works the same way on this target. The name on the talk screen is «Голос: эта задача», as the
   window's status line says; switching to the task's Dispatcher is a `Talk` with the Dispatcher's target.
4. The talk also stands in the task's own journal (`Item::Voice`: the person's words as `User`, the voice's answers as
   `Text`, `hub/voice_feed.rs`), where the window shows it among the task's conversation. The voice's own conversation is `Entries`/`Watch`/
   `Activity` with the voice's target. The task's conversation stays the task's target.
5. Keep the voice per task while the task lives. It closes with its task: a later `Talk` with it is refused by the
   guard (the connection ends after the proof); ask `Companion` again — a recreated task has a new voice.
6. Files go to the task, not to the voice: the voice does not pass them on (the tasks' door takes no files, lessons
   #1169).
7. An owner of an earlier revision ends the connection before its challenge (`Error::Transport { after_proof: false,
   .. }`): that computer has no task voices; offer talking with the project's Dispatcher instead.

| Refusal | Meaning |
|---|---|
| `InvalidRequest` | the target is a Dispatcher (talk to it with `Talk` directly) or a voice |
| `Forbidden` | the session is not of the project any more |
| `Unavailable` | the voice could not be made now; try again later |
| `Unsupported` | (from the lease) the session does not talk by voice |

## 4. Client adapter

`client::companion(device, signer, fresh, conn, task) -> Done<Result<Target, ErrorCode>>`: an ordinary `call`, the
answer verified against the intent (the voice of exactly this task, another session of its project).

## 5. Checks

- `cargo test -p nova-phone --features contract`: `tests/companion` (2 positive documents, 7 negatives each refused for
  its stated reason, tag 33 in both spaces, the fields' order as `Talk`'s target, answer binding),
  `tests/d1_client/companion.rs` (the adapter returns the voice, passes the owner's refusals, rejects a voice of another
  task, of another project, the task itself and another answer). `tests/activity` records its `unknown-operation`
  negative with 255: its tag 33 is the voice's now.
- `cargo test -p nova-agentd`: `hub::phone_manage` (made once for a task of the project, the window's voice is the same,
  refused for another project's task, a Dispatcher and a voice, and no voice in `Overview`, `Targets` or the task list),
  `phone::owner::admission` (profile 1 serves none, the right `say`, the grant).
- `scripts/check-phone-stand`: `run::companion_tests` — made and named with the incarnation the guard checks, the same
  again, not in `Targets`, its conversation reads; a Dispatcher and a voice refused by signed answers, a task named under
  another project refused by the guard, a device that may only read before its challenge; with `nova-voxd`, the phone's
  `Talk` takes the voice.
- `scripts/check-phone-companion-compat`: the released contract the phone vendors (`da70868ca`) decodes every earlier
  frame as before and refuses both new frames by their tag.

## 6. Release to the phone

As [`b2-manage.md`](b2-manage.md) §6: after the merge the revision of main is exported (`scripts/phone-export REV`), its
`signal_sha256` written in a RELEASE section of [`b2-staging-handoff.md`](b2-staging-handoff.md), and the client imports
it. The exporter is unchanged; this document is not among its normative documents, as `b2-activity.md`.
