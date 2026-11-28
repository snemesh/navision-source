// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Durable staging of phone uploads (media, plan R7) in the owner's private state: authoritative offset, conditional append, verified
//! finish, opaque capabilities. Semantics after tus 1.0 (offset is the server's, append only
//! at it, checksum before use, termination), not its wire. One snapshot, rewritten atomically after every change
//! and fsynced with its folder BEFORE the answer: an answered offset is on disk. Bytes past the snapshot's offset
//! are unacknowledged and cut on the next append or reopen. Paths never leave this module except to the owner's
//! own Hub delivery (`staged`), and the phone never names one.
use nova_phone::app::Id;
use std::io;

fn error(reason: impl std::fmt::Display) -> io::Error { io::Error::other(reason.to_string()) }
/// The id a key of the snapshot names (written by `hex` here; a malformed one is never written).
fn unhex(k: &str) -> Id {
    let mut id = [0; 32];
    for (i, b) in id.iter_mut().enumerate() { *b = k.get(2 * i..2 * i + 2).and_then(|p| u8::from_str_radix(p, 16).ok()).unwrap_or(0); }
    id
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
use nova_phone::app::media::{FileRef, Manifest, MediaError, MediaKind, UploadState};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::{File, OpenOptions}, io::{Read, Write}, os::unix::fs::{FileExt, OpenOptionsExt}, path::{Path, PathBuf},
    sync::Mutex};

