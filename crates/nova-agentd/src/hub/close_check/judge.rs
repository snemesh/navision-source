// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a chat may go to the archive by «Проверить и закрыть», from what
//! was found of it ([`Facts`]), with no agent: a pure rule. It may when
//! nothing would be lost (the rule of every way to the archive,
//! [`super::super::at_risk`]) in any folder its tree worked in, every branch
//! of its work is merged — a branch pushed with no pull request is not —,
//! the merged work is installed where the project
//! installs it, its last version was checked live by a test session that
//! noted no bug (started after its last commit), and nothing in its tree
//! waits for the user's answer. A chat that changed no code has nothing to
//! merge, install or check; one that changed code where its commits cannot
//! be told apart is not known to be done.

use super::left::{Part, Report};
use super::live::Run;
use crate::hub::at_risk::{Found, Place, Risk};
use nova_agent::work::PullState;
use crate::words::close as w;

/// A branch with the chat's own work: its last commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::hub) struct Tip {
    pub branch: String,
    pub sha: String,
    /// The commit its merged pull request made: a squash or rebase leaves
    /// `sha` out of main, this one is in it.
    pub merged_as: Option<String>,
    /// The commit's time (Unix ms).
    pub at: i64,
}

/// Whether the merged work is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::hub) enum Install {
    /// The project installs nothing this way, or there is no work to install.
    NotUsed,
    /// Every tip is in installed commit `sha`.
    Has { sha: String },
    /// `branch` is not in installed commit `sha`.
    Lacks { branch: String, sha: String },
    Unknown(String),
}

/// One folder the chat's tree worked in: its work and whether it is installed.
#[derive(Debug, Clone)]
pub(in crate::hub) struct Folder {
    pub cwd: String,
    /// Its work as git and GitHub tell it, or why they could not.
    pub work: Result<Found, String>,
    /// Its branches with work of their own.
    pub tips: Vec<Tip>,
    pub install: Install,
    /// The tree's agents changed files in it by their tools, or committed
    /// there by shell commands.
    pub changed: bool,
    /// All its work is documents (`docs/`, `*.md`, `*.txt`): its tips'
    /// commits and its tools' edits; `false` when unknown.
    pub docs: bool,
}

/// What was found of a chat and its tree.
#[derive(Debug, Clone)]
pub(in crate::hub) struct Facts {
    /// Every folder its sessions worked in, the chat's first.
    pub folders: Vec<Folder>,
    /// The latest finished test session that started after its last
    /// commit (any, when no commit is known).
    pub live: Option<Run>,
    /// The questions its tree's answers left to the user.
    pub asks: Vec<String>,
    /// What the latest answers of its tree (the close subtasks' aside)
    /// leave to a person, quoted ([`super::left::left_open`]).
    pub left: Vec<String>,
    /// The close subtask's report, when its «✅» asked for this look
    /// ([`super::left::report`]).
    pub report: Option<Report>,
}

/// The rule's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::hub) struct Verdict {
    /// What keeps it from the archive that an agent may finish.
    pub missing: Vec<String>,
    /// What keeps it that only a person can take back: a decision, a check
    /// an agent could not make, a question. No subtask is started for it.
    pub person: Vec<String>,
    pub facts: Vec<String>,
}

impl Verdict {
    pub fn ready(&self) -> bool {
        self.missing.is_empty() && self.person.is_empty()
    }
}

