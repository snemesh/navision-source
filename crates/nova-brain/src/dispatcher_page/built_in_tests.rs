// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Встроенные» in the form: the text comes from the service, an edit is a saved revision with a reason, a reset is
//! one too, and a place a newer build rewrote waits for the person's choice.
use super::*;
use nova_agent::dispatcher_settings::{built_in::{lines, Wording}, BuiltIn, Catalog, Command, Settings, Snapshot};
use nova_agent::wire::{Message, Request};
use nova_settings::dispatcher::{DispatcherAction as A, TAB_BUILT_IN};

const BASE: &str = "You are the voice of NovaOS. When the work will take long, say so once. Say the important thing first. \
    This machine: box. Never invent results.";

/// The page on the system's Dispatcher, its «Встроенные» open, with `saved` edits and the service's text `base`.
fn page(saved: Settings, base: &str) -> Page {
    let mut page = Page::default();
    page.action(A::Scope(1));
    let mut catalog = Catalog::default();
    let mut snapshot = catalog.save(Scope::System, 0, saved, "initial".into(), 1).unwrap_or_else(|_| catalog.snapshot(&Scope::System));
    page.action(A::Tab(TAB_BUILT_IN));
    assert!(page.take_jobs().iter().any(|j| matches!(&j.work, Work::Agent(Request::DispatcherSettings { command })
        if matches!(command.as_ref(), Command::BuiltIn { scope: Scope::System, .. }))), "the tab asks the service for its text");
    snapshot.built_in = Some(BuiltIn { variant: Default::default(), text: base.into() });
    answer(&mut page, Kind::BuiltIn, snapshot);
    page
}

