// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Установить навык» was given, as a person types or pastes it: a
//! folder (or its `SKILL.md`), an archive (`.zip`, a `.skill` from
//! claude.ai, a tarball), a git address — a GitHub page of a folder in a
//! repository too — or GitHub's `owner/repo` with a path and `@skill`, as
//! `npx skills add` (vercel-labs/skills) takes them.

use std::path::{Path, PathBuf};

/// Where a skill is installed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Folder(PathBuf),
    Archive(PathBuf),
    Git(Git),
}

/// A repository and what in it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Git {
    /// What `git clone` takes.
    pub url: String,
    /// Its branch or tag; its default when none.
    pub branch: Option<String>,
    /// The folder in it the skill (or skills) are in.
    pub sub: Option<String>,
    /// The skill wanted, by name, when it has several.
    pub skill: Option<String>,
}

impl Source {
    /// How the install names its origin (the gate's report).
    pub fn origin(&self) -> String {
        match self {
            Source::Folder(p) | Source::Archive(p) => nova_paths::xdg::tilde(p),
            Source::Git(g) => match &g.sub {
                Some(sub) => format!("{} ({sub})", g.url),
                None => g.url.clone(),
            },
        }
    }
}

/// `name` is an archive a skill comes in.
pub fn is_archive(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".skill") || nova_files::ops::is_archive(name)
}

/// What `text` means; `cwd` is the chat's folder (a relative path is in
/// it), `is_dir` what the disk says of a path (`None`: not there).
/// Blocking only through `is_dir`.
pub fn parse(text: &str, cwd: &Path, is_dir: &dyn Fn(&Path) -> Option<bool>) -> Result<Source, String> {
    let text = text.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if text.is_empty() {
        return Err(super::words::no_source().into());
    }
    if let Some(path) = nova_paths::uri::file_path(text) {
        return local(&path, is_dir);
    }
    if let Some(git) = github_page(text) {
        return Ok(Source::Git(git));
    }
    let remote = ["https://", "http://", "ssh://", "git://", "git@"].iter().any(|p| text.starts_with(p));
    if remote {
        return Ok(Source::Git(Git { url: text.to_string(), ..Git::default() }));
    }
    let path = if text.starts_with('~') { nova_paths::xdg::expand_tilde(text) } else { cwd.join(text) };
    let pathy = text.starts_with(['/', '~', '.']);
    if pathy || is_dir(&path).is_some() {
        return local(&path, is_dir);
    }
    shorthand(text).map(Source::Git).ok_or_else(|| super::words::not_a_source(text))
}

/// A path on this computer.
fn local(path: &Path, is_dir: &dyn Fn(&Path) -> Option<bool>) -> Result<Source, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match is_dir(path) {
        None => Err(super::words::not_there(&nova_paths::xdg::tilde(path))),
        Some(true) => Ok(Source::Folder(path.to_path_buf())),
        Some(false) if name == "SKILL.md" => Ok(Source::Folder(path.parent().unwrap_or(path).to_path_buf())),
        Some(false) if is_archive(&name) => Ok(Source::Archive(path.to_path_buf())),
        Some(false) => Err(super::words::not_an_archive(&name)),
    }
}

/// A GitHub page of a repository, of a folder (`/tree/<ref>/<path>`) or of
/// a file in one (`/blob/<ref>/<path>`, its folder).
fn github_page(text: &str) -> Option<Git> {
    let rest = text.strip_prefix("https://github.com/").or_else(|| text.strip_prefix("http://github.com/"))?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest).trim_end_matches('/');
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?.trim_end_matches(".git"));
    let url = format!("https://github.com/{owner}/{repo}.git");
    let kind = parts.next();
    let (branch, mut path): (Option<String>, Vec<&str>) = match kind {
        Some("tree" | "blob") => (parts.next().map(String::from), parts.collect()),
        _ => (None, Vec::new()),
    };
    if kind == Some("blob") || path.last().is_some_and(|l| *l == "SKILL.md") {
        path.pop();
    }
    let sub = Some(path.join("/")).filter(|s| !s.is_empty());
    Some(Git { url, branch, sub, skill: None })
}

