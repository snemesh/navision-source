// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Media domain rules and answer binding. No storage or authority decisions: those are the owner's.
use super::*;
use super::super::Result;
fn require(ok: bool) -> Result<()> { if ok { Ok(()) } else { Err("media semantics") } }
fn id(v: &Id) -> Result<()> { require(*v != [0; 32]) }
/// One path component only: never a path, never hidden, never a dot entry or a control character.
fn name(n: &str) -> Result<()> {
    require(!n.is_empty() && n.len() <= MAX_NAME && n != "." && n != ".." && !n.starts_with('.')
        && !n.chars().any(|c| c == '/' || c == '\\' || c.is_control()))
}
fn manifest(m: &Manifest) -> Result<()> { name(&m.name)?; require(m.size > 0)?; id(&m.sha256) }
/// A window has the owner's number, never 0; the screen and the desk are named by their kind alone.
fn source(kind: SourceKind, n: u64) -> Result<()> { require((kind == SourceKind::Window) == (n != 0)) }
/// Words shown to the person: bounded, one line, no control characters.
fn words(t: &str) -> Result<()> { require(t.len() <= MAX_SOURCE_TEXT && !t.chars().any(char::is_control)) }
/// A link's span (file links v1): a journal entry's `seq` (never 0) and its text, bounded, without control characters.
fn link(entry: u64, text: &str) -> Result<()> {
    require(entry > 0 && !text.trim().is_empty() && text.len() <= MAX_LINK_TEXT && !text.chars().any(char::is_control))
}
fn file(f: &FileRef) -> Result<()> { id(&f.blob)?; manifest(&f.manifest) }
/// A path below a named folder (places v1): shown names only, at most `MAX_BELOW` of them.
fn below(names: &[String]) -> Result<()> { require(names.len() <= MAX_BELOW)?; names.iter().try_for_each(|n| name(n)) }
/// HTTP headers (places v1): token names, values without control characters but a tab, together bounded.
fn headers(h: &[WebHeader]) -> Result<()> {
    let token = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    require(h.iter().map(|x| x.name.len() + x.value.len()).sum::<usize>() <= MAX_WEB_HEADERS)?;
    for x in h { require(token(&x.name) && !x.value.chars().any(|c| c.is_control() && c != '\t'))?; }
    Ok(())
}
pub(crate) fn document(i: &MediaIntent) -> Result<()> {
    match i {
        MediaIntent::Limits { .. } | MediaIntent::Files { .. } => Ok(()),
        MediaIntent::Prepare { manifest: m, .. } => manifest(m),
        MediaIntent::Append { upload, offset, chunk, .. } => { id(upload)?; require(!chunk.is_empty() && chunk.len() <= MAX_CHUNK
            && offset.checked_add(chunk.len() as u64).is_some()) }
        MediaIntent::Finish { upload, .. } | MediaIntent::Cancel { upload, .. } => id(upload),
        MediaIntent::SayWith { message, text, blobs, .. } => {
            require(*message != [0; 16] && text.len() <= super::super::MAX_TEXT && !text.contains('\0') && !blobs.is_empty())?;
            for (n, b) in blobs.iter().enumerate() { id(b)?; require(!blobs[..n].contains(b))?; }
            Ok(())
        }
        MediaIntent::Status { message, .. } => require(*message != [0; 16]),
        MediaIntent::Download { blob, offset, length, .. } => { id(blob)?;
            require(*length > 0 && *length as usize <= MAX_CHUNK && offset.checked_add(u64::from(*length)).is_some()) }
        MediaIntent::Placed { .. } | MediaIntent::Sources { .. } => Ok(()),
        MediaIntent::Preview { blob, edge, .. } => { id(blob)?; require((PREVIEW_EDGE_MIN..=PREVIEW_EDGE_MAX).contains(edge)) }
        MediaIntent::Capture { kind, id: n, .. } => source(*kind, *n),
        MediaIntent::Links { .. } => Ok(()),
        MediaIntent::Open { entry, text, .. } => link(*entry, text),
        MediaIntent::Places { .. } => Ok(()),
        MediaIntent::Listing { entry, text, below: b, .. } | MediaIntent::OpenBelow { entry, text, below: b, .. } => { link(*entry, text)?; below(b) }
        MediaIntent::Fetch { entry, text, method, path, headers: h, body, .. } => {
            link(*entry, text)?; headers(h)?;
            require(WEB_METHODS.contains(&method.as_str()) && path.starts_with('/') && path.len() <= MAX_WEB_PATH
                && !path.chars().any(|c| c.is_control() || c == ' ') && body.len() <= MAX_WEB_INLINE)
        }
    }
}
pub(crate) fn body(b: &MediaBody) -> Result<()> {
    match b {
        MediaBody::Limits(l) => require(l.max_chunk > 0 && l.max_chunk as usize <= MAX_CHUNK && l.max_blob > 0
            && l.max_message >= l.max_blob && l.lifetime > 0),
        MediaBody::Upload { upload, manifest: m, offset, state } => { id(upload)?; manifest(m)?; require(*offset <= m.size)?;
            match state { UploadState::Complete { blob } => { id(blob)?; require(*offset == m.size) }, _ => Ok(()) } }
        MediaBody::Refused(_) | MediaBody::Status { .. } => Ok(()),
        MediaBody::Files { files } => { for f in files { id(&f.blob)?; manifest(&f.manifest)?; } Ok(()) }
        MediaBody::Chunk { blob, size, sha256, offset, bytes } => { id(blob)?; id(sha256)?;
            require(*size > 0 && offset.checked_add(bytes.len() as u64).is_some_and(|end| end <= *size)) }
        MediaBody::Placed { files } => {
            for (n, p) in files.iter().enumerate() {
                id(&p.file.blob)?; manifest(&p.file.manifest)?; require(p.message != Some([0; 16]))?;
                require(!files[..n].iter().any(|q| q.file.blob == p.file.blob))?;
            }
            Ok(())
        }
        MediaBody::Preview { blob, picture } => { id(blob)?; match picture { None => Ok(()), Some(p) => { id(&p.sha256)?;
            require(p.width > 0 && p.height > 0 && p.width.max(p.height) <= PREVIEW_EDGE_MAX && !p.png.is_empty()) } } }
        MediaBody::Sources { sources } => {
            require(sources.len() <= MAX_SOURCES)?;
            for (n, s) in sources.iter().enumerate() {
                source(s.kind, s.id)?; words(&s.title)?; words(&s.app)?;
                require((s.kind == SourceKind::Window || !s.active) && !sources[..n].iter().any(|q| (q.kind, q.id) == (s.kind, s.id)))?;
            }
            Ok(())
        }
        MediaBody::Captured { kind, id: n, file } => { source(*kind, *n)?; id(&file.blob)?; manifest(&file.manifest)?;
            require(file.manifest.kind == MediaKind::Image) }
        MediaBody::Links { links } => {
            require(links.len() <= MAX_LINKS)?;
            for (n, l) in links.iter().enumerate() { link(l.entry, &l.text)?; require(!links[..n].contains(l))?; }
            Ok(())
        }
        MediaBody::Opened { file: f } => file(f),
        MediaBody::Places { places } => {
            require(places.len() <= MAX_LINKS)?;
            for (n, p) in places.iter().enumerate() {
                link(p.entry, &p.text)?; require(!places[..n].iter().any(|q| (q.entry, &q.text) == (p.entry, &p.text)))?;
            }
            Ok(())
        }
        MediaBody::Listing { items } => {
            require(items.len() <= MAX_LISTING)?;
            for (n, i) in items.iter().enumerate() {
                name(&i.name)?; require((!i.folder || i.size == 0) && !items[..n].iter().any(|q| q.name == i.name))?;
            }
            Ok(())
        }
        MediaBody::Fetched { status, headers: h, body } => {
            require((100..=599).contains(status))?; headers(h)?;
            match body { WebBody::Inline(b) => require(b.len() <= MAX_WEB_INLINE), WebBody::Stored(f) => file(f) }
        }
    }
}
/// The owner's media answer is about exactly this intent: same upload, manifest, offsets, message or capability.
pub(crate) fn answer(body: &MediaBody, intent: &MediaIntent, binding: &Binding) -> Result<()> {
    match (body, intent) {
        (MediaBody::Refused(_), MediaIntent::Prepare { .. } | MediaIntent::Append { .. } | MediaIntent::Finish { .. }
            | MediaIntent::Cancel { .. } | MediaIntent::Download { .. } | MediaIntent::SayWith { .. } | MediaIntent::Files { .. }
            | MediaIntent::Placed { .. } | MediaIntent::Preview { .. } | MediaIntent::Sources { .. } | MediaIntent::Capture { .. }
            | MediaIntent::Links { .. } | MediaIntent::Open { .. } | MediaIntent::Places { .. } | MediaIntent::Listing { .. }
            | MediaIntent::OpenBelow { .. } | MediaIntent::Fetch { .. }) => Ok(()),
        (MediaBody::Limits(_), MediaIntent::Limits { .. }) => Ok(()),
        (MediaBody::Upload { upload, manifest: m, offset, state }, MediaIntent::Prepare { target, manifest: asked }) => {
            require(m == asked && *upload == upload_id(binding, target, asked)?)?;
            require(!matches!(state, UploadState::Open) || *offset < m.size)
        }
        (MediaBody::Upload { upload, offset, state, .. }, MediaIntent::Append { upload: asked, offset: at, chunk, .. }) =>
            require(upload == asked && matches!(state, UploadState::Open | UploadState::Complete { .. })
                && *offset == at + chunk.len() as u64),
        (MediaBody::Upload { upload, state, .. }, MediaIntent::Finish { upload: asked, .. }) =>
            require(upload == asked && matches!(state, UploadState::Complete { .. })),
        (MediaBody::Upload { upload, state, .. }, MediaIntent::Cancel { upload: asked, .. }) =>
            require(upload == asked && *state == UploadState::Cancelled),
        (MediaBody::Status { message, .. }, MediaIntent::Status { message: asked, .. }) => require(message == asked),
        (MediaBody::Files { .. }, MediaIntent::Files { .. }) => Ok(()),
        (MediaBody::Chunk { blob, offset, bytes, size, .. }, MediaIntent::Download { blob: asked, offset: at, length, .. }) =>
            require(blob == asked && offset == at && bytes.len() <= *length as usize && (!bytes.is_empty() || offset == size)),
        (MediaBody::Placed { .. }, MediaIntent::Placed { .. }) => Ok(()),
        (MediaBody::Preview { blob, picture }, MediaIntent::Preview { blob: asked, edge, .. }) =>
            require(blob == asked && picture.as_ref().is_none_or(|p| p.width.max(p.height) <= *edge)),
        (MediaBody::Sources { .. }, MediaIntent::Sources { .. }) => Ok(()),
        (MediaBody::Captured { kind, id, .. }, MediaIntent::Capture { kind: asked, id: of, .. }) => require(kind == asked && id == of),
        (MediaBody::Links { .. }, MediaIntent::Links { .. }) | (MediaBody::Opened { .. }, MediaIntent::Open { .. }) => Ok(()),
        (MediaBody::Places { .. }, MediaIntent::Places { .. }) | (MediaBody::Listing { .. }, MediaIntent::Listing { .. })
            | (MediaBody::Opened { .. }, MediaIntent::OpenBelow { .. }) | (MediaBody::Fetched { .. }, MediaIntent::Fetch { .. }) => Ok(()),
        _ => Err("media answer/intent mismatch"),
    }
}
