// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! freedesktop's thumbnail cache (the Thumbnail Managing Standard, as
//! GNOME and KDE keep it): `~/.cache/thumbnails/<size>/<md5 of the URI>.png`
//! with the source's URI and modification time in the PNG's text, so a
//! thumbnail another program made is read here and ours there; a file that
//! cannot have one is marked in `fail/nova-files/`.

use super::Picture;
use md5::{Digest, Md5};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The standard's sizes, px, smallest first, with their folders.
const SIZES: &[(u32, &str)] = &[(128, "normal"), (256, "large"), (512, "x-large"), (1024, "xx-large")];
/// The largest thumbnail made.
pub(super) const LARGEST: u32 = 1024;

/// The standard's size made for `px`: the smallest that holds it, else the largest.
pub(super) fn standard(px: u32) -> u32 {
    SIZES.iter().find(|&&(s, _)| s >= px).map_or(LARGEST, |&(s, _)| s)
}
/// Our folder of failures, as the standard names one per program.
const FAIL: &str = "fail/nova-files";
/// A thumbnail in the cache is no bigger than this: a larger file there is
/// not one (and is not read whole).
const MAX_FILE: u64 = 16 << 20;
/// Nor of more pixels than its size's square.
const MAX_PIXELS: u64 = (LARGEST as u64) * (LARGEST as u64);

thread_local! {
    /// Where the cache is, for tests: the user's otherwise.
    static ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub(super) fn root() -> PathBuf {
    ROOT.with(|r| r.borrow().clone()).unwrap_or_else(|| nova_paths::xdg::cache_home().join("thumbnails"))
}

/// Run `f` with the cache at `dir` on this thread.
#[cfg(test)]
pub(super) fn with_root(dir: &Path, f: impl FnOnce()) {
    ROOT.with(|r| *r.borrow_mut() = Some(dir.to_path_buf()));
    f();
    ROOT.with(|r| *r.borrow_mut() = None);
}

/// Whether `path` is in the cache itself: its pictures get no thumbnails.
pub(super) fn holds(path: &Path) -> bool {
    path.starts_with(root())
}

pub(super) enum Found {
    Picture(Picture),
    /// Marked as one that cannot have a thumbnail, since it last changed.
    Failed,
    Nothing,
}

/// A file's place in the cache, at the size it is wanted.
pub(super) struct Entry {
    uri: String,
    mtime: String,
    /// The file name, the same in every size's folder.
    name: String,
    /// The size made for `px` and the folders read, the made one first.
    pub side: u32,
    dirs: Vec<&'static str>,
}

impl Entry {
    pub fn of(path: &Path, mtime: u64, px: u32) -> Self {
        let uri = nova_paths::uri::file_uri(path);
        let name = format!("{:x}.png", Md5::digest(uri.as_bytes()));
        let at = SIZES.iter().position(|&(s, _)| s >= px).unwrap_or(SIZES.len() - 1);
        Self { uri, mtime: mtime.to_string(), name, side: SIZES[at].0, dirs: SIZES[at..].iter().map(|&(_, d)| d).collect() }
    }

    /// The fresh thumbnail of this size or a bigger one, or the mark that
    /// none can be made.
    pub fn load(&self) -> Found {
        let root = root();
        for dir in &self.dirs {
            if let Some(p) = self.read(&root.join(dir).join(&self.name)) {
                return Found::Picture(p);
            }
        }
        if self.fresh(&root.join(FAIL).join(&self.name)).is_some() {
            return Found::Failed;
        }
        Found::Nothing
    }

    /// The PNG's bytes when it is a thumbnail of this file as it is now.
    fn fresh(&self, at: &Path) -> Option<Vec<u8>> {
        if std::fs::metadata(at).ok()?.len() > MAX_FILE {
            return None;
        }
        let bytes = std::fs::read(at).ok()?;
        let text = nova_image::png_text(&bytes);
        let is = |key: &str, value: &str| text.iter().any(|(k, v)| k == key && v == value);
        (is("Thumb::URI", &self.uri) && is("Thumb::MTime", &self.mtime)).then_some(bytes)
    }

    fn read(&self, at: &Path) -> Option<Picture> {
        let bytes = self.fresh(at)?;
        let (width, height, mut rgba) = nova_image::decode(&bytes, MAX_PIXELS).ok()?;
        nova_image::premultiply(&mut rgba);
        Some(Picture { width, height, rgba: Arc::new(rgba) })
    }

    /// Keep `p` (premultiplied) as this file's thumbnail.
    pub fn save(&self, p: &Picture) {
        let png = nova_image::encode_png_text(p.width, p.height, &straight(&p.rgba), &self.text());
        let dir = SIZES.iter().find(|&&(s, _)| s == self.side).map_or("normal", |&(_, d)| d);
        self.write(dir, png);
    }

    /// Mark the file as one no thumbnail can be made of, until it changes.
    pub fn fail(&self) {
        self.write(FAIL, nova_image::encode_png_text(1, 1, &[0; 4], &self.text()));
    }

    fn text(&self) -> [(&str, &str); 3] {
        [("Thumb::URI", self.uri.as_str()), ("Thumb::MTime", self.mtime.as_str()), ("Software", "NovaOS Files")]
    }

    fn write(&self, dir: &str, png: Result<Vec<u8>, String>) {
        let at = root().join(dir).join(&self.name);
        // The standard: only the user reads thumbnails (they show what
        // the files hold), the folders are 0700.
        if let Err(err) = png.map_err(std::io::Error::other).and_then(|png| nova_paths::file::write_private(&at, &png)) {
            tracing::debug!(%err, at = %at.display(), "files: cannot keep a thumbnail");
        }
    }
}

/// Premultiplied RGBA back to straight, as a PNG holds it.
fn straight(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for p in out.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_sizes_are_the_standards() {
        // The standard's own example.
        let e = Entry::of(Path::new("/home/jens/photos/me.png"), 1, 100);
        assert_eq!(e.name, "c6ee772d9e49320e97ec29a7eb5b1697.png");
        assert_eq!((e.side, e.dirs[0]), (128, "normal"));
        let e = Entry::of(Path::new("/a"), 1, 168);
        assert_eq!((e.side, e.dirs.as_slice()), (256, &["large", "x-large", "xx-large"][..]), "a bigger one does too");
        assert_eq!(Entry::of(Path::new("/a"), 1, 5000).side, 1024);
        for (px, side) in [(1, 128), (128, 128), (129, 256), (700, 1024), (5000, 1024)] {
            assert_eq!(standard(px), side, "{px}");
            assert_eq!(Entry::of(Path::new("/a"), 1, px).side, side, "the same size as the cache makes");
        }
    }

    #[test]
    fn premultiplied_comes_back_straight() {
        assert_eq!(straight(&[64, 32, 0, 128, 9, 9, 9, 255, 0, 0, 0, 0]), [128, 64, 0, 128, 9, 9, 9, 255, 0, 0, 0, 0]);
    }
}
