// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Client media steps over the verified one-intent `call`: resumable upload driven only by the owner's durable
//! offset, bounded verified download. Every retry decision after a transport failure is the CALLER's: calling
//! `upload` again resumes from what the owner made durable (Prepare), it never resends confirmed bytes.
use super::*;
use super::super::media::*;

/// File bytes the device offers, read at an offset (a picked asset, an exported video).
pub trait Source { fn read(&mut self, offset: u64, bytes: &mut [u8]) -> std::io::Result<usize>; }
/// Where downloaded bytes go, in order.
pub trait Sink { fn write(&mut self, bytes: &[u8]) -> std::io::Result<()>; }

/// One verified media answer, or the owner's typed read error.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer { Media(MediaBody), Owner(crate::ErrorCode) }
/// What `placed` learned (placement v1, docs/phone/b2-media-placement.md).
#[derive(Debug, PartialEq, Eq)]
pub enum Placed {
    Files(Vec<Placement>),
    /// The owner predates placement v1: it refused the frame and closed the connection before its challenge. Keep
    /// `Files` (and the phone's own places) for this computer; a newer owner answers on a later connection.
    Unsupported,
    Refused(MediaError),
    Owner(crate::ErrorCode),
}
/// What `sources` learned (capture v1, docs/phone/b2-media-capture.md).
#[derive(Debug, PartialEq, Eq)]
pub enum Sources {
    List(Vec<CaptureSource>),
    /// The owner predates capture v1 (see `Placed::Unsupported`): the phone keeps asking in words.
    Unsupported,
    Refused(MediaError),
    Owner(crate::ErrorCode),
}
/// What `links` learned (file links v1, docs/phone/b2-media-links.md).
#[derive(Debug, PartialEq, Eq)]
pub enum Links {
    List(Vec<FileLink>),
    /// The owner predates file links v1 (see `Placed::Unsupported`): the phone shows those spans as plain text.
    Unsupported,
    Refused(MediaError),
    Owner(crate::ErrorCode),
}
/// What `places` learned (places v1, docs/phone/b2-media-places.md).
#[derive(Debug, PartialEq, Eq)]
pub enum Places {
    List(Vec<Place>),
    /// The owner predates places v1 (see `Placed::Unsupported`): the phone asks `Links` for the files alone.
    Unsupported,
    Refused(MediaError),
    Owner(crate::ErrorCode),
}
/// One request of a page to its site (places v1): `path` begins with `/` and carries the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRequest { pub method: String, pub path: String, pub headers: Vec<WebHeader>, pub body: Vec<u8> }
/// A site's answer to one request of a page (places v1), its body in hand: downloaded and checked when it was large.
#[derive(Debug, PartialEq, Eq)]
pub struct Fetched { pub status: u16, pub headers: Vec<WebHeader>, pub body: Vec<u8> }
/// How an upload ended without a transport failure.
#[derive(Debug, PartialEq, Eq)]
pub enum Uploaded { Complete { blob: Id }, Refused(MediaError), Owner(crate::ErrorCode) }

