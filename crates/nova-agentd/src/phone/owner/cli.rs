// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The person's commands at the computer for phone access, beside Settings → Телефон (the same calls, `nova_phone_access`): `nova-agentd phone-pair`
//! makes a one-use offer at the root authority and prints the pairing code as a QR in the terminal, with the
//! endpoints from the user's phone access settings; `phone-devices` lists the active registrations; `phone-revoke`
//! revokes one device. The pairing itself is approved only in the protected polkit window when the phone answers.
use super::{bus::Bus, start};
use nova_agent::phone_access::{self, Access, Asked};
use nova_phone::transport::PairingCode;
use nova_phone_access::authority::Error;
use nova_phone_feed::Message;
use qrcodegen::{QrCode, QrCodeEcc};
use std::process::ExitCode;

const USAGE: &str = "usage: nova-agentd phone-pair [--project NAME]… [--say] [--decide]
       nova-agentd phone-devices
       nova-agentd phone-revoke DEVICE_HEX";

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

fn fail(what: impl std::fmt::Display) -> ExitCode { eprintln!("{what}"); ExitCode::FAILURE }

pub(crate) fn run(command: &str, args: &[String]) -> ExitCode {
    let bus = match Bus::system() { Ok(b) => b, Err(e) => return fail(format!("системная шина: {e:?}")) };
    match command {
        "phone-pair" => pair(&bus, args),
        "phone-devices" => devices(&bus),
        "phone-revoke" => match args.first().map(|h| unhex(h)) {
            Some(Some(device)) => match bus.revoke(&device) {
                Ok(generation) => { println!("Отозвано (поколение реестра {generation})."); ExitCode::SUCCESS }
                Err(e) => fail(format!("не отозвано: {e:?}")),
            },
            _ => fail(USAGE),
        },
        _ => fail(USAGE),
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    // ASCII only: the pairs below are cut by bytes.
    if text.len() != 64 || !text.is_ascii() { return None; }
    (0..32).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()).collect()
}

/// What `phone-pair` asks for: the projects (sorted, once each), «писать», «решать».
#[derive(Debug, PartialEq, Eq)]
struct Ask { projects: Vec<String>, say: bool, decide: bool }

/// `--project NAME` takes the next word; `--say` and `--decide` stand alone, in any order. None: not this usage.
fn ask(args: &[String]) -> Option<Ask> {
    let mut ask = Ask { projects: Vec::new(), say: false, decide: false };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--project" => ask.projects.push(it.next()?.clone()),
            "--say" => ask.say = true,
            "--decide" => ask.decide = true,
            _ => return None,
        }
    }
    ask.projects.sort();
    ask.projects.dedup();
    Some(ask)
}

fn pair(bus: &Bus, args: &[String]) -> ExitCode {
    let Some(Ask { projects, say, decide }) = ask(args) else { return fail(USAGE) };
    if projects.is_empty() { return fail("назовите хотя бы один проект: --project NAME"); }
    let endpoints = start::settings(&start::settings_path()).endpoints();
    if endpoints.is_empty() { return fail(format!("доступ с телефона выключен: нет адресов в {}", start::settings_path().display())); }
    // The code names a declaration of this computer's keys and addresses that listen: the running service brings
    // both up, as Настройки → Телефон asks it (a new computer answered «typed semantics» here too).
    if let Err(why) = up(phone_access::ask(&nova_agent::wire::socket_path())) { return fail(why); }
    let offer = match bus.offer(&projects, say, decide) {
        Ok(o) => o,
        Err(e) => return fail(no_code(&e)),
    };
    let code = match (PairingCode { offer, endpoints }).to_text() { Ok(t) => t, Err(e) => return fail(e) };
    let Ok(qr) = QrCode::encode_text(&code, QrCodeEcc::Medium) else { return fail("код не помещается в QR") };
    println!("{}", render(&qr));
    println!("Отсканируйте код в приложении на телефоне. Код одноразовый и действует 5 минут.");
    println!("Привязку подтвердите в окне NovaOS, сверив шестизначный код с телефоном.");
    ExitCode::SUCCESS
}

