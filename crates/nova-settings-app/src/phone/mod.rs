// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Телефон, owned by the window (as Диспетчер's page): what it shows and what its controls do
//! ([`Page`], pure — no bus, no files), and the jobs that do the blocking work on the window's worker ([`work`]). The
//! QR's minutes run out only while it shows: the window wakes once a second for it ([`Page::wake_at`]) and never
//! otherwise.
pub mod install;
pub mod work;

use nova_app::{worker::{Order, Worker}, Waker};
use nova_phone_access::authority::Error;
use nova_phone_feed::Snapshot;
use nova_settings::phone::{Access, Code, Phone, PhoneAction, PhoneModel, Pick, Service};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use install::Installed;
use work::{AccessSet, Answer, Job, NoCode, Qr};

/// The page's state between frames.
#[derive(Default)]
pub struct Page {
    model: PhoneModel,
    /// The QR shown and when its offer expires (Unix seconds).
    code: Option<(Qr, u64)>,
    /// The phones as the registry has them: device, project ids, rights.
    registry: Vec<(Vec<u8>, Vec<String>, bool, bool)>,
    /// What the projects are called, by id.
    names: Vec<(String, String)>,
    jobs: Vec<Job>,
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// The user's words for a failed call.
fn words(e: &Error) -> String {
    match e {
        Error::Missing(_) => "служба телефона не установлена".into(),
        Error::NotAllowed(_) => "служба отказала: звать её может только владелец этого компьютера".into(),
        Error::Busy(_) => "служба занята — попробуйте через минуту".into(),
        Error::Refused(why) => format!("служба отказала: {why}"),
        Error::NoDeclaration(_) => "ключи компьютера ещё не объявлены: нажмите ещё раз".into(),
        Error::Declined(_) => "не подтверждено в защищённом окне".into(),
        Error::TooManyOffers(_) => too_many(e.offers_wait()),
        Error::Failed(why) | Error::Other(why) => format!("служба не ответила: {why}"),
    }
}

/// Why no code came while the authority holds as many pairings as it takes at once (#1887: it read «служба отказала:
/// too many offers»), and when to press again: in `wait` seconds when the authority says so. One installed before
/// 2026-11-26 does not, and there a code nobody scanned holds its place too — for no longer than a code lives.
fn too_many(wait: Option<u64>) -> String {
    match wait {
        Some(seconds) if seconds <= 60 => "идёт слишком много привязок: новый код — через минуту".into(),
        Some(seconds) => format!("идёт слишком много привязок: новый код — через {} мин", seconds.div_ceil(60)),
        None => format!("слишком много кодов подряд: подождите до {} минут", nova_phone::trust::OFFER_SECONDS / 60),
    }
}

/// «Не получилось» with a capital, for a line of its own.
fn sentence(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn unix_now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

impl Page {
    /// The page came up: everything is read anew.
    pub fn shown(&mut self) {
        self.jobs.push(Job::Look);
    }

    pub fn take_jobs(&mut self) -> Vec<Job> { std::mem::take(&mut self.jobs) }

    pub fn action(&mut self, a: PhoneAction) {
        self.model.note = None;
        match a {
            PhoneAction::Access(_) | PhoneAction::Install if self.model.service == Service::Installing => {}
            // Switched on without the service: it is installed first, and access is written only once it is.
            PhoneAction::Access(true) if self.model.service == Service::Missing => self.install(true),
            PhoneAction::Access(on) => {
                self.model.access = Access::Checking;
                self.jobs.push(Job::Access(on));
            }
            PhoneAction::Install if self.model.service == Service::Missing => self.install(false),
            PhoneAction::Install => {}
            PhoneAction::Project(i) => {
                if let Some(p) = self.model.projects.as_mut().and_then(|l| l.get_mut(i)) { p.chosen = !p.chosen; }
            }
            PhoneAction::Say => self.model.say = !self.model.say,
            PhoneAction::Decide => self.model.decide = !self.model.decide,
            PhoneAction::Connect if self.model.can_connect() => {
                self.code = None;
                self.model.code = Code::Asking;
                self.jobs.push(Job::Offer { projects: self.model.chosen(), say: self.model.say, decide: self.model.decide });
            }
            PhoneAction::Connect => {}
            PhoneAction::CloseCode => { self.code = None; self.model.code = Code::None; }
            PhoneAction::Revoke(i) => self.model.confirm = (i < self.registry.len()).then_some(i),
            PhoneAction::RevokeNo => self.model.confirm = None,
            PhoneAction::RevokeYes => {
                if let Some((device, ..)) = self.model.confirm.take().and_then(|i| self.registry.get(i)) {
                    self.jobs.push(Job::Revoke(device.clone()));
                }
            }
        }
    }

    pub fn receive(&mut self, answer: Answer) {
        match answer {
            Answer::Looked { access, registry, projects } => {
                self.model.access = if access.on() { Access::On(access.listen.iter().map(|a| a.to_string()).collect()) } else { Access::Off };
                self.registry_answered(registry);
                match projects {
                    Ok(list) => {
                        let before = self.model.projects.take().unwrap_or_default();
                        let chosen = |id: &str| before.iter().any(|p| p.id == id && p.chosen);
                        self.model.projects = Some(list.iter().map(|(id, name)| Pick { id: id.clone(), name: name.clone(), chosen: chosen(id) }).collect());
                        self.model.projects_note = None;
                        self.names = list;
                    }
                    Err(why) => { self.model.projects = None; self.model.projects_note = Some(sentence(&why)); }
                }
            }
            Answer::Access(set) => self.model.note = Some(self.access_set(set)),
            Answer::Installed(how, set) => self.installed(how, set),
            // No longer asking: left at `Asking`, the button did nothing once a code had come — while it showed and
            // after it ran out too (`model` draws the code from `self.code`, the button asks `self.model`).
            Answer::Offered(Ok((qr, expires))) => { self.code = Some((qr, expires)); self.model.code = Code::None; }
            Answer::Offered(Err(NoCode::Access(why))) => self.model.code = Code::Failed(sentence(&why)),
            Answer::Offered(Err(NoCode::Authority(e))) => {
                if matches!(e, Error::Missing(_)) { self.model.service = Service::Missing; self.model.code = Code::None; }
                else { self.model.code = Code::Failed(sentence(&words(&e))); }
            }
            Answer::Revoked(registry) => {
                let ok = registry.is_ok();
                self.registry_answered(registry);
                if ok { self.model.note = Some("Телефон отозван: он больше не подключится без новой привязки.".into()); }
            }
        }
    }

    /// The service installed: the switch waits, the person answers the password window.
    fn install(&mut self, access: bool) {
        self.model.service = Service::Installing;
        self.jobs.push(Job::Install { access });
    }

    /// The access file as the worker left it; the note to show.
    fn access_set(&mut self, set: AccessSet) -> String {
        match set {
            Ok((access, up)) => {
                let on = access.on();
                self.model.access = if on { Access::On(access.listen.iter().map(|a| a.to_string()).collect()) } else { Access::Off };
                if !on { self.code = None; self.model.code = Code::None; }
                match (on, up) {
                    // Switched on, the agents' service was asked to listen at once; why it does not is said as it is.
                    // Two lines of small print: each is cut where the page ends.
                    (true, Some(Err(why))) => format!("Доступ включён, но телефон пока не подключится.\n{}.", sentence(&why)),
                    (true, _) => "Доступ включён: телефон можно подключать.".into(),
                    (false, _) => "Доступ выключен. Служба агентов перестанет слушать после перезапуска.".into(),
                }
            }
            Err(why) => {
                self.jobs.push(Job::Look);
                sentence(&why)
            }
        }
    }

    /// The install ended: the service is read again whatever came of it (installed, it answers now; cancelled or
    /// failed, the page shows «Установить» again), and the note says what happened.
    fn installed(&mut self, how: Installed, set: Option<AccessSet>) {
        self.model.service = Service::Checking;
        self.jobs.push(Job::Look);
        self.model.note = Some(match how {
            Installed::Done => match set {
                Some(set) => format!("Служба установлена. {}", self.access_set(set)),
                None => "Служба телефона установлена.".into(),
            },
            Installed::Cancelled => "Установка отменена в окне пароля: ничего не изменено.".into(),
            Installed::Failed(why) => format!("Служба телефона не установлена.\n{}", sentence(&why)),
        });
    }

    fn registry_answered(&mut self, registry: Result<Snapshot, Error>) {
        let installing = self.model.service == Service::Installing;
        match registry {
            Ok(s) => {
                self.model.service = Service::Ready;
                self.registry = s.registrations.into_iter().map(|l| (l.binding.device.to_vec(), l.projects, l.say, l.decide)).collect();
            }
            Err(Error::Missing(_)) => { self.model.service = Service::Missing; self.registry.clear(); }
            Err(e) => { self.model.service = Service::Trouble(sentence(&words(&e))); self.registry.clear(); }
        }
        self.model.confirm = self.model.confirm.filter(|i| *i < self.registry.len());
        // A read asked before the install began answers while it runs: the page goes on saying it installs.
        if installing { self.model.service = Service::Installing; }
    }

    /// The page as it is at `now` (Unix seconds): the QR's time left, or that it ran out.
    pub fn model(&self, now: u64) -> PhoneModel {
        let mut m = self.model.clone();
        let name = |id: &String| self.names.iter().find(|(i, _)| i == id).map_or_else(|| id.clone(), |(_, n)| n.clone());
        m.phones = self.registry.iter().map(|(device, projects, say, decide)| Phone { device: hex(device), projects: projects.iter().map(name).collect(),
            say: *say, decide: *decide }).collect();
        if let Some((qr, expires)) = &self.code {
            let left = expires.saturating_sub(now).min(nova_phone::trust::OFFER_SECONDS) as u32;
            m.code = if left == 0 { Code::Failed("Срок кода истёк: нажмите «Подключить телефон» ещё раз.".into()) }
                else { Code::Shown { size: qr.size, modules: qr.modules.clone(), left, of: nova_phone::trust::OFFER_SECONDS as u32 } };
        }
        m
    }

    /// When the next frame is due without input: the next whole second while a QR runs, else never.
    pub fn wake_at(&self, now: SystemTime) -> Option<Instant> {
        let (_, expires) = self.code.as_ref()?;
        let since = now.duration_since(UNIX_EPOCH).ok()?;
        if since.as_secs() >= *expires { return None; }
        Some(Instant::now() + Duration::from_nanos(1_000_000_000 - u64::from(since.subsec_nanos())))
    }
}

/// The page and its worker, while the window lives.
pub struct Local {
    pub page: Page,
    worker: Worker<Job, Answer>,
}

impl Local {
    pub fn new(wake: Waker) -> Self { Self { page: Page::default(), worker: Worker::new("settings-phone", Order::InTurn, wake, work::run) } }
    pub fn flush(&mut self) { for job in self.page.take_jobs() { self.worker.push(job); } }
    /// Answers taken in; whether any came.
    pub fn pump(&mut self) -> bool {
        let answers = self.worker.answers();
        let changed = !answers.is_empty();
        for a in answers { self.page.receive(a); }
        self.flush();
        changed
    }
}

#[cfg(test)]
mod tests;
