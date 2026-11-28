# Media places v1: folders and sites of the computer on the phone

Status: contract and owner in one PR on top of main. Checked on the build-node: contract round trips and bounds
(`tests/d1_artifact/places_vectors.rs`), the owner's folder policy (`phone/serve/places_tests.rs`) and the site client
against a real local HTTP server (`phone/serve/site_tests.rs`). The phone side lives in Navision Connect.

Asked by the user (22.11.2026): the Dispatcher writes «фронт: `http://demo-fleet.localhost:58100`» or names a folder
(`/home/user/projects/out-live/s678-photo-preview`), and on the phone neither opens: `localhost` there is the
phone itself, and file links v1 opens regular files only (`docs/phone/b2-media-links.md`).

## Operations

Additive, as file links v1 was: every earlier tag keeps its bytes. No new error tag.

| | tag | fields, in wire order | answer |
|---|---|---|---|
| `MediaIntent::Places` | media intent 16 | `target` | `MediaBody::Places { places }` (body 13) |
| `MediaIntent::Listing` | media intent 17 | `target`, `entry`, `text`, `below: Vec<String>` | `MediaBody::Listing { items }` (body 14) |
| `MediaIntent::OpenBelow` | media intent 18 | `target`, `entry`, `text`, `below: Vec<String>` | `MediaBody::Opened { file }` (body 12) |
| `MediaIntent::Fetch` | media intent 19 | `target`, `entry`, `text`, `method`, `path`, `headers`, `body` | `MediaBody::Fetched { status, headers, body }` (body 15) |

- `Place { entry, text, kind }`: `kind` is `File` (1), `Folder` (2) or `Site` (3); `entry` and `text` as in
  `FileLink`. At most `MAX_LINKS`, the newest entries first, each pair once. A phone that gets `Places` does not ask
  `Links`; an owner before places v1 ends the connection before its challenge, and the client reads that as
  `Places::Unsupported` (as `Placed`) — the phone then asks `Links`.
- `below`: shown names inside the named folder, at most `MAX_BELOW` (32); each one component, never `.`/`..` or
  hidden. `Listing` with `below` empty lists the named folder itself; `OpenBelow` needs at least one name.
- `FolderItem { name, folder, size }`: at most `MAX_LISTING` (128, the codec's collection bound), folders first, then
  files, each by name; a folder's size is 0.
- `Fetch`: `method` one of `WEB_METHODS` (GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS — no CONNECT), `path` begins
  with `/` and carries the query (at most `MAX_WEB_PATH`, 8 KiB, no space or control character), `headers` are
  `WebHeader { name, value }` (token names, values without control characters but a tab, at most `MAX_WEB_HEADERS`,
  32 KiB, together), `body` at most `MAX_WEB_INLINE` (128 KiB).
- `Fetched.body` is `WebBody::Inline(bytes)` (tag 1, at most `MAX_WEB_INLINE`) or `WebBody::Stored(FileRef)` (tag 2):
  a capability of the asked target the client downloads and checks as any other (`Media::fetch` does it).
- Refusals: `NotFound` — not a place of that entry, outside the policy, gone, or the site is not running; `TooLarge`
  — a file or an answer past `FILE_MAX`; `Storage` — a copy could not be made.

## The policy (owner, `nova-agentd/src/phone/serve/places.rs`, `site.rs`)

1. **The phone never names a path or an address.** It repeats a pair `Places` gave; the owner finds the span again in
   its own journal of that session (`links::words`, `links::spans`, `site::spans`). A session on another host
   (`ssh://…` working folder) has no places: neither its files nor its sites are on this computer.
2. **Folders** pass the file links policy (`links::Reach`): inside the session's folders or the home, no hidden
   component, not a secret's name. What `below` leads to is resolved again and must stay inside the named folder: a
   link inside it leading out, or a name leading into a hidden folder, opens nothing. `Listing` leaves out hidden,
   secret, empty and leading-out entries. `OpenBelow` copies the file as `Open` does (`links::copy_out`).
3. **Sites** are only this computer's: `http://` with `localhost`, a name under `.localhost` (RFC 6761), `127.0.0.1`
   or `[::1]`, the port as written (80 when none). The owner connects to the loopback address and that very port only
   — another port, another host, `https://` (no TLS client here) is no site. The request goes out with the span's own
   `Host` (a dev server picks its app by it), `Connection: close` and `Accept-Encoding: identity`; hop-by-hop headers
   and the phone's own `Host` stay behind.
4. **Redirects** to the same site (`/p` or the same host and port) are followed by the owner, at most 5, a POST
   becoming a GET on 301/302/303; the cookies they set are sent on the next hop and handed to the page with the last
   answer. A redirect elsewhere is the answer: the page decides.
5. **Right.** `Places` only repeats spans of the conversation a reading device reads. `Listing`, `OpenBelow` and
   `Fetch` go beyond the words and need the registration's `say`, as `Open` does (`owner/admission.rs`).
6. **Store.** A copied file goes to `<media>/opened/` as file links v1. A site's answer larger than `MAX_WEB_INLINE`
   goes to `<media>/fetched/` (`MediaStore::fetched`): the newest `FETCHED_KEPT` (64) and `FETCHED_MAX` (200 MiB)
   together stay, enough for one page's bundles to be downloaded right after they are asked.

Waits: connecting to a site `site::CONNECT` (3 s: it is on this computer, it answers at once or is not running), the
next bytes of an answer `site::IDLE` (60 s: a dev server may build a bundle first).

## On the phone

`Places` replaces `Links` where the owner knows it: a file opens as before, a folder opens a list of what is in it (its
files open as files), a site opens inside the app — a web view whose every request goes through `Fetch`, with the
site's cookies kept by the phone per site. Addresses outside the site (another host) the page cannot reach.
