# The computer's voices on the phone — additive to profile 1

2026-11-25. Code: `crates/nova-phone/src/app/voices.rs` (values and bounds), `app/{types,codec,validate}.rs` (tag 34),
`app/client/voices.rs` (client adapter); owner `crates/nova-agentd/src/phone/owner/run/voices.rs`, `owner/admission.rs`.
Vectors: `crates/nova-phone/tests/voices/vectors.json`. Served by every owner profile that serves `Talk`.

The person's requirement (25.11): two computers are paired with one phone, each speaks with its own voice, and the
person wants to choose on the phone the voice each of them is spoken with. In a direct lease
([`b2-voice-direct.md`](b2-voice-direct.md)) the phone speaks the replies itself: the owner names the voice
(`Speak`, `Taken`), issues a single-use key, and the phone opens the provider's stream with that key **and names the
voice there**. So another voice for the phone alone needs nothing of the owner but the list to choose from, and only
the computer has that list: the provider gives it to the holder of the stored key, which never leaves the computer.

## 1. Tags (allocation in [`b2-app-candidate.md`](b2-app-candidate.md#tag-allocation))

Every earlier frame keeps its bytes (`scripts/check-phone-voices-compat`). Records are positional: the fields in the
order below, nothing optional. An owner of an earlier revision decodes no tag 34 (`unknown operation`) and ends the
connection before its challenge; a phone of an earlier revision never sends it.

| Tag | Intent | Fields | Answer | Proof | Right |
|---|---|---|---|---|---|
| 34 | `Voices` | none: of the computer, not of a project | `Result::Voices` (34): spoken, voices, complete | request key | say (as `Talk`) |

On the wire, after the context (a string is a u32 length and UTF-8 bytes; a list a u16 count and its items):

```
Payload::Intent      1 ‖ 34
Payload::Result      4 ‖ proof:Id ‖ 34 ‖ spoken:Spoken ‖ voices:[VoiceRow] ‖ complete:bool
Spoken               model:string ‖ voice:string ‖ language:string
VoiceRow             id:string ‖ name:string ‖ gender:u8 ‖ languages:[string] ‖ note:string
gender               0 unknown, 1 male, 2 female
```

- `spoken`: the voice the computer's talk speaks with now, exactly what a reply's `Speak` and a streamed lease's `Taken`
  name (model, voice name or id, language).
- `voices`: the provider's voices that read with that model, in the provider's order. `id` is what the provider's
  stream is asked for; `name` what a picker shows (the id when the provider gives no other); `languages` the ones the
  voice is native in (none named: empty — it speaks every language of the model all the same); `note` the provider's
  own words about it (Soniox describes each voice in English).
- `complete`: false when the provider has more voices than an answer holds; the answer then keeps the voice in force.

Bounds (`app/voices.rs`): at most `MAX_VOICES` = 128 voices, each id once; id, name and model 1–128 bytes without
control characters; a note at most 512 bytes on one line; at most 16 languages a voice, each once, a code of at most
8 ASCII letters, digits and `-`. The voice in force need not be in the list (a cloned voice is not: the provider lists
its built-in ones). `validate_answer` takes the answer for `Intent::Voices` only. A refusal is `Result::Error(code)`.

## 2. What the owner does

- **Admission** (`owner/admission.rs`): every profile that serves `Talk`, and its right (`say`): the voices are for a
  talk's replies and a reply read aloud, so a device that may only read is told none. No project is named, so a device
  granted no project is told them too. Proven by the request key.
- **The voice in force**: Settings → Голос as a direct lease resolves it (`talk::direct::voiced`). Not a Soniox voice →
  `Unsupported`: a direct lease is refused `Voice` there, and there is nothing to choose.
- **The list**: asked of a `nova-voxd` of this request's own (`Request::Voices`, the Settings page's request), which
  asks the provider with the stored key. The owner waits `LIST_WAIT` = 12 s for it, below the 20 s after which the
  phone's call gives up, so a provider that does not answer is the owner's signed `Unavailable` and not «no
  connection». No key, no network, `nova-voxd` gone → `Unavailable` too; the reason goes to the log, never to the phone.
- **Release guard**: after the list is here, one actor turn checks that the device is still what it was admitted as;
  the Hub is asked nothing and nothing of the computer changes.
- **Nothing is kept**: no cache, no message id, no ledger. Asked twice, the provider is asked twice.

## 3. How the phone uses it

The phone keeps the person's choice with the computer's own record (one choice a paired computer) and, when a reply is
to be spoken, opens the provider's stream with the chosen id instead of the voice the owner named; model, language and
the single-use key stay the owner's. «As the computer speaks» is the default and stores nothing. A chosen voice the
provider no longer has fails as any speech does, and the phone reads with its own voice.

What the owner cannot see: the key it issues is not bound to a voice, so it does not know which one the phone asked
the provider for. That was so before this intent (the phone always named the voice); the owner's settings stay the
computer's own voice everywhere else.

## 4. Tests

- `nova-phone`: `app::voices::tests` (bounds), `tests/voices/vectors.rs` (3 frames, 8 negatives, the fields' order, the
  answer bound to its intent), `tests/d1_client/voices.rs` (the client adapter).
- `nova-agentd`: `phone::owner::run::voices::tests` (the provider's list within the bounds, a cut list),
  `owner::admission_tests::the_computers_voices_are_served_as_a_talk_is_…`.
- `scripts/check-phone-stand`: `voices_tests` — end to end through the relay and TLS with a real `nova-voxd --fake`:
  no key → `Unavailable`; with a key the voice in force and the list, the same when asked again (steps of
  `talk_tests::a_direct_lease_…`, which owns the process's `NOVA_FAKE_KEYS`); a device that may only read is refused.
- `scripts/check-phone-voices-compat`: the contract revision Navision Connect vendors decodes every earlier frame as
  before and refuses the new ones as unknown.

Not checked: a real Soniox answer through this path (the stand's `nova-voxd` is the fake); the phone's side.
