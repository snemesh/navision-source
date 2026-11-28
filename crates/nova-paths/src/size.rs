// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How big the files under a folder are: their lengths added up, as
//! `ls -l` shows them, not the blocks they take on the disk as `du` counts
//! them. Blocks on the disk for as long as the folder is big: call it off
//! the main thread.

use std::{collections::HashSet, fs, os::unix::fs::MetadataExt, path::Path};

/// Total bytes under `path`, giving up after `budget` entries or as soon as
/// `alive` says the answer is no longer wanted (both return None). Each
/// file, link or other entry that is not a folder counts its length
/// (`len()`, not the blocks it takes: a sparse file counts whole, a link
/// the length of what it points to as written); folders themselves add
/// nothing. A folder on another device than `path` (a disk mounted inside)
/// is not entered, a file with several names (hard links) counts once,
/// and what cannot be read is left out. A missing `path`, or one that is
/// not a folder, is 0.
pub fn dir_size(path: &Path, budget: usize, alive: &dyn Fn() -> bool) -> Option<u64> {
    let Ok(root) = fs::metadata(path) else { return Some(0) };
    let mut total = 0u64;
    let mut seen = 0usize;
    let mut linked = HashSet::new();
    let mut stack = vec![path.to_owned()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > budget || (seen.is_multiple_of(512) && !alive()) {
                return None;
            }
            // Links are counted as links, never followed.
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                if meta.dev() == root.dev() {
                    stack.push(e.path());
                }
            } else if meta.nlink() < 2 || linked.insert((meta.dev(), meta.ino())) {
                total += meta.len();
            }
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_counts_its_files_once_and_a_missing_one_is_empty() {
        let d = std::env::temp_dir().join(format!("nova-paths-size-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("a/b")).unwrap();
        fs::write(d.join("a/b/f"), "12345").unwrap();
        fs::hard_link(d.join("a/b/f"), d.join("a/g")).unwrap();
        fs::write(d.join("h"), "123").unwrap();
        assert_eq!(dir_size(&d, 1000, &|| true), Some(8));
        assert_eq!(dir_size(&d, 1, &|| true), None, "over budget");
        assert_eq!(dir_size(&d.join("none"), 1000, &|| true), Some(0));
        fs::remove_dir_all(&d).unwrap();
    }
}
