// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Disk image operations as data: making an image of a drive or a volume,
//! writing one back, attaching an image file as a loop device and taking
//! it away; and how they fail in ways of their own.

use crate::model::{ObjectId, Snapshot};

/// What [`ImageOp::Attach`] works on: no object of the snapshot yet.
static NO_TARGET: ObjectId = ObjectId(String::new());

/// One disk image operation. Files are absolute paths (`~` expanded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageOp {
    /// Copies a drive (its whole block device) or a volume into a new raw
    /// image file; all-zero blocks stay holes, so the file takes about as
    /// much as the data.
    Create { source: ObjectId, file: String },
    /// Writes an image file over a drive or a volume, after unmounting
    /// everything on it. An image smaller than the target leaves the rest
    /// as it was.
    Restore { target: ObjectId, file: String },
    /// Sets up a loop device over an image file (`.img`, `.iso`), shown as
    /// a drive of its own.
    Attach { file: String, read_only: bool },
    /// Takes a loop device away, after unmounting what is on it.
    Detach { device: ObjectId },
}

impl ImageOp {
    /// The drive or volume it works on; nothing yet for an attach.
    pub fn target(&self) -> &ObjectId {
        match self {
            ImageOp::Create { source, .. } => source,
            ImageOp::Restore { target, .. } => target,
            ImageOp::Detach { device } => device,
            ImageOp::Attach { .. } => &NO_TARGET,
        }
    }

    /// The image file, when there is one.
    pub fn file(&self) -> Option<&str> {
        match self {
            ImageOp::Create { file, .. } | ImageOp::Restore { file, .. } | ImageOp::Attach { file, .. } => Some(file),
            ImageOp::Detach { .. } => None,
        }
    }

    /// The volumes to unmount and lock before it runs: everything on the
    /// target of a restore, everything on a loop device being detached.
    pub(crate) fn frees(&self, snap: &Snapshot) -> Vec<ObjectId> {
        match self {
            ImageOp::Restore { target, .. } => match super::steps::whole(snap, target) {
                Some(d) => d.volumes.iter().map(|v| v.id.clone()).collect(),
                None => vec![target.clone()],
            },
            ImageOp::Detach { device } => {
                let parts = snap.others.iter().filter(|v| v.table() == Some(device)).map(|v| v.id.clone());
                parts.chain(snap.volume(device).map(|v| v.id.clone())).collect()
            }
            ImageOp::Create { .. } | ImageOp::Attach { .. } => Vec::new(),
        }
    }
}

/// Why an image operation failed, beyond what any operation can.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    /// A file is there already; nothing is overwritten.
    Exists(String),
    /// No such image file.
    Missing(String),
    /// Not a regular file (a folder, a device).
    NotFile(String),
    /// The image would lie on the drive or volume being imaged.
    OnSource,
    /// The image is bigger than the drive or volume it should go on.
    TooBig { image: u64, room: u64 },
    /// The filesystem of the image file filled up; the partial file is gone.
    NoSpace,
    /// The source ended before its size: `copied` of `expected` bytes.
    Short { copied: u64, expected: u64 },
    /// The restore stopped part way: the target holds part of the image.
    Interrupted(Box<super::OpError>),
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::Exists(p) => write!(f, "{p} exists already"),
            ImageError::Missing(p) => write!(f, "no image at {p}"),
            ImageError::NotFile(p) => write!(f, "{p} is not a regular file"),
            ImageError::OnSource => f.write_str("the image would lie on the device being imaged"),
            ImageError::TooBig { image, room } => write!(f, "the image ({image} bytes) is bigger than the target ({room} bytes)"),
            ImageError::NoSpace => f.write_str("no space left for the image"),
            ImageError::Short { copied, expected } => write!(f, "the source ended after {copied} of {expected} bytes"),
            ImageError::Interrupted(e) => write!(f, "the restore stopped part way: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use crate::model::Volume;

    fn id(s: &str) -> ObjectId {
        ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
    }

    #[test]
    fn targets_and_files() {
        let c = ImageOp::Create { source: id("sda1"), file: "/home/u/a.img".into() };
        assert_eq!((c.target(), c.file()), (&id("sda1"), Some("/home/u/a.img")));
        let a = ImageOp::Attach { file: "/x.iso".into(), read_only: true };
        assert!(a.target().as_str().is_empty());
        assert_eq!(ImageOp::Detach { device: id("loop9") }.file(), None);
    }

    #[test]
    fn restore_and_detach_free_what_is_on_their_target() {
        let mut s = fake::server();
        let sdb = s.drives[2].id.clone();
        assert_eq!(ImageOp::Restore { target: sdb, file: String::new() }.frees(&s), [id("sdb1"), id("sdb2")]);
        assert_eq!(ImageOp::Restore { target: id("sdb2"), file: String::new() }.frees(&s), [id("sdb2")]);
        let lp = Volume { id: id("loop9"), loop_file: Some("/x.img".into()), ..Volume::default() };
        let mut p1 = Volume { id: id("loop9p1"), ..Volume::default() };
        p1.partition = Some(crate::model::Partition { table: id("loop9"), ..Default::default() });
        s.others.extend([lp, p1]);
        assert_eq!(ImageOp::Detach { device: id("loop9") }.frees(&s), [id("loop9p1"), id("loop9")]);
        assert!(ImageOp::Create { source: id("sda1"), file: String::new() }.frees(&s).is_empty());
    }
}