/// Largest single file and the most staged bytes per scope: the Hub's own limits for files of one message
/// (`files::FILE_MAX`, `files::MESSAGE_MAX`), so a staged upload can always be delivered; not a new policy.
pub(crate) const FILE_MAX: u64 = crate::files::FILE_MAX;
pub(crate) const STAGED_MAX: u64 = crate::files::MESSAGE_MAX;
/// An unfinished upload lives this long then answers `Expired` (never silently
/// restarts) on the owner's monotonic clock. A day covers a phone that went offline mid-upload; the cost is staged disk, bounded by STAGED_MAX.
pub(crate) const LIFETIME: u64 = 24 * 60 * 60;
/// How many pictures the owner took for phones stay on disk (capture v1): the newest, of every scope together.
pub(crate) const SHOTS_KEPT: usize = 24;
/// How many copies of files phones opened stay on disk (file links v1), of every scope together, and their bytes at most:
/// the newest one always (a file is at most `FILE_MAX`), older ones while both bounds hold. A phone keeps what it
/// downloaded; a copy gone since answers `NotFound` and is opened again.
pub(crate) const OPENED_KEPT: usize = 32;
pub(crate) const OPENED_MAX: u64 = STAGED_MAX;
/// Places v1: the large answers of a computer's site to a phone's page (`site::fetch`), kept as `opened` are. A page asks
/// its bundles one after another and downloads each right away: the newest 64 and 200 MiB together outlast a page's load.
pub(crate) const FETCHED_KEPT: usize = 64;
pub(crate) const FETCHED_MAX: u64 = STAGED_MAX;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row { name: String, kind: u8, size: u64, sha256: Id }
impl Row {
    fn of(m: &Manifest) -> Self {
        Self { name: m.name.clone(), kind: m.kind as u8, size: m.size, sha256: m.sha256 }
    }
    fn manifest(&self) -> Manifest {
        let kind = match self.kind { 0 => MediaKind::Image, 1 => MediaKind::Video, 2 => MediaKind::Audio, _ => MediaKind::File };
        Manifest { name: self.name.clone(), kind, size: self.size, sha256: self.sha256 }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Phase { Open, Complete, Cancelled }
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Upload { scope: Id, manifest: Row, offset: u64, phase: Phase, blob: Option<Id>, created: u64 }
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Blob { scope: Id, manifest: Row, path: PathBuf, staged: bool }
/// The most capabilities one `Files` answer lists (the contract's bound).
const FILES_LISTED: usize = 128;
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot { uploads: BTreeMap<String, Upload>, blobs: BTreeMap<String, Blob> }

/// What a media step answers: the upload as the owner now holds it.
pub(crate) struct Held { pub manifest: Manifest, pub offset: u64, pub state: UploadState }
type Step = std::result::Result<Held, MediaError>;

/// `source` copied into a new private file at `path`, hashed on the way: at most `FILE_MAX` bytes, never empty.
fn copy(path: &Path, source: &mut dyn Read, name: &str, kind: MediaKind) -> std::result::Result<Manifest, MediaError> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(path).map_err(storage)?;
    let (mut hash, mut buffer, mut size) = (ring::digest::Context::new(&ring::digest::SHA256), vec![0; 64 * 1024], 0u64);
    loop {
        let n = source.read(&mut buffer).map_err(storage)?;
        if n == 0 { break; }
        size += n as u64;
        if size > FILE_MAX { return Err(MediaError::TooLarge); }
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n]).map_err(storage)?;
    }
    if size == 0 { return Err(MediaError::NotFound); }
    file.sync_all().map_err(storage)?;
    Ok(Manifest { name: name.to_string(), kind, size, sha256: hash.finish().as_ref().try_into().map_err(storage)? })
}
pub(crate) struct MediaStore { dir: PathBuf, state: Mutex<Snapshot> }
fn storage(_: impl std::fmt::Debug) -> MediaError { MediaError::Storage }
fn sync_dir(dir: &Path) -> io::Result<()> { File::open(dir)?.sync_all() }
impl MediaStore {
    pub fn open(dir: PathBuf, init: bool) -> io::Result<Self> {
        if init { std::fs::create_dir(&dir)?; sync_dir(dir.parent().ok_or_else(|| error("media parent"))?)?; }
        let snapshot: Snapshot = if init { Snapshot::default() } else {
            let mut bytes = vec![];
            OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(dir.join("media.json"))?.read_to_end(&mut bytes)?;
            serde_json::from_slice(&bytes)?
        };
        // Unacknowledged tails (written, never answered) are cut back to the durable offset.
        for (key, u) in &snapshot.uploads {
            if u.phase == Phase::Open { Self::data(&dir, key, &u.manifest).and_then(|f| f.set_len(u.offset).and_then(|_| f.sync_all()))?; }
        }
        let store = Self { dir, state: Mutex::new(snapshot) };
        if init { store.save(&store.state.lock().unwrap())?; }
        Ok(store)
    }
    fn data(dir: &Path, key: &str, m: &Row) -> io::Result<File> {
        OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOFOLLOW).open(dir.join(key).join(&m.name))
    }
    fn save(&self, s: &Snapshot) -> io::Result<()> {
        nova_paths::file::write_private(&self.dir.join("media.json"), &serde_json::to_vec(s)?)?; sync_dir(&self.dir)
    }
    /// Commit `next` (disk first, then memory), or leave the old state answering.
    fn commit(&self, state: &mut Snapshot, next: Snapshot) -> std::result::Result<(), MediaError> {
        self.save(&next).map_err(storage)?; *state = next; Ok(())
    }
    fn staged(s: &Snapshot, scope: Id) -> u64 {
        s.uploads.values().filter(|u| u.scope == scope && u.phase == Phase::Open).map(|u| u.manifest.size).sum::<u64>()
            + s.blobs.values().filter(|b| b.scope == scope && b.staged).map(|b| b.manifest.size).sum::<u64>()
    }
    fn held(u: &Upload, now: u64) -> Held {
        let state = match u.phase {
            Phase::Open if now >= u.created.saturating_add(LIFETIME) => UploadState::Expired,
            Phase::Open => UploadState::Open, Phase::Cancelled => UploadState::Cancelled,
            Phase::Complete => UploadState::Complete { blob: u.blob.unwrap_or_default() },
        };
        Held { manifest: u.manifest.manifest(), offset: u.offset, state }
    }
    /// Create-or-lookup by manifest identity (`upload` is derived from binding, target and manifest).
    pub fn prepare(&self, scope: Id, upload: Id, manifest: &Manifest, now: u64) -> Step {
        let key = hex(&upload); let mut state = self.state.lock().map_err(storage)?;
        if let Some(u) = state.uploads.get(&key).filter(|u| u.phase != Phase::Cancelled) {
            return if u.scope == scope { Ok(Self::held(u, now)) } else { Err(MediaError::NotFound) };
        }
        if manifest.size > FILE_MAX || Self::staged(&state, scope).saturating_add(manifest.size) > STAGED_MAX { return Err(MediaError::TooLarge); }
        let folder = self.dir.join(&key);
        let _ = std::fs::remove_dir_all(&folder); // A cancelled upload's leftovers; an explicit Cancel came first.
        std::fs::create_dir(&folder).and_then(|_| OpenOptions::new().write(true).create_new(true).custom_flags(libc::O_NOFOLLOW)
            .open(folder.join(&manifest.name))).and_then(|f| f.sync_all()).and_then(|_| sync_dir(&folder)).map_err(storage)?;
        let u = Upload { scope, manifest: Row::of(manifest), offset: 0, phase: Phase::Open, blob: None, created: now };
        let mut next = state.clone(); next.uploads.insert(key, u.clone()); self.commit(&mut state, next)?; Ok(Self::held(&u, now))
    }
    fn get(state: &Snapshot, key: &str, scope: Id) -> std::result::Result<Upload, MediaError> {
        state.uploads.get(key).filter(|u| u.scope == scope).cloned().ok_or(MediaError::NotFound)
    }
    /// Conditional append: only at exactly the durable offset; data fsynced, then the offset, then the answer.
    pub fn append(&self, scope: Id, upload: Id, offset: u64, chunk: &[u8], now: u64) -> Step {
        let key = hex(&upload); let mut state = self.state.lock().map_err(storage)?; let u = Self::get(&state, &key, scope)?;
        match Self::held(&u, now).state {
            UploadState::Open => {}
            UploadState::Expired => return Err(MediaError::Expired), UploadState::Cancelled => return Err(MediaError::Cancelled),
            UploadState::Complete { .. } => return Err(MediaError::OffsetMismatch { offset: u.offset }),
        }
        if offset != u.offset { return Err(MediaError::OffsetMismatch { offset: u.offset }); }
        let end = offset.checked_add(chunk.len() as u64).ok_or(MediaError::TooLarge)?;
        if end > u.manifest.size { return Err(MediaError::TooLarge); }
        let file = Self::data(&self.dir, &key, &u.manifest).map_err(storage)?;
        file.set_len(offset).and_then(|_| file.write_all_at(chunk, offset)).and_then(|_| file.sync_data()).map_err(storage)?;
        let mut next = state.clone(); next.uploads.get_mut(&key).unwrap().offset = end; self.commit(&mut state, next)?;
        Ok(Self::held(&state.uploads[&key], now))
    }
    /// Verify size and SHA-256 of the stored bytes; a mismatch discards them (offset 0) and issues nothing.
    pub fn finish(&self, scope: Id, upload: Id, blob: Id, now: u64) -> Step {
        let key = hex(&upload); let mut state = self.state.lock().map_err(storage)?; let u = Self::get(&state, &key, scope)?;
        match Self::held(&u, now).state {
            UploadState::Open => {}
            UploadState::Complete { .. } => return Ok(Self::held(&u, now)),
            UploadState::Expired => return Err(MediaError::Expired), UploadState::Cancelled => return Err(MediaError::Cancelled),
        }
        if u.offset != u.manifest.size { return Err(MediaError::OffsetMismatch { offset: u.offset }); }
        let mut file = Self::data(&self.dir, &key, &u.manifest).map_err(storage)?;
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256); let mut buffer = vec![0; 64 * 1024]; let mut total = 0u64;
        loop { let n = file.read(&mut buffer).map_err(storage)?; if n == 0 { break; } hash.update(&buffer[..n]); total += n as u64; }
        let mut next = state.clone();
        if total != u.manifest.size || hash.finish().as_ref() != u.manifest.sha256 {
            file.set_len(0).and_then(|_| file.sync_all()).map_err(storage)?;
            next.uploads.get_mut(&key).unwrap().offset = 0; self.commit(&mut state, next)?; return Err(MediaError::HashMismatch);
        }
        let entry = next.uploads.get_mut(&key).unwrap(); entry.phase = Phase::Complete; entry.blob = Some(blob);
        next.blobs.insert(hex(&blob), Blob { scope, manifest: u.manifest.clone(), path: self.dir.join(&key).join(&u.manifest.name), staged: true });
        self.commit(&mut state, next)?; Ok(Self::held(&state.uploads[&key], now))
    }
    /// Termination: staged bytes go; the tombstone answers Cancelled until an explicit new Prepare.
    pub fn cancel(&self, scope: Id, upload: Id, now: u64) -> Step {
        let key = hex(&upload); let mut state = self.state.lock().map_err(storage)?; let u = Self::get(&state, &key, scope)?;
        let mut next = state.clone(); let entry = next.uploads.get_mut(&key).unwrap(); entry.phase = Phase::Cancelled;
        if let Some(blob) = entry.blob.take() { if next.blobs.get(&hex(&blob)).is_some_and(|b| b.staged) { next.blobs.remove(&hex(&blob)); } }
        self.commit(&mut state, next)?; let _ = std::fs::remove_dir_all(self.dir.join(&key)); let _ = sync_dir(&self.dir);
        let mut held = Self::held(&state.uploads[&key], now); held.manifest = u.manifest.manifest(); Ok(held)
    }
    /// The owner-side files of these capabilities, all in this scope, or NotFound.
    pub fn resolve(&self, scope: Id, blobs: &[Id]) -> std::result::Result<Vec<(Id, PathBuf, Manifest)>, MediaError> {
        let state = self.state.lock().map_err(storage)?;
        blobs.iter().map(|b| state.blobs.get(&hex(b)).filter(|x| x.scope == scope).map(|x| (*b, x.path.clone(), x.manifest.manifest()))
            .ok_or(MediaError::NotFound)).collect()
    }
    /// After an accepted delivery the capability points at the Hub's own copy; the staged bytes go.
    pub fn delivered(&self, delivered: &[(Id, PathBuf)]) -> io::Result<()> {
        let mut state = self.state.lock().map_err(error)?; let mut next = state.clone(); let mut gone = vec![];
        for (blob, path) in delivered {
            if let Some(b) = next.blobs.get_mut(&hex(blob)).filter(|b| b.staged) { gone.push(b.path.clone()); b.path = path.clone(); b.staged = false; }
        }
        self.save(&next)?; *state = next;
        for path in gone { let _ = std::fs::remove_file(path); }
        Ok(())
    }
    /// Whether a blob of `scope` already serves `path` (an upload delivered there, or an earlier offer of it).
    pub fn serves(&self, scope: Id, path: &Path) -> bool {
        let same = |b: &Blob| b.path == path || b.path.canonicalize().is_ok_and(|p| p == path);
        self.state.lock().is_ok_and(|s| s.blobs.values().any(|b| b.scope == scope && !b.staged && same(b)))
    }
    /// The capability of `scope` that serves `path` (placement v1), the same `serves` finds.
    pub fn serving(&self, scope: Id, path: &Path) -> Option<FileRef> {
        let same = |b: &Blob| b.path == path || b.path.canonicalize().is_ok_and(|p| p == path);
        let state = self.state.lock().ok()?;
        state.blobs.iter().find(|(_, b)| b.scope == scope && !b.staged && same(b)).map(|(k, b)| FileRef { blob: unhex(k), manifest: b.manifest.manifest() })
    }
    /// An owner-side file (a session's attachment or shot, `session_files::offer`) offered to this scope for download.
    pub fn publish(&self, scope: Id, blob: Id, path: PathBuf, manifest: &Manifest) -> io::Result<()> {
        let mut state = self.state.lock().map_err(error)?; let mut next = state.clone();
        next.blobs.insert(hex(&blob), Blob { scope, manifest: Row::of(manifest), path, staged: false }); self.save(&next)?; *state = next; Ok(())
    }
    /// A picture the owner took for `scope` (capture v1, `serve::capture`): written to `shots/` beside the uploads and
    /// offered as `blob`. Only the `SHOTS_KEPT` newest stay; an older one goes together with its capability.
    pub fn shot(&self, scope: Id, blob: Id, png: &[u8], manifest: &Manifest) -> std::result::Result<(), MediaError> {
        let write = |path: &Path| nova_paths::file::write_private(path, png).map(|()| manifest.clone()).map_err(storage);
        self.keep("shots", ".png", scope, blob, write, |older, _| older + 1 < SHOTS_KEPT).map(|_| ())
    }
    /// A copy of a file a phone opened (file links v1, `serve::links`), taken now from `source` (at most `FILE_MAX`
    /// bytes, else `TooLarge`; an empty one is `NotFound`) into `opened/` and offered as `blob` of `scope`: what the
    /// phone downloads is the file as it was at `Open`, whatever happens to it since. The newest stay, at most
    /// `OPENED_KEPT` and `OPENED_MAX` bytes together; an older one goes together with its capability.
    pub fn opened(&self, scope: Id, blob: Id, name: &str, kind: MediaKind, source: &mut dyn Read) -> std::result::Result<FileRef, MediaError> {
        let write = |path: &Path| {
            let copied = copy(path, source, name, kind);
            if copied.is_err() { let _ = std::fs::remove_file(path); }
            copied
        };
        let manifest = self.keep("opened", "", scope, blob, write, |older, total| older + 1 < OPENED_KEPT && total <= OPENED_MAX)?;
        Ok(FileRef { blob, manifest })
    }
    /// Places v1: a site's large answer, copied from `source` into `<media>/fetched/` and offered to `scope` as `blob`.
    pub fn fetched(&self, scope: Id, blob: Id, source: &mut dyn Read) -> std::result::Result<FileRef, MediaError> {
        let write = |path: &Path| {
            let copied = copy(path, source, "site-answer", MediaKind::File);
            if copied.is_err() { let _ = std::fs::remove_file(path); }
            copied
        };
        let manifest = self.keep("fetched", "", scope, blob, write, |older, total| older + 1 < FETCHED_KEPT && total <= FETCHED_MAX)?;
        Ok(FileRef { blob, manifest })
    }
    /// A file the owner makes for `scope` in `<media>/<folder>/`, named `<counter>-<capability><ext>` so the names sort
    /// by age, and offers as `blob`: `write` makes it at its path and says what it is. Of the older files, newest first,
    /// those `keep` takes (their number among them, and the bytes of the new one and of those up to them) stay; the
    /// others go together with their capabilities.
    fn keep(&self, folder: &str, ext: &str, scope: Id, blob: Id, write: impl FnOnce(&Path) -> std::result::Result<Manifest, MediaError>,
        keep: impl Fn(usize, u64) -> bool) -> std::result::Result<Manifest, MediaError> {
        let folder = self.dir.join(folder); let mut state = self.state.lock().map_err(storage)?;
        std::fs::create_dir(&folder).or_else(|e| if e.kind() == io::ErrorKind::AlreadyExists { Ok(()) } else { Err(e) }).map_err(storage)?;
        let number = |p: &PathBuf| p.file_name()?.to_str()?.strip_suffix(ext)?.get(..16).and_then(|n| u64::from_str_radix(n, 16).ok());
        let mut kept: Vec<(u64, PathBuf)> = std::fs::read_dir(&folder).map_err(storage)?.filter_map(|e| e.ok().map(|e| e.path()))
            .filter_map(|p| number(&p).map(|n| (n, p))).collect();
        kept.sort();
        let path = folder.join(format!("{:016x}-{}{ext}", kept.last().map_or(0, |(n, _)| n + 1), hex(&blob)));
        let manifest = write(&path)?;
        let mut total = manifest.size;
        let old: Vec<PathBuf> = kept.into_iter().rev().enumerate().filter_map(|(older, (_, p))| {
            total = total.saturating_add(p.metadata().map_or(0, |m| m.len()));
            (!keep(older, total)).then_some(p)
        }).collect();
        let mut next = state.clone();
        next.blobs.retain(|_, b| b.staged || !old.contains(&b.path));
        next.blobs.insert(hex(&blob), Blob { scope, manifest: Row::of(&manifest), path: path.clone(), staged: false });
        if let Err(e) = self.commit(&mut state, next) { let _ = std::fs::remove_file(&path); return Err(e); }
        for path in old { let _ = std::fs::remove_file(path); }
        let _ = sync_dir(&folder); Ok(manifest)
    }
    #[cfg(test)]
    pub fn files(&self, scope: Id) -> std::result::Result<Vec<FileRef>, MediaError> {
        self.files_after(scope, Vec::new())
    }
    /// The `Files` answer with `first` ahead (the session's files the computer offers now, `session_files::offer`):
    /// the scope's other capabilities fill the places left, in the order of their random ids. The capabilities of a
    /// scope only grow, so without this the newest files of a long session fell outside the answer's bound.
    pub fn files_after(&self, scope: Id, first: Vec<FileRef>) -> std::result::Result<Vec<FileRef>, MediaError> {
        let state = self.state.lock().map_err(storage)?;
        let mut files = first;
        files.truncate(FILES_LISTED);
        // A file gone since (the shots folder is bounded) is not offered: its download could only fail.
        for (k, b) in state.blobs.iter().filter(|(_, b)| b.scope == scope && (b.staged || b.path.is_file())) {
            if files.len() == FILES_LISTED { break; }
            let blob = unhex(k);
            if !files.iter().any(|f| f.blob == blob) { files.push(FileRef { blob, manifest: b.manifest.manifest() }); }
        }
        Ok(files)
    }
    /// A bounded range of one capability's bytes; the file must still have its manifest's size.
    pub fn read(&self, scope: Id, blob: Id, offset: u64, length: u32) -> std::result::Result<(Manifest, Vec<u8>), MediaError> {
        let (path, manifest) = { let state = self.state.lock().map_err(storage)?;
            let b = state.blobs.get(&hex(&blob)).filter(|b| b.scope == scope).ok_or(MediaError::NotFound)?; (b.path.clone(), b.manifest.manifest()) };
        if offset > manifest.size { return Err(MediaError::OffsetMismatch { offset: manifest.size }); }
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&path).map_err(storage)?;
        if file.metadata().map_err(storage)?.len() != manifest.size { return Err(MediaError::Storage); }
        let n = (u64::from(length)).min(manifest.size - offset) as usize; let mut bytes = vec![0; n];
        file.read_exact_at(&mut bytes, offset).map_err(storage)?; Ok((manifest, bytes))
    }
}