fn answer(page: &mut Page, kind: Kind, snapshot: Snapshot) {
    page.pending += 1;
    page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind,
        result: Ok(Answer::Agent(Box::new(Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
}

fn saved_settings(page: &mut Page) -> Option<Settings> {
    page.take_jobs().into_iter().find_map(|j| match j.work {
        Work::Agent(Request::DispatcherSettings { command }) => match *command { Command::Save { settings, .. } => Some(settings), _ => None },
        _ => None,
    })
}

fn type_over(page: &mut Page, from: &str, to: &str) {
    let text = page.draft().text(Input::BuiltIn).replace(from, to);
    page.action(A::Caret(Input::BuiltIn, 0));
    page.draft_mut().set(Input::BuiltIn, &text);
    page.changed();
}

#[test]
fn the_text_is_shown_a_sentence_a_line_and_an_edit_is_saved_with_its_reason() {
    let mut page = page(Settings::default(), BASE);
    assert_eq!(page.draft().text(Input::BuiltIn), lines(BASE));
    let view = page.model().built_in;
    assert!(view.ready && !view.read_only && view.edits.is_empty() && view.size.ends_with("· 5 предложений"), "{view:?}");
    assert!(page.model().recipe[0].title.contains("Встроенные"), "the recipe starts with the built-in text");
    type_over(&mut page, "say so once.", "say so once and how long.");
    let model = page.model();
    assert_eq!(model.built_in.edits.len(), 1);
    assert!(model.unsaved.contains("встроенные правила"), "{}", model.unsaved);
    page.action(A::Save);
    assert!(page.model().error.contains("почему меняете"));
    page.draft_mut().set(Input::Reason, "Уточнение после ошибки: срок");
    page.action(A::Save);
    let settings = saved_settings(&mut page).expect("a save");
    assert_eq!(settings.built_in.edits[0].now, vec!["When the work will take long, say so once and how long.".to_string()]);
    assert_eq!(settings.built_in.base, BASE, "saved with the text it was made on");
    assert_eq!(settings.built_in.apply(BASE).0, BASE.replace("say so once.", "say so once and how long."));
}

#[test]
fn the_machine_line_is_the_services_and_a_reset_is_a_revision_too() {
    let edited = lines(BASE).replace("say so once.", "say so twice.");
    let saved = Settings { built_in: Box::new(Wording { base: BASE.into(), edits: Wording::between(BASE, &edited, Default::default(), &[]),
        ..Default::default() }), ..Default::default() };
    let mut page = page(saved, BASE);
    assert_eq!(page.draft().text(Input::BuiltIn), edited, "the field shows the saved edit over the base");
    type_over(&mut page, "This machine: box.", "This machine: mine.");
    page.draft_mut().set(Input::Reason, "машина");
    page.action(A::Save);
    assert!(page.model().error.contains("This machine"), "{}", page.model().error);
    page.action(A::Discard);
    assert_eq!(page.draft().text(Input::BuiltIn), edited);
    page.action(A::ResetBuiltIn(false));
    assert!(page.model().built_in.asking_reset);
    page.action(A::ResetBuiltIn(true));
    let settings = saved_settings(&mut page).expect("the reset is saved");
    assert!(settings.built_in.edits.is_empty());
    assert_eq!(page.draft().text(Input::Reason), "Вернул базовые правила сборки");
}

#[test]
fn a_place_a_newer_build_rewrote_waits_for_the_person_and_their_choice_is_saved() {
    let edited = lines(BASE).replace("say so once.", "say so once and how long.").replace("Say the important", "Say the main");
    let saved = Settings { built_in: Box::new(Wording { base: BASE.into(), edits: Wording::between(BASE, &edited, Default::default(), &[]),
        ..Default::default() }), ..Default::default() };
    let newer = BASE.replace("say so once.", "say so once, in a few words.").replace("Never invent results.", "Never invent any results.");
    let mut page = page(saved.clone(), &newer);
    let view = page.model().built_in;
    assert_eq!(view.conflicts.len(), 1, "{view:?}");
    assert!(view.conflicts[0].build.contains("in a few words") && view.conflicts[0].mine.contains("and how long") && view.conflicts[0].placeable);
    assert_eq!(view.elsewhere, 1, "«any results»: changed where nothing was edited");
    assert!(page.draft().text(Input::BuiltIn).contains("Say the main thing first."), "the other edit is laid as before");
    assert!(page.model().unsaved.is_empty(), "nothing changed by itself");
    page.action(A::KeepMine(0));
    assert!(page.model().built_in.conflicts.is_empty());
    assert!(page.draft().text(Input::BuiltIn).contains("say so once and how long."));
    page.draft_mut().set(Input::Reason, "Оставил свою правку");
    page.action(A::Save);
    let kept = saved_settings(&mut page).expect("saved");
    assert_eq!(kept.built_in.apply(&newer), (newer.replace("say so once, in a few words.", "say so once and how long.")
        .replace("Say the important", "Say the main"), vec![]));
    // Or the build's: the edit goes, the other stays.
    let mut page = super::built_in_tests::page(saved, &newer);
    page.action(A::TakeBuild(0));
    page.draft_mut().set(Input::Reason, "Взял текст сборки");
    page.action(A::Save);
    let took = saved_settings(&mut page).expect("saved");
    assert_eq!(took.built_in.edits.len(), 1);
    assert_eq!(took.built_in.apply(&newer).0, newer.replace("Say the important", "Say the main"));
}

#[test]
fn a_projects_text_is_read_here_and_edited_for_all_projects() {
    let mut page = Page::default();
    page.scopes.push((Scope::Project { id: "p".into() }, "Project".into()));
    page.action(A::Scope(2));
    page.action(A::Tab(TAB_BUILT_IN));
    let mut snapshot = Catalog::default().snapshot(&Scope::Project { id: "p".into() });
    snapshot.built_in = Some(BuiltIn { variant: Default::default(), text: BASE.into() });
    answer(&mut page, Kind::BuiltIn, snapshot);
    assert!(page.model().built_in.read_only);
    assert!(!page.writable(Input::BuiltIn), "read here; edited in «Все проекты»");
}
