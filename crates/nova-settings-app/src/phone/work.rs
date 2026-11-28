// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The blocking half of Settings → Телефон, on the window's worker: the access file and this computer's addresses,
//! the projects as the agents' service lists them (`nova-agentd`, as Диспетчер's page asks), phone access brought up
//! in that service ([`up`]: switched on or asked for a code, it listens at once, with no restart), and the root
//! authority's calls, and the authority installed when it is missing ([`install`]) — each one a job, each answer a
//! value; nothing here is called on the drawing thread.
use nova_agent::{client::Client, phone_access::{self, Access as Up, Asked}, projects::Project, wire::{Message, Request}};
use nova_phone::transport::PairingCode;
use nova_phone_access::{access, authority::{self, Authority, Error}};
use nova_phone_feed::Snapshot;
use qrcodegen::{QrCode, QrCodeEcc};
use super::install::{self, Installed};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Everything the page shows, read anew.
    Look,
    /// Access on (the addresses found now) or off.
    Access(bool),
    /// A pairing code for these project ids, with the rights asked for (the person allows them in the protected window).
    Offer { projects: Vec<String>, say: bool, decide: bool },
    /// Revoke this device, then the registry again.
    Revoke(Vec<u8>),
    /// Install the phone service ([`install`]); once installed, access switched on (`access`) or, if it already is,
    /// brought up in the agents' service.
    Install { access: bool },
}

/// A QR's modules, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qr { pub size: u32, pub modules: Vec<bool> }

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Looked { access: access::Settings, registry: Result<Snapshot, Error>, projects: Result<Vec<(String, String)>, String> },
    /// The file as written, and for access switched on, whether the agents' service listens now (else why not).
    Access(AccessSet),
    /// The QR and when the offer stops being taken (Unix seconds).
    Offered(Result<(Qr, u64), NoCode>),
    Revoked(Result<Snapshot, Error>),
    /// How the install ended, and after one that was done, access as [`Answer::Access`] tells it (none: access is off).
    Installed(Installed, Option<AccessSet>),
}

/// The access file as written, and for access on, whether the agents' service listens now (else why not).
pub type AccessSet = Result<(access::Settings, Option<Result<(), String>>), String>;

/// Why no code came.
#[derive(Debug, Clone, PartialEq)]
pub enum NoCode {
    /// Phone access did not come up in the agents' service: the words for the person.
    Access(String),
    /// The root authority's call failed.
    Authority(Error),
}

impl From<Error> for NoCode {
    fn from(e: Error) -> Self { Self::Authority(e) }
}

pub fn run(job: Job) -> Answer {
    match job {
        Job::Look => Answer::Looked { access: access::read(&access::path()), registry: Authority::system().and_then(|a| a.snapshot()), projects: projects() },
        Job::Access(on) => Answer::Access(set_access(on)),
        Job::Offer { projects, say, decide } => Answer::Offered(offer(&projects, say, decide)),
        Job::Revoke(device) => Answer::Revoked(Authority::system().and_then(|a| { a.revoke(&device)?; a.snapshot() })),
        Job::Install { access } => installed(access, install::run()),
    }
}

/// After an install: access switched on as asked, or brought up if the file already has it on — the owner in the
/// agents' service needs the authority just installed.
fn installed(access: bool, how: Installed) -> Answer {
    if how != Installed::Done { return Answer::Installed(how, None); }
    if access { return Answer::Installed(how, Some(set_access(true))); }
    let settings = access::read(&access::path());
    let on = settings.on().then(|| Ok((settings, Some(said(up())))));
    Answer::Installed(how, on)
}

/// The projects (id, name) as the agents' service has them.
fn projects() -> Result<Vec<(String, String)>, String> {
    let (mut client, _) = Client::connect(&nova_agent::wire::socket_path(), None).map_err(|e| format!("служба агентов недоступна: {e}"))?;
    match client.request(&Request::Projects).map_err(|e| e.to_string())? {
        Message::Projects { projects } => Ok(projects.into_iter().map(|Project { id, name, .. }| (id, name)).collect()),
        other => Err(format!("служба агентов ответила не списком проектов: {other:?}")),
    }
}

