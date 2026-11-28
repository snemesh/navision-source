// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Finding the file of an icon name: the program's own `IconThemePath`
//! first, then the icon themes (the user's GTK theme, Yaru, hicolor,
//! Adwaita, breeze) in every icon directory of the XDG base dirs, then
//! `/usr/share/pixmaps`. Within a theme an SVG wins, else the smallest PNG
//! at least as big as asked, else the largest. Answers and theme indexes
//! are remembered, within limits.

use super::{
    cache::Bounded,
    theme::{self, Index},
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

/// How many answers are remembered.
const ANSWERS: usize = 256;
/// How many theme directories' indexes are remembered.
const INDEXES: usize = 64;
/// The themes looked in after the user's own, in order.
const THEMES: [&str; 4] = ["Yaru", "hicolor", "Adwaita", "breeze"];

/// A file that could be the icon.
#[derive(Debug, Clone, PartialEq)]
struct Candidate {
    path: PathBuf,
    svg: bool,
    px: u32,
    scalable: bool,
}

pub struct Lookup {
    /// Directories that hold themes (`/usr/share/icons`).
    bases: Vec<PathBuf>,
    themes: Vec<String>,
    /// Directories of loose icon files (`/usr/share/pixmaps`).
    loose: Vec<PathBuf>,
    indexes: Bounded<PathBuf, Rc<Index>>,
    answers: Bounded<(String, String, u32), Option<PathBuf>>,
}

impl Lookup {
    pub fn new(bases: Vec<PathBuf>, themes: Vec<String>, loose: Vec<PathBuf>) -> Self {
        let mut unique: Vec<String> = Vec::new();
        for t in themes {
            if !t.is_empty() && !unique.contains(&t) {
                unique.push(t);
            }
        }
        Self { bases, themes: unique, loose, indexes: Bounded::new(INDEXES), answers: Bounded::new(ANSWERS) }
    }

    /// As the desktop has it: the XDG data dirs and the user's GTK theme.
    pub fn system() -> Self {
        let mut bases = nova_paths::xdg::data_paths("icons");
        bases.push(nova_paths::xdg::home().join(".icons"));
        bases.dedup();
        let user = std::fs::read_to_string(nova_paths::xdg::config_home().join("gtk-3.0/settings.ini")).ok().and_then(|t| gtk_theme(&t));
        let themes = user.into_iter().chain(THEMES.iter().map(|t| t.to_string())).collect();
        Self::new(bases, themes, vec!["/usr/share/pixmaps".into()])
    }

    /// The file for icon `name` drawn `px` wide, `theme_path` being the
    /// program's own icon directory (may be empty).
    pub fn find(&mut self, name: &str, theme_path: &str, px: u32) -> Option<PathBuf> {
        let key = (name.to_owned(), theme_path.to_owned(), px);
        if let Some(answer) = self.answers.get(&key) {
            return answer.clone();
        }
        let answer = self.search(name, theme_path, px);
        tracing::debug!(name, theme_path, px, ?answer, "icon looked up");
        self.answers.insert(key, answer).clone()
    }

    fn search(&mut self, name: &str, theme_path: &str, px: u32) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        if name.starts_with('/') {
            return Path::new(name).is_file().then(|| name.into());
        }
        let name = ["png", "svg", "svgz", "xpm"].iter().find_map(|ext| name.strip_suffix(&format!(".{ext}"))).unwrap_or(name);
        if name.contains('/') {
            return None;
        }
        if !theme_path.is_empty() {
            let own = Path::new(theme_path);
            if let Some(found) = loose(own, name) {
                return Some(found);
            }
            // Its directory may be a theme itself or hold themes.
            let mut found = Vec::new();
            self.candidates(own, name, &mut found);
            for t in self.themes.clone() {
                self.candidates(&own.join(t), name, &mut found);
            }
            if let Some(best) = pick(&found, px) {
                return Some(best.path.clone());
            }
        }
        for t in self.themes.clone() {
            let mut found = Vec::new();
            for base in self.bases.clone() {
                self.candidates(&base.join(&t), name, &mut found);
            }
            if let Some(best) = pick(&found, px) {
                return Some(best.path.clone());
            }
        }
        self.loose.iter().find_map(|dir| loose(dir, name))
    }

    /// The files of `name` in the theme at `dir`.
    fn candidates(&mut self, dir: &Path, name: &str, out: &mut Vec<Candidate>) {
        let index = self.index(dir);
        for d in &index.dirs {
            for (ext, svg) in [("svg", true), ("png", false)] {
                let path = dir.join(&d.path).join(format!("{name}.{ext}"));
                if path.is_file() {
                    out.push(Candidate { path, svg, px: d.px, scalable: d.scalable });
                }
            }
        }
    }

    fn index(&mut self, dir: &Path) -> Rc<Index> {
        if let Some(index) = self.indexes.get(&dir.to_path_buf()) {
            return index.clone();
        }
        let index = if dir.is_dir() { theme::load(dir) } else { Index::default() };
        self.indexes.insert(dir.to_path_buf(), Rc::new(index)).clone()
    }
}

/// `name.svg` or `name.png` right in `dir`.
fn loose(dir: &Path, name: &str) -> Option<PathBuf> {
    ["svg", "png"].iter().map(|ext| dir.join(format!("{name}.{ext}"))).find(|p| p.is_file())
}

