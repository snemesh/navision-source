// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture given to the agent with a message: what kind of picture a
//! file is, told by its first bytes (not its name), and its bytes for the
//! agents that take pictures inside the message (Claude).

use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

/// Media types the agents take as pictures.
pub const PICTURE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

/// A picture on disk, its media type and its bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub path: PathBuf,
    /// One of [`PICTURE_TYPES`].
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

impl Picture {
    /// Read the picture at `path`; an error when it is no picture the
    /// agents take.
    pub fn read(path: &Path) -> io::Result<Picture> {
        let bytes = std::fs::read(path)?;
        let media_type = sniff(&bytes).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{} is not a PNG, JPEG, WebP or GIF picture", path.display())))?;
        Ok(Picture { path: path.to_path_buf(), media_type, bytes })
    }
}

/// The picture type the bytes begin with: PNG, JPEG, WebP or GIF.
pub fn sniff(head: &[u8]) -> Option<&'static str> {
    match head {
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        _ => None,
    }
}

/// The picture type of the file at `path` by its first bytes; `None` for
/// any other file (or one that cannot be read).
pub fn sniff_file(path: &Path) -> Option<&'static str> {
    let mut head = [0u8; 12];
    let mut file = std::fs::File::open(path).ok()?;
    let mut n = 0;
    while n < head.len() {
        match file.read(&mut head[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    sniff(&head[..n])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_told_by_their_first_bytes() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]), Some("image/jpeg"));
        assert_eq!(sniff(b"RIFF\x10\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff(b"GIF89a\x01\0"), Some("image/gif"));
        assert_eq!(sniff(b"RIFF\x10\0\0\0WAVEfmt "), None, "a RIFF that is no WebP");
        assert_eq!(sniff(b"\x89PN"), None, "too short");
        assert_eq!(sniff(b"hello"), None);
        let dir = std::env::temp_dir().join(format!("nova-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake.png");
        std::fs::write(&fake, "not a picture").unwrap();
        assert_eq!(sniff_file(&fake), None, "the name does not make a picture");
        assert!(Picture::read(&fake).is_err());
        let real = dir.join("real.bin");
        std::fs::write(&real, b"GIF87a....").unwrap();
        assert_eq!(Picture::read(&real).unwrap().media_type, "image/gif");
        let _ = std::fs::remove_dir_all(dir);
    }
}
