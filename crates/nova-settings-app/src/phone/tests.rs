// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_phone_access::access::Settings;
use nova_phone_feed::{Binding, Live};

fn live(device: u8, projects: &[&str]) -> Live {
    Live { binding: Binding { computer: [0; 32], device: [device; 32], epoch: [0; 32] }, request: vec![4; 65], decision: None, grant: 1,
        projects: projects.iter().map(|p| p.to_string()).collect(), say: true, decide: false, awaiting_decision: false, decision_until: 0 }
}

fn snapshot(lives: Vec<Live>) -> Snapshot { Snapshot { generation: 1, declaration: None, registrations: lives, tombstones: Vec::new() } }

fn looked(page: &mut Page) {
    page.receive(Answer::Looked {
        access: Settings { listen: vec!["192.0.2.36:47811".parse().unwrap()], ..Settings::default() },
        registry: Ok(snapshot(vec![live(0xab, &["p1"])])),
        projects: Ok(vec![("p1".into(), "NovaOS".into()), ("p2".into(), "Пульт".into())]),
    });
}

#[test]
fn shown_it_reads_everything_and_names_the_phones_projects() {
    let mut page = Page::default();
    page.shown();
    assert_eq!(page.take_jobs(), [Job::Look]);
    looked(&mut page);
    let m = page.model(0);
    assert_eq!((m.access, m.service), (Access::On(vec!["192.0.2.36:47811".into()]), Service::Ready));
    assert_eq!(m.phones[0].projects, ["NovaOS"], "names, not ids");
    assert_eq!(m.phones[0].short(), "abab abab");
}

#[test]
fn a_code_is_asked_for_the_chosen_projects_and_runs_out() {
    let mut page = Page::default();
    looked(&mut page);
    page.action(PhoneAction::Connect);
    assert!(page.take_jobs().is_empty(), "nothing chosen: no code");
    page.action(PhoneAction::Project(1));
    page.action(PhoneAction::Say);
    page.action(PhoneAction::Connect);
    assert_eq!(page.take_jobs(), [Job::Offer { projects: vec!["p2".into()], say: true, decide: false }]);
    assert_eq!(page.model(0).code, Code::Asking);
    page.receive(Answer::Offered(Ok((Qr { size: 1, modules: vec![true] }, 1_000_300))));
    assert!(matches!(page.model(1_000_001).code, Code::Shown { left: 299, of: 300, .. }));
    assert!(page.wake_at(UNIX_EPOCH + Duration::from_millis(1_000_001_250)).is_some(), "the next second while it runs");
    assert!(matches!(page.model(1_000_300).code, Code::Failed(_)), "run out");
    assert_eq!(page.wake_at(UNIX_EPOCH + Duration::from_secs(1_000_300)), None, "nothing ticks after");
    page.action(PhoneAction::CloseCode);
    assert_eq!((page.model(0).code, page.wake_at(SystemTime::now())), (Code::None, None), "put away: nothing ticks");
}

#[test]
fn without_the_service_nothing_pretends_to_work() {
    let mut page = Page::default();
    let missing = Err(Error::Missing("ServiceUnknown".into()));
    page.receive(Answer::Looked { access: Settings::default(), registry: missing, projects: Err("служба агентов недоступна".into()) });
    let m = page.model(0);
    assert_eq!((&m.service, &m.access), (&Service::Missing, &Access::Off));
    assert_eq!(m.projects_note.as_deref(), Some("Служба агентов недоступна"));
    assert!(!m.can_connect() && m.phones.is_empty());
    page.receive(Answer::Offered(Err(Error::Missing("x".into()).into())));
    assert_eq!(page.model(0).code, Code::None, "no fake code");
}