/// No declaration of this computer's keys after the service was asked: only a service older than the request
/// leaves it so (it declares them at its own start).
const NO_DECLARATION: &str = "служба телефона не знает ключей этого компьютера: служба агентов ещё прежней версии — \
перезагрузите компьютер и повторите команду";

/// Why the authority made no code, for the person at the terminal: what to do, not the authority's own words
/// (#1887: «предложение не создано: Refused("too many offers")»).
fn no_code(e: &Error) -> String {
    match e {
        Error::NoDeclaration(_) => NO_DECLARATION.into(),
        Error::TooManyOffers(_) => match e.offers_wait() {
            Some(seconds) => format!("код не создан: идёт слишком много привязок — повторите команду через {} мин", seconds.div_ceil(60).max(1)),
            // An authority installed before it said when: there a code nobody scanned holds its place for its life.
            None => format!("код не создан: слишком много кодов подряд — повторите команду через {} минут", nova_phone::trust::OFFER_SECONDS / 60),
        },
        e => format!("код не создан: {e:?}"),
    }
}

/// What the running service said about bringing phone access up, for the person at the terminal; `Ok`: go on to
/// the code (an older service is not asked — what it brought up at its start stands, and the offer tells).
fn up(asked: Asked) -> Result<(), String> {
    match asked {
        Asked::Said(Access::Listening { .. }) | Asked::Older => Ok(()),
        Asked::Said(Access::Off) => Err("доступ с телефона выключен: включите его в Настройки → Телефон".into()),
        Asked::Said(Access::Declined) => Err("ключи этого компьютера не подтверждены в защищённом окне: повторите команду и подтвердите".into()),
        Asked::Said(Access::Failed { why }) => Err(format!("служба агентов не запустила доступ с телефона: {why}")),
        Asked::Said(Access::Unknown) => Err("служба агентов ответила о доступе с телефона непонятно: перезагрузите компьютер".into()),
        Asked::NotRunning(why) => Err(format!("служба агентов не запущена: {why}")),
        Asked::Refused(why) => Err(format!("служба агентов отказала: {why}")),
    }
}

