// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab as drawn: its search and forms, the list with what each row
//! lets do, the catalogs' finds, a preview with its scripts marked, the
//! job's line with «Отмена».

use super::super::tests::{found, texts};
use super::*;
use nova_brain::kit::read::{From, Item};
use nova_brain::kit::skills::catalog::{At, Entry, Preview};
use nova_brain::kit::skills::stage::File;

fn page() -> BrainApp {
    let mut a = crate::ui::tests::app();
    a.current = None;
    a.new_chat.cwd = "/srv/none".into();
    a.open_kit();
    let folder = a.kit_folder();
    let mut f = found();
    f.skills.push(Item { name: "synced".into(), about: "from the account".into(), from: From::Account, path: Some("/a/synced/SKILL.md".into()) });
    a.projects.kit.read_in(folder, f);
    a
}

fn has(hits: &[BrainAction], a: SkillAction) -> bool {
    hits.contains(&act(a))
}

#[test]
fn the_forms_open_under_the_search() {
    let mut a = page();
    let (said, hits) = texts(&mut a);
    assert!(said.iter().any(|t| t == w::search_hint()) && said.iter().any(|t| t == w::new_skill()), "{said:?}");
    assert!(has(&hits, SkillAction::Form(Form::New)) && has(&hits, SkillAction::Form(Form::Install)));
    assert!(!has(&hits, SkillAction::New(Place::Project)), "no form yet");
    a.projects.kit.skills.toggle(Form::New);
    let (said, hits) = texts(&mut a);
    assert!(has(&hits, SkillAction::New(Place::Project)) && has(&hits, SkillAction::New(Place::Mine)));
    assert!(said.iter().any(|t| t == w::name_hint()), "{said:?}");
    a.projects.kit.skills.toggle(Form::Install);
    let (_, hits) = texts(&mut a);
    assert!(has(&hits, SkillAction::Install(Place::Mine)) && !has(&hits, SkillAction::New(Place::Mine)));
}

#[test]
fn only_the_project_s_and_the_user_s_skills_may_be_removed_and_it_asks_first() {
    let mut a = page();
    let (_, hits) = texts(&mut a);
    assert!(has(&hits, SkillAction::Remove("/p/release/SKILL.md".into())) && has(&hits, SkillAction::Remove("/p/lint/SKILL.md".into())));
    assert!(!has(&hits, SkillAction::Remove("/a/synced/SKILL.md".into())), "claude.ai's stays");
    assert!(has(&hits, SkillAction::Open("/a/synced/SKILL.md".into())));
    a.ask_remove_skill("/p/release/SKILL.md".into());
    let (said, hits) = texts(&mut a);
    assert!(said.iter().any(|t| *t == w::remove_ask("/release")), "{said:?}");
    assert!(has(&hits, SkillAction::RemoveYes) && has(&hits, SkillAction::RemoveNo));
}

#[test]
fn the_search_filters_the_list_and_shows_what_the_catalogs_found() {
    let mut a = page();
    a.projects.kit.form.draft(Field::Search).paste("pdf");
    let (said, _) = texts(&mut a);
    assert!(!said.iter().any(|t| t == "/release") && said.iter().any(|t| *t == w::no_match("pdf")), "{said:?}");
    assert!(said.iter().any(|t| t == w::press_enter()), "Enter asks the catalogs: {said:?}");
    let s = &mut a.projects.kit.skills;
    s.query = "pdf".into();
    let entry = Entry {
        catalog: "skills.sh".into(),
        name: "pdf-tools".into(),
        about: String::new(),
        from: "o/r".into(),
        installs: Some(1200),
        at: At::Named { repo: "o/r".into(), id: "pdf-tools".into() },
    };
    let key = entry.key();
    s.results = vec![entry];
    let (said, hits) = texts(&mut a);
    assert!(said.iter().any(|t| t == w::in_catalogs()) && said.iter().any(|t| t == "pdf-tools"), "{said:?}");
    assert!(said.iter().any(|t| t.starts_with("o/r · 1200")), "where it is, how many installed: {said:?}");
    assert!(has(&hits, SkillAction::Look(key)));
}

#[test]
fn a_preview_shows_the_package_with_its_scripts_and_installs_either_way() {
    let mut a = page();
    let at = At::Github { repo: "anthropics/skills".into(), dir: "skills/pdf".into() };
    let (catalog, from) = ("anthropics/skills".into(), "anthropics/skills".into());
    let entry = Entry { catalog, name: "pdf".into(), about: "PDF forms".into(), from, installs: None, at };
    let files = vec![File { path: "scripts/fill.py".into(), size: 900, script: true }, File { path: "SKILL.md".into(), size: 300, script: false }];
    let text = "---\nname: pdf\n---\n# Fill PDF forms\n\nRun the script.".into();
    a.projects.kit.skills.preview = Some(Preview { at: entry.at.clone(), entry, text, files });
    let (said, hits) = texts(&mut a);
    assert!(said.iter().any(|t| t == "scripts/fill.py") && said.iter().any(|t| t == w::script()), "{said:?}");
    assert!(said.iter().any(|t| *t == w::scripts_note(1)), "{said:?}");
    assert!(said.iter().any(|t| t.contains("Fill PDF forms")), "its SKILL.md drawn: {said:?}");
    assert!(has(&hits, SkillAction::Get(Place::Project)) && has(&hits, SkillAction::Get(Place::Mine)) && has(&hits, SkillAction::Back));
    assert!(!said.iter().any(|t| t == "/release"), "in place of the list");
}

#[test]
fn a_job_says_what_it_does_and_can_be_cancelled() {
    let mut a = page();
    a.projects.kit.skills.busy = Some(Busy::Fetching("anthropics/skills".into()));
    a.projects.kit.skills.toggle(Form::Install);
    let (said, hits) = texts(&mut a);
    assert!(said.iter().any(|t| *t == w::fetching("anthropics/skills")) && has(&hits, SkillAction::Cancel), "{said:?}");
    assert!(!has(&hits, SkillAction::Install(Place::Project)), "no second job meanwhile");
    a.projects.kit.skills.busy = None;
    a.projects.kit.skills.said = Some(Said::Failed("git: repository not found".into()));
    let (said, _) = texts(&mut a);
    assert!(said.iter().any(|t| t == "git: repository not found"), "{said:?}");
}
