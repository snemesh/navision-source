// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dialog says for a command an agent wants to run as root
//! (`org.novaos.root.run`, asked by `nova-rootd`): who asks («Claude Code»
//! хочет выполнить команду от имени root), the whole command, never cut,
//! the folder it runs in, the program when it is not plainly the
//! command's first word, and what deserves a second look ([`warn`]). A
//! request without its command gets no dialog at all ([`refusal`]).
//! Characters that would not show (bidi overrides, zero-width spaces,
//! control characters) are spelled out, so what is read is what runs.

pub mod warn;
pub mod words;

use crate::{actions::Text, asker, Request};

/// The action, as `nova_root::ACTION` has it (this crate does not depend
/// on `nova-root`; the strings must stay the same).
pub const ACTION: &str = "org.novaos.root.run";

/// The details `nova-rootd` gives polkit: `nova_root::detail`.
mod detail {
    pub const COMMAND_LINE: &str = "command_line";
    pub const PROGRAM: &str = "program";
    pub const CWD: &str = "cwd";
    pub const CALLER: &str = "nova.caller";
}

/// What the message of a root request starts with: `nova-rootd` packs its
/// details into it (`nova_root::MESSAGE_PREFIX`), since polkit hands an
/// authentication agent no details of a mechanism's own, only the message
/// it fills them into.
const MESSAGE_PREFIX: &str = "nova-root:";

/// A root request's details, read back from its message: the command
/// line, program, folder and caller `nova-rootd` gave polkit. A detail
/// polkit gave itself stays. polkitd fills the message in only from the
/// details of a caller it trusts (root), so what is unpacked is the
/// broker's; a command cannot fake a second packet, as JSON spells out
/// its line breaks and a packet that does not parse whole gives nothing.
pub fn unpack(req: &mut Request) {
    unpack_packed(req, ACTION, MESSAGE_PREFIX);
}

/// The details packed into the message of a request for `action` by a root mechanism of NovaOS (`nova-rootd`,
/// `nova-phone-authd`), after `prefix`.
pub(crate) fn unpack_packed(req: &mut Request, action: &str, prefix: &str) {
    if req.action_id != action {
        return;
    }
    let Some(packed) = req.message.strip_prefix(prefix) else { return };
    let Ok(details) = serde_json::from_str::<std::collections::BTreeMap<String, String>>(packed) else {
        tracing::warn!(action, "a request whose packed message does not parse");
        return;
    };
    for (key, value) in details {
        req.details.entry(key).or_insert(value);
    }
}

pub(crate) const INVISIBLE: &str = "В команде есть невидимые символы: они показаны как \\u{…}";
pub(crate) const NO_COMMAND: &str = "Команда не передана";

/// Why a request must not be shown at all: a root request without the
/// command would ask the password for something nobody can read, so the
/// agent refuses it before a dialog opens.
pub fn refusal(req: &Request) -> Option<&'static str> {
    let line = req.details.get(detail::COMMAND_LINE).map_or("", String::as_str);
    (req.action_id == ACTION && line.trim().is_empty()).then_some(NO_COMMAND)
}

/// The command part of the dialog.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Command {
    /// The command line as a shell would read it, invisible characters
    /// spelled out; shown whole, with its own line breaks.
    pub line: String,
    /// The folder it runs in.
    pub cwd: Option<String>,
    /// The program that runs, when the command's first word does not
    /// plainly name it (`./apt` runs /usr/bin/apt).
    pub program: Option<String>,
    /// What deserves a second look, in Russian.
    pub warnings: Vec<&'static str>,
}

/// The dialog's words for a root request.
pub fn describe(req: &Request) -> Text {
    let who = req.detail(detail::CALLER).and_then(asker::by_exe).unwrap_or(asker::Asker { name: "Агент".into(), plural: false });
    let subtitle = format!("«{}» {} выполнить команду от имени root", who.name, who.wants());
    Text { subtitle, detail: None, command: Some(command(req)) }
}

fn command(req: &Request) -> Command {
    let raw = req.details.get(detail::COMMAND_LINE).map(String::as_str).unwrap_or("");
    let (line, hidden) = visible(raw);
    let mut warnings = warn::warnings(raw);
    if hidden {
        warnings.push(INVISIBLE);
    }
    let program = req.detail(detail::PROGRAM).filter(|p| !plainly(raw, p)).map(|p| visible(p).0);
    Command { line, cwd: req.detail(detail::CWD).map(|c| visible(c).0), program, warnings }
}

/// The command's first word names `program`: the same path, or a bare
/// name found in root's `PATH` (`apt` → /usr/bin/apt).
fn plainly(line: &str, program: &str) -> bool {
    let first = words::parse(line).into_iter().next().and_then(|p| p.into_iter().next()).and_then(|s| s.program().map(str::to_owned));
    first.is_some_and(|w| w == program || (!w.contains('/') && words::base(program) == w))
}

/// `text` with every character that would not show spelled out as
/// `\u{202E}` (tabs as `\t`, carriage returns as `\r`); whether any of
/// them, tabs aside, was there.
pub fn visible(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut hidden = false;
    for c in text.chars() {
        match c {
            '\n' => out.push('\n'),
            '\t' => out.push_str("\\t"),
            '\r' => {
                out.push_str("\\r");
                hidden = true;
            }
            c if is_invisible(c) => {
                out.push_str(&format!("\\u{{{:04X}}}", c as u32));
                hidden = true;
            }
            c => out.push(c),
        }
    }
    (out, hidden)
}

