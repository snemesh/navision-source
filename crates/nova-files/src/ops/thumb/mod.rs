// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A file's thumbnail, the picture «Файлы» draw in place of its icon (as
//! Finder does): taken from freedesktop's thumbnail cache when it is
//! fresh, else made by the first [`Source`] that can (`nova-image` and
//! `nova-pdf` here, `ffmpeg` for videos, the system's `.thumbnailer`s for
//! the rest) and kept there for every program that reads that cache.
//! Blocks: called on the thumbnail workers only.

mod cache;
mod desktop;
mod video;

use super::picture::{fit, picture_head, Picture};
use std::{path::Path, process::Command, sync::Arc, time::Duration};

/// How long a thumbnailer may take over one file. Why: it runs on one of
/// the few thumbnail workers, and one that hangs (a broken video, a file
/// on a dead network disk) would hold every thumbnail behind it. What it
/// cuts: a thumbnail of a minute's work — a frame of a 4K video or a
/// big HEIC takes a second even on a loaded machine, so no file that
/// can have one loses it. Then: the program and what it started are
/// killed, the log says so, the file shows its icon and is marked so it
/// is not tried again until it changes.
const THUMBNAILER_WAIT: Duration = Duration::from_secs(60);

/// What `command` printed, when it ran to a good end within [`THUMBNAILER_WAIT`].
fn run(command: Command) -> Option<Vec<u8>> {
    let program = command.get_program().to_string_lossy().into_owned();
    match nova_child::probe::output(command, THUMBNAILER_WAIT) {
        Ok(out) if out.status.success() => Some(out.stdout),
        Ok(out) => {
            tracing::debug!(program, status = %out.status, stderr = %String::from_utf8_lossy(&out.stderr).trim(), "files: a thumbnailer failed");
            None
        }
        Err(err) => {
            tracing::info!(program, %err, "files: a thumbnailer did not finish");
            None
        }
    }
}

/// A PNG a program made, premultiplied and fitted into `side`.
fn decoded(png: &[u8], side: u32) -> Option<Picture> {
    let (width, height, mut rgba) = nova_image::decode(png, u64::from(cache::LARGEST) * 4 * u64::from(cache::LARGEST) * 4).ok()?;
    nova_image::premultiply(&mut rgba);
    Some(fit(Picture { width, height, rgba: Arc::new(rgba) }, side))
}

/// A way to make a thumbnail: a picture fitted into a square of `side` px
/// (premultiplied), or none when it cannot. Each kind of file has its own:
/// a new kind is a new source in [`SOURCES`], not a branch here.
pub(crate) trait Source: Sync {
    /// Whether files named so may be this source's (by their extension,
    /// lower case): asked on the window's thread, so it never reads a disk.
    fn takes(&self, ext: &str) -> bool;
    fn make(&self, path: &Path, side: u32) -> Option<Picture>;
}

/// Pictures and PDFs, read here by their first bytes.
struct Builtin;

/// What [`Builtin`] reads (it checks the bytes, so a misnamed text is no picture).
const BUILTIN: &[&str] = &["png", "jpg", "jpeg", "jpe", "jfif", "webp", "gif", "svg", "pdf"];

impl Source for Builtin {
    fn takes(&self, ext: &str) -> bool {
        BUILTIN.contains(&ext)
    }
    fn make(&self, path: &Path, side: u32) -> Option<Picture> {
        picture_head(path, side)
    }
}

/// Tried in order: the first that takes a file and makes a picture wins.
static SOURCES: &[&dyn Source] = &[&Builtin, &video::Ffmpeg, &desktop::Thumbnailers];

fn ext_of(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Whether a file named `name` may have a thumbnail: no disk read, for
/// the window's thread (everything else draws its icon, never asked).
pub fn may_have(name: &str) -> bool {
    ext_of(name).is_some_and(|ext| SOURCES.iter().any(|s| s.takes(&ext)))
}

/// The size a thumbnail for `px` is made and kept at: one of the
/// standard's four (128, 256, 512, 1024), so a box that grows px by px
/// (a window being resized) asks again only when it passes one.
pub fn standard_side(px: u32) -> u32 {
    cache::standard(px)
}

/// Keep `p` (premultiplied) in the cache as the thumbnail of the file at
/// `path` as it is now, at its standard size: for tests that need a
/// thumbnail no source of the machine they run on can make.
#[doc(hidden)]
pub fn keep(path: &Path, p: &Picture) {
    let Some(mtime) = std::fs::metadata(path).ok().and_then(|m| m.modified().ok()) else { return };
    let Ok(mtime) = mtime.duration_since(std::time::UNIX_EPOCH) else { return };
    cache::Entry::of(path, mtime.as_secs(), p.width.max(p.height)).save(p);
}

/// The thumbnail of the file at `path`, fitted into a square of `px`
/// pixels; none when no source can make one (remembered in the cache's
/// «fail» folder, so a broken video is not decoded again every time).
pub fn thumb(path: &Path, px: u32) -> Option<Picture> {
    let px = px.clamp(1, cache::LARGEST);
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || cache::holds(path) {
        return None;
    }
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let entry = cache::Entry::of(path, mtime, px);
    match entry.load() {
        cache::Found::Picture(p) => return Some(fit(p, px)),
        cache::Found::Failed => return None,
        cache::Found::Nothing => {}
    }
    let ext = ext_of(&path.file_name()?.to_string_lossy())?;
    let made = SOURCES.iter().filter(|s| s.takes(&ext)).find_map(|s| s.make(path, entry.side));
    match made {
        Some(p) => {
            entry.save(&p);
            Some(fit(p, px))
        }
        None => {
            entry.fail();
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_which_files_may_have_one() {
        assert!(may_have("Фото.JPG"));
        assert!(may_have("a.pdf") && may_have("clip.mp4") && may_have("x.svg"));
        assert!(!may_have("notes.txt"));
        assert!(!may_have(".png"), "a hidden name, no extension");
        assert!(!may_have("Makefile"));
    }

    #[test]
    fn a_picture_is_made_once_then_read_from_the_cache() {
        let dir = std::env::temp_dir().join(format!("nova-files-thumb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("cache");
        cache::with_root(&cache, || {
            let svg = dir.join("wide.svg");
            std::fs::write(&svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100"><rect width="400" height="100" fill="red"/></svg>"#).unwrap();
            let p = thumb(&svg, 112).unwrap();
            assert_eq!((p.width, p.height), (112, 28), "fitted into the pixels asked");
            assert_eq!(&p.rgba[..4], [255, 0, 0, 255]);
            let kept: Vec<_> = std::fs::read_dir(cache.join("normal")).unwrap().collect();
            assert_eq!(kept.len(), 1, "kept at 128, freedesktop's «normal»");
            // Asked again, smaller: read from the cache, nothing new made.
            let p = thumb(&svg, 64).unwrap();
            assert_eq!((p.width, p.height), (64, 16));
            assert_eq!(std::fs::read_dir(cache.join("normal")).unwrap().count(), 1);
            let text = dir.join("bad.png");
            std::fs::write(&text, "not a picture").unwrap();
            assert!(thumb(&text, 112).is_none());
            assert_eq!(std::fs::read_dir(cache.join("fail/nova-files")).unwrap().count(), 1, "the failure remembered");
            assert!(thumb(&dir, 112).is_none(), "a folder");
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
