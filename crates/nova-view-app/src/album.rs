// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pictures of the folder the shown one is in, in Files' order
//! (natural, case-insensitive): ← and → go through them as Preview does.

use std::path::{Path, PathBuf};

/// The names a picture [`nova_image::decode`] reads goes by.
const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "jpe", "webp", "gif", "svg"];

/// Whether `path` is named as a picture this viewer shows.
pub fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    paths: Vec<PathBuf>,
    at: usize,
}

impl Album {
    /// `shown` alone.
    pub fn single(shown: &Path) -> Self {
        Self { paths: vec![shown.to_path_buf()], at: 0 }
    }

    /// The pictures among `found` (the folder's files) in order, at
    /// `shown`, which is kept even when not named as a picture.
    pub fn of(shown: &Path, found: Vec<PathBuf>) -> Self {
        let mut paths: Vec<PathBuf> = found.into_iter().filter(|p| is_picture(p) || p == shown).collect();
        if !paths.iter().any(|p| p == shown) {
            paths.push(shown.to_path_buf());
        }
        let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        paths.sort_by(|a, b| nova_files::ops::natural_cmp(&name(a), &name(b)));
        let at = paths.iter().position(|p| p == shown).unwrap_or(0);
        Self { paths, at }
    }

    /// The album of `shown`'s folder. Blocks: reads it off the window's thread.
    pub fn read(shown: &Path) -> Self {
        let Some(dir) = shown.parent() else { return Self::single(shown) };
        let Ok(list) = std::fs::read_dir(dir) else { return Self::single(shown) };
        let found = list.flatten().filter(|e| e.file_type().is_ok_and(|t| !t.is_dir())).map(|e| e.path()).collect();
        Self::of(shown, found)
    }

    #[cfg(test)]
    pub fn current(&self) -> &Path {
        &self.paths[self.at]
    }

    /// The picture `by` steps on (back when negative), none past the ends.
    pub fn step(&self, by: isize) -> Option<&Path> {
        let i = self.at.checked_add_signed(by)?;
        self.paths.get(i).map(PathBuf::as_path)
    }

    /// Show `path` now, if it is one of the album's.
    pub fn go(&mut self, path: &Path) -> bool {
        match self.paths.iter().position(|p| p == path) {
            Some(i) => {
                self.at = i;
                true
            }
            None => false,
        }
    }

    /// «3 из 12»; nothing for a picture alone.
    pub fn position(&self) -> Option<String> {
        (self.paths.len() > 1).then(|| format!("{} из {}", self.at + 1, self.paths.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|n| Path::new("/p").join(n)).collect()
    }

    #[test]
    fn pictures_go_in_natural_order_and_other_files_stay_out() {
        let shown = Path::new("/p/img10.png");
        let mut a = Album::of(shown, paths(&["img10.png", "notes.txt", "IMG2.JPG", "img1.webp", "a.svg", "b.pdf"]));
        assert_eq!(a.current(), shown);
        assert_eq!(a.position().as_deref(), Some("4 из 4"));
        assert_eq!(a.step(-1), Some(Path::new("/p/IMG2.JPG")), "2 before 10, any case");
        assert_eq!(a.step(1), None, "the last");
        assert_eq!(a.step(-3), Some(Path::new("/p/a.svg")));
        assert!(a.go(Path::new("/p/img1.webp")) && a.position().as_deref() == Some("2 из 4"));
        assert!(!a.go(Path::new("/p/notes.txt")));
    }

    #[test]
    fn a_picture_alone_or_oddly_named_is_still_shown() {
        let odd = Path::new("/p/photo.bin");
        let a = Album::of(odd, paths(&["x.png"]));
        assert_eq!((a.current(), a.position().as_deref()), (odd, Some("1 из 2")));
        assert_eq!(Album::single(odd).position(), None);
        assert!(is_picture(Path::new("a.JPEG")) && !is_picture(Path::new("a.txt")) && !is_picture(Path::new("png")));
    }
}
