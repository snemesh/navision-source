// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Media (M1) typed domain of the contract: resumable content-checked blob upload, an atomic message with blob
//! references, scoped download. Semantics from 552's request (docs/media/CONTRACT.md) and tus 1.0's authoritative
//! offset / conditional append / checksum / termination — only the meaning, not its HTTP wire. No paths ever cross:
//! the phone names a file by a single validated component and the owner answers with opaque capabilities.
mod codec;
mod validate;
pub(crate) use validate::{document as validate_document, answer as validate_answer, body as validate_body};
use super::{Binding, Id, Target};

/// Largest chunk one Append may carry: half the signed body budget (512 KiB), leaving room for context and
/// signature, so a chunk never trips the frame bound. The owner may advertise less in `Limits`.
pub const MAX_CHUNK: usize = 256 * 1024;
/// A file name is one path component, as a filesystem allows (255 bytes).
pub const MAX_NAME: usize = 255;
/// A preview's longer side, in pixels, the phone may ask for (`Preview.edge`): a thumbnail of a message, not a picture.
pub const PREVIEW_EDGE_MIN: u16 = 32;
pub const PREVIEW_EDGE_MAX: u16 = 512;
/// A preview's encoded bytes at most: one chunk, so it travels in its answer (the frame bound holds).
pub const PREVIEW_MAX: usize = MAX_CHUNK;

/// Capture v1 (docs/phone/b2-media-capture.md): the answer to `Sources` names at most this many things to take a
/// picture of, each with a title and an application name of at most this many bytes.
pub const MAX_SOURCES: usize = 64;
pub const MAX_SOURCE_TEXT: usize = 160;

/// File links v1 (docs/phone/b2-media-links.md): the answer to `Links` names at most this many spans, each at most this
/// many bytes of text — the newest entries' first. The codec's collection bound; 128 × 512 bytes leave the frame bound
/// far away.
pub const MAX_LINKS: usize = 128;
pub const MAX_LINK_TEXT: usize = 512;

