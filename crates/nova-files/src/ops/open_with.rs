// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Открывать в программе» of «Свойства», as Finder's Get Info has it:
//! which programs open a file's type, which one opens this file, and the
//! choice — for this file alone, or «Для всех» files of its type. Read
//! and written through `nova_launch::assoc`; blocks, so it runs on the
//! read pool.

use nova_launch::assoc::{self, Handler};
use std::path::Path;

/// A file's type and its programs.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenWith {
    /// `image/png`.
    pub mime: String,
    pub programs: Vec<Handler>,
    /// What every file of the type opens with.
    pub default: Option<String>,
    /// What this one file opens with, chosen for it.
    pub own: Option<String>,
}

impl OpenWith {
    /// The program the file opens with now.
    pub fn current(&self) -> Option<&str> {
        self.own.as_deref().or(self.default.as_deref())
    }

    /// What program `id` is called.
    pub fn name_of(&self, id: &str) -> String {
        self.programs.iter().find(|h| h.id == id).map_or_else(|| id.trim_end_matches(".desktop").to_string(), |h| h.name.clone())
    }

    /// This file opens otherwise than its type: «Для всех» means something.
    pub fn differs(&self) -> bool {
        self.own.is_some() && self.own != self.default
    }
}

/// The programs of `path`'s type; none when its type is not known.
pub fn open_with(path: &Path) -> Option<OpenWith> {
    let mime = assoc::mime_of(path);
    if mime.is_empty() {
        return None;
    }
    let default = assoc::default_for(&mime);
    let own = assoc::file_choice(path);
    let prefer: Vec<&str> = [&default, &own].into_iter().flatten().map(String::as_str).collect();
    let mut programs = assoc::handlers(&mime, &prefer);
    // A default or a choice whose file does not name the type still shows.
    for id in [&default, &own].into_iter().flatten() {
        if !programs.iter().any(|h| &h.id == id) {
            if let Some(d) = assoc::desktop(id) {
                programs.push(Handler { id: id.clone(), name: d.name });
            }
        }
    }
    Some(OpenWith { mime, programs, default, own })
}

/// Open `path` with `id` from now on: this file alone, or (`all`) every
/// file of `mime`, this one's own choice dropped.
pub fn choose_program(path: &Path, mime: &str, id: &str, all: bool) -> std::io::Result<()> {
    if all {
        assoc::set_default(mime, id)?;
        return assoc::set_file_choice(path, None);
    }
    assoc::set_file_choice(path, Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_program_is_the_files_own_else_the_types() {
        let h = |id: &str, name: &str| Handler { id: id.into(), name: name.into() };
        let mut w = OpenWith { mime: "image/png".into(), programs: vec![h("gimp.desktop", "GIMP"), h("nova-view.desktop", "Просмотр")], default: Some("nova-view.desktop".into()), own: None };
        assert_eq!((w.current(), w.differs()), (Some("nova-view.desktop"), false));
        w.own = Some("gimp.desktop".into());
        assert_eq!((w.current(), w.differs()), (Some("gimp.desktop"), true));
        assert_eq!(w.name_of("gimp.desktop"), "GIMP");
        assert_eq!(w.name_of("krita.desktop"), "krita", "unknown: its id");
    }
}
