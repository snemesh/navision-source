# Media file links v1: open on the phone a file the agent named

Status: contract, client steps and owner adapter in one PR on top of main `2131f942f`. Checked on the build-node:
contract vectors (`tests/d1_artifact/links_vectors.rs`), the owner's policy (`phone/serve/links_tests.rs`), the stand
end to end (`phone/owner/run/links_tests.rs`: relay → TLS → owner → the real Hub), and the codec the phone imports
today (`scripts/check-phone-links-compat`, contract `da70868ca`).

Asked by the user: the Dispatcher writes «Описание проекта готово: `docs/SPEC-OLD.md`, 1933 строки…» (the file is
`docs/SPEC-OLD.md` of the project's folder, 224 KB), and the phone must open that file. The
Помощник window already makes that span a link; the phone had no way to get a capability for a file the agent only
*named* — `serve/session_files.rs` offers attachments and shots and left this «a new policy».

## Operations

Additive, as placement v1 and capture v1 were: every earlier tag keeps its bytes (`links_vectors.rs`
`links_add_tags_and_change_no_earlier_bytes`, `scripts/check-phone-links-compat`). No new error tag.

| | tag | fields, in wire order | answer |
|---|---|---|---|
| `MediaIntent::Links` | media intent 14 | `target` | `MediaBody::Links { links }` (body 11) |
| `MediaIntent::Open` | media intent 15 | `target`, `entry: u64`, `text: String` | `MediaBody::Opened { file: FileRef }` (body 12), or `Refused` |

- `FileLink { entry: u64, text: String }` — `entry` is the `seq` of the journal entry, the same `seq` `Entries`
  carries; `text` is the span exactly as the phone shows it: a Markdown link's words (`здесь` of `[здесь](</p q.png>)`),
  a code span without its backticks (`docs/SPEC-OLD.md`), a plain path as written (`/var/log/x.log:12`).
- `Links` is a `Vec` (a `u16` count, at most `MAX_LINKS` = 128, the codec's collection bound), the newest entries
  first, then in the entry's order; each pair once.
- `text`: not blank, at most `MAX_LINK_TEXT` (512) bytes, no control characters (one line); `entry` never 0.
- `Opened.file` is a capability of the asked target, like a capture: `Download` gives its bytes (checked against the
  manifest's size and SHA-256 by the client), `Preview` draws a picture small, `SayWith` may put it into a message.
- Refusals: `NotFound` — not a link of that entry, gone, or outside the policy (the phone is not told which);
  `TooLarge` — the file grew past `FILE_MAX` since `Links`; `Storage` — the copy could not be made.

## Which spans are links

The Помощник window's own rule, one implementation (`nova-markdown`, moved out of `nova-brain` for this,
`Doc::path_links`): the agent's words (`Event::Text` entries — what the phone shows as `Content::Text`; never the
user's messages) parsed as Markdown; a link to a path is a Markdown link (`[x](/p)`, `[x](</p with spaces>)`,
`[x](docs/p.md)` from the chat's folder), a code span or plain text that is a path (`/p`, `~/p`, `/p:12`); a name
without its folder (`` `docs/SPEC-OLD.md` ``, `1-before.png`) becomes one only if it is found — in the session's
working folder first, then in the folders the answer's own links name. A span text that names two different files in
one entry is no link (the phone could not tell which it opens). Addresses (`https://…`) and chats are not files.

## The policy (owner, `nova-agentd/src/phone/serve/links.rs`)

What a phone may have of the files an agent named. `Links` lists only spans whose file passes it now; `Open` checks it
again.

1. **The phone never names a path.** `Open` carries a pair `Links` produced. The owner reads its own journal of that
   session, takes entry `entry`, finds the span `text` among that entry's links by the rule above, and resolves the
   path itself. A text the agent did not write in that entry, or another session's entry, opens nothing.
2. **A regular file**, not empty, of at most `FILE_MAX` (50 MiB, the Hub's file limit). Links are resolved
   (`canonicalize`); the file is opened `O_NOFOLLOW | O_NONBLOCK`, and the path of the opened descriptor
   (`/proc/self/fd`) must be the checked one and pass the policy again, so a folder swapped for a link in between
   leads nowhere; its size is checked on the descriptor.
3. **Where.** Inside the session's working folder or one of its project's folders, or else under the user's home
   (`nova_paths::xdg::agents_home`); below that folder **no hidden component** — `~/.ssh`, `~/.config`, `~/.local`,
   `~/.gnupg`, `.git`, `.env`, `.nova`, any name starting with `.`. A session folder in the home's own hidden folders
   (`~/.config/x`) is none, a hidden folder deeper is one (a task's worktree `~/projects/x/.nova/worktrees/s1` opens
   its own files). A folder as wide as the home or wider (`/`, `/home`, `~`) is no session folder: the home's rule
   holds there. Files outside the home and the session's folders are never opened.
4. **Not a secret's name** (lower case): starts with `.env` or `id_`; contains `key`, `secret`, `token`, `passw`,
   `credential`; ends with `.pem`, `.p12`, `.pfx`, `.kdbx`, `.jks`, `.gpg`, `.asc`, `.ovpn`. Wider than needed on
   purpose (`keyboard.md`, `tokens.json` too): what the phone cannot open, the person opens on the computer.
5. **A session on another host** (`ssh://…` working folder) has no links: its files are not on this computer.
6. **Right.** `Links` only repeats spans of the conversation a reading device reads: no right beyond reading.
   `Open` gives a file's bytes and needs the registration's `say` — what a device that may speak to the agent could
   ask it to show in words, as `Capture` does (`owner/admission.rs`).
7. **A snapshot.** The file is copied at `Open` into the owner's media store (`<media>/opened/`, private, fsynced,
   hashed while copied) and issued as a fresh read-only capability of the asking scope, as `Captured` is: what the
   phone downloads is the file as it was at that moment, whatever the agent writes there since. Opening again makes a
   new copy. The newest copies stay — at most `OPENED_KEPT` (32) and `OPENED_MAX` (200 MiB) together, the newest
   always; an older one goes together with its capability (`NotFound` then; the phone opens the span again).

Nothing is hashed for `Links`: it reads the journal and asks the disk only what is there (`stat`).

## Older owners and phones

An owner before file links v1 refuses tags 14 and 15 before its challenge (unknown media operation) and ends the
connection without an answer. `client::media::Media::links` then asks `Files` on a fresh connection and, when that is
answered, reads `Links::Unsupported` (as `placed` and `sources` do); a lost network stays a transport error. **The
phone then shows those spans as plain text** and opens nothing. A phone before v1 never sends the tags and never
meets bodies 11–12.

## How the phone uses it

1. With the conversation's entries, ask `media.links(&target)` once per refresh of the visible conversation (after
   `Entries`/`Watch` brought new agent text). `Links::List(links)` → underline in entry `entry` every occurrence of
   `text` in the text shown (the rendered Markdown: link words, code span contents, plain paths).
2. On a tap: `media.open(&target, &link)` → `Ok(file)`; then `media.download(&target, &file, sink, chunk)` (verified)
   and show it — text and Markdown up to 512 KiB in the viewer, a picture through `preview`, anything else as a file
   to share. `Err(NotFound)` → «Файл недоступен на телефоне» (gone, or kept on the computer by its policy);
   `Err(TooLarge)` → too large for the phone.
3. `Links::Unsupported` → plain text, no taps; ask again on a later connection only after the computer was updated.

## Not done

- The phone's own UI (underline, viewer) is the client's, in the Navision Connect repository.
- User messages are not scanned (the agent's words only).
- A secret inside an innocently named file is not detected: the policy is by place and name, not by content.