/// Asks the agents' service to bring phone access up now: it starts the owner if it does not run (the person may be
/// asked about this computer's keys in the protected window — the call waits for them) and listens on the addresses
/// of the file.
fn up() -> Asked { phone_access::ask(&nova_agent::wire::socket_path()) }

/// What the agents' service said about bringing phone access up, as the person reads it; `Ok`: the phone can connect.
/// The words go into one line of the page, cut with «…» where it ends (seen on 2026-11-23: «…или после переза…»), so
/// what to do comes within the test's `LINE`; only a reason of the service's own may run past it.
pub fn said(asked: Asked) -> Result<(), String> {
    match asked {
        Asked::Said(Up::Listening { .. }) => Ok(()),
        Asked::Said(Up::Off) => Err("доступ с телефона выключен: включите его выше".into()),
        Asked::Said(Up::Declined) => Err(DECLINED.into()),
        Asked::Said(Up::Failed { why }) => Err(format!("служба агентов не запустила доступ: {why}")),
        Asked::Said(Up::Unknown) => Err("ответ службы агентов не понят: нужна перезагрузка".into()),
        Asked::Older => Err(OLDER.into()),
        Asked::NotRunning(why) => Err(format!("служба агентов недоступна: {why}")),
        Asked::Refused(why) => Err(format!("служба агентов отказала: {why}")),
    }
}

/// A service older than this window (the release is installed, the service waits for its agents to finish before
/// it restarts): it knows no [`Request::PhoneAccess`] and brings access up only at its own start.
const OLDER: &str = "служба агентов ещё не обновилась: нужна перезагрузка";

/// The person did not confirm this computer's keys in the protected window.
const DECLINED: &str = "не подтверждено в защищённом окне: нажмите ещё раз";

/// Characters of a line under «Код не получен» that are seen in a narrow window: as many as the longest line the
/// page already shows there («Одноразовый код на 5 минут для приложения «Navision Connect»»).
#[cfg(test)]
const LINE: usize = 60;

/// Why the authority made no offer. Under an older service, which could not be asked to bring access up, «no
/// declaration» means it did not do so at its start: the person is told to wait for it, not the authority's words.
pub fn no_offer(e: Error, older: bool) -> NoCode {
    match e {
        Error::NoDeclaration(_) if older => NoCode::Access(OLDER.into()),
        e => NoCode::Authority(e),
    }
}

fn set_access(on: bool) -> AccessSet {
    let path = access::path();
    if !on {
        access::remove(&path).map_err(|e| format!("файл {} не удалён: {e}", path.display()))?;
        return Ok((access::read(&path), None));
    }
    let ips = access::interface_ips().map_err(|e| format!("адреса компьютера не прочитаны: {e}"))?;
    let listen = access::listen_on(ips.iter().map(|(name, ip)| (name.as_str(), *ip)));
    if listen.is_empty() {
        return Err("у компьютера нет адреса в домашней сети или Tailscale: телефону не к чему подключиться".into());
    }
    access::write(&path, listen).map_err(|e| format!("файл {} не записан: {e}", path.display()))?;
    Ok((access::read(&path), Some(said(up()))))
}