/// The best of the files for `px`: an SVG of a scalable directory, then
/// any SVG, then the smallest PNG at least `px`, then the largest PNG.
fn pick(found: &[Candidate], px: u32) -> Option<&Candidate> {
    let svgs = || found.iter().filter(|c| c.svg);
    let pngs = || found.iter().filter(|c| !c.svg);
    svgs()
        .find(|c| c.scalable)
        .or_else(|| svgs().next())
        .or_else(|| pngs().filter(|c| c.px >= px).min_by_key(|c| c.px))
        .or_else(|| pngs().max_by_key(|c| c.px))
}

/// `gtk-icon-theme-name` of a GTK `settings.ini`.
pub fn gtk_theme(settings: &str) -> Option<String> {
    settings.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "gtk-icon-theme-name").then(|| value.trim().trim_matches('"').to_owned()).filter(|v| !v.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree of icon directories under a fresh temporary directory.
    struct Tree(PathBuf);

    impl Tree {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!("nova-trayd-lookup-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn file(&self, rel: &str) -> PathBuf {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"x").unwrap();
            path
        }
        fn text(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const HICOLOR: &str = "[Icon Theme]\nDirectories=16x16/apps,48x48/apps,64x64/apps,scalable/apps\n\
        [16x16/apps]\nSize=16\n[48x48/apps]\nSize=48\n[64x64/apps]\nSize=64\n[scalable/apps]\nSize=128\nType=Scalable\n";

    fn lookup(tree: &Tree, themes: &[&str]) -> Lookup {
        Lookup::new(vec![tree.0.join("local/icons"), tree.0.join("usr/icons")], themes.iter().map(|t| t.to_string()).collect(), vec![tree.0.join("pixmaps")])
    }

    #[test]
    fn sizes_are_chosen_within_a_theme() {
        let tree = Tree::new("sizes");
        tree.text("usr/icons/hicolor/index.theme", HICOLOR);
        tree.file("usr/icons/hicolor/16x16/apps/app.png");
        let big = tree.file("usr/icons/hicolor/48x48/apps/app.png");
        let biggest = tree.file("usr/icons/hicolor/64x64/apps/app.png");
        let mut l = lookup(&tree, &["hicolor"]);
        assert_eq!(l.find("app", "", 36), Some(big.clone()), "the smallest at least as big");
        assert_eq!(l.find("app", "", 128), Some(biggest), "none big enough: the largest");
        assert_eq!(l.find("app.png", "", 36), Some(big), "an extension in the name is fine");
        let svg = tree.file("usr/icons/hicolor/scalable/apps/vector.svg");
        tree.file("usr/icons/hicolor/48x48/apps/vector.png");
        assert_eq!(l.find("vector", "", 36), Some(svg), "an SVG wins");
        assert_eq!(l.find("missing", "", 36), None);
    }

    #[test]
    fn themes_in_order_and_the_users_dir_too() {
        let tree = Tree::new("order");
        tree.text("usr/icons/hicolor/index.theme", HICOLOR);
        tree.file("usr/icons/hicolor/48x48/apps/net.png");
        // breeze puts the size last and ships no index here: scanned.
        let breeze = tree.file("local/icons/breeze/status/22/net.svg");
        let mut l = lookup(&tree, &["breeze", "hicolor"]);
        assert_eq!(l.find("net", "", 22), Some(breeze));
        let mut l = lookup(&tree, &["hicolor", "breeze"]);
        assert!(l.find("net", "", 22).unwrap().ends_with("48x48/apps/net.png"));
    }

    #[test]
    fn the_programs_own_directory_comes_first() {
        let tree = Tree::new("own");
        tree.text("usr/icons/hicolor/index.theme", HICOLOR);
        tree.file("usr/icons/hicolor/48x48/apps/tg.png");
        let flat = tree.file("app/icons/tg.png");
        let themed = tree.file("app2/hicolor/22x22/apps/tg.png");
        let mut l = lookup(&tree, &["hicolor"]);
        assert_eq!(l.find("tg", tree.0.join("app/icons").to_str().unwrap(), 36), Some(flat));
        assert_eq!(l.find("tg", tree.0.join("app2").to_str().unwrap(), 36), Some(themed), "a theme inside it, without an index");
        assert!(l.find("tg", tree.0.join("nowhere").to_str().unwrap(), 36).unwrap().starts_with(tree.0.join("usr")));
    }

    #[test]
    fn absolute_paths_and_loose_pixmaps() {
        let tree = Tree::new("loose");
        let abs = tree.file("somewhere/logo.png");
        let loose = tree.file("pixmaps/old-app.png");
        let mut l = lookup(&tree, &["hicolor"]);
        assert_eq!(l.find(abs.to_str().unwrap(), "", 36), Some(abs));
        assert_eq!(l.find("/no/such/file.png", "", 36), None);
        assert_eq!(l.find("old-app", "", 36), Some(loose));
        assert_eq!(l.find("../escape", "", 36), None);
    }

    #[test]
    fn answers_are_remembered() {
        let tree = Tree::new("cache");
        let mut l = lookup(&tree, &["hicolor"]);
        assert_eq!(l.find("late", "", 36), None);
        tree.file("pixmaps/late.png");
        assert_eq!(l.find("late", "", 36), None, "the answer is remembered");
        assert!(l.find("late", "", 48).is_some(), "another size is another question");
    }

    #[test]
    fn the_gtk_theme_is_read() {
        assert_eq!(gtk_theme("[Settings]\ngtk-theme-name=Yaru-dark\ngtk-icon-theme-name = Papirus\n"), Some("Papirus".into()));
        assert_eq!(gtk_theme("[Settings]\n"), None);
        let l = Lookup::new(Vec::new(), vec!["Yaru".into(), "hicolor".into(), "Yaru".into(), String::new()], Vec::new());
        assert_eq!(l.themes, ["Yaru", "hicolor"]);
    }
}
