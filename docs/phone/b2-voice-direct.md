# Direct Soniox on the phone — the owner's side (agreed with 642, 18.11)

Status: **implemented on branch `nova/s544-voice-direct`, tested without network or real keys; nothing installed,
no service changed, no live key used.** Proposal `bf24b38ee`; 642's answer: `iOS-компаньона NovaOS` `ea5a82c`
`docs/voice/SONIOX-CONTRACT-REPLY.md` (client ports `DispatcherSpeechPort`, `SpeechCredentialPort`,
`SonioxRegion`). Priority stays with the first full pairing check (541, b2-client-requirements.md §8).

## Decisions taken from 642's answer

1. **Correlation through the Hub, not timing.** A phrase goes to the session with the phone's delivery identity
   (`Delivery { device_id: phone:<binding digest>, client_msg_id: voice:<hex turn> }`, the same identity text
   messages carry) and `Follow::Queue` (an existing follow mode: no change of the Hub's policy). So a phrase always
   starts a turn of its own once the agent is free, and the Hub's journal proves which entry is that phrase. Its
   reply is the agent's messages from that entry to `TurnFinished`/`Exited`. Another person's message inside that
   turn closes the reply: what came before it is the reply, what comes after is not proven and is not spoken. The
   Hub's own turn id never travels; the phone gets back its own `turn`.
2. **Exactly one terminal result per phrase**, `Down::Reply { turn, outcome }`: `Speak` (full bounded text + the
   voice), `Silent(Quiet | Aside | Cut | Refused)` or `NoVoice`. `[молчу]`, a tool-only turn and a stopped turn are
   `Quiet`; words judged said to someone else (`whom`) are `Aside`. `Says`/`Speech`/`Spoken` are never sent in
   direct mode; the phone needs no preliminary text to start TTS. (A lease opened with `DirectStream` gets the text
   earlier, in pieces, and the same one terminal: «Streamed replies» below.)
3. **Voice and language from NovaOS**, resolved when the reply is ready by the same settings the computer's talk
   reads (`settings.json` → `speech`): model, voice name (the provider default filled in), language (empty: the
   text's own). Another provider is `DirectRefused { Voice }` at the start and `NoVoice` (text told to the Hub as
   unheard) if the settings changed mid-lease — never a silent substitute.
4. **Region from the owner**, a type, no URL: `Region::Us` — `nova-voxd`'s `speech::soniox::API` is
   `api.soniox.com`. EU is in the type for later; nothing claims it now.
5. **STT hints from NovaOS**, non-strict, once, in `Down::Direct`: `languages` (the Soniox engine's `ru`, `en`),
   `terms` and `text` from the computer's dictionary (`Dictionary::context`), bounded (≤ 8 hints, ≤ 200 terms,
   ≤ 16 KiB of terms, ≤ 8 KiB of text, whole sentences only). Model, format and endpointing are the phone's; the
   computer's STT config (endpoint detection off) is not copied. No history, device names, provider settings or
   credentials in it.

## Wire (voice layer, new tags; PCM leases and old clients unaffected; vectors in `nova-phone/tests/voice`)

Phone → owner (`voice::Up`): `Direct` (6, the first frame after `Lease`); `Phrase { turn: [u8; 32], text }` (7,
non-empty, ≤ `MAX_TEXT`); `Key { request: u32, purpose: Stt | Tts { turn, utterance } }` (8); `CutTurn { turn,
started }` (9).

Owner → phone (`voice::Down`): `Direct { region, hints }` (9); `DirectRefused { Voice | Unavailable | Late }` (10,
the lease ends with it, no fallback to PCM); `Reply { turn, outcome }` (11); `Key { request, key, expires_at }` (12,
Unix seconds by the owner's clock, counted from before the call, so never later than Soniox's); `KeyRefused {
request, Budget | Turn | Order | Unavailable }` (13). `LostReason::Full` (5): the lease saw `MAX_PHRASES` (4096)
phrases; a new lease goes on.

Types: `nova_phone::app::voice_direct` (`Key` and `Outcome` never show their text in `Debug`).

## Rules the owner keeps (`owner/run/talk/direct.rs`, a machine without I/O)

- **Negotiation**: `Direct` after any audio → `Late`; the computer's voice not Soniox → `Voice`; else the STT
  session of the lease is cancelled and `nova-voxd` checks the stored key: ready → `Direct`, missing/locked →
  `Unavailable`. Any frame before the answer ends the lease.
- **Phrase ids**: every id of the lease is kept (up to `MAX_PHRASES`); a repeat is dropped — never a second `Say`,
  never a second terminal. Ids are never forgotten within a lease, so a repeat is never a new phrase.
- **Cut by turn**: before the Hub journaled the phrase → `Silent(Cut)` now, and when it is journaled its turn is
  muted and the Hub told `Unheard { rest }`; while composing → `Silent(Cut)` + `Unheard { what was composed, rest }`;
  after `Speak` → `Unheard { the whole text, cut: started }` (how much was heard is not promised: none counts as
  heard) and its TTS key, if still being made, is dropped. Late text of a cut turn is never anyone's reply.
- **Keys**: request numbers go up (`Order`); one outstanding per purpose and at least `KEY_EVERY` (2 s) apart
  (`Budget`); TTS only for the latest `Speak` reply, once, not cut (`Turn`). A key that arrives for a request no
  longer live is dropped; a refused or lost lease ends every pending request. `nova-voxd` issues it:
  `Request::TemporaryKey { usage: transcribe_websocket | tts_rt, expires_in: 30, max_session: 1800 | 120, reference:
  <first 8 bytes of digest(lease), hex> }` → `POST {API}/auth/temporary-api-key` with `single_use: true`
  (`nova-voxd/src/temporary.rs`); `--fake` answers `fake-temporary-N` with no keyring and no network. Neither key
  is logged; Soniox's words on a refusal are not either. An older `nova-voxd` answers the op as unknown (`failed`),
  so the voice protocol stays 10.
- **Bounds**: a reply is whole speakable sentences (`nova_words::speech::Chunker`), sentences joined by a space,
  messages by a blank line, ≤ `MAX_REPLY` (16 KiB); what does not fit is told to the Hub as unheard.

## Hub change (the only one)

The delivery identity now goes through the `whom` judge (`Waiting.delivery`, `heard_on`), and an aside verdict
journals `Item::Aside { text, delivery }` (`#[serde(default)]`; windows ignore the field). Before, a heard phrase
lost its identity in the judge. Test: `hub::whom::a_phones_identity_of_its_phrase_goes_with_it_…`.

## Checks

- `cargo test -p nova-agentd talk::` — `direct_tests.rs`: one reply per phrase with the computer's voice; silence,
  aside and refusal as terminals; cut before the Hub took it; the old turn's late answer after a cut never becomes
  the new phrase's reply; another person's message and another device; NoVoice and the bound; keys (order, budget,
  current reply only, late key after cut); `MAX_PHRASES`; hints and voice resolution.
- `cargo test -p nova-phone --features contract --test voice` — retained vectors (old bytes unchanged) + negatives
  (empty phrase, bad language hint, empty key, voiceless reply).
- `cargo test -p nova-voxd temporary` — the real HTTP adapter against a loopback server: body, bearer, parse,
  redaction, a refusal without the provider's words.
- `scripts/check-phone-stand` — `talk_tests::a_direct_lease_…`: relay → TLS → owner → real Hub (echo agent) →
  `nova-voxd --fake`: refused without a key, granted with one, STT key, phrase → one `Reply` with the echo, TTS key,
  repeat dropped, `Release`.

Not provable here: whether the user's Soniox key may create temporary keys (console.soniox.com), the real audio,
the region of the user's project, the phone's own STT/TTS.

## Words the Hub takes and then cannot give (18.11, second revision)

A phrase removed from the Hub's queue by hand, one the Hub cannot give the agent after the `whom` judge (the queue
full, the agent gone) and one whose wait for its model server ends in a failure used to get no terminal. Now the
Hub tells the session's talk holder at each of these three points, by the path it already tells it its own news
(`Talk::push`, as `VoicedTaken`): `Message::NotSaid { id, delivery }` (a push, never a reply), with the identity the
phone gave the words; words of no phone tell nothing. The lease ends such a phrase with `Silent(Refused)` — once: a
phrase already cut, or already journaled (its turn's reply is its terminal), ends nothing more. The Hub's policy is
unchanged (the queue, the judge and the held messages do what they did); only the word of it reaches the talk.
**The phone's wire does not change** (`Silent(Refused)` already exists). Tests: `hub::whom::a_phones_phrase_removed_…`,
`…_the_hub_cannot_give_after_the_judge_…` (both fail without the push), `talk::direct::…_will_not_give_the_agent_…`.
A queue held after «Стоп» still waits for the person (not dropped: the phrase goes when they go on); `CutTurn` ends
it from the phone.

## Streamed replies (19.11, branch `nova/phone-direct-stream`)

Before, the phone stayed silent until the whole turn was over: the reply's sentences were gathered and sent at
`TurnFinished` as one `Speak`, and the quick voice («Быстрый голос») never reached a direct lease. On the computer the
quick phrase fills the pause at once and the reply is read while it is written. Now the phone gets the same text as
soon as it exists, finer than sentences: it voices one Soniox `tts-websocket` stream per turn and appends text to it,
so the earlier a piece comes, the earlier the first sound. Same proof, same rules — only earlier delivery.

**Opt-in, new tags only** (the codec is positional and strict: an unknown tag is an error, so nothing changes for a
phone or an owner of before). The phone opens the lease with `Up::DirectStream` (10) instead of `Direct`; the answer
is the same `Direct`/`DirectRefused`. An owner of before cannot decode tag 10 and ends the connection: the phone may
then open a new lease with `Direct` and get whole replies. In a streamed lease, per phrase:

1. `Down::Taken { turn, utterance, model, voice, language }` (14) — the Hub journaled the phrase (its turn is proven
   ours); the voice is resolved now, once, by the same settings `Speak` names. From now on the phone may ask a
   TTS key for `(turn, utterance)`, before any text exists, and open its `tts-websocket` stream with it.
2. `Down::Piece { turn, index, kind, text }` (15), `index` from 0 in a row within the turn, in speaking order:
   - `Quick` — the quick voice's phrase on this phrase's entry (`Message::Quick::about` = the entry's seq), only while
     the agent has written nothing in the turn (the window's own rule, `nova-brain` `talk::quick`: a phrase that comes
     after the agent's first words is not said, never in the middle of the reply); the Hub is told `QuickSaid` as the
     window tells it. Up to two come, as on the computer: one when the turn starts, one on its first tool.
   - `Words` / `Paragraph` — the reply's text in clauses (`nova_words::speech::Chunker::clauses`, the window's
     chunker cut finer): a piece ends at its first punctuation mark (`,` `;` `:` a dash between spaces, a sentence
     end) or after `WORDS` = 4 words, whichever comes first; whole words that waited `FLUSH` = 150 ms with no end go
     anyway (a deadline of the lease only while such words wait). Markdown is read as the window reads it (code and
     tables «показаны в чате», links by their text); unclosed markup waits. `Paragraph` begins another message (a
     blank line before it). Joined (space / blank line, quick phrases left out) they are the reply's words.
3. The terminal `Down::Reply` — exactly one, as before: `Outcome::Streamed { utterance, pieces }` (outcome tag 4,
   `pieces` > 0) when anything was streamed; `Silent(Quiet)` when nothing was (`[молчу]`, tools only); `Silent(Cut)`,
   `Silent(Aside)`, `Silent(Refused)` as before. The phone ends its speech after `pieces` pieces.

A phrase whose voice is not a Soniox one when it is taken gets no `Taken` and ends as before (`NoVoice`). The phone
speaks every piece it gets (the Hub was told the quick phrase as said); not hearing them is `CutTurn`.

**Rules kept**: nothing of a message is taken while it could still be `[молчу]`; another person's message in the turn
closes it (what came after is not streamed); a phrase cut before the Hub took it is never `Taken`; a cut while
streaming is `Silent(Cut)` once, the turn's rest is muted (`Unheard { what was written, cut: started, rest: true }`,
none counts as heard), a TTS key still being made is dropped. The reply stays within `MAX_REPLY`: pieces past it
are never sent and are told to the Hub as unheard (`cut: true`) at the turn's end. A quick phrase is cut to the
Hub's 200 letters.

**Keys**: `Tts { turn, utterance }` is allowed for the turn taken now (from `Taken` until its terminal, not cut) or
the latest finished reply. The turn taken now gets a fresh single-use key each time the phone asks, up to
`MAX_TURN_KEYS` = 8 per turn: Soniox ends a `tts-websocket` that waits too long for text (`408 request_timeout`, seen
19.11 while the Dispatcher ran tools), and the phone goes on with a new stream for the same turn; past the bound it is
`Turn` and the phone shows the rest as text. Once the turn's terminal went, a turn keyed while it ran is not keyed
again, and the latest finished reply never keyed gets one key, as before; a cut turn, another lease's turn and an
older reply get none. Budgets unchanged (`KEY_EVERY` 2 s per purpose, one outstanding, request numbers go up). In a streamed lease a TTS key's session is `STREAM_SESSION` = 1800 s (a whole turn — thinking,
tools, more messages — and its playback, not one finished text); `KEY_OPENS` stays 30 s: the phone asks at `Taken`
and connects at once.