/// A computer's first pairing (2026-11-23): access switched on listens at once, and a code that could not be made
/// because the agents' service did not bring access up says what to do, not «Служба отказала: typed semantics».
#[test]
fn access_switched_on_listens_at_once_and_a_code_says_why_it_did_not_come() {
    let mut page = Page::default();
    looked(&mut page);
    let on = || Settings { listen: vec!["192.0.2.128:47811".parse().unwrap()], ..Settings::default() };
    page.receive(Answer::Access(Ok((on(), Some(Ok(()))))));
    let note = page.model(0).note.unwrap();
    assert!(note.contains("можно подключать") && !note.contains("ерезапус"), "no restart is asked for: {note}");
    let declined = nova_agent::phone_access::Asked::Said(nova_agent::phone_access::Access::Declined);
    page.receive(Answer::Access(Ok((on(), Some(work::said(declined))))));
    let note = page.model(0).note.unwrap();
    assert_eq!(note, "Доступ включён, но телефон пока не подключится.\nНе подтверждено в защищённом окне: нажмите ещё раз.");
    assert_eq!(page.model(0).access, Access::On(vec!["192.0.2.128:47811".into()]), "the file is written all the same");
    page.action(PhoneAction::Project(0));
    page.action(PhoneAction::Connect);
    page.receive(Answer::Offered(Err(NoCode::Access("не подтверждено в защищённом окне: нажмите ещё раз".into()))));
    assert_eq!(page.model(0).code, Code::Failed("Не подтверждено в защищённом окне: нажмите ещё раз".into()));
    assert!(page.model(0).can_connect(), "the button is there to press again");
    // The authority's typed answers have the person's words too, never its own.
    page.receive(Answer::Offered(Err(Error::NoDeclaration("typed semantics".into()).into())));
    let Code::Failed(why) = page.model(0).code else { panic!("no code") };
    assert!(why.contains("ещё раз") && !why.contains("typed semantics"), "{why}");
}

/// Found with #1887 (2026-11-26): once a code had come, «Подключить телефон» did nothing — while the QR showed and
/// after «Срок кода истёк: нажмите «Подключить телефон» ещё раз» too — until the code was put away by its cross. The
/// button makes a new code, and the new QR takes the place of the one on the page.
#[test]
fn the_button_makes_a_new_code_while_one_shows_and_after_it_ran_out() {
    let mut page = Page::default();
    looked(&mut page);
    page.action(PhoneAction::Project(0));
    let offer = || [Job::Offer { projects: vec!["p1".into()], say: false, decide: false }];
    page.action(PhoneAction::Connect);
    assert_eq!(page.take_jobs(), offer());
    page.action(PhoneAction::Connect);
    assert!(page.take_jobs().is_empty(), "one code is asked for at a time");
    page.receive(Answer::Offered(Ok((Qr { size: 1, modules: vec![true] }, 1_000_300))));
    assert!(matches!(page.model(1_000_001).code, Code::Shown { .. }) && page.model(1_000_001).can_connect());
    page.action(PhoneAction::Connect);
    assert_eq!(page.take_jobs(), offer(), "pressed while the QR shows: a new one is asked for");
    assert_eq!(page.model(1_000_002).code, Code::Asking, "and the old one is off the page");
    page.receive(Answer::Offered(Ok((Qr { size: 1, modules: vec![false] }, 1_000_302))));
    assert!(matches!(page.model(1_000_302).code, Code::Failed(_)), "run out");
    page.action(PhoneAction::Connect);
    assert_eq!(page.take_jobs(), offer(), "pressed again, as the page says to");
}