/// The rule.
pub(in crate::hub) fn judge(f: &Facts) -> Verdict {
    let mut v = Verdict::default();
    let mut code = false;
    for folder in &f.folders {
        code |= judge_folder(folder, &mut v);
    }
    let docs = f.folders.iter().filter(|d| d.changed || !d.tips.is_empty()).all(|d| d.docs);
    if !code {
        v.facts.push(w::no_code().to_string());
    } else if docs {
        // Opening a document proves nothing (394): its check is the person's reading.
        v.facts.push(w::docs_only().to_string());
    } else {
        match &f.live {
            None => v.missing.push(w::no_live_check().to_string()),
            Some(run) if run.bugs > 0 => v.missing.push(w::live_bugs(run.bugs, headline(&run.verdict))),
            Some(run) => {
                v.facts.push(w::checked_live(headline(&run.verdict)));
                // The test's own words that something was not checked (422's «переподключение … только тестами»).
                v.person.extend(super::left::left_open(&run.verdict).iter().map(|l| w::left_to_person(l)));
            }
        }
    }
    v.person.extend(f.asks.iter().map(|q| w::waits_for_answer(q)));
    v.person.extend(f.left.iter().map(|l| w::left_to_person(l)));
    match &f.report {
        None | Some(Report::Clean) => {}
        Some(Report::Missing(_)) => v.missing.push(w::no_report().to_string()),
        Some(Report::Left(Part::Unchecked, what)) => v.person.push(w::unchecked(what)),
        Some(Report::Left(Part::ForPerson, what)) => v.person.push(w::for_person(what)),
    }
    v
}

/// One folder's part of the rule: whether code work was done there.
fn judge_folder(f: &Folder, v: &mut Verdict) -> bool {
    let found = match &f.work {
        Err(why) => {
            v.missing.push(w::git_unknown(why));
            return f.changed;
        }
        Ok(found) => found,
    };
    let risks = found.risks();
    v.missing.extend(risks.iter().map(said));
    // Each branch on its own: one merged pull request hides no other branch.
    let known = found.pulls_unknown.is_empty();
    for b in found.branches.iter().filter(|b| b.left > 0) {
        match &b.pull {
            Some(p) if p.state == PullState::Merged => v.facts.push(w::pull_merged(p.number)),
            None if b.unpushed == 0 && known => v.missing.push(w::not_merged(&b.name)),
            _ => {}
        }
    }
    for b in found.branches.iter().filter(|b| b.left == 0 && f.tips.iter().any(|t| t.branch == b.name)) {
        v.facts.push(w::merged(&b.name));
    }
    let in_git = !matches!(found.place, Place::OutsideGit | Place::Gone);
    if f.tips.is_empty() {
        // Changed in git, but which commits are its work is not known: a
        // shared checkout on its default branch, a detached HEAD.
        if f.changed && in_git && risks.is_empty() {
            v.missing.push(w::commits_unknown(&f.cwd));
        }
        return f.changed;
    }
    match &f.install {
        Install::NotUsed => {}
        Install::Has { sha } => v.facts.push(w::installed(short(sha))),
        Install::Lacks { branch, sha } => v.missing.push(w::not_installed(branch, short(sha))),
        Install::Unknown(why) => v.missing.push(w::install_unknown(why)),
    }
    true
}

/// A test's verdict, its first line (its summary follows).
fn headline(verdict: &str) -> &str {
    verdict.lines().next().unwrap_or("")
}

/// A risk in the user's words.
fn said(risk: &Risk) -> String {
    match risk {
        Risk::Uncommitted { files } => w::uncommitted(*files),
        Risk::Shared => w::shared().to_string(),
        Risk::Unpushed { branch, commits } => w::unpushed(branch, *commits),
        Risk::PullOpen { number, .. } => w::pull_open(*number),
        Risk::PullClosed { number, .. } => w::pull_closed(*number),
        Risk::PullsUnknown { branch, why, .. } => w::pulls_unknown(branch, why),
    }
}

