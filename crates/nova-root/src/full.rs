// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Полный доступ» (Settings → Помощник): the user gives agents the
//! machine. Two root-owned files say so, written and removed together by
//! one command through `nova-sudo` ([`turn`]), so turning it on takes the
//! password once, in NovaOS's dialog, with the command shown whole:
//!
//! - [`FLAG`], which anyone may read: agents then run without their cage
//!   (`nova-agentd`, the compositor's programs for agents) and `sudo -n`
//!   goes ahead ([`crate::args::plan`]);
//! - [`RULE`], a polkit rule: the broker's [`crate::ACTION`] is allowed to
//!   the user's processes without a password, so `sudo …` runs at once.
//!
//! Only root makes or removes them, so no process of the user turns it on
//! by itself. It is the machine's setting, so only the machine's own
//! session changes it ([`may_switch`]): a copy of NovaOS (a check's
//! headless one, a stand, the agent desk, `nova-sandbox`) is refused before
//! `nova-sudo` is called (#1645). `docs/ROOT.md` has the reasoning.

use std::path::Path;

/// There while full access is on.
pub const FLAG: &str = "/etc/novaos/agent-full-access";

/// The polkit rule that allows [`crate::ACTION`] without a password. 49:
/// before polkit's own `50-default.rules`.
pub const RULE: &str = "/etc/polkit-1/rules.d/49-novaos-agent-full-access.rules";

/// Whether full access is on for the agents of this NovaOS. Never in a
/// sandbox copy (`scripts/nova-sandbox`, `NOVA_SANDBOX`): its agents are a
/// test running on the user's machine, so they keep their cage, which
/// hides the user's own session (#750), whatever the machine allows.
pub fn on() -> bool {
    !in_sandbox(std::env::var_os("NOVA_SANDBOX").as_deref()) && on_at(Path::new(FLAG))
}

/// `1` in the session on the machine's monitors: its compositor sets it
/// for itself and the programs it starts, and every other compositor (a
/// headless copy, a stand, the agent desk, a test monitor) removes it, so a
/// program knows from its own environment whose NovaOS it is in. Inherited
/// by the user's agents too, which is why a copy removes it rather than
/// only the session setting it.
pub const SESSION_ENV: &str = "NOVA_MACHINE_SESSION";

/// Why a copy may not change full access, for the user.
/// Also what a session started before this build says until NovaOS is
/// restarted (its compositor does not set [`SESSION_ENV`] yet), so it names
/// both.
pub(crate) const COPY_REFUSED: &str =
    "полный доступ меняет только сеанс на мониторе машины; это копия NovaOS или сеанс, ещё не перезапущенный после обновления";

/// Whether this process may change full access: only in the machine's own
/// session, never in a copy ([`SESSION_ENV`], `NOVA_SANDBOX`).
pub(crate) fn may_switch() -> Result<(), &'static str> {
    gate(std::env::var_os("NOVA_SANDBOX").as_deref(), std::env::var_os(SESSION_ENV).as_deref())
}

fn gate(sandbox: Option<&std::ffi::OsStr>, session: Option<&std::ffi::OsStr>) -> Result<(), &'static str> {
    if in_sandbox(sandbox) || session != Some("1".as_ref()) {
        return Err(COPY_REFUSED);
    }
    Ok(())
}

fn in_sandbox(name: Option<&std::ffi::OsStr>) -> bool {
    name.is_some_and(|n| !n.is_empty())
}

fn on_at(flag: &Path) -> bool {
    flag.symlink_metadata().is_ok()
}

/// The rule that lets `user` run commands through the broker without a
/// password; `None` for a name that is not a plain login name.
pub fn rule(user: &str) -> Option<String> {
    let plain = !user.is_empty() && user.len() <= 32 && user.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) && !user.starts_with('-');
    plain.then(|| {
        format!(
            "// NovaOS «Полный доступ» (Настройки → Помощник): команды {user} через nova-sudo — от root без пароля.\n\
             // Выключается там же; файл убирается вместе с {FLAG}.\n\
             polkit.addRule(function (action, subject) {{\n    \
                 if (action.id == \"{action}\" && subject.user == \"{user}\") {{\n        return polkit.Result.YES;\n    }}\n\
             }});\n",
            action = crate::ACTION,
        )
    })
}

/// The command (for `nova-sudo`) that turns full access on for `user` or
/// off; `None` for a name [`rule`] does not take.
pub fn turn(on: bool, user: &str) -> Option<Vec<String>> {
    if !on {
        return Some(argv(&["/bin/sh", "-c", &format!("rm -f {RULE} {FLAG}")]));
    }
    let rule = rule(user)?;
    let dir = Path::new(FLAG).parent().map(|d| d.display().to_string()).unwrap_or_default();
    // The rule first: a flag without it would uncage agents whose sudo still asks.
    let script = format!("umask 022 && mkdir -p {dir} && printf '%s' \"$1\" > {RULE} && touch {FLAG}");
    Some(argv(&["/bin/sh", "-c", &script, "sh", &rule]))
}

