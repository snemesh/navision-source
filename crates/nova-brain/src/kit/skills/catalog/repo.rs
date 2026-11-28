// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A GitHub repository of skills as a catalog — Anthropic's own
//! `anthropics/skills` (github.com/anthropics/skills: `skills/*/SKILL.md`,
//! the skills Claude.ai ships). It has no search of its own, so its index
//! (each skill's name, what it does, its folder) is made from its tree and
//! kept on disk with the commit it was made at. The first search after the
//! page opens asks GitHub whether the repository moved (one conditional
//! request by the commit's ETag: an unchanged answer costs nothing); only
//! a new commit makes the index again. Nothing is asked in between.

use super::super::front::{front, slug, valid};
use super::super::net::Ask;
use super::{github, matches, At, Catalog, Ctx, Entry};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Anthropic's repository of skills.
pub const ANTHROPIC: &str = "anthropics/skills";
/// `SKILL.md`s read at once while the index is made: a repository of a
/// few dozen skills is read in a few round trips, and GitHub is not sent
/// a burst it would take for abuse.
const AT_ONCE: usize = 8;

/// The index of a repository at a commit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub commit: String,
    #[serde(default)]
    pub etag: Option<String>,
    pub skills: Vec<Skill>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub about: String,
    pub dir: String,
}

pub struct Repo {
    repo: String,
    /// The index as checked since the page opened.
    checked: Mutex<Option<Index>>,
}

impl Repo {
    pub fn new(repo: &str) -> Self {
        Repo { repo: repo.into(), checked: Mutex::new(None) }
    }

    fn file(&self, cache: &Path) -> PathBuf {
        cache.join(format!("index-{}.json", self.repo.replace('/', "-")))
    }

    /// The index: as checked already, else the kept one checked against
    /// GitHub (made again when the repository moved). A kept one serves
    /// when GitHub cannot be asked.
    fn index(&self, cx: &Ctx) -> Result<Index, String> {
        let mut checked = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = checked.as_ref() {
            return Ok(i.clone());
        }
        let file = self.file(cx.cache);
        let kept: Option<Index> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let url = format!("https://api.github.com/repos/{}/commits/HEAD", self.repo);
        let token = (cx.token)();
        let ask = Ask { etag: kept.as_ref().and_then(|k| k.etag.as_deref()), accept: Some("application/vnd.github.sha"), token: token.as_deref() };
        let index = match cx.net.get(&url, ask, cx.cancel) {
            Ok(r) if r.status == 304 && kept.is_some() => kept.expect("checked"),
            Ok(r) if (200..300).contains(&r.status) => {
                let commit = String::from_utf8_lossy(&r.body).trim().to_string();
                match kept.filter(|k| k.commit == commit) {
                    Some(k) => Index { etag: r.etag, ..k },
                    None => {
                        let (made, whole) = self.make(&commit, r.etag, cx)?;
                        if let Some(bytes) = serde_json::to_vec(&made).ok().filter(|_| whole) {
                            let _ = std::fs::create_dir_all(cx.cache);
                            if let Err(err) = nova_paths::file::write_atomic(&file, &bytes) {
                                tracing::warn!(%err, path = %file.display(), "skills: cannot keep a catalog's index");
                            }
                        }
                        made
                    }
                }
            }
            Ok(r) => match kept {
                Some(k) => k,
                None => return Err(r.ok(&url).err().unwrap_or_default()),
            },
            Err(err) => match kept {
                Some(k) if !cx.cancel.cancelled() => k,
                _ => return Err(err),
            },
        };
        *checked = Some(index.clone());
        Ok(index)
    }