/// A commit as people name it.
fn short(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::at_risk::Branch;
    use nova_agent::work::Pull;
    use nova_words::lang::{with, Lang};

    fn branch(name: &str, left: usize, unpushed: usize, pull: Option<PullState>) -> Branch {
        let pull = pull.map(|state| Pull { number: 7, title: String::new(), branch: name.into(), state, draft: false, labels: Vec::new(), merged_as: None });
        Branch { name: name.into(), left, made: Some(left.max(1)), unpushed, pull }
    }

    fn found(branches: Vec<Branch>) -> Found {
        Found { place: Place::Own { shared: false }, main: "origin/main".into(), has_remote: true, branches, ..Found::default() }
    }

    fn tip() -> Tip {
        Tip { branch: "nova/s1".into(), sha: "0123456789abcdef".into(), merged_as: None, at: 100 }
    }

    fn folder(b: Branch) -> Folder {
        let install = Install::Has { sha: "fedcba9876543210".into() };
        Folder { cwd: "/p/wt".into(), work: Ok(found(vec![b])), tips: vec![tip()], install, changed: true, docs: false }
    }

    /// Merged, installed and checked live: everything a closing needs.
    fn done() -> Facts {
        Facts { folders: vec![folder(branch("nova/s1", 0, 0, None))], live: Some(Run { started: 150, at: 200, verdict: "Готово".into(), bugs: 0 }), asks: Vec::new(), left: Vec::new(), report: None }
    }

    fn missing(f: &Facts) -> Vec<String> {
        with(Lang::Ru, || {
            let v = judge(f);
            v.missing.into_iter().chain(v.person).collect()
        })
    }

    fn with_folder(f: Folder) -> Facts {
        Facts { folders: vec![f], ..done() }
    }

    #[test]
    fn merged_installed_and_checked_live_may_go() {
        let v = with(Lang::Ru, || judge(&done()));
        assert!(v.ready(), "{v:?}");
        assert_eq!(v.facts, ["Ветка nova/s1 влита", "Установлено: версия fedcba98 содержит работу", "Проверено вживую: Готово"]);
    }

    #[test]
    fn a_merge_is_no_proof_of_a_live_check() {
        let f = Facts { live: None, ..done() };
        assert_eq!(missing(&f).len(), 1);
        assert!(missing(&f)[0].contains("живой проверки"), "{:?}", missing(&f));
        let buggy = Facts { live: Some(Run { started: 150, at: 200, verdict: "Кнопка мёртвая".into(), bugs: 2 }), ..done() };
        assert_eq!(missing(&buggy), ["Живая проверка отметила баги (2): Кнопка мёртвая"]);
    }

    #[test]
    fn merged_but_not_installed_is_not_done() {
        let lacks = Folder { install: Install::Lacks { branch: "nova/s1".into(), sha: "ac8db2e1b0".into() }, ..folder(branch("nova/s1", 0, 0, None)) };
        assert_eq!(missing(&with_folder(lacks)), ["Влитое не установлено: в установленной версии ac8db2e1 нет ветки nova/s1"]);
        let unknown = Folder { install: Install::Unknown("нет RELEASE".into()), ..folder(branch("nova/s1", 0, 0, None)) };
        assert_eq!(missing(&with_folder(unknown)), ["Не понять, что установлено: нет RELEASE"]);
        let none = Folder { install: Install::NotUsed, ..folder(branch("nova/s1", 0, 0, None)) };
        assert!(judge(&with_folder(none)).ready(), "a project that installs nothing ends with its merge");
    }

    #[test]
    fn work_not_merged_or_at_risk_keeps_it() {
        let open = with_folder(folder(branch("nova/s1", 2, 0, Some(PullState::Open))));
        assert_eq!(missing(&open), ["PR #7 открыт: ещё не влит"]);
        let pushed = with_folder(folder(branch("nova/s1", 2, 0, None)));
        assert_eq!(missing(&pushed), ["Ветка nova/s1 отправлена, но не влита, и PR у неё нет"]);
        let local = with_folder(folder(branch("nova/s1", 2, 2, None)));
        assert_eq!(missing(&local), ["Коммиты ветки nova/s1 не отправлены: 2"]);
        let git = with_folder(Folder { work: Err("broken".into()), ..folder(branch("nova/s1", 0, 0, None)) });
        assert_eq!(missing(&git), ["git не сказал, что лежит в папке задачи: broken"]);
    }

    #[test]
    fn one_merged_pull_request_hides_no_other_branch() {
        let both = Folder { work: Ok(found(vec![branch("nova/s1", 3, 0, Some(PullState::Merged)), branch("nova/s1-b", 1, 0, None)])), ..folder(branch("x", 0, 0, None)) };
        assert_eq!(missing(&with_folder(both)), ["Ветка nova/s1-b отправлена, но не влита, и PR у неё нет"]);
    }

    #[test]
    fn every_folder_of_the_tree_counts() {
        let sub = Folder { cwd: "/p/wt-sub".into(), work: Ok(found(vec![branch("nova/s2", 0, 0, None)])), tips: Vec::new(), install: Install::NotUsed, changed: false, docs: false };
        let dirty = Folder { work: Ok(Found { changed: 2, ..found(Vec::new()) }), ..sub.clone() };
        let f = Facts { folders: vec![folder(branch("nova/s1", 0, 0, None)), dirty], ..done() };
        assert_eq!(missing(&f), ["Не закоммичено файлов: 2"], "a subtask's own worktree too");
        assert!(judge(&Facts { folders: vec![folder(branch("nova/s1", 0, 0, None)), sub], ..done() }).ready());
    }

    #[test]
    fn changed_code_whose_commits_cannot_be_told_is_not_known_done() {
        let shared = Folder { cwd: "/p".into(), work: Ok(Found { place: Place::Theirs, ..found(vec![branch("main", 0, 0, None)]) }), tips: Vec::new(), install: Install::NotUsed, changed: true, docs: false };
        assert_eq!(missing(&with_folder(shared)), ["Не понять, какие коммиты в /p — работа задачи: она меняла файлы в общей папке или без своей ветки"]);
    }

    #[test]
    fn a_question_left_to_the_user_keeps_it() {
        let f = Facts { asks: vec!["Какой цвет оставить?".into()], ..done() };
        assert_eq!(missing(&f), ["Ждёт ответа пользователя: Какой цвет оставить?"]);
    }

    #[test]
    fn a_chat_that_changed_no_code_needs_no_merge_install_or_check() {
        let talk = Folder { cwd: "/tmp".into(), work: Ok(Found::default()), tips: Vec::new(), install: Install::NotUsed, changed: false, docs: false };
        let f = Facts { folders: vec![talk.clone()], live: None, asks: Vec::new(), left: Vec::new(), report: None };
        let v = with(Lang::Ru, || judge(&f));
        assert!(v.ready() && v.facts == ["Изменений в коде нет: вливать и проверять нечего"], "{v:?}");
        let edited = Facts { folders: vec![Folder { changed: true, ..talk }], live: None, asks: Vec::new(), left: Vec::new(), report: None };
        assert!(!judge(&edited).ready(), "files changed by its tools need a live check");
    }

    #[test]
    fn what_the_answers_leave_to_a_person_keeps_it_with_no_subtask() {
        let f = Facts { left: vec!["8. Вливать ли PR 1494 в main".into()], ..done() };
        let v = with(Lang::Ru, || judge(&f));
        assert!(!v.ready() && v.missing.is_empty(), "nothing for an agent: {v:?}");
        assert_eq!(v.person, ["Осталось за человеком: 8. Вливать ли PR 1494 в main"]);
    }

    #[test]
    fn the_subtasks_yes_needs_its_report() {
        let no = Facts { report: Some(Report::Missing(Part::Unchecked)), ..done() };
        assert!(!judge(&no).ready() && !judge(&no).missing.is_empty(), "a «✅» without the report is no proof (422, 423)");
        let left = Facts { report: Some(Report::Left(Part::Unchecked, "Bluetooth-гарнитура".into())), ..done() };
        assert_eq!(missing(&left), ["Не проверено вживую: Bluetooth-гарнитура"]);
        assert!(judge(&Facts { report: Some(Report::Clean), ..done() }).ready());
    }

    #[test]
    fn documents_need_no_ritual_live_check() {
        let docs = Folder { docs: true, ..folder(branch("nova/s1", 0, 0, None)) };
        let v = with(Lang::Ru, || judge(&Facts { folders: vec![docs], live: None, ..done() }));
        assert!(v.ready(), "{v:?}");
        assert!(v.facts.iter().any(|f| f.starts_with("Только документы")), "{v:?}");
    }

    #[test]
    fn what_the_test_itself_says_was_not_checked_is_left() {
        let said = "Работает\nРазговор включается; переподключение после обрыва сети вживую не проверено.";
        let f = Facts { live: Some(Run { started: 150, at: 200, verdict: said.into(), bugs: 0 }), ..done() };
        let v = with(Lang::Ru, || judge(&f));
        assert!(!v.ready() && v.facts.contains(&"Проверено вживую: Работает".to_string()), "{v:?}");
        assert!(v.person[0].contains("вживую не проверено"), "{v:?}");
    }
}