/// #1887: «Код не получен / Служба отказала: too many offers» — English and with no word on when to try again.
#[test]
fn too_many_pairings_under_way_say_in_russian_when_to_press_again() {
    let mut page = Page::default();
    looked(&mut page);
    page.action(PhoneAction::Project(0));
    let mut failed = |reason: &str| {
        page.action(PhoneAction::Connect);
        // As `Authority::offer` tells the authority's refusal apart.
        let e = Error::TooManyOffers(reason.into());
        page.receive(Answer::Offered(Err(e.into())));
        assert!(page.model(0).can_connect(), "the button is there to press again");
        let Code::Failed(why) = page.model(0).code else { panic!("no words") };
        assert!(!why.contains("too many") && !why.contains("лужба отказала"), "the authority's own words: {why}");
        // One line under «Код не получен», cut where the page ends: what to do must fit (as `work::LINE`).
        assert!(why.chars().count() <= 60, "{} characters: {why}", why.chars().count());
        why
    };
    assert_eq!(failed("too many offers: free in 137 s"), "Идёт слишком много привязок: новый код — через 3 мин");
    assert_eq!(failed("too many offers: free in 60 s"), "Идёт слишком много привязок: новый код — через минуту");
    assert_eq!(failed("too many offers: free in 0 s"), "Идёт слишком много привязок: новый код — через минуту");
    assert_eq!(failed("too many offers: free in 300 s"), "Идёт слишком много привязок: новый код — через 5 мин");
    // An authority installed before it said when: a code lives five minutes, so no longer than that.
    assert_eq!(failed("too many offers"), "Слишком много кодов подряд: подождите до 5 минут");
}

#[test]
fn revoking_asks_then_revokes_that_device() {
    let mut page = Page::default();
    looked(&mut page);
    page.action(PhoneAction::Revoke(0));
    assert_eq!(page.model(0).confirm, Some(0));
    assert!(page.take_jobs().is_empty(), "asked first");
    page.action(PhoneAction::RevokeNo);
    assert_eq!(page.model(0).confirm, None);
    page.action(PhoneAction::Revoke(0));
    page.action(PhoneAction::RevokeYes);
    assert_eq!(page.take_jobs(), [Job::Revoke(vec![0xab; 32])]);
    page.receive(Answer::Revoked(Ok(snapshot(Vec::new()))));
    let m = page.model(0);
    assert!(m.phones.is_empty() && m.note.is_some());
}

#[test]
fn access_switched_says_what_comes_next_and_off_drops_the_code() {
    let mut page = Page::default();
    looked(&mut page);
    page.action(PhoneAction::Access(false));
    assert_eq!((page.take_jobs(), page.model(0).access), (vec![Job::Access(false)], Access::Checking));
    page.receive(Answer::Access(Ok((Settings::default(), None))));
    let m = page.model(0);
    assert_eq!(m.access, Access::Off);
    assert!(m.note.unwrap().contains("после перезапуска"));
    page.receive(Answer::Access(Err("у компьютера нет адреса".into())));
    assert_eq!(page.take_jobs(), [Job::Look], "a failure reads the file again");
    assert_eq!(page.model(0).note.as_deref(), Some("У компьютера нет адреса"));
}

#[test]
fn decisions_are_off_until_chosen_and_go_with_the_code() {
    let mut page = Page::default();
    looked(&mut page);
    assert!(!page.model(0).decide, "off by default");
    page.action(PhoneAction::Project(0));
    page.action(PhoneAction::Connect);
    assert!(matches!(page.take_jobs().as_slice(), [Job::Offer { decide: false, .. }]), "not chosen: not asked");
    page.action(PhoneAction::CloseCode);
    page.action(PhoneAction::Decide);
    page.action(PhoneAction::Connect);
    assert!(matches!(page.take_jobs().as_slice(), [Job::Offer { decide: true, .. }]));
    page.action(PhoneAction::CloseCode);
    page.action(PhoneAction::Decide);
    assert!(!page.model(0).decide, "and off again");
}

/// The page without the service, as `looked` would leave it: access `on` or off.
fn missing(page: &mut Page, on: bool) {
    let access = if on { Settings { listen: vec!["192.0.2.36:47811".parse().unwrap()], ..Settings::default() } } else { Settings::default() };
    page.receive(Answer::Looked { access, registry: Err(Error::Missing("ServiceUnknown".into())), projects: Ok(vec![("p1".into(), "NovaOS".into())]) });
}

