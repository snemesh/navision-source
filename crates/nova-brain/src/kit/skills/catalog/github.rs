// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A GitHub repository as the catalogs read it: the tree of its default
//! branch (one request of the REST API, with every file's path, size and
//! mode), a file of it (raw.githubusercontent.com, not counted against
//! the API's limit), and a skill's folder found in the tree by its name,
//! as `npx skills` finds one (vercel-labs/skills `blob.ts`).

use super::super::front::{front, slug};
use super::super::net::Ask;
use super::super::stage::{is_script, sort_files, File};
use super::{At, Ctx, Entry, Preview};
use serde_json::Value;

/// A file of a tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Blob {
    pub path: String,
    pub size: u64,
    /// Its git mode: `100755` may be executed.
    pub mode: String,
}

/// A repository's tree at its default branch: the tree's sha and its files.
pub fn tree(repo: &str, cx: &Ctx) -> Result<(String, Vec<Blob>), String> {
    let url = format!("https://api.github.com/repos/{repo}/git/trees/HEAD?recursive=1");
    let token = (cx.token)();
    let ask = Ask { accept: Some("application/vnd.github+json"), token: token.as_deref(), ..Ask::default() };
    let body = cx.net.get(&url, ask, cx.cancel)?.ok(&url)?;
    let v: Value = serde_json::from_slice(&body).map_err(|e| format!("api.github.com: {e}"))?;
    let blobs = v["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["type"] == "blob")
        .filter_map(|e| {
            let path = e["path"].as_str()?.to_string();
            Some(Blob { path, size: e["size"].as_u64().unwrap_or(0), mode: e["mode"].as_str().unwrap_or("").into() })
        })
        .collect();
    Ok((v["sha"].as_str().unwrap_or("").to_string(), blobs))
}

/// The text of `path` in `repo` at `at` (a commit, a branch, `HEAD`).
pub fn raw(repo: &str, at: &str, path: &str, cx: &Ctx) -> Result<String, String> {
    let url = format!("https://raw.githubusercontent.com/{repo}/{at}/{path}");
    let body = cx.net.get(&url, Ask::default(), cx.cancel)?.ok(&url)?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// The folders of `blobs` with a `SKILL.md` (`""` for the top).
pub fn skill_dirs(blobs: &[Blob]) -> Vec<String> {
    let mut dirs: Vec<String> = blobs
        .iter()
        .filter_map(|b| if b.path == "SKILL.md" { Some(String::new()) } else { b.path.strip_suffix("/SKILL.md").map(String::from) })
        .collect();
    dirs.sort();
    dirs
}

/// The files of `blobs` in `dir`, by their path in it, scripts first.
pub fn files_in(blobs: &[Blob], dir: &str) -> Vec<File> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let mut out: Vec<File> = blobs
        .iter()
        .filter_map(|b| {
            let path = b.path.strip_prefix(&prefix)?;
            let mode = u32::from_str_radix(&b.mode, 8).unwrap_or(0o644);
            Some(File { path: path.to_string(), size: b.size, script: is_script(path, b"", mode) })
        })
        .collect();
    sort_files(&mut out);
    out
}

/// The folder of skill `id` in `repo`'s `blobs`: the one named so, else
/// the one whose frontmatter names it so (read one by one).
pub fn find(repo: &str, blobs: &[Blob], id: &str, cx: &Ctx) -> Result<String, String> {
    let dirs = skill_dirs(blobs);
    let last = |d: &str| d.rsplit('/').next().unwrap_or(d).to_string();
    if let Some(d) = dirs.iter().find(|d| last(d) == id || slug(&last(d)) == slug(id)) {
        return Ok(d.clone());
    }
    for d in &dirs {
        let path = if d.is_empty() { "SKILL.md".to_string() } else { format!("{d}/SKILL.md") };
        let text = raw(repo, "HEAD", &path, cx)?;
        if front(&text).name.is_some_and(|n| n == id || slug(&n) == slug(id)) {
            return Ok(d.clone());
        }
    }
    Err(super::super::words::not_in_repo(&format!("{repo}@{id}")))
}

/// The preview of a skill of `repo`: in `dir`, or found by its `id`.
pub fn preview(entry: &Entry, repo: &str, dir: Option<&str>, id: Option<&str>, cx: &Ctx) -> Result<Preview, String> {
    let (_, blobs) = tree(repo, cx)?;
    let dir = match (dir, id) {
        (Some(d), _) => d.to_string(),
        (None, Some(id)) => find(repo, &blobs, id, cx)?,
        (None, None) => String::new(),
    };
    let path = if dir.is_empty() { "SKILL.md".to_string() } else { format!("{dir}/SKILL.md") };
    let text = raw(repo, "HEAD", &path, cx)?;
    let mut entry = entry.clone();
    if entry.about.is_empty() {
        entry.about = front(&text).description;
    }
    Ok(Preview { entry, at: At::Github { repo: repo.into(), dir: dir.clone() }, text, files: files_in(&blobs, &dir) })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::super::net::tests::Canned;
    use super::super::super::run::Cancel;
    use super::*;

    pub(crate) const TREE: &str = r#"{"sha":"t1","truncated":false,"tree":[
        {"path":"README.md","type":"blob","mode":"100644","size":10},
        {"path":"skills","type":"tree","mode":"040000"},
        {"path":"skills/pdf/SKILL.md","type":"blob","mode":"100644","size":300},
        {"path":"skills/pdf/scripts/fill.py","type":"blob","mode":"100644","size":900},
        {"path":"skills/pdf/bin/run","type":"blob","mode":"100755","size":50},
        {"path":"skills/doc-kit/SKILL.md","type":"blob","mode":"100644","size":200}]}"#;

    pub(crate) fn net() -> Canned {
        Canned::default()
            .with("https://api.github.com/repos/o/r/git/trees/HEAD?recursive=1", 200, None, TREE)
            .with("https://raw.githubusercontent.com/o/r/HEAD/skills/pdf/SKILL.md", 200, None, "---\nname: pdf\ndescription: PDF forms\n---\n# PDF\n")
            .with("https://raw.githubusercontent.com/o/r/HEAD/skills/doc-kit/SKILL.md", 200, None, "---\nname: docs\ndescription: Docs\n---\n")
    }

    #[test]
    fn a_named_skill_is_found_and_previewed_with_its_scripts() {
        let net = net();
        let cancel = Cancel::default();
        let cx = Ctx { net: &net, cancel: &cancel, cache: std::path::Path::new("/nonexistent"), token: &|| None };
        let e = Entry { catalog: "skills.sh".into(), name: "pdf".into(), about: String::new(), from: "o/r".into(), installs: Some(5), at: At::Named { repo: "o/r".into(), id: "pdf".into() } };
        let p = super::super::preview(&e, &cx).unwrap();
        assert_eq!(p.at, At::Github { repo: "o/r".into(), dir: "skills/pdf".into() });
        assert_eq!(p.entry.about, "PDF forms", "said by its frontmatter");
        let files: Vec<_> = p.files.iter().map(|f| (f.path.as_str(), f.script)).collect();
        assert_eq!(files, [("bin/run", true), ("scripts/fill.py", true), ("SKILL.md", false)]);
        // Named otherwise than its folder: its frontmatter says.
        let (_, blobs) = tree("o/r", &cx).unwrap();
        assert_eq!(find("o/r", &blobs, "docs", &cx), Ok("skills/doc-kit".into()));
        assert!(find("o/r", &blobs, "none", &cx).is_err());
    }
}
