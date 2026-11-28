// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Serialized durable synthetic registry transactions; explicit initialization and fail-closed recovery.
use super::Device;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fs::{File, OpenOptions}, io::{self, Read, Write}, os::unix::fs::OpenOptionsExt,
    path::PathBuf, sync::{Mutex, atomic::{AtomicBool, Ordering}}};

const MAX_STORE: u64 = 1024 * 1024; // Fixture resource budget; oversize freezes instead of allocating unbounded state.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot { anchored: bool, version: u8, identity: String, generation: u64, devices: Vec<Device>, revoked: Vec<String> }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope { payload: String, checksum: String }
pub struct Store {
    dir: PathBuf,
    checkpoint: Option<PathBuf>,
    _lock: super::held::Held,
    snapshot: Mutex<Snapshot>,
    healthy: AtomicBool,
}
fn invalid(reason: &str) -> io::Error { io::Error::other(reason) }
fn digest(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }
fn read(path: &std::path::Path) -> io::Result<Vec<u8>> {
    let f = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    if !f.metadata()?.is_file() || f.metadata()?.len() > MAX_STORE { return Err(invalid("invalid store file/size")); }
    let mut bytes = vec![]; f.take(MAX_STORE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_STORE { return Err(invalid("store grew beyond budget")); }
    Ok(bytes)
}
impl Store {
    #[cfg(test)]
    pub fn open(dir: PathBuf, initialize: bool, checkpoint: Option<PathBuf>) -> io::Result<Self> {
        Self::open_mode(dir, initialize, checkpoint, false)
    }
    pub fn open_mode(dir: PathBuf, initialize: bool, checkpoint: Option<PathBuf>, recover: bool) -> io::Result<Self> {
        if initialize && recover { return Err(invalid("initialization is not recovery")); }
        if !dir.is_absolute() || checkpoint.as_ref().is_some_and(|p| !p.is_absolute() || p.starts_with(&dir)) {
            return Err(invalid("absolute store/checkpoint paths required; checkpoint must be outside store"));
        }
        if initialize {
            std::fs::create_dir(&dir)?; // Existing, empty, missing or restored stores are never silently reinitialized.
            std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
            File::open(dir.parent().ok_or_else(|| invalid("missing parent"))?)?.sync_all()?;
        }
        if !std::fs::symlink_metadata(&dir)?.file_type().is_dir() { return Err(invalid("store is not a directory")); }
        let lock = OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(dir.join("lock"))?;
        // Held for this Store's lifetime; a second owner is refused at once, and an owner that ends gives it back itself.
        let lock = super::held::Held::take(lock)?;
        let pending = match std::fs::symlink_metadata(dir.join("pending")) {
            Ok(_) => true, Err(e) if e.kind() == io::ErrorKind::NotFound => false, Err(e) => return Err(e),
        };
        if pending && !recover { return Err(invalid("unfinished transaction: offline recovery required")); }
        if recover && (!pending || checkpoint.is_none()) { return Err(invalid("recovery requires pending transaction and retained checkpoint")); }
        let dir = dir.canonicalize()?;
        let checkpoint = checkpoint.map(|p| -> io::Result<PathBuf> {
            let parent = p.parent().ok_or_else(|| invalid("checkpoint parent missing"))?.canonicalize()?;
            if parent.starts_with(&dir) { return Err(invalid("checkpoint aliases store")); }
            Ok(parent.join(p.file_name().ok_or_else(|| invalid("checkpoint filename missing"))?))
        }).transpose()?;
        let snapshot = if initialize {
            let mut random = [0; 16]; File::open("/dev/urandom")?.read_exact(&mut random)?;
            Snapshot { anchored: checkpoint.is_some(), version: 1, identity: random.iter().map(|b| format!("{b:02x}")).collect(), generation: 0,
                devices: vec![], revoked: vec![] }
        } else {
            let envelope: Envelope = serde_json::from_slice(&read(&dir.join("snapshot"))?)?;
            if digest(envelope.payload.as_bytes()) != envelope.checksum { return Err(invalid("store checksum mismatch")); }
            let snapshot: Snapshot = serde_json::from_str(&envelope.payload)?;
            validate(&snapshot)?;
            if snapshot.anchored != checkpoint.is_some() { return Err(invalid("checkpoint policy mismatch")); }
            if let Some(anchor) = &checkpoint {
                if read(anchor)? != checkpoint_bytes(&snapshot, &envelope.checksum) { return Err(invalid("checkpoint mismatch: freeze")); }
            }
            snapshot
        };
        if recover {
            let envelope: Envelope = serde_json::from_slice(&read(&dir.join("snapshot"))?)?;
            if read(&dir.join("pending"))? != checkpoint_bytes(&snapshot, &envelope.checksum) {
                return Err(invalid("pending target not committed; recovery refused"));
            }
            File::open(dir.join("snapshot"))?.sync_all()?;
            let anchor = checkpoint.as_ref().ok_or_else(|| invalid("checkpoint missing"))?;
            File::open(anchor)?.sync_all()?; File::open(anchor.parent().ok_or_else(|| invalid("checkpoint parent"))?)?.sync_all()?;
            File::open(&dir)?.sync_all()?;
            std::fs::remove_file(dir.join("pending"))?; File::open(&dir)?.sync_all()?;
        }
        let store = Self { dir, checkpoint, _lock: lock, snapshot: Mutex::new(snapshot), healthy: AtomicBool::new(true) };
        if initialize {
            if store.checkpoint.as_ref().is_some_and(|p| p.exists()) { return Err(invalid("checkpoint already exists")); }
            let initial = store.snapshot.lock().map_err(|_| invalid("store poisoned"))?.clone();
            store.write(&initial)?;
        }
        Ok(store)
    }
    pub fn healthy(&self) -> bool { self.healthy.load(Ordering::Acquire) && !self.snapshot.is_poisoned() }
    pub fn records(&self) -> io::Result<(Vec<Device>, Vec<String>)> {
        if !self.healthy() { return Err(invalid("store frozen")); }
        let s = self.snapshot.lock().map_err(|_| invalid("store poisoned"))?;
        Ok((s.devices.clone(), s.revoked.clone()))
    }
    pub fn current(&self, candidate: Device) -> io::Result<Device> {
        let (devices, revoked) = self.records()?;
        if revoked.contains(&candidate.device_id) { return Err(invalid("durably revoked")); }
        match devices.into_iter().find(|d| d.device_id == candidate.device_id) {
            Some(d) if d.capability == candidate.capability && !d.revoked => Ok(d),
            Some(_) => Err(invalid("registration identity mismatch")),
            None => Ok(candidate),
        }
    }
    pub fn enroll(&self, candidate: Device) -> io::Result<Device> {
        self.update(|s| {
            if candidate.revoked || s.revoked.contains(&candidate.device_id) { return Err(invalid("durably revoked")); }
            if let Some(d) = s.devices.iter().find(|d| d.device_id == candidate.device_id) {
                if d.capability != candidate.capability { return Err(invalid("registration key mismatch")); }
                return Ok((d.clone(), false));
            }
            s.devices.push(candidate.clone()); Ok((candidate, true))
        })
    }
    pub fn revoke(&self, device: &str) -> io::Result<()> {
        self.update(|s| {
            if s.revoked.iter().any(|d| d == device) { return Ok(((), false)); }
            s.revoked.push(device.into()); Ok(((), true))
        })
    }
    pub fn reduce(&self, device: &str, projects: Vec<String>, allow_say: bool) -> io::Result<Device> {
        self.update(|s| {
            if s.revoked.iter().any(|d| d == device) { return Err(invalid("revoked registration")); }
            let d = s.devices.iter_mut().find(|d| d.device_id == device).ok_or_else(|| invalid("unknown registration"))?;
            if (allow_say && !d.allow_say) || projects.iter().any(|p| !d.projects.contains(p)) { return Err(invalid("reduction cannot add authority")); }
            let mut next = d.clone(); next.projects = projects; next.allow_say = allow_say;
            let changed = *d != next; *d = next.clone(); Ok((next, changed))
        })
    }
    fn update<T>(&self, apply: impl FnOnce(&mut Snapshot) -> io::Result<(T, bool)>) -> io::Result<T> {
        let mut current = self.snapshot.lock().map_err(|_| invalid("store poisoned"))?;
        if !self.healthy() { return Err(invalid("store frozen")); }
        let mut next = current.clone(); let (answer, changed) = apply(&mut next)?;
        if !changed { return Ok(answer); }
        next.generation = next.generation.checked_add(1).ok_or_else(|| invalid("generation exhausted"))?;
        next.devices.sort_by(|a,b| a.device_id.cmp(&b.device_id)); next.revoked.sort();
        validate(&next)?;
        if let Err(e) = self.write(&next) { self.healthy.store(false, Ordering::Release); return Err(e); }
        *current = next; Ok(answer)
    }
    fn write(&self, s: &Snapshot) -> io::Result<()> {
        let payload = serde_json::to_string(s)?; let checksum = digest(payload.as_bytes());
        let bytes = serde_json::to_vec(&Envelope { payload, checksum: checksum.clone() })?;
        if bytes.len() as u64 > MAX_STORE { return Err(invalid("store budget exhausted")); }
        let mut pending = OpenOptions::new().create_new(true).write(true).mode(0o600).open(self.dir.join("pending"))?;
        pending.write_all(&checkpoint_bytes(s, &checksum))?; pending.sync_all()?; File::open(&self.dir)?.sync_all()?;
        crash("pending");
        nova_paths::file::write_private(&self.dir.join("snapshot"), &bytes)?;
        File::open(&self.dir)?.sync_all()?; crash("snapshot");
        if let Some(anchor) = &self.checkpoint {
            nova_paths::file::write_private(anchor, &checkpoint_bytes(s, &checksum))?;
            File::open(anchor.parent().ok_or_else(|| invalid("checkpoint parent missing"))?)?.sync_all()?;
        }
        crash("checkpoint");
        std::fs::remove_file(self.dir.join("pending"))?; File::open(&self.dir)?.sync_all()?;
        crash("committed"); Ok(())
    }
}
fn checkpoint_bytes(s: &Snapshot, checksum: &str) -> Vec<u8> { format!("{}:{}:{checksum}\n", s.identity, s.generation).into_bytes() }
fn validate(s: &Snapshot) -> io::Result<()> {
    let devices: BTreeMap<_,_> = s.devices.iter().map(|d| (&d.device_id, d)).collect();
    let revoked: BTreeSet<_> = s.revoked.iter().collect();
    if s.version != 1 || s.identity.len() != 32 || !s.identity.bytes().all(|b| b.is_ascii_hexdigit())
        || devices.len() != s.devices.len() || revoked.len() != s.revoked.len()
        || s.revoked.iter().any(|id| id.is_empty() || id.len() > 128)
        || s.devices.iter().any(|d| d.device_id.is_empty() || d.device_id.len() > 128 || d.capability.is_empty() || d.capability.len() > 256
            || d.projects.len() > 32 || d.projects.iter().collect::<BTreeSet<_>>().len() != d.projects.len()
            || d.projects.iter().any(|p| p.is_empty() || p.len() > 128)) {
        return Err(invalid("invalid or duplicate store identity/records"));
    }
    Ok(())
}
fn crash(stage: &str) {
    // Explicit test-phone store only. Process death at real durability boundaries; never used by normal agentd.
    if std::env::var("NOVA_TEST_PHONE_STORE_CRASH").as_deref() == Ok(stage) {
        // SAFETY: intentional isolated crash test, no Rust destructors/automatic recovery.
        unsafe { libc::_exit(86) }
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
