// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab's work as a person goes through it, without a window: a skill
//! made, installed from a folder, an archive and a source with several,
//! removed, and found in catalogs answering from canned data.

use super::catalog::At;
use super::net::tests::Canned;
use super::stage::tests::{skill, tmp};
use super::*;
use crate::kit::form::Field;
use crate::BrainApp;
use std::path::Path;

/// A page open on a chat in `root/project`, the user's `.claude` in `root/home`.
fn page(root: &Path) -> BrainApp {
    let mut a = crate::tests::app();
    a.current = None;
    a.new_chat.cwd = root.join("project").to_string_lossy().into_owned();
    std::fs::create_dir_all(root.join("project")).unwrap();
    a.open_kit();
    let s = &mut a.projects.kit.skills;
    s.wiring.home = Some(root.join("home"));
    s.wiring.cache = root.join("cache");
    s.wiring.stage = root.join("stage");
    s.wiring.token = |_| None;
    s.wiring.trash = |p| {
        let to = p.parent().unwrap().join(format!(".trashed-{}", p.file_name().unwrap().to_string_lossy()));
        std::fs::rename(p, to).map_err(|e| e.to_string())
    };
    a
}

/// Every job of the window answered and taken in: the page's jobs, the
/// gate's check, the folder read again after.
fn idle(a: &mut BrainApp) {
    a.rest();
    assert!(a.projects.kit.skills.busy.is_none(), "a job left busy: {:?}", a.projects.kit.skills.busy);
}

/// Somebody else's skill at the gate: a safe one goes through by itself
/// once checked; one with questions waits for «Установить». Then the
/// install runs to its end.
fn through_gate(a: &mut BrainApp) {
    idle(a);
    if let Some(p) = a.gate() {
        assert!(p.report.is_some() && !p.reading, "checked");
        a.gate_go();
        idle(a);
    }
}

fn typed(a: &mut BrainApp, field: Field, text: &str) {
    let f = &mut a.projects.kit.form;
    f.clear(field);
    f.draft(field).paste(text);
}

