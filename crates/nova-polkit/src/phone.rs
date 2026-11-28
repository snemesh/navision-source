// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dialog says when a phone asks to be connected to this computer (`eu.novaos.phone.pair`, asked by
//! `nova-phone-authd`, docs/phone/b2-authd-adapters.md): the device's name, the six digits to compare with the
//! phone, the projects and rights it gets, and whether it replaces a device already connected. The authority builds
//! every word from the object it will sign (its digest is in the details); a question with any field missing or
//! malformed gets no dialog at all ([`refusal`]). The device's name comes from the phone: characters that would
//! not show are spelled out, so what is read is what was sent. Rotating the computer's working keys asks the same
//! action with `phone.kind` = `declare`.
use crate::{actions::Text, root, Request};

pub use nova_phone_feed::bus::{question as detail, question::MESSAGE_PREFIX, ACTION};

pub(crate) const INCOMPLETE: &str = "Вопрос о телефоне неполон";

/// A phone question's details, read back from its message (see [`root::unpack`] for why that is safe).
pub fn unpack(req: &mut Request) { root::unpack_packed(req, ACTION, MESSAGE_PREFIX); }

fn yes_no(req: &Request, key: &str) -> Option<bool> {
    match req.detail(key)? { "yes" => Some(true), "no" => Some(false), _ => None }
}

/// The question as the authority built it; `None` when anything is missing or malformed.
enum Question { Pair(Pair), Declare { generation: u64 } }

struct Pair { code: String, device: String, replaces: bool, projects: Vec<String>, say: bool, decide: bool }

fn question(req: &Request) -> Option<Question> {
    let pending = req.detail(detail::PENDING)?;
    if pending.len() != 64 || !pending.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    match req.detail(detail::KIND)? {
        "declare" => Some(Question::Declare { generation: req.detail(detail::GENERATION)?.parse().ok()? }),
        "pair" => {
            let code = req.detail(detail::CODE)?;
            if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) { return None; }
            let projects: Vec<String> = serde_json::from_str(req.detail(detail::PROJECTS)?).ok()?;
            Some(Question::Pair(Pair {
                code: format!("{} {}", &code[..3], &code[3..]),
                device: req.detail(detail::DEVICE)?.to_owned(),
                replaces: yes_no(req, detail::REPLACES)?,
                projects,
                say: yes_no(req, detail::SAY)?,
                decide: yes_no(req, detail::DECIDE)?,
            }))
        }
        _ => None,
    }
}

/// Why a phone question must not be shown: without every field the person would approve something unread.
pub fn refusal(req: &Request) -> Option<&'static str> {
    (req.action_id == ACTION && question(req).is_none()).then_some(INCOMPLETE)
}

/// The dialog's words for a phone question. The transcript goes in the command's box: shown whole, never cut.
pub fn describe(req: &Request) -> Text {
    let (subtitle, lines, warnings) = match question(req) {
        Some(Question::Pair(p)) => {
            let device = root::visible(&p.device);
            let projects = if p.projects.is_empty() { "нет".to_owned() } else { p.projects.iter().map(|n| root::visible(n).0).collect::<Vec<_>>().join(", ") };
            let mut rights = vec!["читать задачи и вопросы"];
            if p.say { rights.push("писать Диспетчеру"); }
            if p.decide { rights.push("отвечать на вопросы"); }
            let lines = format!("Код: {}\nУстройство: {}\nПроекты: {projects}\nПрава: {}", p.code, device.0, rights.join(", "));
            let mut warnings = vec!["Разрешайте, только если тот же код сейчас на экране телефона"];
            if p.replaces { warnings.push("Это устройство уже подключено: ключи и права заменятся"); }
            if device.1 { warnings.push(root::INVISIBLE); }
            ("Подключить телефон к этому компьютеру".to_owned(), lines, warnings)
        }
        Some(Question::Declare { generation }) => {
            ("Сменить ключи, которыми компьютер отвечает телефонам".to_owned(), format!("Поколение ключей: {generation}"), vec![])
        }
        None => (INCOMPLETE.to_owned(), String::new(), vec![]),
    };
    Text { subtitle, detail: None, command: Some(root::Command { line: lines, cwd: None, program: None, warnings }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(details: &[(&str, &str)]) -> Request {
        Request { action_id: ACTION.into(), details: details.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Request::default() }
    }

    const FULL: [(&str, &str); 8] = [
        ("phone.kind", "pair"), ("phone.pending", "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12"), ("phone.code", "042137"),
        ("phone.device", "iPhone Маши\u{202E}"), ("phone.replaces", "yes"), ("phone.projects", r#"["alpha","beta"]"#), ("phone.say", "yes"),
        ("phone.decide", "no"),
    ];

    #[test]
    fn a_whole_question_shows_the_code_device_projects_and_rights() {
        let r = req(&FULL);
        assert_eq!(refusal(&r), None);
        let text = crate::actions::describe(&r, None);
        let command = text.command.unwrap();
        assert_eq!(command.line, "Код: 042 137\nУстройство: iPhone Маши\\u{202E}\nПроекты: alpha, beta\nПрава: читать задачи и вопросы, писать Диспетчеру");
        assert!(command.warnings.contains(&root::INVISIBLE) && command.warnings.len() == 3);
    }

    #[test]
    fn a_question_missing_or_bending_any_field_gets_no_dialog() {
        for (skip, (key, _)) in FULL.iter().enumerate() {
            let partial: Vec<_> = FULL.iter().enumerate().filter(|(i, _)| *i != skip).map(|(_, kv)| *kv).collect();
            assert_eq!(refusal(&req(&partial)), Some(INCOMPLETE), "without {key}");
        }
        for (key, bad) in [("phone.code", "42137"), ("phone.code", "04213x"), ("phone.say", "true"), ("phone.projects", "alpha"), ("phone.pending", "zz"), ("phone.kind", "run")] {
            let mut r = req(&FULL);
            r.details.insert(key.into(), bad.into());
            assert_eq!(refusal(&r), Some(INCOMPLETE), "{key}={bad}");
        }
        let mut other = req(&[]);
        other.action_id = "org.freedesktop.udisks2.filesystem-mount".into();
        assert_eq!(refusal(&other), None, "other actions are not phone questions");
    }

    #[test]
    fn the_details_come_back_from_the_message_only_for_this_action() {
        let mut r = req(&[]);
        r.message = format!("{MESSAGE_PREFIX}{}", serde_json::json!({"phone.kind": "declare", "phone.generation": "3", "phone.pending": "ab".repeat(32)}));
        unpack(&mut r);
        assert_eq!(refusal(&r), None);
        assert_eq!(describe(&r).command.unwrap().line, "Поколение ключей: 3");
        let mut root_req = req(&[]);
        root_req.action_id = root::ACTION.into();
        root_req.message = r.message.clone();
        unpack(&mut root_req);
        assert!(root_req.details.is_empty());
    }
}