/// Everything one media step needs: the device trust, its ports and a way to open a fresh connection.
pub struct Media<'a> {
    pub device: &'a Device, pub signer: &'a dyn Signer, pub fresh: &'a mut dyn Fresh,
    pub open: &'a mut dyn FnMut() -> std::io::Result<Box<dyn Connection>>,
}
impl Media<'_> {
    /// One media intent on one fresh connection; the answer is verified against it.
    pub fn ask(&mut self, intent: MediaIntent) -> Done<Answer> {
        let mut conn = (self.open)().map_err(io(false))?;
        let answer = call(self.device, self.signer, self.fresh, conn.as_mut(), &Intent::Media(intent))?;
        match answer.document.payload {
            Payload::Result { body: ResultBody::Media(body), .. } => Ok(Answer::Media(body)),
            Payload::Result { body: ResultBody::Error(code), .. } => Ok(Answer::Owner(code)),
            _ => Err(Error::Rejected("not a media answer")),
        }
    }
    /// The atomic message: its signed Receipt (`Accepted`/`Uncertain`/`Conflict`). An `Uncertain` or a transport
    /// failure after proof is resolved by `Status` or by resending the SAME message id, never by a new id.
    /// `Err(MediaError)`: refused before any reservation (a capability outside this target, too large).
    pub fn say(&mut self, target: Target, message: [u8; 16], text: String, blobs: Vec<Id>) -> Done<std::result::Result<Outcome, MediaError>> {
        let mut conn = (self.open)().map_err(io(false))?;
        let answer = call(self.device, self.signer, self.fresh, conn.as_mut(), &Intent::Media(MediaIntent::SayWith { target, message, text, blobs }))?;
        match answer.document.payload {
            Payload::Receipt { outcome, .. } => Ok(Ok(outcome)),
            Payload::Result { body: ResultBody::Media(MediaBody::Refused(e)), .. } => Ok(Err(e)),
            _ => Err(Error::Rejected("not a receipt")),
        }
    }
    /// The session's files with the journal entries that name them. An owner before placement v1 cannot answer the tag:
    /// it ends the connection before any challenge, which reads here as `Unsupported` only after `Files` on a fresh
    /// connection to the same owner is answered — a lost network stays a transport error the caller retries.
    pub fn placed(&mut self, target: &Target) -> Done<Placed> {
        match self.ask(MediaIntent::Placed { target: target.clone() }) {
            Ok(Answer::Media(MediaBody::Placed { files })) => Ok(Placed::Files(files)),
            Ok(Answer::Media(MediaBody::Refused(e))) => Ok(Placed::Refused(e)),
            Ok(Answer::Owner(code)) => Ok(Placed::Owner(code)),
            Ok(Answer::Media(_)) => Err(Error::Rejected("placed answer")),
            Err(Error::Transport { after_proof: false, error }) => match self.ask(MediaIntent::Files { target: target.clone() }) {
                Ok(Answer::Media(MediaBody::Files { .. })) => Ok(Placed::Unsupported),
                _ => Err(Error::Transport { after_proof: false, error }),
            },
            Err(e) => Err(e),
        }
    }
    /// A preview of `blob` fitted into `edge` px (clamped to the contract's bounds), its SHA-256 checked; `None` when
    /// the owner cannot draw that file. An owner before placement v1: a transport error before proof, as for `placed`.
    pub fn preview(&mut self, target: &Target, blob: Id, edge: u16) -> Done<std::result::Result<Option<Picture>, MediaError>> {
        let edge = edge.clamp(PREVIEW_EDGE_MIN, PREVIEW_EDGE_MAX);
        match self.ask(MediaIntent::Preview { target: target.clone(), blob, edge })? {
            Answer::Media(MediaBody::Preview { picture: Some(p), .. }) => {
                if ring::digest::digest(&ring::digest::SHA256, &p.png).as_ref() != p.sha256 { return Err(Error::Rejected("preview hash")); }
                Ok(Ok(Some(p)))
            }
            Answer::Media(MediaBody::Preview { picture: None, .. }) => Ok(Ok(None)),
            Answer::Media(MediaBody::Refused(e)) => Ok(Err(e)),
            Answer::Owner(_) => Ok(Err(MediaError::NotFound)),
            Answer::Media(_) => Err(Error::Rejected("preview answer")),
        }
    }
    /// What can be taken a picture of now. An owner before capture v1 ends the connection before any challenge, which
    /// reads as `Unsupported` only after `Files` on a fresh connection to the same owner is answered (as `placed`).
    pub fn sources(&mut self, target: &Target) -> Done<Sources> {
        match self.ask(MediaIntent::Sources { target: target.clone() }) {
            Ok(Answer::Media(MediaBody::Sources { sources })) => Ok(Sources::List(sources)),
            Ok(Answer::Media(MediaBody::Refused(e))) => Ok(Sources::Refused(e)),
            Ok(Answer::Owner(code)) => Ok(Sources::Owner(code)),
            Ok(Answer::Media(_)) => Err(Error::Rejected("sources answer")),
            Err(Error::Transport { after_proof: false, error }) => match self.ask(MediaIntent::Files { target: target.clone() }) {
                Ok(Answer::Media(MediaBody::Files { .. })) => Ok(Sources::Unsupported),
                _ => Err(Error::Transport { after_proof: false, error }),
            },
            Err(e) => Err(e),
        }
    }
    /// A picture of one source, taken now: a capability of this target to `download`, `preview` or `say`.
    pub fn capture(&mut self, target: &Target, kind: SourceKind, id: u64) -> Done<std::result::Result<FileRef, MediaError>> {
        match self.ask(MediaIntent::Capture { target: target.clone(), kind, id })? {
            Answer::Media(MediaBody::Captured { file, .. }) => Ok(Ok(file)),
            Answer::Media(MediaBody::Refused(e)) => Ok(Err(e)),
            Answer::Owner(_) => Ok(Err(MediaError::Unavailable)),
            Answer::Media(_) => Err(Error::Rejected("capture answer")),
        }
    }
    /// Which spans of the session's entries the computer opens as files. An owner before file links v1 ends the
    /// connection before any challenge, which reads as `Unsupported` only after `Files` on a fresh connection to the same
    /// owner is answered (as `placed`).
    pub fn links(&mut self, target: &Target) -> Done<Links> {
        match self.ask(MediaIntent::Links { target: target.clone() }) {
            Ok(Answer::Media(MediaBody::Links { links })) => Ok(Links::List(links)),
            Ok(Answer::Media(MediaBody::Refused(e))) => Ok(Links::Refused(e)),
            Ok(Answer::Owner(code)) => Ok(Links::Owner(code)),
            Ok(Answer::Media(_)) => Err(Error::Rejected("links answer")),
            Err(Error::Transport { after_proof: false, error }) => match self.ask(MediaIntent::Files { target: target.clone() }) {
                Ok(Answer::Media(MediaBody::Files { .. })) => Ok(Links::Unsupported),
                _ => Err(Error::Transport { after_proof: false, error }),
            },
            Err(e) => Err(e),
        }
    }
    /// The file a span of `links` leads to, copied at this moment: a capability of this target to `download` (its bytes
    /// checked against the manifest) or `preview`. `NotFound`: not a link of that entry, gone, or not one to show.
    pub fn open(&mut self, target: &Target, link: &FileLink) -> Done<std::result::Result<FileRef, MediaError>> {
        match self.ask(MediaIntent::Open { target: target.clone(), entry: link.entry, text: link.text.clone() })? {
            Answer::Media(MediaBody::Opened { file }) => Ok(Ok(file)),
            Answer::Media(MediaBody::Refused(e)) => Ok(Err(e)),
            Answer::Owner(_) => Ok(Err(MediaError::NotFound)),
            Answer::Media(_) => Err(Error::Rejected("open answer")),
        }
    }
    /// Every span of the session's entries that leads somewhere: a file, a folder, a site of the computer. An owner
    /// before places v1 reads as `Unsupported` as for `placed`.
    pub fn places(&mut self, target: &Target) -> Done<Places> {
        match self.ask(MediaIntent::Places { target: target.clone() }) {
            Ok(Answer::Media(MediaBody::Places { places })) => Ok(Places::List(places)),
            Ok(Answer::Media(MediaBody::Refused(e))) => Ok(Places::Refused(e)),
            Ok(Answer::Owner(code)) => Ok(Places::Owner(code)),
            Ok(Answer::Media(_)) => Err(Error::Rejected("places answer")),
            Err(Error::Transport { after_proof: false, error }) => match self.ask(MediaIntent::Files { target: target.clone() }) {
                Ok(Answer::Media(MediaBody::Files { .. })) => Ok(Places::Unsupported),
                _ => Err(Error::Transport { after_proof: false, error }),
            },
            Err(e) => Err(e),
        }
    }
    /// What is in the folder a span leads to, or in the one `below` names inside it.
    pub fn listing(&mut self, target: &Target, place: &Place, below: &[String]) -> Done<std::result::Result<Vec<FolderItem>, MediaError>> {
        let intent = MediaIntent::Listing { target: target.clone(), entry: place.entry, text: place.text.clone(), below: below.to_vec() };
        match self.ask(intent)? {
            Answer::Media(MediaBody::Listing { items }) => Ok(Ok(items)),
            Answer::Media(MediaBody::Refused(e)) => Ok(Err(e)),
            Answer::Owner(_) => Ok(Err(MediaError::NotFound)),
            Answer::Media(_) => Err(Error::Rejected("listing answer")),
        }
    }
    /// The file `below` names inside the folder a span leads to, copied at this moment (as `open`).
    pub fn open_below(&mut self, target: &Target, place: &Place, below: &[String]) -> Done<std::result::Result<FileRef, MediaError>> {
        let intent = MediaIntent::OpenBelow { target: target.clone(), entry: place.entry, text: place.text.clone(), below: below.to_vec() };
        match self.ask(intent)? {
            Answer::Media(MediaBody::Opened { file }) => Ok(Ok(file)),
            Answer::Media(MediaBody::Refused(e)) => Ok(Err(e)),
            Answer::Owner(_) => Ok(Err(MediaError::NotFound)),
            Answer::Media(_) => Err(Error::Rejected("open answer")),
        }
    }
    /// One request of a page to the site a span leads to. A large answer is downloaded in `chunk`-sized steps and checked.
    pub fn fetch(&mut self, target: &Target, place: &Place, request: WebRequest, chunk: u32) -> Done<std::result::Result<Fetched, MediaError>> {
        let WebRequest { method, path, headers, body } = request;
        let intent = MediaIntent::Fetch { target: target.clone(), entry: place.entry, text: place.text.clone(), method, path, headers, body };
        let (status, headers, body) = match self.ask(intent)? {
            Answer::Media(MediaBody::Fetched { status, headers, body }) => (status, headers, body),
            Answer::Media(MediaBody::Refused(e)) => return Ok(Err(e)),
            Answer::Owner(_) => return Ok(Err(MediaError::NotFound)),
            Answer::Media(_) => return Err(Error::Rejected("fetch answer")),
        };
        let body = match body {
            WebBody::Inline(bytes) => bytes,
            WebBody::Stored(file) => {
                struct Into(Vec<u8>);
                impl Sink for Into { fn write(&mut self, b: &[u8]) -> std::io::Result<()> { self.0.extend_from_slice(b); Ok(()) } }
                let mut sink = Into(Vec::with_capacity(file.manifest.size.min(64 << 20) as usize));
                if let Err(e) = self.download(target, &file, &mut sink, chunk)? { return Ok(Err(e)); }
                sink.0
            }
        };
        Ok(Ok(Fetched { status, headers, body }))
    }
    /// Prepare, append from the owner's durable offset in `chunk`-sized steps, Finish.
    pub fn upload(&mut self, target: &Target, manifest: &Manifest, source: &mut dyn Source, chunk: usize) -> Done<Uploaded> {
        let chunk = chunk.clamp(1, MAX_CHUNK);
        let upload = upload_id(&self.device.binding, target, manifest)?;
        let mut offset = match self.ask(MediaIntent::Prepare { target: target.clone(), manifest: manifest.clone() })? {
            Answer::Media(MediaBody::Upload { state: UploadState::Complete { blob }, .. }) => return Ok(Uploaded::Complete { blob }),
            Answer::Media(MediaBody::Upload { offset, state: UploadState::Open, .. }) => offset,
            Answer::Media(MediaBody::Refused(e)) => return Ok(Uploaded::Refused(e)),
            Answer::Media(MediaBody::Upload { state: UploadState::Cancelled, .. }) => return Ok(Uploaded::Refused(MediaError::Cancelled)),
            Answer::Media(MediaBody::Upload { state: UploadState::Expired, .. }) => return Ok(Uploaded::Refused(MediaError::Expired)),
            Answer::Owner(code) => return Ok(Uploaded::Owner(code)),
            Answer::Media(_) => return Err(Error::Rejected("prepare answer")),
        };
        let mut bytes = vec![0; chunk];
        while offset < manifest.size {
            let want = chunk.min((manifest.size - offset) as usize);
            let mut got = 0;
            while got < want {
                let n = source.read(offset + got as u64, &mut bytes[got..want]).map_err(io(false))?;
                if n == 0 { return Err(Error::Transport { after_proof: false, error: std::io::Error::other("source shorter than its manifest") }); }
                got += n;
            }
            let asked = MediaIntent::Append { target: target.clone(), upload, offset, chunk: bytes[..want].to_vec() };
            offset = match self.ask(asked)? {
                Answer::Media(MediaBody::Upload { offset: next, .. }) => next,
                // The owner is authoritative: a chunk it already holds (lost ACK) moves us FORWARD to its offset only.
                Answer::Media(MediaBody::Refused(MediaError::OffsetMismatch { offset: durable })) if durable > offset => durable,
                Answer::Media(MediaBody::Refused(e)) => return Ok(Uploaded::Refused(e)),
                Answer::Owner(code) => return Ok(Uploaded::Owner(code)),
                Answer::Media(_) => return Err(Error::Rejected("append answer")),
            };
        }
        match self.ask(MediaIntent::Finish { target: target.clone(), upload })? {
            Answer::Media(MediaBody::Upload { state: UploadState::Complete { blob }, .. }) => Ok(Uploaded::Complete { blob }),
            Answer::Media(MediaBody::Refused(e)) => Ok(Uploaded::Refused(e)),
            Answer::Owner(code) => Ok(Uploaded::Owner(code)),
            Answer::Media(_) => Err(Error::Rejected("finish answer")),
        }
    }
    /// All bytes of `file` into `sink`, each range checked against the immutable size/hash and the whole against
    /// the SHA-256; a mismatch is a rejection, and the sink then holds unverified bytes the caller discards.
    pub fn download(&mut self, target: &Target, file: &FileRef, sink: &mut dyn Sink, chunk: u32) -> Done<std::result::Result<(), MediaError>> {
        let chunk = chunk.clamp(1, MAX_CHUNK as u32);
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256); let mut offset = 0;
        while offset < file.manifest.size {
            let length = chunk.min((file.manifest.size - offset).min(u64::from(u32::MAX)) as u32);
            match self.ask(MediaIntent::Download { target: target.clone(), blob: file.blob, offset, length })? {
                Answer::Media(MediaBody::Chunk { size, sha256, bytes, .. }) => {
                    if size != file.manifest.size || sha256 != file.manifest.sha256 || bytes.is_empty() {
                        return Err(Error::Rejected("download identity changed"));
                    }
                    hash.update(&bytes); sink.write(&bytes).map_err(io(true))?; offset += bytes.len() as u64;
                }
                Answer::Media(MediaBody::Refused(e)) => return Ok(Err(e)),
                Answer::Owner(_) => return Ok(Err(MediaError::NotFound)),
                Answer::Media(_) => return Err(Error::Rejected("download answer")),
            }
        }
        if hash.finish().as_ref() != file.manifest.sha256 { return Err(Error::Rejected("download hash")); }
        Ok(Ok(()))
    }
}
