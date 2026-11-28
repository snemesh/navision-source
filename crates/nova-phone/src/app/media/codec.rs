// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Strict bounded encoding of the media domain (Intent tag 16, ResultBody tag 16). NOT a released wire. Placement v1 adds
//! intent tags 10–11 and body tags 7–8 only: every earlier tag keeps its bytes (docs/phone/b2-media-placement.md).
//! Capture v1 adds intent tags 12–13, body tags 9–10 and error tags 8–9, again changing no earlier byte
//! (docs/phone/b2-media-capture.md). File links v1 adds intent tags 14–15 and body tags 11–12, and no error tag
//! (docs/phone/b2-media-links.md). Places v1 adds intent tags 16–19 and body tags 13–15, and no error tag
//! (docs/phone/b2-media-places.md).
use super::*;
use crate::wire::{Wire, R, W, record, token_get, token_put};
use super::super::Result;
record!(Manifest {name,kind,size,sha256});
record!(Limits {max_chunk,max_blob,max_message,lifetime});
record!(FileRef {blob,manifest});
record!(Placement {entry,file,message});
record!(CaptureSource {kind,id,title,app,active});
record!(FileLink {entry,text});
record!(Place {entry,text,kind});
record!(FolderItem {name,folder,size});
record!(WebHeader {name,value});
macro_rules! unit_enum { ($t:ty; $($tag:literal => $v:path),+) => {impl Wire for $t {
    fn put(&self,w:&mut W)->crate::wire::Result<()> { match self { $($v=>$tag as u8),+ }.put(w) }
    fn get(r:&mut R<'_>)->crate::wire::Result<Self> { match u8::get(r)? { $($tag=>Ok($v)),+, _=>Err("unknown media enum") } }
}}; }
unit_enum!(MediaKind; 1=>MediaKind::Image,2=>MediaKind::Video,3=>MediaKind::Audio,4=>MediaKind::File);
unit_enum!(SourceKind; 1=>SourceKind::Screen,2=>SourceKind::Window,3=>SourceKind::Desk);
unit_enum!(PlaceKind; 1=>PlaceKind::File,2=>PlaceKind::Folder,3=>PlaceKind::Site);
unit_enum!(DeliveryStatus; 1=>DeliveryStatus::Accepted,2=>DeliveryStatus::Absent,3=>DeliveryStatus::Unknown,4=>DeliveryStatus::Conflict);
type Res<T> = crate::wire::Result<T>;
fn bytes_put(b: &[u8], w: &mut W) -> Res<()> { token_put(b, w, MAX_CHUNK) }
fn bytes_get(r: &mut R<'_>) -> Res<Vec<u8>> { token_get(r, MAX_CHUNK) }
impl Wire for Picture {
    fn put(&self, w: &mut W) -> Res<()> { self.width.put(w)?; self.height.put(w)?; self.sha256.put(w)?; token_put(&self.png, w, PREVIEW_MAX) }
    fn get(r: &mut R<'_>) -> Res<Self> {
        Ok(Self { width: Wire::get(r)?, height: Wire::get(r)?, sha256: Wire::get(r)?, png: token_get(r, PREVIEW_MAX)? })
    }
}
impl Wire for WebBody {
    fn put(&self, w: &mut W) -> Res<()> { match self {
        Self::Inline(b) => { 1u8.put(w)?; token_put(b, w, MAX_WEB_INLINE) }
        Self::Stored(f) => { 2u8.put(w)?; f.put(w) }
    }}
    fn get(r: &mut R<'_>) -> Res<Self> { Ok(match u8::get(r)? {
        1 => Self::Inline(token_get(r, MAX_WEB_INLINE)?), 2 => Self::Stored(Wire::get(r)?), _ => return Err("web body"),
    })}
}
macro_rules! put_fields { ($w:ident,$tag:literal,$($x:expr),+) => {{ ($tag as u8).put($w)?; $($x.put($w)?;)+ Ok(()) }}; }
impl Wire for UploadState {
    fn put(&self, w: &mut W) -> Res<()> { match self {
        Self::Open => 1u8.put(w), Self::Complete { blob } => put_fields!(w, 2, blob), Self::Cancelled => 3u8.put(w), Self::Expired => 4u8.put(w),
    }}
    fn get(r: &mut R<'_>) -> Res<Self> { Ok(match u8::get(r)? {
        1 => Self::Open, 2 => Self::Complete { blob: Wire::get(r)? }, 3 => Self::Cancelled, 4 => Self::Expired, _ => return Err("upload state"),
    })}
}
impl Wire for MediaError {
    fn put(&self, w: &mut W) -> Res<()> { match self {
        Self::NotFound => 1u8.put(w), Self::OffsetMismatch { offset } => put_fields!(w, 2, offset), Self::HashMismatch => 3u8.put(w),
        Self::TooLarge => 4u8.put(w), Self::Cancelled => 5u8.put(w), Self::Expired => 6u8.put(w), Self::Storage => 7u8.put(w),
        Self::Locked => 8u8.put(w), Self::Unavailable => 9u8.put(w),
    }}
    fn get(r: &mut R<'_>) -> Res<Self> { Ok(match u8::get(r)? {
        1 => Self::NotFound, 2 => Self::OffsetMismatch { offset: Wire::get(r)? }, 3 => Self::HashMismatch, 4 => Self::TooLarge,
        5 => Self::Cancelled, 6 => Self::Expired, 7 => Self::Storage, 8 => Self::Locked, 9 => Self::Unavailable,
        _ => return Err("media error"),
    })}
}
impl Wire for MediaIntent {
    fn put(&self, w: &mut W) -> Res<()> { match self {
        Self::Limits { target } => put_fields!(w, 1, target),
        Self::Prepare { target, manifest } => put_fields!(w, 2, target, manifest),
        Self::Append { target, upload, offset, chunk } => { put_fields!(w, 3, target, upload, offset)?; bytes_put(chunk, w) }
        Self::Finish { target, upload } => put_fields!(w, 4, target, upload),
        Self::Cancel { target, upload } => put_fields!(w, 5, target, upload),
        Self::SayWith { target, message, text, blobs } => put_fields!(w, 6, target, message, text, blobs),
        Self::Status { target, message } => put_fields!(w, 7, target, message),
        Self::Files { target } => put_fields!(w, 8, target),
        Self::Download { target, blob, offset, length } => put_fields!(w, 9, target, blob, offset, length),
        Self::Placed { target } => put_fields!(w, 10, target),
        Self::Preview { target, blob, edge } => put_fields!(w, 11, target, blob, edge),
        Self::Sources { target } => put_fields!(w, 12, target),
        Self::Capture { target, kind, id } => put_fields!(w, 13, target, kind, id),
        Self::Links { target } => put_fields!(w, 14, target),
        Self::Open { target, entry, text } => put_fields!(w, 15, target, entry, text),
        Self::Places { target } => put_fields!(w, 16, target),
        Self::Listing { target, entry, text, below } => put_fields!(w, 17, target, entry, text, below),
        Self::OpenBelow { target, entry, text, below } => put_fields!(w, 18, target, entry, text, below),
        Self::Fetch { target, entry, text, method, path, headers, body } => {
            put_fields!(w, 19, target, entry, text, method, path, headers)?; token_put(body, w, MAX_WEB_INLINE)
        }
    }}
    fn get(r: &mut R<'_>) -> Res<Self> { Ok(match u8::get(r)? {
        1 => Self::Limits { target: Wire::get(r)? },
        2 => Self::Prepare { target: Wire::get(r)?, manifest: Wire::get(r)? },
        3 => Self::Append { target: Wire::get(r)?, upload: Wire::get(r)?, offset: Wire::get(r)?, chunk: bytes_get(r)? },
        4 => Self::Finish { target: Wire::get(r)?, upload: Wire::get(r)? },
        5 => Self::Cancel { target: Wire::get(r)?, upload: Wire::get(r)? },
        6 => Self::SayWith { target: Wire::get(r)?, message: Wire::get(r)?, text: Wire::get(r)?, blobs: Wire::get(r)? },
        7 => Self::Status { target: Wire::get(r)?, message: Wire::get(r)? },
        8 => Self::Files { target: Wire::get(r)? },
        9 => Self::Download { target: Wire::get(r)?, blob: Wire::get(r)?, offset: Wire::get(r)?, length: Wire::get(r)? },
        10 => Self::Placed { target: Wire::get(r)? },
        11 => Self::Preview { target: Wire::get(r)?, blob: Wire::get(r)?, edge: Wire::get(r)? },
        12 => Self::Sources { target: Wire::get(r)? },
        13 => Self::Capture { target: Wire::get(r)?, kind: Wire::get(r)?, id: Wire::get(r)? },
        14 => Self::Links { target: Wire::get(r)? },
        15 => Self::Open { target: Wire::get(r)?, entry: Wire::get(r)?, text: Wire::get(r)? },
        16 => Self::Places { target: Wire::get(r)? },
        17 => Self::Listing { target: Wire::get(r)?, entry: Wire::get(r)?, text: Wire::get(r)?, below: Wire::get(r)? },
        18 => Self::OpenBelow { target: Wire::get(r)?, entry: Wire::get(r)?, text: Wire::get(r)?, below: Wire::get(r)? },
        19 => Self::Fetch { target: Wire::get(r)?, entry: Wire::get(r)?, text: Wire::get(r)?, method: Wire::get(r)?, path: Wire::get(r)?,
            headers: Wire::get(r)?, body: token_get(r, MAX_WEB_INLINE)? },
        _ => return Err("unknown media operation"),
    })}
}
impl Wire for MediaBody {
    fn put(&self, w: &mut W) -> Res<()> { match self {
        Self::Limits(l) => put_fields!(w, 1, l),
        Self::Upload { upload, manifest, offset, state } => put_fields!(w, 2, upload, manifest, offset, state),
        Self::Refused(e) => put_fields!(w, 3, e),
        Self::Status { message, status } => put_fields!(w, 4, message, status),
        Self::Files { files } => put_fields!(w, 5, files),
        Self::Chunk { blob, size, sha256, offset, bytes } => { put_fields!(w, 6, blob, size, sha256, offset)?; bytes_put(bytes, w) }
        Self::Placed { files } => put_fields!(w, 7, files),
        Self::Preview { blob, picture } => put_fields!(w, 8, blob, picture),
        Self::Sources { sources } => put_fields!(w, 9, sources),
        Self::Captured { kind, id, file } => put_fields!(w, 10, kind, id, file),
        Self::Links { links } => put_fields!(w, 11, links),
        Self::Opened { file } => put_fields!(w, 12, file),
        Self::Places { places } => put_fields!(w, 13, places),
        Self::Listing { items } => put_fields!(w, 14, items),
        Self::Fetched { status, headers, body } => put_fields!(w, 15, status, headers, body),
    }}
    fn get(r: &mut R<'_>) -> Res<Self> { Ok(match u8::get(r)? {
        1 => Self::Limits(Wire::get(r)?),
        2 => Self::Upload { upload: Wire::get(r)?, manifest: Wire::get(r)?, offset: Wire::get(r)?, state: Wire::get(r)? },
        3 => Self::Refused(Wire::get(r)?),
        4 => Self::Status { message: Wire::get(r)?, status: Wire::get(r)? },
        5 => Self::Files { files: Wire::get(r)? },
        6 => Self::Chunk { blob: Wire::get(r)?, size: Wire::get(r)?, sha256: Wire::get(r)?, offset: Wire::get(r)?, bytes: bytes_get(r)? },
        7 => Self::Placed { files: Wire::get(r)? },
        8 => Self::Preview { blob: Wire::get(r)?, picture: Wire::get(r)? },
        9 => Self::Sources { sources: Wire::get(r)? },
        10 => Self::Captured { kind: Wire::get(r)?, id: Wire::get(r)?, file: Wire::get(r)? },
        11 => Self::Links { links: Wire::get(r)? },
        12 => Self::Opened { file: Wire::get(r)? },
        13 => Self::Places { places: Wire::get(r)? },
        14 => Self::Listing { items: Wire::get(r)? },
        15 => Self::Fetched { status: Wire::get(r)?, headers: Wire::get(r)?, body: Wire::get(r)? },
        _ => return Err("media result tag"),
    })}
}
pub(super) fn upload_id(b: &Binding, t: &Target, m: &Manifest) -> Res<Id> {
    let mut w = W(b"NAVISION-CONNECT-MEDIA-UPLOAD\0".to_vec()); b.put(&mut w)?; t.put(&mut w)?; m.put(&mut w)?; Ok(super::super::digest(&w.0))
}
