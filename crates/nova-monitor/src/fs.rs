// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading the kernel's files under a root: `/` on the machine, a folder
//! of made-up `/proc` and `/sys` files in tests.

use std::path::{Path, PathBuf};

/// Where `/proc` and `/sys` are.
#[derive(Debug, Clone)]
pub struct Root(PathBuf);

impl Default for Root {
    fn default() -> Self {
        Self(PathBuf::from("/"))
    }
}

impl Root {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// `rel` (`"proc/stat"`, no leading slash) under the root.
    pub fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel.trim_start_matches('/'))
    }

    /// The file's text; `None` when it cannot be read (a process gone, a
    /// sensor without that input, a file only root may read).
    pub fn text(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.path(rel)).ok()
    }

    /// The file's first line, trimmed, as a number.
    pub fn number<T: std::str::FromStr>(&self, rel: &str) -> Option<T> {
        Self::number_at(&self.path(rel))
    }

    pub fn number_at<T: std::str::FromStr>(path: &Path) -> Option<T> {
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    /// The trimmed first line of the file.
    pub fn line(&self, rel: &str) -> Option<String> {
        Some(self.text(rel)?.lines().next()?.trim().to_string())
    }

    /// The names in a directory, sorted; empty when it cannot be read.
    pub fn names(&self, rel: &str) -> Vec<String> {
        Self::names_at(&self.path(rel))
    }

    pub fn names_at(path: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .map(|dir| dir.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! A made-up root for tests: files written under a fresh temp folder.

    use super::Root;
    use std::path::PathBuf;

    pub struct Fake {
        pub dir: PathBuf,
    }

    impl Fake {
        pub fn new(name: &str) -> Self {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("nova-monitor-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("temp dir");
            Self { dir }
        }

        pub fn file(&self, rel: &str, text: &str) -> &Self {
            let path = self.dir.join(rel);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
            std::fs::write(path, text).expect("write");
            self
        }

        pub fn link(&self, rel: &str, target: &str) -> &Self {
            let path = self.dir.join(rel);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
            let _ = std::fs::remove_file(&path);
            std::os::unix::fs::symlink(target, path).expect("symlink");
            self
        }

        pub fn root(&self) -> Root {
            Root::new(&self.dir)
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;

    #[test]
    fn reads_numbers_lines_and_names_under_the_root() {
        let f = Fake::new("fs");
        f.file("sys/a/temp1_input", "43000\n").file("sys/a/name", "k10temp\n").file("sys/b", "x");
        let root = f.root();
        assert_eq!(root.number::<u64>("/sys/a/temp1_input"), Some(43000));
        assert_eq!(root.line("sys/a/name").as_deref(), Some("k10temp"));
        assert_eq!(root.names("sys"), ["a", "b"]);
        assert_eq!(root.text("sys/missing"), None, "a file that is not there is None, not an error");
    }
}