/// `owner/repo`, `owner/repo/path/in/it`, each with `@skill` after.
fn shorthand(text: &str) -> Option<Git> {
    let (path, skill) = match text.rsplit_once('@') {
        Some((p, s)) if !s.is_empty() && !s.contains('/') => (p, Some(s.to_string())),
        _ => (text, None),
    };
    let ok = |s: &str| !s.is_empty() && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 2 || !parts.iter().all(|p| ok(p)) {
        return None;
    }
    let sub = Some(parts[2..].join("/")).filter(|s| !s.is_empty());
    Some(Git { url: format!("https://github.com/{}/{}.git", parts[0], parts[1]), branch: None, sub, skill })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(p: &Path) -> Option<bool> {
        match p.to_str()? {
            "/w/skills/pdf" | "/w/project" | "/home/u/dl" => Some(true),
            "/w/skills/pdf/SKILL.md" | "/w/pdf.zip" | "/w/pdf.skill" | "/w/notes.txt" | "/w/project/kit.tar.gz" => Some(false),
            _ => None,
        }
    }

    fn parsed(text: &str) -> Result<Source, String> {
        parse(text, Path::new("/w/project"), &disk)
    }

    #[test]
    fn paths_folders_and_archives() {
        assert_eq!(parsed("/w/skills/pdf"), Ok(Source::Folder("/w/skills/pdf".into())));
        assert_eq!(parsed("'/w/skills/pdf/SKILL.md'"), Ok(Source::Folder("/w/skills/pdf".into())), "a skill's file: its folder");
        assert_eq!(parsed("file:///w/pdf.zip"), Ok(Source::Archive("/w/pdf.zip".into())));
        assert_eq!(parsed("/w/pdf.skill"), Ok(Source::Archive("/w/pdf.skill".into())));
        assert_eq!(parsed("kit.tar.gz"), Ok(Source::Archive("/w/project/kit.tar.gz".into())), "relative: in the chat's folder");
        assert!(parsed("/w/notes.txt").is_err(), "not an archive");
        assert!(parsed("/w/gone").is_err(), "not there");
        assert!(parsed("  ").is_err());
    }

    #[test]
    fn git_addresses_and_github_pages() {
        let git = |url: &str, branch: Option<&str>, sub: Option<&str>, skill: Option<&str>| {
            Ok(Source::Git(Git { url: url.into(), branch: branch.map(Into::into), sub: sub.map(Into::into), skill: skill.map(Into::into) }))
        };
        assert_eq!(parsed("https://github.com/anthropics/skills"), git("https://github.com/anthropics/skills.git", None, None, None));
        assert_eq!(
            parsed("https://github.com/anthropics/skills/tree/main/skills/pdf"),
            git("https://github.com/anthropics/skills.git", Some("main"), Some("skills/pdf"), None)
        );
        assert_eq!(
            parsed("https://github.com/anthropics/skills/blob/main/skills/pdf/SKILL.md"),
            git("https://github.com/anthropics/skills.git", Some("main"), Some("skills/pdf"), None)
        );
        assert_eq!(parsed("git@gitlab.com:me/kit.git"), git("git@gitlab.com:me/kit.git", None, None, None));
        assert_eq!(parsed("https://gitlab.com/me/kit.git"), git("https://gitlab.com/me/kit.git", None, None, None));
        assert_eq!(parsed("anthropics/skills@pdf"), git("https://github.com/anthropics/skills.git", None, None, Some("pdf")));
        assert_eq!(parsed("vercel-labs/agent-skills/skills"), git("https://github.com/vercel-labs/agent-skills.git", None, Some("skills"), None));
        assert!(parsed("just words here").is_err());
        assert!(parsed("a/../b").is_err(), "no way out of the repository");
    }
}