/// Two modules per character (upper and lower half blocks), with the quiet zone; dark on light whatever the theme.
fn render(qr: &QrCode) -> String {
    let (size, quiet) = (qr.size(), 2);
    let dark = |x: i32, y: i32| x >= 0 && y >= 0 && x < size && y < size && qr.get_module(x, y);
    let mut out = String::new();
    for y in (-quiet..size + quiet).step_by(2) {
        out.push_str("\x1b[30;47m");
        for x in -quiet..size + quiet {
            out.push(match (dark(x, y), dark(x, y + 1)) { (true, true) => '█', (true, false) => '▀', (false, true) => '▄', (false, false) => ' ' });
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

fn devices(bus: &Bus) -> ExitCode {
    let text = match bus.snapshot_text() { Ok(t) => t, Err(e) => return fail(format!("реестр недоступен: {e:?}")) };
    let Ok(Message::Snapshot(s)) = serde_json::from_str::<Message>(&text) else { return fail("реестр недоступен") };
    if s.registrations.is_empty() { println!("Привязанных телефонов нет."); }
    for r in s.registrations {
        let rights = [r.say.then_some("писать"), r.decide.then_some("решать")].into_iter().flatten().collect::<Vec<_>>().join(", ");
        println!("{}  проекты: {}  права: {}", hex(&r.binding.device), r.projects.join(", "), if rights.is_empty() { "читать" } else { &rights });
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1887: the fifth `phone-pair` in five minutes printed «предложение не создано: Refused("too many offers")».
    #[test]
    fn too_many_pairings_are_told_in_russian_with_when_to_try_again() {
        let full = no_code(&Error::TooManyOffers("too many offers: free in 137 s".into()));
        assert_eq!(full, "код не создан: идёт слишком много привязок — повторите команду через 3 мин");
        assert!(no_code(&Error::TooManyOffers("too many offers: free in 0 s".into())).ends_with("через 1 мин"));
        let older = no_code(&Error::TooManyOffers("too many offers".into()));
        assert_eq!(older, "код не создан: слишком много кодов подряд — повторите команду через 5 минут");
        for words in [full, older] { assert!(!words.contains("too many") && !words.contains("Refused"), "{words}"); }
        assert_eq!(no_code(&Error::NoDeclaration("typed semantics".into())), NO_DECLARATION);
        assert!(no_code(&Error::Refused("projects not valid".into())).contains("projects not valid"), "another refusal keeps its reason");
    }

    #[test]
    fn flags_stand_alone_in_any_order_and_decisions_are_asked_only_by_name() {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ask = |w: &[&str]| ask(&words(w));
        assert_eq!(ask(&["--project", "b", "--project", "a", "--project", "b"]), Some(Ask { projects: vec!["a".into(), "b".into()], say: false, decide: false }));
        let both = Some(Ask { projects: vec!["a".into()], say: true, decide: true });
        assert_eq!(ask(&["--say", "--decide", "--project", "a"]), both);
        assert_eq!(ask(&["--project", "a", "--decide", "--say"]), both);
        assert_eq!(ask(&["--project", "a", "--say"]).map(|a| a.decide), Some(false), "no --decide: no decisions");
        assert_eq!(ask(&["--project"]), None);
        assert_eq!(ask(&["--project", "a", "--deside"]), None);
    }

    /// `phone-pair` on a computer never paired (#2091 in the terminal): the service is asked first, and what it
    /// says stops the command with what to do; only a listening owner or an older service goes on to the offer.
    #[test]
    fn the_service_is_asked_before_the_code_and_its_no_stops_the_command() {
        assert_eq!(up(Asked::Said(Access::Listening { addresses: vec!["192.0.2.128:47811".into()] })), Ok(()));
        assert_eq!(up(Asked::Older), Ok(()), "as before the request: the authority's answer tells");
        assert!(up(Asked::Said(Access::Declined)).unwrap_err().contains("повторите команду и подтвердите"));
        assert!(up(Asked::Said(Access::Off)).unwrap_err().contains("включите его"));
        assert!(up(Asked::Said(Access::Failed { why: "keys: denied".into() })).unwrap_err().ends_with("keys: denied"));
        assert!(up(Asked::NotRunning("no socket".into())).unwrap_err().starts_with("служба агентов не запущена"));
        assert!(up(Asked::Refused("refused: not yours".into())).unwrap_err().starts_with("служба агентов отказала"));
        assert!(up(Asked::Said(Access::Unknown)).is_err());
        assert!(NO_DECLARATION.contains("прежней версии") && !NO_DECLARATION.contains("  "), "one line: {NO_DECLARATION}");
    }

    #[test]
    fn the_qr_holds_the_pairing_code_and_hex_ids_parse_strictly() {
        let code = PairingCode { offer: vec![7; 150], endpoints: vec!["192.0.2.36:47811".into()] }.to_text().unwrap();
        let qr = QrCode::encode_text(&code, QrCodeEcc::Medium).unwrap();
        let text = render(&qr);
        assert_eq!(text.lines().count() as i32, (qr.size() + 4 + 1) / 2);
        assert_eq!(unhex(&"ab".repeat(32)), Some(vec![0xab; 32]));
        assert_eq!(unhex("ab"), None);
        assert_eq!(unhex(&"zz".repeat(32)), None);
    }
    /// 64 bytes that are not 64 letters: refused like any other non-hex, the usage is printed.
    #[test]
    fn a_device_with_letters_of_two_bytes_is_refused() {
        let typo = format!("a{}b", "ж".repeat(31));
        assert_eq!(typo.len(), 64);
        assert_eq!(unhex(&typo), None);
    }
}