fn offer(projects: &[String], say: bool, decide: bool) -> Result<(Qr, u64), NoCode> {
    // A file written by hand may name more than a code holds: the first ones go; a tunnel's public end comes last.
    let endpoints = access::read(&access::path()).endpoints();
    if endpoints.is_empty() { return Err(Error::Refused("доступ с телефона выключен".into()).into()); }
    // The code names a declaration of this computer's keys and addresses that listen: both are the agents' service's
    // to bring up, here if it has not yet (access switched on a moment ago, a question about the keys not answered).
    // An older service cannot be asked: where it brought access up at its own start the code comes as before
    // (2026-11-23: the window of a new release refused every code until the service restarted).
    let asked = up();
    let older = asked == Asked::Older;
    if !older { said(asked).map_err(NoCode::Access)?; }
    let offer = Authority::system()?.offer(projects, say, decide).map_err(|e| no_offer(e, older))?;
    let expires = authority::expires(&offer).ok_or_else(|| Error::Other("предложение не читается".into()))?;
    let text = PairingCode { offer, endpoints }.to_text().map_err(|e| Error::Other(e.into()))?;
    Ok((qr(&text).ok_or_else(|| Error::Other("код не помещается в QR".into()))?, expires))
}

/// `text` as a QR (medium correction, as the terminal's `nova-agentd phone-pair` makes it).
pub fn qr(text: &str) -> Option<Qr> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = code.size();
    let modules = (0..size).flat_map(|y| (0..size).map(move |x| (x, y))).map(|(x, y)| code.get_module(x, y)).collect();
    Some(Qr { size: size as u32, modules })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first pairing of a computer (2026-11-23, «Служба отказала: typed semantics»): what the agents' service
    /// says about bringing access up reaches the person as what to do, never as the authority's own words.
    #[test]
    fn what_the_agents_service_says_about_access_is_told_in_the_persons_words() {
        assert_eq!(said(Asked::Said(Up::Listening { addresses: vec!["192.0.2.128:47811".into()] })), Ok(()));
        assert!(said(Asked::Said(Up::Declined)).unwrap_err().contains("нажмите ещё раз"));
        assert!(said(Asked::Said(Up::Off)).unwrap_err().contains("включите его выше"));
        assert!(said(Asked::Said(Up::Failed { why: "keys: denied".into() })).unwrap_err().ends_with("keys: denied"));
        assert!(said(Asked::Older).unwrap_err().contains("ещё не обновилась"));
        // What to do is not cut off by the end of the line.
        for asked in [Asked::Said(Up::Declined), Asked::Said(Up::Off), Asked::Said(Up::Unknown), Asked::Older] {
            let words = said(asked).unwrap_err();
            assert!(words.chars().count() <= LINE, "{} characters: {words}", words.chars().count());
        }
        assert!(said(Asked::Refused("phone access is the user's own".into())).unwrap_err().starts_with("служба агентов отказала"));
        assert!(said(Asked::NotRunning("no socket".into())).unwrap_err().starts_with("служба агентов недоступна"));
        assert!(said(Asked::Said(Up::Unknown)).is_err(), "no answer about access is no access");
    }

    /// A window newer than the running service (2026-11-23, right after the release with `PhoneAccess` was installed:
    /// the service waited for its agents and the window refused every code). Where that service brought access up
    /// at its start the code comes as before; only «no declaration» says to wait for the service.
    #[test]
    fn under_an_older_service_the_code_comes_as_before_and_only_no_declaration_says_to_wait() {
        let none = Error::NoDeclaration("typed semantics".into());
        assert_eq!(no_offer(none.clone(), true), NoCode::Access(OLDER.into()));
        assert_eq!(no_offer(none.clone(), false), NoCode::Authority(none), "a service that was asked is not blamed for it");
        let many = Error::Refused("too many offers".into());
        assert_eq!(no_offer(many.clone(), true), NoCode::Authority(many), "any other refusal is the authority's own");
    }

    #[test]
    fn a_pairing_code_becomes_a_square_of_modules() {
        let text = PairingCode { offer: vec![7; 150], endpoints: vec!["192.0.2.36:47811".into()] }.to_text().unwrap();
        let q = qr(&text).unwrap();
        assert_eq!(q.modules.len(), (q.size * q.size) as usize);
        assert!(q.size >= 21 && q.modules[0], "a finder pattern in the corner");
    }
}