/// The switch was on and the service missing (2026-11-24, «Служба телефона не установлена», the button dead): the
/// switch alone installed nothing. Now switching on installs the service first, and access is written only once it is.
#[test]
fn access_switched_on_without_the_service_installs_it_first() {
    let mut page = Page::default();
    missing(&mut page, false);
    page.action(PhoneAction::Access(true));
    assert_eq!(page.take_jobs(), [Job::Install { access: true }], "no access file before the service is there");
    assert_eq!((page.model(0).service, page.model(0).access), (Service::Installing, Access::Off));
    page.action(PhoneAction::Access(true));
    page.action(PhoneAction::Install);
    assert!(page.take_jobs().is_empty(), "one install at a time");
    missing(&mut page, false);
    assert_eq!(page.model(0).service, Service::Installing, "a read asked before the install does not take its row away");
    let on = Settings { listen: vec!["192.0.2.36:47811".parse().unwrap()], ..Settings::default() };
    page.receive(Answer::Installed(Installed::Done, Some(Ok((on, Some(Ok(())))))));
    let m = page.model(0);
    assert_eq!(m.access, Access::On(vec!["192.0.2.36:47811".into()]));
    assert_eq!(m.note.as_deref(), Some("Служба установлена. Доступ включён: телефон можно подключать."));
    assert_eq!(m.service, Service::Checking, "read again: the service is asked, not assumed");
    assert_eq!(page.take_jobs(), [Job::Look]);
    looked(&mut page);
    assert!(page.model(0).service == Service::Ready);
}

/// The state on the screenshot: access on, no service. «Установить» is right there; closing the password window or a
/// failure changes nothing, says so, and leaves «Установить» to press again.
#[test]
fn with_access_on_the_service_is_installed_from_the_page_and_a_cancel_or_failure_can_be_retried() {
    let mut page = Page::default();
    missing(&mut page, true);
    page.action(PhoneAction::Install);
    assert_eq!(page.take_jobs(), [Job::Install { access: false }]);
    page.receive(Answer::Installed(Installed::Cancelled, None));
    assert_eq!(page.model(0).note.as_deref(), Some("Установка отменена в окне пароля: ничего не изменено."));
    assert_eq!(page.take_jobs(), [Job::Look]);
    missing(&mut page, true);
    let m = page.model(0);
    assert_eq!((m.service, m.access), (Service::Missing, Access::On(vec!["192.0.2.36:47811".into()])), "the switch stays on");
    page.action(PhoneAction::Install);
    assert_eq!(page.take_jobs(), [Job::Install { access: false }], "pressed again");
    page.receive(Answer::Installed(Installed::Failed("нужен брокер root: sudo scripts/install-root".into()), None));
    assert_eq!(page.model(0).note.as_deref(), Some("Служба телефона не установлена.\nНужен брокер root: sudo scripts/install-root"));
    let _ = page.take_jobs();
    missing(&mut page, true);
    page.action(PhoneAction::Install);
    let _ = page.take_jobs();
    page.receive(Answer::Installed(Installed::Done, None));
    assert_eq!(page.model(0).note.as_deref(), Some("Служба телефона установлена."));
}

/// Cancelled from the switch: access stays off, nothing was written.
#[test]
fn a_cancelled_install_from_the_switch_leaves_access_off() {
    let mut page = Page::default();
    missing(&mut page, false);
    page.action(PhoneAction::Access(true));
    let _ = page.take_jobs();
    page.receive(Answer::Installed(Installed::Cancelled, None));
    assert_eq!(page.model(0).access, Access::Off);
}

/// A computer where the service runs never sees an install: the switch only writes the file, «Установить» does nothing.
#[test]
fn an_installed_service_is_never_installed_again() {
    let mut page = Page::default();
    looked(&mut page);
    page.action(PhoneAction::Install);
    assert!(page.take_jobs().is_empty());
    page.action(PhoneAction::Access(false));
    page.action(PhoneAction::Access(true));
    assert_eq!(page.take_jobs(), [Job::Access(false), Job::Access(true)]);
}
