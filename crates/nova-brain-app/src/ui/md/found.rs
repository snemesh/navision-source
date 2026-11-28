// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The file names of an answer looked up on disk ([`nova_brain::markdown::Span::name`]):
//! a name is looked for in the chat's folder, then in the folders the
//! answer names; the first file or folder there becomes its link — the
//! rule of [`nova_brain::markdown::look`], which the phone's links follow
//! too. Done on the layout cache's worker: drawing never waits for the
//! disk. A chat on a remote host has its files elsewhere: its names stay text.

use nova_brain::markdown::{Doc, Link};
use std::path::Path;
use std::sync::Arc;

/// A name to look for and where.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct NameKey {
    pub name: Link,
    /// The chat's folder first, then the answer's folders.
    pub folders: Arc<[String]>,
}

/// Where the names of `doc` are looked for in a chat in `cwd`; none for a
/// chat on a remote host.
pub(super) fn folders(doc: &Doc, cwd: &str) -> Option<Arc<[String]>> {
    if nova_brain::remote::of(cwd).is_some() {
        return None;
    }
    Some(doc.look_in(cwd).into())
}

/// The link `key`'s name comes to: the path of the first folder that has
/// it (`there` says whether a path is there).
pub(crate) fn look(key: &NameKey, there: &dyn Fn(&Path) -> bool) -> Option<Link> {
    nova_brain::markdown::look(&key.name, &key.folders, there)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_for_in_the_chats_folder_then_the_answers() {
        let doc = nova_brain::markdown::parse("Снимки в /tmp/shots: `1.png`, лог в /var/p/x.log");
        let folders = folders(&doc, "/home/u/proj").unwrap();
        assert_eq!(&*folders, ["/home/u/proj", "/tmp/shots", "/var/p"]);
        let key = NameKey { name: Link::Path { path: "only.png".into(), line: None }, folders };
        let there = |p: &Path| p == Path::new("/tmp/shots/only.png");
        assert_eq!(look(&key, &there), Some(Link::Path { path: "/tmp/shots/only.png".into(), line: None }));
        assert!(super::folders(&doc, "ssh://host/srv").is_none(), "a remote chat's files are not here");
    }
}