#[test]
fn a_new_skill_is_made_and_opened_and_its_name_is_never_taken_twice() {
    let root = tmp("new");
    let mut a = page(&root);
    typed(&mut a, Field::SkillName, "Release Notes");
    a.new_skill(Place::Project);
    idle(&mut a);
    let file = root.join("project/.claude/skills/release-notes/SKILL.md");
    assert_eq!(a.projects.kit.skills.said, Some(Said::Created("release-notes".into())));
    assert_eq!(a.projects.kit.skills.take_open(), Some(file.clone()));
    assert!(file.is_file() && a.projects.kit.form.text(Field::SkillName).is_empty());
    typed(&mut a, Field::SkillName, "release-notes");
    a.new_skill(Place::Project);
    idle(&mut a);
    assert!(matches!(&a.projects.kit.skills.said, Some(Said::Failed(why)) if why.contains("release-notes")), "{:?}", a.projects.kit.skills.said);
    typed(&mut a, Field::SkillName, "Отчёт");
    a.new_skill(Place::Mine);
    assert_eq!(a.projects.kit.skills.said, Some(Said::Failed(words::bad_name().into())), "no job for a name that is none");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn skills_install_from_a_folder_and_from_a_source_with_several() {
    let root = tmp("install");
    let mut a = page(&root);
    skill(&root.join("elsewhere/pdf"), "pdf");
    std::fs::write(root.join("elsewhere/pdf/fill.py"), "print(1)").unwrap();
    typed(&mut a, Field::SkillSource, &root.join("elsewhere/pdf").to_string_lossy());
    a.install_skill(Place::Mine);
    through_gate(&mut a);
    assert_eq!(a.projects.kit.skills.said, Some(Said::Installed("pdf".into(), Place::Mine)));
    assert!(root.join("home/skills/pdf/fill.py").is_file());
    // Again: the name is taken, and the one there stays.
    typed(&mut a, Field::SkillSource, &root.join("elsewhere/pdf").to_string_lossy());
    a.install_skill(Place::Mine);
    through_gate(&mut a);
    assert!(matches!(&a.projects.kit.skills.said, Some(Said::Failed(_))), "{:?}", a.projects.kit.skills.said);
    // A folder of several: a choice, then the one chosen.
    skill(&root.join("kit/skills/alpha"), "alpha");
    skill(&root.join("kit/skills/beta"), "beta");
    typed(&mut a, Field::SkillSource, &root.join("kit").to_string_lossy());
    a.install_skill(Place::Project);
    idle(&mut a);
    let names: Vec<_> = a.projects.kit.skills.choices.iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, ["alpha", "beta"]);
    assert_eq!(a.projects.kit.skills.choice_place(), Some(Place::Project));
    a.install_choice(1);
    through_gate(&mut a);
    assert_eq!(a.projects.kit.skills.said, Some(Said::Installed("beta".into(), Place::Project)));
    assert!(root.join("project/.claude/skills/beta/SKILL.md").is_file() && !root.join("project/.claude/skills/alpha").exists());
    assert!(a.projects.kit.skills.choices.is_empty());
    // Nothing there: said so.
    typed(&mut a, Field::SkillSource, &root.join("nothing").to_string_lossy());
    a.install_skill(Place::Mine);
    idle(&mut a);
    assert!(matches!(&a.projects.kit.skills.said, Some(Said::Failed(_))));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_skill_from_the_chat_s_own_folder_needs_no_gate() {
    let root = tmp("own");
    let mut a = page(&root);
    skill(&root.join("project/drafts/notes"), "notes");
    typed(&mut a, Field::SkillSource, "drafts/notes");
    a.install_skill(Place::Mine);
    idle(&mut a);
    assert!(a.gate().is_none());
    assert_eq!(a.projects.kit.skills.said, Some(Said::Installed("notes".into(), Place::Mine)));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_skill_of_the_project_goes_to_the_trash_once_confirmed() {
    let root = tmp("remove");
    let mut a = page(&root);
    // The page's first reading may have begun before the skill was written:
    // once it is in, the tab reads the folder again.
    a.rest();
    skill(&root.join("project/.claude/skills/old"), "old");
    a.kit_tab(crate::kit::Tab::Skills);
    a.rest();
    assert!(a.kit().is_some_and(|f| f.skills.iter().any(|s| s.name == "old")), "read");
    let file = root.join("project/.claude/skills/old/SKILL.md");
    a.ask_remove_skill(file.clone());
    assert_eq!(a.projects.kit.skills.removing, Some(file.clone()));
    a.remove_skill();
    idle(&mut a);
    assert_eq!(a.projects.kit.skills.said, Some(Said::Removed("old".into())));
    assert!(!file.exists() && root.join("project/.claude/skills/.trashed-old/SKILL.md").is_file(), "moved, not deleted");
    // What is not the project's or the user's is not removed from here.
    a.ask_remove_skill("/etc/passwd".into());
    a.remove_skill();
    assert_eq!(a.projects.kit.skills.said, Some(Said::Failed(words::not_removable().into())));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_catalogs_are_searched_at_once_and_a_skill_is_looked_at_then_installed() {
    let root = tmp("search");
    let mut a = page(&root);
    skill(&root.join("home/plugins/marketplaces/official/plugins/docs/skills/pdf-tools"), "pdf-tools");
    let net = Canned::default()
        .with("https://api.github.com/repos/anthropics/skills/commits/HEAD", 200, Some("\"e\""), "c1")
        .with(
            "https://api.github.com/repos/anthropics/skills/git/trees/HEAD?recursive=1",
            200,
            None,
            r#"{"sha":"t","tree":[{"path":"skills/pdf/SKILL.md","type":"blob","mode":"100644","size":9}]}"#,
        )
        .with("https://raw.githubusercontent.com/anthropics/skills/c1/skills/pdf/SKILL.md", 200, None, "---\nname: pdf\ndescription: PDF forms\n---\n")
        .with(
            "https://skills.sh/api/search?q=pdf",
            200,
            None,
            r#"{"skills":[{"source":"anthropics/skills","skillId":"pdf","name":"pdf","installs":9},
                {"source":"o/r","skillId":"pdf-x","name":"pdf-x","installs":3}]}"#,
        );
    a.projects.kit.skills.wiring.net = std::sync::Arc::new(net);
    typed(&mut a, Field::Search, "pdf");
    a.search_skills();
    assert!(a.projects.kit.skills.searching());
    a.rest();
    assert!(!a.projects.kit.skills.searching(), "every catalog answered");
    let found: Vec<_> = a.projects.kit.skills.results.iter().map(|e| (e.catalog.as_str(), e.name.as_str())).collect();
    assert_eq!(found, [("anthropics/skills", "pdf"), ("official", "pdf-tools"), ("skills.sh", "pdf-x")], "{:?}", a.projects.kit.skills.failed);
    // The marketplace's: looked at, then installed through the gate.
    let key = a.projects.kit.skills.results[1].key();
    a.preview_skill(&key);
    idle(&mut a);
    let p = a.projects.kit.skills.preview.clone().expect("previewed");
    assert!(p.text.contains("name: pdf-tools") && matches!(p.at, At::Disk(_)));
    a.install_preview(Place::Mine);
    through_gate(&mut a);
    assert_eq!(a.projects.kit.skills.said, Some(Said::Installed("pdf-tools".into(), Place::Mine)));
    assert!(root.join("home/skills/pdf-tools/SKILL.md").is_file() && a.projects.kit.skills.preview.is_none());
    // A query emptied: no results, no catalog asked.
    typed(&mut a, Field::Search, " ");
    a.search_skills();
    assert!(a.projects.kit.skills.results.is_empty() && !a.projects.kit.skills.searching());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_cancelled_job_s_outcome_is_not_taken() {
    let root = tmp("cancel");
    let mut a = page(&root);
    skill(&root.join("elsewhere/pdf"), "pdf");
    typed(&mut a, Field::SkillSource, &root.join("elsewhere/pdf").to_string_lossy());
    a.install_skill(Place::Mine);
    a.cancel_skill_job();
    assert!(a.projects.kit.skills.busy.is_none());
    // Its thread still answers: the answer is dropped.
    a.rest();
    assert_eq!(a.projects.kit.skills.said, None, "dropped");
    let _ = std::fs::remove_dir_all(&root);
}

/// The real catalogs over the network (run by hand: `cargo test -p nova-brain live_catalogs -- --ignored`).
#[test]
#[ignore]
fn live_catalogs() {
    let root = tmp("live");
    let mut a = page(&root);
    // The real net and token; the home and the cache stay the test's own.
    let w = &mut a.projects.kit.skills.wiring;
    (w.net, w.token) = (std::sync::Arc::new(net::Curl), wire::Wiring::default().token);
    typed(&mut a, Field::Search, "pdf");
    a.search_skills();
    a.rest();
    let s = &a.projects.kit.skills;
    eprintln!("failed: {:?}", s.failed);
    for e in s.results.iter().take(12) {
        eprintln!("{:20} {:30} {:?} {}", e.catalog, e.name, e.installs, e.about.chars().take(60).collect::<String>());
    }
    assert!(s.failed.is_empty() && s.results.iter().any(|e| e.catalog == "anthropics/skills"));
    let i = s.results.iter().position(|e| e.catalog == "skills.sh").expect("skills.sh answered");
    let key = a.projects.kit.skills.results[i].key();
    a.preview_skill(&key);
    idle(&mut a);
    let p = a.projects.kit.skills.preview.clone().unwrap_or_else(|| panic!("{:?}", a.projects.kit.skills.said));
    eprintln!("{:?} {} files, scripts: {:?}", p.at, p.files.len(), p.files.iter().filter(|f| f.script).map(|f| &f.path).collect::<Vec<_>>());
    a.install_preview(Place::Mine);
    through_gate(&mut a);
    eprintln!("{:?}", a.projects.kit.skills.said);
    assert!(matches!(a.projects.kit.skills.said, Some(Said::Installed(_, Place::Mine))));
    assert!(std::fs::read_dir(root.join("home/skills")).unwrap().count() == 1, "into the test's home");
    let _ = std::fs::remove_dir_all(&root);
}