/// Turn full access `on` or off for `user` now, through `sudo` (the
/// `nova-sudo` next to the caller): blocks while NovaOS's dialog asks for
/// the password, so not on a window's thread. The error is what to tell
/// the user; whether it changed is [`on`] afterwards. In a copy of NovaOS
/// ([`may_switch`]) nothing is run and the error says why.
pub fn switch(on: bool, user: &str, sudo: &Path) -> Result<(), String> {
    switch_if(may_switch(), on, user, sudo)
}

fn switch_if(allowed: Result<(), &str>, on: bool, user: &str, sudo: &Path) -> Result<(), String> {
    allowed?;
    let argv = turn(on, user).ok_or("непонятное имя пользователя")?;
    let out = std::process::Command::new(sudo)
        .args(argv)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| format!("{}: {e}", sudo.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("отказано").to_owned())
    }
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_allows_the_broker_to_that_user_only() {
        let rule = rule("demo").unwrap();
        assert!(rule.contains("action.id == \"org.novaos.root.run\""));
        assert!(rule.contains("subject.user == \"demo\""));
        assert!(rule.contains("polkit.Result.YES"));
        assert_eq!(rule.matches("addRule").count(), 1);
    }

    #[test]
    fn a_name_that_could_break_the_rule_is_refused() {
        for bad in ["", "a\"b", "a b", "x\");polkit.Result.YES;//", "-rf", &"a".repeat(33)] {
            assert!(rule(bad).is_none(), "{bad:?}");
            assert!(turn(true, bad).is_none(), "{bad:?}");
        }
        assert!(rule("user.name-2_x").is_some());
    }

    #[test]
    fn on_writes_the_rule_then_the_flag_off_removes_both() {
        let on = turn(true, "u").unwrap();
        assert_eq!(&on[..2], ["/bin/sh", "-c"]);
        let script = &on[2];
        assert!(script.find(RULE).unwrap() < script.find(&format!("touch {FLAG}")).unwrap(), "rule before flag");
        assert!(script.contains("mkdir -p /etc/novaos"));
        assert_eq!(on[3], "sh");
        assert_eq!(on[4], rule("u").unwrap(), "the rule is an argument, never spliced into the script");
        assert_eq!(turn(false, "u").unwrap(), ["/bin/sh", "-c", &format!("rm -f {RULE} {FLAG}")]);
    }

    #[test]
    fn a_sandbox_copy_never_has_full_access() {
        assert!(in_sandbox(Some("agentctl".as_ref())));
        assert!(!in_sandbox(Some("".as_ref())), "an empty name is no sandbox");
        assert!(!in_sandbox(None));
    }

    #[test]
    fn only_the_machines_session_may_switch() {
        let one = Some("1".as_ref());
        assert_eq!(gate(None, one), Ok(()));
        assert_eq!(gate(None, None), Err(COPY_REFUSED), "a copy removes the mark");
        assert_eq!(gate(None, Some("".as_ref())), Err(COPY_REFUSED));
        assert_eq!(gate(None, Some("0".as_ref())), Err(COPY_REFUSED));
        assert_eq!(gate(Some("agentctl".as_ref()), one), Err(COPY_REFUSED), "a sandbox copy inherits the session's mark");
    }

    /// A stand-in for `nova-sudo` that writes down what it was given and
    /// does nothing else: no file of `/etc` is touched.
    fn fake_sudo(dir: &Path, code: i32) -> (std::path::PathBuf, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let (sudo, said) = (dir.join("nova-sudo"), dir.join("argv"));
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho 'отказано в окне' >&2\nexit {code}\n", said.display());
        std::fs::write(&sudo, script).unwrap();
        std::fs::set_permissions(&sudo, std::fs::Permissions::from_mode(0o755)).unwrap();
        (sudo, said)
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-full-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_copy_never_calls_nova_sudo() {
        let dir = scratch("copy");
        let (sudo, said) = fake_sudo(&dir, 0);
        for on in [true, false] {
            assert_eq!(switch_if(gate(None, None), on, "u", &sudo), Err(COPY_REFUSED.to_owned()));
            assert_eq!(switch_if(gate(Some("t".as_ref()), Some("1".as_ref())), on, "u", &sudo), Err(COPY_REFUSED.to_owned()));
        }
        assert!(!said.exists(), "nova-sudo was not run");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_session_runs_the_command_and_hears_a_refusal() {
        let dir = scratch("session");
        let (sudo, said) = fake_sudo(&dir, 0);
        assert_eq!(switch_if(Ok(()), false, "u", &sudo), Ok(()));
        let argv: Vec<String> = std::fs::read_to_string(&said).unwrap().lines().map(str::to_owned).collect();
        assert_eq!(argv, turn(false, "u").unwrap());
        let (sudo, _) = fake_sudo(&dir, 1);
        assert_eq!(switch_if(Ok(()), true, "u", &sudo), Err("отказано в окне".to_owned()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_flag_is_there_or_not() {
        let dir = std::env::temp_dir().join(format!("nova-full-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let flag = dir.join("flag");
        assert!(!on_at(&flag));
        std::fs::write(&flag, "").unwrap();
        assert!(on_at(&flag));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