    /// The index at `commit`: its tree's skills, each one's frontmatter read.
    /// Whether every one was read comes with it: only a whole index is kept.
    fn make(&self, commit: &str, etag: Option<String>, cx: &Ctx) -> Result<(Index, bool), String> {
        let (_, blobs) = github::tree(&self.repo, cx)?;
        let dirs = github::skill_dirs(&blobs);
        let (mut skills, mut whole) = (Vec::new(), true);
        for chunk in dirs.chunks(AT_ONCE) {
            let read: Vec<Result<String, String>> = std::thread::scope(|s| {
                let jobs: Vec<_> = chunk
                    .iter()
                    .map(|d| {
                        let path = if d.is_empty() { "SKILL.md".to_string() } else { format!("{d}/SKILL.md") };
                        s.spawn(move || github::raw(&self.repo, commit, &path, cx))
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(String::new()))).collect()
            });
            for (dir, text) in chunk.iter().zip(read) {
                // One that cannot be read now leaves the rest listed; the index is not kept then.
                let text = match text {
                    Ok(t) => t,
                    Err(err) if !cx.cancel.cancelled() => {
                        tracing::warn!(%err, repo = %self.repo, %dir, "skills: a catalog's SKILL.md not read");
                        whole = false;
                        continue;
                    }
                    Err(err) => return Err(err),
                };
                let f = front(&text);
                let folder = dir.rsplit('/').next().unwrap_or(dir);
                // As it will be installed (`stage::skills`): a valid frontmatter name, else its folder's.
                let name = f.name.filter(|n| valid(n)).unwrap_or_else(|| slug(folder));
                skills.push(Skill { name, about: f.description, dir: dir.clone() });
            }
        }
        Ok((Index { commit: commit.into(), etag, skills }, whole))
    }
}

impl Catalog for Repo {
    fn name(&self) -> &str {
        &self.repo
    }

    fn search(&self, query: &str, cx: &Ctx) -> Result<Vec<Entry>, String> {
        let index = self.index(cx)?;
        Ok(index
            .skills
            .into_iter()
            .filter(|s| matches(query, &s.name, &s.about))
            .map(|s| Entry {
                catalog: self.repo.clone(),
                name: s.name,
                about: s.about,
                from: self.repo.clone(),
                installs: None,
                at: At::Github { repo: self.repo.clone(), dir: s.dir },
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::run::Cancel;
    use super::super::github::tests::net;
    use super::*;

    #[test]
    fn the_index_is_made_once_per_commit_and_asked_once_per_page() {
        let cache = super::super::super::stage::tests::tmp("index");
        let commit = "https://api.github.com/repos/o/r/commits/HEAD";
        let net = net()
            .with(commit, 200, Some("\"e1\""), "c1\n")
            .with("https://raw.githubusercontent.com/o/r/c1/skills/pdf/SKILL.md", 200, None, "---\nname: pdf\ndescription: PDF forms\n---\n")
            .with("https://raw.githubusercontent.com/o/r/c1/skills/doc-kit/SKILL.md", 200, None, "---\ndescription: Docs\n---\n");
        let cancel = Cancel::default();
        let cx = Ctx { net: &net, cancel: &cancel, cache: &cache, token: &|| None };
        let repo = Repo::new("o/r");
        let found = repo.search("forms", &cx).unwrap();
        assert_eq!(found.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["pdf"]);
        assert_eq!(found[0].at, At::Github { repo: "o/r".into(), dir: "skills/pdf".into() });
        assert_eq!(repo.search("", &cx).unwrap().len(), 2, "the folder names one without a name");
        let asked = net.asked.lock().unwrap().len();
        assert_eq!(asked, 4, "the commit, the tree, two SKILL.md — once for both searches");
        // The page opens again: one question, and an unchanged answer.
        let again = Repo::new("o/r");
        assert_eq!(again.search("docs", &cx).unwrap().len(), 1);
        let asked: Vec<_> = net.asked.lock().unwrap()[4..].to_vec();
        assert_eq!(asked, [(commit.to_string(), Some("\"e1\"".to_string()))], "only the commit, by its tag");
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn a_kept_index_serves_when_github_cannot_be_asked() {
        let cache = super::super::super::stage::tests::tmp("index-kept");
        let kept = Index { commit: "c0".into(), etag: None, skills: vec![Skill { name: "pdf".into(), about: "PDF".into(), dir: "skills/pdf".into() }] };
        std::fs::write(cache.join("index-o-gone.json"), serde_json::to_vec(&kept).unwrap()).unwrap();
        let net = super::super::super::net::tests::Canned::default();
        let cancel = Cancel::default();
        let cx = Ctx { net: &net, cancel: &cancel, cache: &cache, token: &|| None };
        assert_eq!(Repo::new("o/gone").search("pdf", &cx).unwrap().len(), 1);
        assert!(Repo::new("o/none").search("pdf", &cx).is_err(), "nothing kept: the error");
        let _ = std::fs::remove_dir_all(&cache);
    }
}