/// Places v1 (docs/phone/b2-media-places.md): a folder's answer names at most this many things (the codec's collection
/// bound), a path below a named folder at most this many names.
pub const MAX_LISTING: usize = 128;
pub const MAX_BELOW: usize = 32;
/// Places v1, a site of the computer: a request's or an answer's headers together at most this many bytes, its path
/// with the query at most this many, a body travelling inside the answer (or the request) at most this many — a larger
/// answer is a capability the phone downloads in chunks. Together far below the frame bound.
pub const MAX_WEB_HEADERS: usize = 32 * 1024;
pub const MAX_WEB_PATH: usize = 8 * 1024;
pub const MAX_WEB_INLINE: usize = 128 * 1024;
/// The methods a page may send to its site.
pub const WEB_METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind { Image, Video, Audio, File }
/// What a picture is taken of (capture v1): the whole screen the person looks at, one window of it, or the agent's
/// own desk (the nested desktop where an agent works).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind { Screen, Window, Desk }
/// One thing the phone may ask a picture of. `id` is the owner's number of a window (never 0) and 0 for the screen
/// and the desk; it names the window only for a moment: a window closed since is `NotFound` at `Capture`.
/// `active`: the window the person works in now (the screen and the desk: false).
/// A span of one journal entry's text that the computer opens as a file (file links v1): `entry` is the `seq` of that
/// entry (the same `seq` `Entries` carries), `text` the span exactly as the phone shows it — a Markdown link's words, a
/// code span without its backticks, a path as written. The phone underlines those spans and repeats the pair in `Open`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLink { pub entry: u64, pub text: String }
/// What a span of the agent's words leads to (places v1): a file (as file links v1), a folder, or a site running on the
/// computer itself (`http://localhost:5173`, `http://app.localhost:8080`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceKind { File, Folder, Site }
/// A span of one journal entry that leads somewhere (places v1): `entry` and `text` as in `FileLink`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place { pub entry: u64, pub text: String, pub kind: PlaceKind }
/// One thing in a folder (places v1): its name (one shown component), whether it is a folder, a file's size in bytes
/// (0 for a folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderItem { pub name: String, pub folder: bool, pub size: u64 }
/// One HTTP header of a site's request or answer (places v1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebHeader { pub name: String, pub value: String }
/// A site's answer body: in the answer itself, or a capability of the asked target the phone downloads (larger ones).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebBody { Inline(Vec<u8>), Stored(FileRef) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureSource { pub kind: SourceKind, pub id: u64, pub title: String, pub app: String, pub active: bool }
/// Immutable identity of one file the phone offers: what it is, how big, and its SHA-256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest { pub name: String, pub kind: MediaKind, pub size: u64, pub sha256: Id }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaIntent {
    /// The owner's negotiated limits for this target.
    Limits { target: Target },
    /// Idempotent create-or-lookup by manifest identity; answers the durable offset.
    Prepare { target: Target, manifest: Manifest },
    /// Conditional append: applied only at exactly the durable offset; durable before the answer.
    Append { target: Target, upload: Id, offset: u64, chunk: Vec<u8> },
    /// Verify size and SHA-256 of what is stored; answers an opaque scoped capability.
    Finish { target: Target, upload: Id },
    Cancel { target: Target, upload: Id },
    /// One atomic message: comment plus blob capabilities, deduplicated by the full binding and payload.
    SayWith { target: Target, message: [u8; 16], text: String, blobs: Vec<Id> },
    /// What became of a message id: accepted, absent, unknown (never inferred from the id alone).
    Status { target: Target, message: [u8; 16] },
    /// The capabilities this target may download.
    Files { target: Target },
    /// A bounded range of one capability's immutable bytes.
    Download { target: Target, blob: Id, offset: u64, length: u32 },
    /// Placement v1 (tag 10, docs/phone/b2-media-placement.md): the session's downloadable files, each with the journal
    /// entry that names it. Only a client that knows the tag sends it; an owner before it refuses the frame (unknown
    /// media operation) and the connection ends without an answer — the client then keeps `Files`.
    Placed { target: Target },
    /// Placement v1 (tag 11): a small picture of one capability, fitted into `edge` px on its longer side.
    Preview { target: Target, blob: Id, edge: u16 },
    /// Capture v1 (tag 12): what can be taken a picture of right now. Only a client that knows the tag sends it; an
    /// owner before it refuses the frame, as with `Placed`.
    Sources { target: Target },
    /// Capture v1 (tag 13): take a picture of one source now. The answer is a capability of this target, as a finished
    /// upload is: the phone downloads and previews it, and `SayWith` puts it into the conversation. Nothing is said
    /// to anyone by `Capture` itself.
    Capture { target: Target, kind: SourceKind, id: u64 },
    /// File links v1 (tag 14, docs/phone/b2-media-links.md): which spans of the session's entries are links to files
    /// the computer would open. Only a client that knows the tag sends it; an owner before it refuses the frame, as with
    /// `Placed` — the phone then shows those spans as plain text.
    Links { target: Target },
    /// File links v1 (tag 15): open the file the span `text` of entry `entry` links to — a pair `Links` gave, never a
    /// path. The answer is a capability of this target holding the file as it was at this moment.
    Open { target: Target, entry: u64, text: String },
    /// Places v1 (tag 16, docs/phone/b2-media-places.md): every span of the session's entries that leads somewhere — a
    /// file, a folder, a site of the computer. Only a client that knows the tag sends it; an owner before it refuses the
    /// frame, as with `Placed` — the phone then asks `Links`.
    Places { target: Target },
    /// Places v1 (tag 17): what is in the folder the span leads to, or in the folder `below` names inside it (shown
    /// names only, never a path).
    Listing { target: Target, entry: u64, text: String, below: Vec<String> },
    /// Places v1 (tag 18): open the file `below` names inside the folder the span leads to, as `Open` opens a file.
    OpenBelow { target: Target, entry: u64, text: String, below: Vec<String> },
    /// Places v1 (tag 19): one request of a page to the site the span leads to: the computer asks that site itself and
    /// answers what it said. `path` begins with `/` and carries the query.
    Fetch { target: Target, entry: u64, text: String, method: String, path: String, headers: Vec<WebHeader>, body: Vec<u8> },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits { pub max_chunk: u32, pub max_blob: u64, pub max_message: u64, pub lifetime: u64 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadState { Open, Complete { blob: Id }, Cancelled, Expired }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaError {
    NotFound, OffsetMismatch { offset: u64 }, HashMismatch, TooLarge, Cancelled, Expired,
    /// The owner could not make the step durable; nothing was acknowledged.
    Storage,
    /// Capture v1: the screen is locked; nothing of it is shown to anyone.
    Locked,
    /// Capture v1: there is no desktop to take a picture of (no session at the monitor, the agent's desk is not open).
    Unavailable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryStatus { Accepted, Absent, Unknown, Conflict }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRef { pub blob: Id, pub manifest: Manifest }
/// A file at its place in the session (placement v1): `entry` is the `seq` of the journal entry that names it — a user
/// message with it attached, or a tool's pictures (`Withheld` on the phone) — the same `seq` `Entries` carries.
/// `message`: the phone's own message id (`SayWith`) when THIS device's binding sent that entry, else `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement { pub entry: u64, pub file: FileRef, pub message: Option<[u8; 16]> }
/// A preview's PNG: its size in pixels and the SHA-256 of `png`, which the phone checks before it shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture { pub width: u16, pub height: u16, pub sha256: Id, pub png: Vec<u8> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaBody {
    Limits(Limits),
    Upload { upload: Id, manifest: Manifest, offset: u64, state: UploadState },
    Refused(MediaError),
    Status { message: [u8; 16], status: DeliveryStatus },
    Files { files: Vec<FileRef> },
    Chunk { blob: Id, size: u64, sha256: Id, offset: u64, bytes: Vec<u8> },
    /// Placement v1 (tag 7): answers `Placed` only, so an older phone never meets it.
    Placed { files: Vec<Placement> },
    /// Placement v1 (tag 8): answers `Preview` only; `None` — not a picture the owner can draw (a document, HEIC, too big).
    Preview { blob: Id, picture: Option<Picture> },
    /// Capture v1 (tag 9): answers `Sources` only. The screen first, then the desk if it is open, then the windows,
    /// the active one first.
    Sources { sources: Vec<CaptureSource> },
    /// Capture v1 (tag 10): answers `Capture` only: the picture (a PNG) as a capability of the asked target.
    Captured { kind: SourceKind, id: u64, file: FileRef },
    /// File links v1 (tag 11): answers `Links` only, the newest entries first, each span once.
    Links { links: Vec<FileLink> },
    /// File links v1 (tag 12): answers `Open` only: a copy of the file taken at `Open`, as a capability of the asked target.
    Opened { file: FileRef },
    /// Places v1 (tag 13): answers `Places` only, the newest entries first, each span once.
    Places { places: Vec<Place> },
    /// Places v1 (tag 14): answers `Listing` only: folders first, then files, each by name.
    Listing { items: Vec<FolderItem> },
    /// Places v1 (tag 15): answers `Fetch` only: what the site said.
    Fetched { status: u16, headers: Vec<WebHeader>, body: WebBody },
}
impl MediaIntent {
    pub fn target(&self) -> &Target {
        match self {
            Self::Limits { target } | Self::Prepare { target, .. } | Self::Append { target, .. } | Self::Finish { target, .. }
            | Self::Cancel { target, .. } | Self::SayWith { target, .. } | Self::Status { target, .. } | Self::Files { target }
            | Self::Download { target, .. } | Self::Placed { target } | Self::Preview { target, .. } | Self::Sources { target }
            | Self::Capture { target, .. } | Self::Links { target } | Self::Open { target, .. } | Self::Places { target }
            | Self::Listing { target, .. } | Self::OpenBelow { target, .. } | Self::Fetch { target, .. } => target,
        }
    }
}
/// The upload a manifest names for this binding and target: both sides compute it; Prepare must answer it.
pub fn upload_id(binding: &Binding, target: &Target, manifest: &Manifest) -> super::Result<Id> {
    codec::upload_id(binding, target, manifest)
}
