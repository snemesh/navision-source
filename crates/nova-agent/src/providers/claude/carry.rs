// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Claude Code session moved with its chat to another folder: Claude Code
//! keeps a session as `<projects>/<folder, dashed>/<id>.jsonl` and
//! `--resume <id>` looks for it only under the folder it runs in. The file
//! (and the session's folder of subagents and tool results beside it, if
//! any) is copied under the new folder's name; the old copy stays, as the
//! folder it ran in may come back.

use std::path::{Path, PathBuf};

/// Claude Code's own limit on a dashed folder name: longer ones get a hash
/// of its own making that NovaOS does not reproduce.
const MOST: usize = 200;

/// Copy session `id` from wherever it lies under `projects` to the folder
/// of `to`: whether `--resume` will find it there.
pub(super) fn carry(projects: &Path, id: &str, to: &Path) -> bool {
    let Some(dir) = dashed(to).map(|d| projects.join(d)) else { return false };
    let file = format!("{id}.jsonl");
    if dir.join(&file).is_file() {
        return true;
    }
    let Some(from) = find(projects, &file) else {
        tracing::info!(id, "claude: no session file to carry");
        return false;
    };
    let copied = std::fs::create_dir_all(&dir).and_then(|()| std::fs::copy(&from, dir.join(&file)).map(drop));
    if let Err(err) = copied {
        tracing::warn!(id, %err, to = %dir.display(), "claude: session not carried");
        return false;
    }
    // Its subagents' and tool results' folder: the conversation reads without it.
    let side = from.with_extension("");
    if side.is_dir() {
        if let Err(err) = copy_tree(&side, &dir.join(id)) {
            tracing::warn!(id, %err, "claude: the session's folder not carried");
        }
    }
    true
}

/// The folder name Claude Code keeps a folder's sessions under: every
/// character but an ASCII letter or digit is `-`, a UTF-16 unit each (its
/// `replace(/[^a-zA-Z0-9]/g, '-')`). `None`: too long to name.
fn dashed(folder: &Path) -> Option<String> {
    let mut out = String::new();
    for c in folder.to_str()?.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else {
            out.extend(std::iter::repeat_n('-', c.len_utf16()));
        }
    }
    (out.len() <= MOST).then_some(out)
}

/// The session's file in one of the folders of `projects`.
fn find(projects: &Path, file: &str) -> Option<PathBuf> {
    let dirs = std::fs::read_dir(projects).ok()?;
    dirs.flatten().map(|d| d.path().join(file)).find(|p| p.is_file())
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_tree(&path, &target)?;
        } else if !target.exists() {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_named_as_claude_code_names_it() {
        assert_eq!(dashed(Path::new("/home/u/projects/NovaOS/.nova/worktrees/s12")).as_deref(), Some("-home-u-projects-NovaOS--nova-worktrees-s12"));
        assert_eq!(dashed(Path::new("/home/u/Проект_1")).as_deref(), Some("-home-u--------1"), "a letter of another alphabet is a dash");
        assert_eq!(dashed(Path::new("/x/🙂")).as_deref(), Some("-x---"), "two UTF-16 units, two dashes");
        assert_eq!(dashed(&Path::new("/").join("a".repeat(MOST))), None);
    }

    #[test]
    fn the_session_goes_where_resume_looks_for_it() {
        let projects = std::env::temp_dir().join(format!("nova-claude-carry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&projects);
        let old = projects.join("-home-u-trees-gone");
        std::fs::create_dir_all(old.join("s1/subagents")).unwrap();
        std::fs::write(old.join("s1.jsonl"), "{\"type\":\"user\"}\n").unwrap();
        std::fs::write(old.join("s1/subagents/a.jsonl"), "{}\n").unwrap();
        let to = Path::new("/home/u/projects/web");
        assert!(carry(&projects, "s1", to));
        let new = projects.join("-home-u-projects-web");
        assert_eq!(std::fs::read_to_string(new.join("s1.jsonl")).unwrap(), "{\"type\":\"user\"}\n");
        assert!(new.join("s1/subagents/a.jsonl").is_file(), "its subagents too");
        assert!(old.join("s1.jsonl").is_file(), "the old copy stays");
        assert!(carry(&projects, "s1", to), "there already");
        assert!(!carry(&projects, "nope", to), "no such session: a new one");
        let _ = std::fs::remove_dir_all(&projects);
    }
}
