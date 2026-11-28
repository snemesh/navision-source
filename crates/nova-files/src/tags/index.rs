// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which files carry which tags, as last seen: what a tag's page and the
//! search by tag start from instead of walking the disk. The tags
//! themselves live in the files (`attr`); the index only remembers where
//! they were, learns from every folder Files reads and every tag it puts
//! on, and is checked against the files when a tag's page opens (a file
//! tagged or moved by another program shows up once Files has seen its
//! folder). It holds tagged files only, so it is as big as the tagging.
//! Pure: kept as text by the store, a line a file:
//! `file URI<TAB>tag,tag`.

use super::{format, parse, same};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    map: BTreeMap<PathBuf, Vec<String>>,
}

impl Index {
    pub fn parse(text: &str) -> Self {
        let map = text
            .lines()
            .filter_map(|line| {
                let (uri, tags) = line.split_once('\t')?;
                let tags = parse(tags.as_bytes());
                Some((nova_paths::uri::file_path(uri)?, tags)).filter(|(_, t)| !t.is_empty())
            })
            .collect();
        Self { map }
    }

    pub fn text(&self) -> String {
        self.map.iter().map(|(p, t)| format!("{}\t{}\n", nova_paths::uri::file_uri(p), String::from_utf8_lossy(&format(t)))).collect()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn tags_of(&self, path: &Path) -> &[String] {
        self.map.get(path).map_or(&[], Vec::as_slice)
    }

    /// `path` carries `tags` now (none: forgotten); true when that is news.
    pub fn note(&mut self, path: &Path, tags: &[String]) -> bool {
        if tags.is_empty() {
            return self.map.remove(path).is_some();
        }
        if self.map.get(path).is_some_and(|t| t == tags) {
            return false;
        }
        self.map.insert(path.to_owned(), tags.to_vec());
        true
    }

    /// Folder `dir` was read, its items with their tags: what it holds
    /// is noted, and what the index had there that is gone is forgotten.
    pub fn seen_dir<'a>(&mut self, dir: &Path, items: impl IntoIterator<Item = (&'a Path, &'a [String])>) -> bool {
        let mut changed = false;
        let mut present = Vec::new();
        for (path, tags) in items {
            changed |= self.note(path, tags);
            present.push(path);
        }
        let gone: Vec<PathBuf> = self.map.keys().filter(|p| p.parent() == Some(dir) && !present.contains(&p.as_path())).cloned().collect();
        for p in gone {
            self.map.remove(&p);
            changed = true;
        }
        changed
    }

    /// The files that carry every one of `names`, in path order.
    pub fn with_all(&self, names: &[String]) -> Vec<PathBuf> {
        self.map.iter().filter(|(_, t)| names.iter().all(|n| t.iter().any(|x| same(x, n)))).map(|(p, _)| p.clone()).collect()
    }

    /// `from` (and what is inside it) is at `to` now.
    pub fn moved(&mut self, from: &Path, to: &Path) -> bool {
        let under: Vec<PathBuf> = self.map.keys().filter(|p| p.starts_with(from)).cloned().collect();
        for p in &under {
            if let (Some(tags), Ok(rest)) = (self.map.remove(p), p.strip_prefix(from)) {
                let new = if rest.as_os_str().is_empty() { to.to_owned() } else { to.join(rest) };
                self.map.insert(new, tags);
            }
        }
        !under.is_empty()
    }

    /// `path` (and what was inside it) is gone.
    pub fn forget(&mut self, path: &Path) -> bool {
        let before = self.map.len();
        self.map.retain(|p, _| !p.starts_with(path));
        self.map.len() != before
    }

    /// Every tag name in use, each once.
    pub fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in self.map.values().flatten() {
            if !out.iter().any(|o| same(o, t)) {
                out.push(t.clone());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_tag_finds_its_files_and_the_text_keeps_them() {
        let mut i = Index::default();
        assert!(i.note(Path::new("/h/Изображения/смета.xlsx"), &tags(&["Зелёный", "Красный"])));
        assert!(i.note(Path::new("/h/Документы/договор, аренда.pdf"), &tags(&["Красный"])));
        assert!(!i.note(Path::new("/h/Документы/договор, аренда.pdf"), &tags(&["Красный"])));
        assert_eq!(i.with_all(&tags(&["красный"])).len(), 2);
        assert_eq!(i.with_all(&tags(&["Красный", "Зелёный"])), [PathBuf::from("/h/Изображения/смета.xlsx")]);
        assert_eq!(Index::parse(&i.text()), i);
        assert_eq!(i.names(), ["Красный", "Зелёный"]);
    }

    #[test]
    fn a_folder_read_again_forgets_what_left_it_and_a_move_takes_the_tags_along() {
        let mut i = Index::default();
        i.note(Path::new("/h/a/x"), &tags(&["Синий"]));
        i.note(Path::new("/h/a/y"), &tags(&["Синий"]));
        i.note(Path::new("/h/a/sub/z"), &tags(&["Синий"]));
        let y = tags(&["Синий", "Серый"]);
        assert!(i.seen_dir(Path::new("/h/a"), [(Path::new("/h/a/y"), y.as_slice())]));
        assert!(i.tags_of(Path::new("/h/a/x")).is_empty(), "gone from its folder");
        assert_eq!(i.tags_of(Path::new("/h/a/y")), y);
        assert_eq!(i.tags_of(Path::new("/h/a/sub/z")), ["Синий"], "deeper ones are another folder's");
        assert!(i.moved(Path::new("/h/a"), Path::new("/h/b")));
        assert_eq!(i.tags_of(Path::new("/h/b/sub/z")), ["Синий"]);
        assert!(i.forget(Path::new("/h/b")) && i.is_empty());
    }
}
