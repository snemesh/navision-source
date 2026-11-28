// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Installing the phone's root authority from Settings → Телефон: `scripts/install-phone` of the release this window
//! runs from, through `nova-sudo` — NovaOS's password window shows the command and asks the owner; the password never
//! passes through here. Runs on the page's worker for as long as it takes (the window waits for the person, the script
//! for `systemctl`): nothing cuts it. The script keeps an existing key, registry and owner state, so a repeat changes
//! no pairing.
use std::{
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Checks only: the command run instead of `nova-sudo …/install-phone`, in words (`scripts/check-phone-install`).
pub const INSTALL_ENV: &str = "NOVA_PHONE_INSTALL";

/// How an install ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    Done,
    /// The person closed the password window: nothing was changed.
    Cancelled,
    /// It did not start or the script failed: why, in the person's words.
    Failed(String),
}

/// `scripts/install-phone` of the release `exe` belongs to: `<release>/target/release/<exe>` → `<release>/scripts`.
fn script_of(exe: &Path) -> Option<PathBuf> {
    Some(exe.parent()?.parent()?.parent()?.join("scripts/install-phone"))
}

/// The command to run: a check's stand-in, else `nova-sudo` and the release's script.
fn argv() -> Result<Vec<OsString>, String> {
    if let Some(words) = std::env::var(INSTALL_ENV).ok().filter(|v| !v.trim().is_empty()) {
        return Ok(nova_launch::words(&words).into_iter().map(Into::into).collect());
    }
    let exe = std::env::current_exe().map_err(|e| format!("не найдена папка NovaOS: {e}"))?;
    let script = script_of(&exe).filter(|s| s.is_file()).ok_or("в этой сборке NovaOS нет scripts/install-phone")?;
    let sudo = nova_launch::beside(nova_root::SUDO).ok_or("нет nova-sudo, чтобы спросить пароль администратора")?;
    Ok(vec![sudo.into(), script.into()])
}

/// Runs the install to its end; its output goes to the log.
pub fn run() -> Installed {
    let argv = match argv() {
        Ok(a) => a,
        Err(why) => return Installed::Failed(why),
    };
    tracing::info!(target: "phone", argv = ?argv, "settings: installing the phone service");
    let (mut reader, writer) = match std::io::pipe() {
        Ok(p) => p,
        Err(e) => return Installed::Failed(format!("установка не запустилась: {e}")),
    };
    let child = writer.try_clone().and_then(|err| Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(writer).stderr(err).spawn());
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return Installed::Failed(format!("установка не запустилась: {e}")),
    };
    let mut out = String::new();
    let _ = reader.read_to_string(&mut out);
    let ok = child.wait().is_ok_and(|s| s.success());
    tracing::info!(target: "phone", ok, output = %out.trim(), "settings: phone service install ended");
    ended(ok, &out)
}

/// How a run with this exit and output ended, as the person reads it.
pub fn ended(ok: bool, out: &str) -> Installed {
    if ok {
        return Installed::Done;
    }
    let last = out.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default();
    match last.strip_prefix("nova-sudo:").map(str::trim) {
        Some(refused) if refused.starts_with("отказано") => Installed::Cancelled,
        Some(e) if e.contains("nova-rootd") => Installed::Failed("нужен брокер root: sudo scripts/install-root".into()),
        Some(e) => Installed::Failed(e.to_string()),
        None if last.is_empty() => Installed::Failed("установка завершилась с ошибкой без объяснения".into()),
        None => Installed::Failed(last.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_the_releases_own() {
        let exe = Path::new("/usr/lib/novaos/releases/6a654bb/target/release/nova-settings");
        assert_eq!(script_of(exe), Some(PathBuf::from("/usr/lib/novaos/releases/6a654bb/scripts/install-phone")));
    }

    #[test]
    fn a_closed_password_window_is_a_cancel_and_anything_else_says_why() {
        assert_eq!(ended(true, "Готово: служба телефона установлена"), Installed::Done);
        assert_eq!(ended(false, "nova-sudo: отказано\n"), Installed::Cancelled);
        assert_eq!(ended(false, "nova-sudo: nova-rootd не установлен — выполните sudo scripts/install-root"),
            Installed::Failed("нужен брокер root: sudo scripts/install-root".into()));
        assert_eq!(ended(false, "install: cannot create\nСначала соберите службу: cargo build\n\n"), Installed::Failed("Сначала соберите службу: cargo build".into()));
        assert!(matches!(ended(false, ""), Installed::Failed(why) if why.contains("без объяснения")));
    }
}
