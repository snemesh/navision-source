// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the worker threads do with tags: change them on many files at
//! once, and read the files a tag's page shows, checking each against
//! the disk. Blocking: never on the window's thread.

use super::{attr, same, toggle};
use crate::entry::Entry;
use std::path::{Path, PathBuf};

/// A change of tags made to files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Put tag `name` on (`true`) or take it off.
    Toggle(String, bool),
    /// Tag `old` is called `new` now.
    Rename(String, String),
    /// Exactly these tags («Свойства», ⌘Z).
    Set(Vec<String>),
}

impl Edit {
    /// `tags` after the change; None when it changes nothing.
    pub fn apply(&self, tags: &[String]) -> Option<Vec<String>> {
        let mut out = tags.to_vec();
        let changed = match self {
            Edit::Toggle(name, on) => toggle(&mut out, name, *on),
            Edit::Rename(old, new) => {
                let mut changed = false;
                for t in out.iter_mut().filter(|t| same(t, old)) {
                    *t = super::name(new);
                    changed = true;
                }
                if changed {
                    // The new name may have been there already.
                    out = super::parse(&super::format(&out));
                }
                changed
            }
            Edit::Set(set) => {
                let set = super::parse(&super::format(set));
                let changed = set != out;
                out = set;
                changed
            }
        };
        changed.then_some(out)
    }
}

/// What a change of tags did.
#[derive(Debug, Default)]
pub struct Done {
    /// Each file changed, with its tags before and after.
    pub changed: Vec<(PathBuf, Vec<String>, Vec<String>)>,
    /// Files it could not change and why (in the person's words).
    pub failed: Vec<(PathBuf, String)>,
}

/// Make `edit` to each of `paths`.
pub fn retag(paths: &[PathBuf], edit: &Edit) -> Done {
    let mut done = Done::default();
    for path in paths {
        let before = attr::read(path);
        let Some(after) = edit.apply(&before) else { continue };
        match attr::write(path, &after) {
            Ok(()) => done.changed.push((path.clone(), before, after)),
            Err(err) => done.failed.push((path.clone(), err.to_string())),
        }
    }
    done
}

/// The items of a tag's page: those of `paths` that are still there and
/// still carry every one of `names`. Returns them, and every path looked
/// at with the tags it has now (none: gone or untagged), for the index.
pub fn page(paths: &[PathBuf], names: &[String]) -> (Vec<Entry>, Vec<(PathBuf, Vec<String>)>) {
    let mut items = Vec::new();
    let mut seen = Vec::with_capacity(paths.len());
    for path in paths {
        let entry = Entry::from_path(path);
        let tags = entry.as_ref().map(|e| e.tags.clone()).unwrap_or_default();
        seen.push((path.clone(), tags.clone()));
        if let Some(e) = entry.filter(|_| names.iter().all(|n| tags.iter().any(|t| same(t, n)))) {
            items.push(e);
        }
    }
    (items, seen)
}

/// The folders the items of a page are in, each once (watched while it shows).
pub fn folders(items: &[Entry]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = items.iter().filter_map(|e| e.path.parent().map(Path::to_owned)).collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn edits_change_only_what_they_name() {
        assert_eq!(Edit::Toggle("Красный".into(), true).apply(&t(&["Синий"])), Some(t(&["Синий", "Красный"])));
        assert_eq!(Edit::Toggle("красный".into(), true).apply(&t(&["Красный"])), None);
        assert_eq!(Edit::Rename("Работа".into(), "Синий".into()).apply(&t(&["Синий", "работа"])), Some(t(&["Синий"])));
        assert_eq!(Edit::Rename("Работа".into(), "Дом".into()).apply(&t(&["Синий"])), None);
        assert_eq!(Edit::Set(t(&["Синий"])).apply(&t(&["Синий"])), None);
    }

    /// A tag renamed to a name with a comma gets on the files the name the
    /// catalog keeps (the comma a space), not one the disk cannot hold.
    #[test]
    fn a_rename_to_a_name_with_a_comma_matches_the_catalog() {
        let mut c = super::super::Catalog::default();
        assert!(c.rename("Красный", "Срочно, важно"));
        let after = Edit::Rename("Красный".into(), "Срочно, важно".into()).apply(&t(&["Красный"])).unwrap();
        assert_eq!(after, t(&["Срочно  важно"]));
        assert_eq!(c.get(&after[0]).map(|d| d.name.as_str()), Some("Срочно  важно"));
    }

    #[test]
    fn a_page_shows_what_still_carries_the_tags_and_tells_the_index_the_rest() {
        let d = std::env::temp_dir().join(format!("nova-files-tags-work-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        if !attr::supported(&d) {
            eprintln!("skipped: the temp disk keeps no user attributes");
            return;
        }
        let (a, b, gone) = (d.join("a.pdf"), d.join("b"), d.join("gone"));
        std::fs::write(&a, b"").unwrap();
        std::fs::create_dir(&b).unwrap();
        let done = retag(&[a.clone(), b.clone(), gone.clone()], &Edit::Toggle("Красный".into(), true));
        assert_eq!(done.changed.len(), 2);
        assert_eq!(done.failed.len(), 1, "a file that is not there is named");
        retag(std::slice::from_ref(&b), &Edit::Toggle("Красный".into(), false));
        let (items, seen) = page(&[a.clone(), b.clone(), gone.clone()], &t(&["красный"]));
        assert_eq!(items.iter().map(|e| e.path.as_path()).collect::<Vec<_>>(), [a.as_path()]);
        assert_eq!(seen, [(a, t(&["Красный"])), (b, vec![]), (gone, vec![])]);
        assert_eq!(folders(&items), std::slice::from_ref(&d));
        let _ = std::fs::remove_dir_all(&d);
    }
}
