// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where skills are found to install: catalogs behind one trait, each an
//! adapter — a GitHub repository of skills ([`repo`], Anthropic's own
//! `anthropics/skills`), the plugin marketplaces Claude Code keeps on disk
//! ([`market`]), and a search service ([`skills_sh`], the open directory
//! behind `npx skills`). A new catalog is a new adapter: its search says
//! where each skill is ([`At`]); preview and fetch go by that.
//!
//! All of it blocks (network, disk): run on a job's thread.

pub mod github;
pub mod market;
pub mod repo;
pub mod skills_sh;

use super::net::Net;
use super::run::Cancel;
use super::stage::{self, File, Stage};
use std::path::{Path, PathBuf};

/// Where a catalog's skill is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    /// A folder of a GitHub repository (`owner/repo`, the path in it).
    Github { repo: String, dir: String },
    /// A skill of a GitHub repository known by its name only (a search
    /// service's): its folder is found in the repository's tree.
    Named { repo: String, id: String },
    /// A folder on this computer (a marketplace's copy).
    Disk(PathBuf),
}

/// A skill a catalog has.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The catalog's name, shown as the row's tag.
    pub catalog: String,
    pub name: String,
    /// What it does; empty when the catalog does not say (a preview does).
    pub about: String,
    /// More of where it comes from (`owner/repo`, a plugin's name).
    pub from: String,
    /// How many installed it, when the catalog counts.
    pub installs: Option<u64>,
    pub at: At,
}

impl Entry {
    /// What tells it from the other results, whatever their order.
    pub fn key(&self) -> String {
        format!("{}\n{}\n{}", self.catalog, self.from, self.name)
    }
}

/// A skill looked at before it is installed.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub entry: Entry,
    /// Where it was found to be (a named one's folder).
    pub at: At,
    /// Its `SKILL.md`.
    pub text: String,
    /// Its package: every file, scripts first.
    pub files: Vec<File>,
}

/// What a catalog's work gets.
pub struct Ctx<'a> {
    pub net: &'a dyn Net,
    pub cancel: &'a Cancel,
    /// The catalogs' folder in the cache (their indexes).
    pub cache: &'a Path,
    /// A GitHub token, asked for (once per page) only by what talks to GitHub.
    pub token: &'a (dyn Fn() -> Option<String> + Sync),
}

/// A catalog of skills.
pub trait Catalog: Send + Sync {
    /// Its name, as the rows' tag says it.
    fn name(&self) -> &str;
    /// Its skills that `query` matches, best first.
    fn search(&self, query: &str, cx: &Ctx) -> Result<Vec<Entry>, String>;
}

/// The catalogs searched: Anthropic's own repository, the marketplaces
/// on disk under `home` (the user's `.claude`), skills.sh.
pub fn all(home: Option<&Path>) -> Vec<Box<dyn Catalog>> {
    let mut out: Vec<Box<dyn Catalog>> = vec![Box::new(repo::Repo::new(repo::ANTHROPIC))];
    if let Some(home) = home {
        out.push(Box::new(market::Markets::new(home.join("plugins/marketplaces"))));
    }
    out.push(Box::new(skills_sh::SkillsSh::new()));
    out
}

/// Does `query` match a skill named `name` that does `about`? Every word
/// of it is in one or the other, case aside.
pub fn matches(query: &str, name: &str, about: &str) -> bool {
    let (name, about) = (name.to_lowercase(), about.to_lowercase());
    query.split_whitespace().map(str::to_lowercase).all(|w| name.contains(&w) || about.contains(&w))
}

/// Results of several catalogs as one list: in the catalogs' order, and
/// a skill some catalog before has from the same place is not listed
/// twice (skills.sh lists `anthropics/skills` too).
pub fn merge(lists: &[Vec<Entry>]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for e in lists.iter().flatten() {
        let key = |e: &Entry| match &e.at {
            At::Github { repo, .. } | At::Named { repo, .. } => Some(repo.to_lowercase()),
            At::Disk(_) => None,
        };
        let twice = out.iter().any(|o| o.name == e.name && key(o).is_some() && key(o) == key(e));
        if !twice {
            out.push(e.clone());
        }
    }
    out
}

/// Look at `entry`: its `SKILL.md` and its files.
pub fn preview(entry: &Entry, cx: &Ctx) -> Result<Preview, String> {
    match &entry.at {
        At::Disk(dir) => {
            let text = std::fs::read(dir.join("SKILL.md")).map_err(|e| e.to_string())?;
            Ok(Preview { entry: entry.clone(), at: entry.at.clone(), text: String::from_utf8_lossy(&text).into_owned(), files: stage::files(dir) })
        }
        At::Github { repo, dir } => github::preview(entry, repo, Some(dir), None, cx),
        At::Named { repo, id } => github::preview(entry, repo, None, Some(id), cx),
    }
}

/// Bring the skill at `at` (a preview's, its folder known) into `stage`;
/// returns its folder there.
pub fn fetch(at: &At, stage: &Stage, cx: &Ctx) -> Result<PathBuf, String> {
    match at {
        At::Disk(dir) => stage::pack(dir, stage),
        At::Github { repo, dir } => {
            let sub = Some(dir.clone()).filter(|d| !d.is_empty());
            let git = super::source::Git { url: format!("https://github.com/{repo}.git"), sub, ..Default::default() };
            let root = stage::fetch(&super::source::Source::Git(git), stage, cx.cancel)?;
            Ok(root)
        }
        At::Named { repo, id } => Err(super::words::not_in_repo(&format!("{repo}@{id}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(catalog: &str, name: &str, at: At) -> Entry {
        Entry { catalog: catalog.into(), name: name.into(), about: String::new(), from: String::new(), installs: None, at }
    }

    #[test]
    fn every_word_matches_the_name_or_what_it_does() {
        assert!(matches("PDF forms", "pdf", "Fill PDF forms and read them"));
        assert!(matches("", "x", ""));
        assert!(!matches("pdf excel", "pdf", "Fill PDF forms"));
    }

    #[test]
    fn a_skill_from_the_same_place_is_listed_once() {
        let official = vec![entry("anthropics/skills", "pdf", At::Github { repo: "anthropics/skills".into(), dir: "skills/pdf".into() })];
        let found = vec![
            entry("skills.sh", "pdf", At::Named { repo: "Anthropics/skills".into(), id: "pdf".into() }),
            entry("skills.sh", "pdf", At::Named { repo: "openai/skills".into(), id: "pdf".into() }),
        ];
        let all = merge(&[official, found]);
        assert_eq!(all.iter().map(|e| e.catalog.as_str()).collect::<Vec<_>>(), ["anthropics/skills", "skills.sh"]);
        assert!(matches!(&all[1].at, At::Named { repo, .. } if repo == "openai/skills"));
    }
}
