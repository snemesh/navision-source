// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rule alone, on work as a test sets it; on real repositories it is
//! tried through `tidy_project` (`hub/finished_tasks`) and `close_chat`
//! (`hub/close_done/tests.rs`).

use super::*;

fn branch(name: &str, left: usize, unpushed: usize, pull: Option<(u32, PullState)>) -> Branch {
    let pull = pull.map(|(number, state)| Pull { number, title: String::new(), branch: name.into(), state, draft: false, labels: vec![], merged_as: None });
    Branch { name: name.into(), left, made: None, unpushed, pull }
}

fn found(place: Place, branches: Vec<Branch>) -> Found {
    Found { place, main: "origin/main".into(), has_remote: true, branches, ..Found::default() }
}

#[test]
fn where_the_folder_is_is_no_risk_in_itself() {
    let merged = || vec![branch("nova/s130", 0, 0, None)];
    for place in [Place::Gone, Place::Theirs, Place::Own { shared: false }] {
        let f = found(place, merged());
        assert!(f.risks().is_empty(), "{place:?}");
        assert_eq!(f.safe(), Safe::Merged { branch: "nova/s130".into(), into: "origin/main".into() }, "{place:?}");
    }
    assert_eq!(found(Place::Gone, vec![]).safe(), Safe::Gone);
    assert_eq!(Found::default().safe(), Safe::NoGit);
    let fresh = Branch { made: Some(0), ..branch("nova/s1", 0, 0, None) };
    assert_eq!(found(Place::Own { shared: false }, vec![fresh]).safe(), Safe::NoWork);
}

#[test]
fn every_branch_counts_and_only_real_risks_hold() {
    let f = found(
        Place::Own { shared: false },
        vec![
            branch("nova/s230", 0, 0, None),
            branch("nova/s230-live3", 2, 0, Some((1200, PullState::Merged))),
            branch("nova/s230-plan", 1, 1, None),
            branch("nova/s230-talk", 3, 0, Some((1015, PullState::Open))),
            branch("nova/s230-old", 1, 0, Some((9, PullState::Closed))),
            branch("nova/s230-pushed", 4, 0, None),
        ],
    );
    assert_eq!(
        f.risks(),
        [
            Risk::Unpushed { branch: "nova/s230-plan".into(), commits: 1 },
            Risk::PullOpen { branch: "nova/s230-talk".into(), number: 1015 },
            Risk::PullClosed { branch: "nova/s230-old".into(), number: 9 },
        ]
    );
    let dirty = Found { changed: 2, ..found(Place::Theirs, vec![branch("main", 0, 0, None)]) };
    assert_eq!(dirty.risks(), [Risk::Uncommitted { files: 2 }]);
    assert_eq!(found(Place::Own { shared: true }, vec![]).risks(), [Risk::Shared]);
}

#[test]
fn pushed_work_with_no_pull_request_is_on_the_remote_unless_github_could_not_be_asked() {
    let pushed = found(Place::Own { shared: false }, vec![branch("nova/s5", 3, 0, None)]);
    assert!(pushed.risks().is_empty());
    assert_eq!(pushed.safe(), Safe::Pushed { branch: "nova/s5".into() });
    let unknown = Found { pulls_unknown: "GitHub for agents is off".into(), ..pushed };
    assert_eq!(unknown.risks(), [Risk::PullsUnknown { branch: "nova/s5".into(), commits: 3, why: "GitHub for agents is off".into() }]);
    let squashed = found(Place::Gone, vec![branch("nova/s197-latency", 1, 0, Some((1095, PullState::Merged)))]);
    assert_eq!((squashed.risks(), squashed.safe()), (vec![], Safe::PullMerged { branch: "nova/s197-latency".into(), number: 1095 }));
}