**Pause fillers, as on the computer.** The Hub decides them, not the client: `quick_ask` when a turn of the person's
words starts (not of the tasks' news: the Dispatcher's own work, since 22.11) (talk client set and unpaused, «Быстрый голос» on — `RoleModels::quick_off`), and
`quick_act` once on the turn's first tool if the agent has said nothing yet. There is no periodic filler during a long
tool run on the computer either. The phone's lease holds the talk as the window does (`Request::Talk { on, paused:
false }`), so both fire for it unchanged. **Hub change**: a queued message that goes when the turn ends (or by
«Сейчас») now asks the quick voice too, as one that goes at once always did; a phone's phrase heard while the agent
works waits in the queue (`Follow::Queue`), so before this its turn never got a filler. Test:
`hub::quick::queued_tests` (window and phone's talk; the phone's phrase gets its filler on its own entry before the
agent writes; «Быстрый голос» off is silence). Not on the phone: the window's speech shaping of the answer after a
filler (`nova-brain` `talk::quick::go_on` drops an opening «Да,»/«Ага,» or a first sentence repeating the filler, and
a 1 s pause after a filler heard to its end) — `go_on` is the window's, and it needs the answer's first sentence,
which a clause stream does not wait for.

Checks: `talk::direct::stream_tests` (same words as `Speak`, earlier; clauses at the first mark or 4 words, the 150 ms
wait; quick only on its entry and before the agent writes; `[молчу]`, cut, another person, another provider, bound;
keys from `Taken`, a fresh one each time while the turn runs, `MAX_TURN_KEYS`, none after the terminal), `talk::stream::tests`, `nova_words::speech` clause tests, vectors `taken`, `piece-*`,
`reply-streamed`, `direct-stream` and negatives `empty-piece`, `streamed-nothing`, `voiceless-taken` (old vectors
unchanged), and the streamed part of `talk_tests::a_direct_lease_…` in `scripts/check-phone-stand`.
Seen 19.11 on the iPhone: Soniox does not keep a `tts-websocket` open through a long silence while the agent works
(`408 request_timeout`; none of our code sends keepalives), hence a fresh key per restart (**Keys** above).

## A card waits (21.11, branch `nova/voice-waiting`)

When the turn of the phone's phrase stopped on an approval or a question card, the phone said nothing: the window's
«Разговор» says «Нужно ваше разрешение: посмотрите в окне.» itself (its own phrase, never the agent's), but while the
phone holds the talk the window does not talk. The person heard silence and did not know the Dispatcher waited for
them. Now the owner says it, by the window's rule: **one line for the cards that come together, none for an ask to
archive** (the Dispatcher tells that one itself), none for a card answered or withdrawn in the look at the journal that
saw it — the rule is one module for both talks now, `nova_agent::cards` (moved from `nova-brain` `talk/cards.rs`).

- **What is said** (`phone/owner/run/talk/waiting.rs`, words `nova_agent::words::cards`, the window's phrase beside them):
  «Нужно ваше разрешение: git push origin HEAD. Карточка на экране.» — the command as typed (its first line, no `$`),
  a file to change («Изменить ~/x»), a server's question; «У меня вопрос — он на экране.» / «У меня вопросы — они на
  экране.» for a question card (its options are on the card). Secrets masked as the activity masks them
  (`phone::serve::redact::hidden`, before the cut), one line of at most 120 letters. The phone names what is asked and
  the window does not: the window's card is beside its talk, the phone may be in a pocket.
- **How it goes**: a `Piece { kind: Quick }` of the turn's stream, next in its row, decided at the end of the look
  (`Direct::waited`): the phone speaks it with the turn's speech key, as the quick voice's fillers, and counts it in
  `Outcome::Streamed { pieces }`. The line is the computer's word, not the agent's: it is not of the reply's text, so
  it is never told to the Hub as unheard, and the agent is not told it (the window does not tell it either). A quick
  phrase of the Hub after it is late. **The wire and the phone do not change.**
- **Not said**: in a lease of before (`Direct`, whole replies) and in an audio lease; with no streamed turn of the
  phone's (the agent's own turn, the tasks' news); after the turn was cut; for a dispatcher's task's card (the window
  reads those from its task list, the lease sees the Dispatcher's journal only). A line the person did not hear is not
  said again (the window owes its phrase until heard, `talk/asks.rs`; the phone tells no `heard` of a quick piece).

Checks: `talk::direct::waiting_tests` (one piece, next in the row, never again for the same card, one for cards that
come together, the next card after both answered is news, a quick phrase after it is late, the lines counted in
`pieces` and never unheard; none without a streamed turn, in a lease of before, after a cut, in the agent's own turn;
none for a card answered or withdrawn in the same look, an ask to archive, a card gone with the turn; a token masked),
`talk::waiting::tests` (the words in every language, the bound, the masks), `nova_agent::cards::tests`.

## Reading a reply aloud (23.11)

The speaker under a reply on the phone read it with the iPhone's own voice; the person wants it in the Dispatcher's
voice, as the talk speaks. The phone opens a direct lease (`Direct` or `DirectStream`) for the conversation and sends
`Up::Read { turn, entry }` (11): the journal entry whose agent words to read, named `turn` as a phrase is. **The
phone names an entry, never words**: the lease reads that entry's agent words from the session's journal itself
(`serve::links::words`, the text the phone shows), so a key is never made for text the phone brought.

The answer is one terminal `Down::Reply { turn, outcome }`, as a phrase's whole reply, in a streamed lease too:
`Speak` — the sentences the talk would speak (`nova_words::speech::Chunker`, code left out, `[молчу]` never, within
`MAX_REPLY`), with the computer's voice now; `Silent(Refused)` — no agent words at that entry; `Silent(Quiet)` —
nothing to speak in them; `NoVoice` — the computer's voice is not a Soniox one. A `Speak` becomes the reply a TTS key
is issued for (once, by the same rules: `KEY_EVERY`, one outstanding). Cutting it (`CutTurn`) tells the Hub nothing:
the words answered nobody, unlike a reply. What is past `MAX_REPLY` is not read.

An owner of before decodes no tag 11 and ends the connection: the phone reads with its own voice then. Tests:
`talk::direct::tests::an_entry_read_aloud_…`; vectors `read`, `read-no-entry` (entry 0) in
`nova-phone/tests/voice/vectors.json`, the frames before unchanged.