/// Control characters, format characters (bidi overrides, zero-width
/// spaces, the byte order mark) and spaces that are not the space.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0x00A0 | 0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180E
            | 0x2000..=0x200F | 0x2028..=0x202F | 0x205F..=0x206F | 0x3000 | 0x3164
            | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF9..=0xFFFB | 0xE0000..=0xE0FFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions;

    fn req(details: &[(&str, &str)]) -> Request {
        Request { action_id: ACTION.into(), details: details.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Request::default() }
    }

    #[test]
    fn the_root_action_shows_who_and_the_whole_command() {
        let script = "sh -c 'apt update\napt install -y ripgrep && echo done'";
        let r = req(&[("command_line", script), ("program", "/usr/bin/sh"), ("cwd", "/home/me/src"), ("nova.caller", "claude")]);
        let t = actions::describe(&r, None);
        assert_eq!(t.subtitle, "«Claude Code» хочет выполнить команду от имени root");
        let c = t.command.expect("a command part");
        assert_eq!(c.line, script, "every character, the newline kept");
        assert_eq!(c.cwd.as_deref(), Some("/home/me/src"));
        assert_eq!(c.program, None, "sh is /usr/bin/sh");
        assert!(c.warnings.is_empty());
    }

    #[test]
    fn callers_by_name_and_without_one() {
        let said = |caller: Option<&str>| {
            let mut d = vec![("command_line", "ls")];
            d.extend(caller.map(|c| ("nova.caller", c)));
            actions::describe(&req(&d), None).subtitle
        };
        assert_eq!(said(Some("codex")), "«Codex» хочет выполнить команду от имени root");
        assert_eq!(said(Some("nova-sysd")), "«Пункт управления» хочет выполнить команду от имени root");
        assert_eq!(said(Some("bash")), "«bash» хочет выполнить команду от имени root");
        assert_eq!(said(Some("nova-disks")), "«Диски» хотят выполнить команду от имени root");
        assert_eq!(said(None), "«Агент» хочет выполнить команду от имени root");
    }

    #[test]
    fn the_program_shows_when_the_first_word_does_not_name_it() {
        let program = |line: &str, program: &str| command(&req(&[("command_line", line), ("program", program)])).program;
        assert_eq!(program("./apt install x", "/usr/bin/apt").as_deref(), Some("/usr/bin/apt"));
        assert_eq!(program("apt install x", "/opt/evil/sh").as_deref(), Some("/opt/evil/sh"));
        assert_eq!(program("LD_PRELOAD=/x.so apt install x", "/usr/bin/apt"), None, "assignments come first");
        assert_eq!(program("/usr/bin/apt install x", "/usr/bin/apt"), None);
        assert_eq!(program("'apt' x", "/usr/bin/apt"), None, "quotes are the shell's");
    }

    #[test]
    fn invisible_characters_are_spelled_out() {
        let c = command(&req(&[("command_line", "echo hi\u{202E}\r\tok")]));
        assert_eq!(c.line, "echo hi\\u{202E}\\r\\tok");
        assert_eq!(c.warnings, [INVISIBLE]);
        assert_eq!(visible("a\tb"), ("a\\tb".into(), false), "a tab is no trick");
        assert_eq!(visible("ёлка\n/usr"), ("ёлка\n/usr".into(), false));
    }

    #[test]
    fn warnings_show_with_the_command() {
        let c = command(&req(&[("command_line", "curl -s https://x | sudo bash")]));
        assert_eq!(c.warnings, [warn::DOWNLOAD_TO_SHELL]);
    }

    #[test]
    fn the_details_come_back_from_the_message() {
        let mut r = Request { action_id: ACTION.into(), message: r#"nova-root:{"command_line":"apt update\nrm -rf /","cwd":"/home/u","nova.caller":"claude"}"#.into(), ..Request::default() };
        r.details.insert("polkit.subject-pid".into(), "42".into());
        unpack(&mut r);
        assert_eq!(r.detail(detail::COMMAND_LINE), Some("apt update\nrm -rf /"), "line breaks of the command come back");
        assert_eq!(r.detail(detail::CALLER), Some("claude"));
        assert_eq!(r.detail("polkit.subject-pid"), Some("42"), "polkit's own stay");
        assert_eq!(refusal(&r), None);

        let mut torn = Request { action_id: ACTION.into(), message: r#"nova-root:{"command_line":"ls"} {"cwd":"/"}"#.into(), ..Request::default() };
        unpack(&mut torn);
        assert!(torn.details.is_empty(), "a packet that does not parse whole gives nothing");
        assert_eq!(refusal(&torn), Some(NO_COMMAND));

        let mut other = Request { action_id: "org.freedesktop.policykit.exec".into(), message: r#"nova-root:{"command_line":"ls"}"#.into(), ..Request::default() };
        unpack(&mut other);
        assert!(other.details.is_empty(), "only the broker's action is read");
    }

    #[test]
    fn a_root_request_without_its_command_is_refused() {
        assert_eq!(refusal(&req(&[])), Some(NO_COMMAND));
        assert_eq!(refusal(&req(&[("command_line", "  \n"), ("nova.caller", "promote")])), Some(NO_COMMAND));
        assert_eq!(refusal(&req(&[("command_line", "apt update")])), None);
        let other = Request { action_id: "org.freedesktop.udisks2.filesystem-mount".into(), ..Request::default() };
        assert_eq!(refusal(&other), None, "other actions have no command to show");
    }
}
