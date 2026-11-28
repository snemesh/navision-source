// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Name patterns of mime types, from the shared-mime-info database
//! (`mime/globs2`, `mime/subclasses`, `mime/aliases` in the XDG data
//! folders): a filter for `image/*` or `text/plain` becomes the names
//! those files have, their subtypes' too (`text/x-csrc` is plain text).
//! The database is read once, on the first filter that names a type.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::OnceLock,
};

#[derive(Debug, Default)]
pub struct Mimes {
    globs: HashMap<String, Vec<String>>,
    /// Parent type → its direct subtypes.
    children: HashMap<String, Vec<String>>,
    /// Alias → the type's own name.
    aliases: HashMap<String, String>,
}

impl Mimes {
    /// Add one data folder's files (`globs2`, `subclasses`, `aliases`).
    pub fn add(&mut self, globs2: &str, subclasses: &str, aliases: &str) {
        for line in globs2.lines().filter(|l| !l.starts_with('#')) {
            // weight:type:glob[:flags]
            let mut parts = line.splitn(4, ':');
            let (Some(_), Some(mime), Some(glob)) = (parts.next(), parts.next(), parts.next()) else { continue };
            let globs = self.globs.entry(mime.to_owned()).or_default();
            if !globs.iter().any(|g| g == glob) {
                globs.push(glob.to_owned());
            }
        }
        for (child, parent) in pairs(subclasses) {
            self.children.entry(parent).or_default().push(child);
        }
        for (alias, real) in pairs(aliases) {
            self.aliases.insert(alias, real);
        }
    }

    /// The name patterns of `mime` (`type/*`: of every type of `type`) and
    /// of its subtypes, most likely first.
    pub fn globs(&self, mime: &str) -> Vec<String> {
        let mime = mime.to_lowercase();
        let roots: Vec<String> = match mime.strip_suffix("/*") {
            Some(major) => self.globs.keys().filter(|k| k.split('/').next() == Some(major)).cloned().collect(),
            None => vec![self.aliases.get(&mime).cloned().unwrap_or(mime)],
        };
        let mut seen: HashSet<String> = HashSet::new();
        let mut queue = roots;
        queue.sort();
        let mut out = Vec::new();
        while let Some(m) = (!queue.is_empty()).then(|| queue.remove(0)) {
            if !seen.insert(m.clone()) {
                continue;
            }
            for g in self.globs.get(&m).into_iter().flatten() {
                if !out.contains(g) {
                    out.push(g.clone());
                }
            }
            queue.extend(self.children.get(&m).into_iter().flatten().cloned());
        }
        out
    }
}

fn pairs(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.lines().filter_map(|l| {
        let mut it = l.split_whitespace();
        Some((it.next()?.to_owned(), it.next()?.to_owned()))
    })
}

/// The data folders, most important first ($XDG_DATA_HOME, then $XDG_DATA_DIRS).
fn data_dirs() -> Vec<PathBuf> {
    std::iter::once(nova_paths::xdg::data_home()).chain(nova_paths::xdg::data_dirs()).collect()
}

/// The system's database, read on first use.
pub fn system() -> &'static Mimes {
    static DB: OnceLock<Mimes> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Mimes::default();
        for dir in data_dirs() {
            let read = |name: &str| std::fs::read_to_string(dir.join("mime").join(name)).unwrap_or_default();
            db.add(&read("globs2"), &read("subclasses"), &read("aliases"));
        }
        db
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Mimes {
        let mut db = Mimes::default();
        db.add(
            "# comment\n80:image/png:*.png\n50:image/jpeg:*.jpg\n50:image/jpeg:*.jpeg\n50:text/plain:*.txt\n50:text/x-csrc:*.c\n50:application/pdf:*.pdf:cs\n",
            "text/x-csrc text/plain\n",
            "image/jpg image/jpeg\n",
        );
        db
    }

    #[test]
    fn types_give_their_names_and_their_subtypes() {
        let db = db();
        assert_eq!(db.globs("image/png"), ["*.png"]);
        assert_eq!(db.globs("image/jpg"), ["*.jpg", "*.jpeg"], "an alias");
        assert_eq!(db.globs("text/plain"), ["*.txt", "*.c"], "C source is plain text");
        assert_eq!(db.globs("IMAGE/*"), ["*.jpg", "*.jpeg", "*.png"]);
        assert_eq!(db.globs("application/pdf"), ["*.pdf"], "flags are not part of the glob");
        assert!(db.globs("video/mp4").is_empty());
    }

    #[test]
    fn the_system_database_knows_pictures() {
        // shared-mime-info is on every desktop; without it nothing is known.
        if std::path::Path::new("/usr/share/mime/globs2").exists() {
            assert!(system().globs("image/png").contains(&"*.png".to_owned()));
        }
    }
}
