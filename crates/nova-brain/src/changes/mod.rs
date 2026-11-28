// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a session changed in its files, for the «Изменения» pane: where it
//! works (a git branch over its base, or a plain folder), the files with
//! +N −M, the hunks of the one the user looks at.
//!
//! Where the changes come from is a [`ChangesSource`]: [`git::Git`] reads
//! `git diff` in the session's folder, [`journal::Journal`] sums the
//! session's own edit calls. A [`Chain`] asks them in order and shows the
//! first that answers. Git goes first: it sees every change on disk — the
//! agent's shell commands and subagents too, and an edit taken back shows
//! nothing — where the journal knows only Edit and Write calls. The journal
//! answers where git cannot (no repository, no git on the machine), so the
//! pane is never empty for a session that did edit files.
//!
//! The sources may block (git is a process): they run on a short thread of
//! their own ([`view`]), never the window's.

pub mod files;
pub mod git;
pub mod journal;
pub mod notes;
pub mod review;
mod view;

pub use view::Changes;

use crate::FileDiff;
use std::path::{Path, PathBuf};

/// Where the session works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A git work tree at `root`, on `branch` (a short commit id when
    /// detached), compared with where it left `base` (`main`), if known.
    Git { root: PathBuf, branch: String, base: Option<String> },
    /// A folder that is no repository.
    Folder(PathBuf),
}

impl Place {
    /// What the pane's head says: «main → sn/x», or the folder.
    pub fn label(&self) -> String {
        match self {
            Place::Git { branch, base: Some(base), .. } if base != branch => format!("{base} → {branch}"),
            Place::Git { branch, .. } => branch.clone(),
            // The folder's name, as Claude Code names a project's.
            Place::Folder(dir) => dir.file_name().map_or_else(|| nova_paths::xdg::tilde(dir), |n| n.to_string_lossy().into_owned()),
        }
    }
}

/// Which source answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Git,
    Journal,
}

/// What a session changed.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionChanges {
    pub place: Place,
    /// Per file, by path; paths relative to the place when inside it.
    pub files: Vec<FileDiff>,
    /// Only this file's hunks were read (git reads one file's at a time);
    /// `None`: every file has its hunks.
    pub hunks_of: Option<String>,
    pub from: Origin,
}

impl SessionChanges {
    pub fn file(&self, path: &str) -> Option<&FileDiff> {
        self.files.iter().find(|f| f.path == path)
    }

    /// The hunks of `path` are here (not still to be read).
    pub fn has_hunks(&self, path: &str) -> bool {
        self.hunks_of.as_deref().is_none_or(|p| p == path)
    }
}

/// What a source is asked.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// The session's folder.
    pub cwd: PathBuf,
    /// The file whose hunks are wanted (as [`SessionChanges::files`] names
    /// it); `None`: the first file's.
    pub focus: Option<String>,
    /// The session's edit calls in order, as [`journal::edits`] takes them
    /// from its transcript.
    pub edits: Vec<FileDiff>,
}

/// Why a source has no answer; the next one in the [`Chain`] is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// The folder is not in a repository of this source.
    NotHere,
    /// The tool is not there or failed: what it said.
    Failed(String),
}

/// A source of a session's changes. May block: it is called on a thread
/// of its own.
pub trait ChangesSource: Send + Sync {
    fn read(&self, ask: &Ask) -> Result<SessionChanges, Unavailable>;
}

/// Sources asked in order; the first that answers is shown.
pub struct Chain(pub Vec<Box<dyn ChangesSource>>);

impl Chain {
    /// Git over the journal.
    pub fn standard() -> Chain {
        Chain(vec![Box::new(git::Git::default()), Box::new(journal::Journal)])
    }
}

impl ChangesSource for Chain {
    fn read(&self, ask: &Ask) -> Result<SessionChanges, Unavailable> {
        let mut last = Unavailable::NotHere;
        for source in &self.0 {
            match source.read(ask) {
                Ok(found) => return Ok(found),
                // A host that did not answer: the journal would say «nothing changed».
                Err(why @ Unavailable::Failed(_)) if ask.cwd.to_str().and_then(crate::remote::of).is_some() => return Err(why),
                Err(why) => {
                    tracing::debug!(?why, cwd = %ask.cwd.display(), "a changes source has no answer");
                    last = why;
                }
            }
        }
        Err(last)
    }
}

/// `path` as the pane names it: relative to `root` when inside it.
pub(crate) fn relative(path: &str, root: &Path) -> String {
    let p = Path::new(path);
    if p.is_absolute() {
        if let Ok(rel) = p.strip_prefix(root) {
            return rel.to_string_lossy().into_owned();
        }
        return nova_paths::xdg::tilde(p);
    }
    path.trim_start_matches("./").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Says(Result<SessionChanges, Unavailable>);
    impl ChangesSource for Says {
        fn read(&self, _: &Ask) -> Result<SessionChanges, Unavailable> {
            self.0.clone()
        }
    }

    fn found(from: Origin) -> SessionChanges {
        SessionChanges { place: Place::Folder("/p".into()), files: vec![], hunks_of: None, from }
    }

    #[test]
    fn the_chain_shows_the_first_that_answers() {
        let chain = Chain(vec![Box::new(Says(Err(Unavailable::NotHere))), Box::new(Says(Ok(found(Origin::Journal)))), Box::new(Says(Ok(found(Origin::Git))))]);
        assert_eq!(chain.read(&Ask::default()).unwrap().from, Origin::Journal);
        let none = Chain(vec![Box::new(Says(Err(Unavailable::Failed("no git".into()))))]);
        assert_eq!(none.read(&Ask::default()), Err(Unavailable::Failed("no git".into())));
        let unreached = || Chain(vec![Box::new(Says(Err(Unavailable::Failed("Connection refused".into())))), Box::new(Says(Ok(found(Origin::Journal))))]);
        assert_eq!(unreached().read(&Ask::default()).unwrap().from, Origin::Journal, "here: git failed, the journal tells");
        let host = Ask { cwd: "ssh://bs/~/p".into(), ..Ask::default() };
        assert_eq!(unreached().read(&host), Err(Unavailable::Failed("Connection refused".into())), "a host that did not answer is not «nothing changed»");
    }

    #[test]
    fn heads_and_paths() {
        let git = |base: Option<&str>| Place::Git { root: "/r".into(), branch: "sn/x".into(), base: base.map(Into::into) };
        assert_eq!(git(Some("main")).label(), "main → sn/x");
        assert_eq!(git(None).label(), "sn/x");
        assert_eq!(Place::Folder("/home/u/projects/NovaOS".into()).label(), "NovaOS");
        assert_eq!(Place::Git { root: "/r".into(), branch: "main".into(), base: Some("main".into()) }.label(), "main");
        assert_eq!(relative("/r/src/a.rs", Path::new("/r")), "src/a.rs");
        assert_eq!(relative("./src/a.rs", Path::new("/r")), "src/a.rs");
        assert_eq!(relative("/etc/hosts", Path::new("/r")), "/etc/hosts");
        let mut c = found(Origin::Git);
        c.hunks_of = Some("a".into());
        assert!(c.has_hunks("a") && !c.has_hunks("b"));
    }
}
