// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What `project_status` is told of a session's folder in the world
//! (`nova_agent::work`, as `nova-agentd`'s `hub/work` reads it in git and on
//! GitHub): made from the case's verdict for the session, so that it tells
//! the same facts `tidy_project` and `close_chat` tell of it. A stand-in
//! that said «not in git» of a task with unpushed commits led the model
//! past them (the first run with `project_status` answered, 2026-11-19).

use nova_agent::{
    finished::Verdict,
    work::{Git, Pull, PullState, Work},
};

/// The main branch the world's repositories compare with.
const MAIN: &str = "origin/main";

/// Session `id`'s work by `verdict`; `finished`: its turn is over and nothing waits.
pub(super) fn of(id: u64, verdict: &Verdict, finished: bool) -> Work {
    let own = |branch: &str, ahead: usize| {
        let made = Some(ahead.max(1));
        Git { branch: branch.into(), own_tree: true, main: MAIN.into(), made, ahead, ..Git::default() }
    };
    let pull = |branch: &str, number: u32, state| {
        Some(Pull { number, title: String::new(), branch: branch.into(), state, draft: false, labels: vec![], merged_as: None })
    };
    let git = match verdict {
        Verdict::NoWork => Some(Git { branch: "main".into(), main: MAIN.into(), ..Git::default() }),
        Verdict::Merged { branch, into } => Some(Git { main: into.clone(), ..own(branch, 0) }),
        Verdict::PullMerged { branch, number } => Some(Git { pull: pull(branch, *number, PullState::Merged), ..own(branch, 1) }),
        Verdict::Pushed { branch } => Some(own(branch, 1)),
        Verdict::Uncommitted { files } => Some(Git { branch: "main".into(), main: MAIN.into(), changed: *files, ..Git::default() }),
        Verdict::Unpushed { branch, commits } => Some(Git { unpushed: *commits, ..own(branch, *commits) }),
        Verdict::Unmerged { branch, into } => Some(Git { main: into.clone(), ..own(branch, 1) }),
        Verdict::PullOpen { branch, number } => Some(Git { pull: pull(branch, *number, PullState::Open), ..own(branch, 1) }),
        Verdict::PullClosed { branch, number } => Some(Git { pull: pull(branch, *number, PullState::Closed), ..own(branch, 1) }),
        _ => None,
    };
    let why = match (&git, verdict) {
        (Some(_), _) => "",
        (None, Verdict::NoGit) => "not in git",
        (None, _) => "git could not tell of its folder",
    };
    Work { id, git, why: why.into(), finished: finished && verdict.safe() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sessions_work_tells_what_its_verdict_tells() {
        let unpushed = of(6, &Verdict::Unpushed { branch: "nova/s6".into(), commits: 2 }, true);
        let git = unpushed.git.unwrap();
        assert_eq!((git.branch.as_str(), git.ahead, git.unpushed, unpushed.finished), ("nova/s6", 2, 2, false), "held: its commits could be lost");
        let merged = of(5, &Verdict::Merged { branch: "nova/s5".into(), into: "origin/main".into() }, true);
        assert_eq!((merged.git.as_ref().map(|g| g.ahead), merged.finished), (Some(0), true));
        assert!(!of(5, &Verdict::Merged { branch: "nova/s5".into(), into: "origin/main".into() }, false).finished, "still at work");
        let open = of(7, &Verdict::PullOpen { branch: "nova/s7".into(), number: 41 }, true);
        assert_eq!(open.git.and_then(|g| g.pull).map(|p| (p.number, p.state)), Some((41, PullState::Open)));
        assert_eq!(of(8, &Verdict::Uncommitted { files: 3 }, true).git.map(|g| g.changed), Some(3));
        let none = of(9, &Verdict::NoGit, true);
        assert_eq!((none.git, none.why.as_str(), none.finished), (None, "not in git", true));
        assert!(of(4, &Verdict::NoWork, true).git.is_some_and(|g| g.ahead == 0 && g.changed == 0));
    }
}
