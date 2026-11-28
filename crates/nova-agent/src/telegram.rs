// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Telegram as the agents reach it: `tg` (demo-knowledge's `telegram/`), an
//! MCP server and a program of its own on this computer. Whether it is
//! connected is `tg status --json`'s one line ([`Status`]); the Помощник's
//! «Подключения» connects it (`nova-brain`'s `kit::connect`), Settings →
//! Аккаунты says it ([`ask_status`]). The session and every secret stay in
//! tg and the keyring: one connection, whoever asks.

use serde::Deserialize;
use std::{path::PathBuf, process::Command, time::Duration};

/// The account connected.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Account {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub username: String,
    /// What the service's list of devices calls this computer.
    #[serde(default)]
    pub device: String,
}

/// Whether a service is connected here, as `tg status --json` says it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Status {
    /// The app key is in the keyring (connecting again needs only the QR code).
    #[serde(default)]
    pub app_keys: bool,
    /// A session is there and the service took it.
    #[serde(default)]
    pub session: bool,
    #[serde(default)]
    pub user: Option<Account>,
    /// Voice messages can be turned into text (a Soniox key is there).
    #[serde(default)]
    pub voice: bool,
    /// Why it could not be told (the keyring, the network).
    #[serde(default)]
    pub error: Option<String>,
    /// What agents may do, by action (`read`, `send`…): `allow`, `ask` or
    /// `deny`. Shown; only the person changes it, with `tg policy`.
    #[serde(default)]
    pub policy: std::collections::BTreeMap<String, String>,
}

/// `tg status --json`'s line; a line it cannot read is said as an error.
pub fn status(line: &str) -> Status {
    serde_json::from_str(line.trim()).unwrap_or_else(|e| Status { error: Some(format!("tg status: {e}")), ..Status::default() })
}

/// The program, when installed: `~/.local/bin/tg`, where
/// `telegram/install.sh` links it, else the `PATH`.
pub fn program() -> Option<PathBuf> {
    let linked = Some(nova_paths::xdg::home().join(".local/bin/tg")).filter(|p| p.is_file());
    linked.or_else(|| crate::detect::find_program("tg"))
}

/// How long `tg status` may take to answer its one line.
/// Why: tg starts Python, reads its secrets from the keyring (`secret-tool`) and asks Telegram whether the
/// session is alive — a few seconds on a loaded machine; but with the keyring locked and its prompt closed
/// `secret-tool` waits for ever, and Settings → Аккаунты said «Проверяю…» for ever with it, taking no new
/// ask (#2254). What it cuts: a tg that has not answered by then is killed with all it started; a status
/// leaves nothing half done. Who sees it: the Telegram line says tg did not answer and what to check, and
/// the page's next ask (opening it again, «Обновить») asks tg anew.
const STATUS_LIMIT: Duration = Duration::from_secs(30);

/// Ask tg whether it is connected: `None` when it is not installed. Blocks
/// for as long as tg takes (it may ask Telegram whether the session is
/// alive), at most [`STATUS_LIMIT`]: called on a thread — the page that
/// asks says «Проверяю…» until it answers.
pub fn ask_status() -> Option<Status> {
    let mut tg = Command::new(program()?);
    tg.args(["status", "--json"]);
    Some(status_of(tg, STATUS_LIMIT))
}

/// What `tg` (`tg status --json`, or a stand-in in a test) says, waited for at most `limit`.
fn status_of(tg: Command, limit: Duration) -> Status {
    let failed = |why: String| Status { error: Some(why), ..Status::default() };
    let out = match nova_child::probe::output(tg, limit) {
        Ok(out) => out,
        Err(nova_child::probe::Error::TimedOut(waited)) => {
            return failed(crate::words::accounts::tg_silent(&waited.as_secs().to_string()).to_string());
        }
        Err(e) => return failed(e.to_string()),
    };
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        return failed(said.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("tg status failed").to_string());
    }
    status(String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_what_tg_says() {
        let s = status(r#"{"app_keys": true, "session": true, "user": {"name": "владелец", "username": "demo"}, "voice": true, "policy": {"send": "ask"}}"#);
        assert!(s.app_keys && s.session && s.voice);
        assert_eq!(s.policy.get("send").map(String::as_str), Some("ask"));
        assert_eq!(s.user.unwrap().username, "demo");
        assert!(status("Traceback …").error.is_some());
    }

    /// #2254: a tg that never answers (its `secret-tool` waiting at a locked keyring) is given up at the
    /// limit, and the page is told it did not answer instead of waiting with it for ever.
    #[test]
    fn a_tg_that_never_answers_is_given_up_at_the_limit() {
        let mut tg = Command::new("sh");
        tg.args(["-c", "sleep 600"]);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || drop(tx.send(status_of(tg, Duration::from_millis(300)))));
        let said = rx.recv_timeout(Duration::from_secs(60)).expect("the asking thread is not held by a silent tg");
        assert_eq!(said.error, Some(crate::words::accounts::tg_silent("0").to_string()));
        assert!(!said.session);
    }

    /// An answer in time is read as before: the last line of stdout, or the last words of stderr.
    #[test]
    fn an_answer_in_time_is_read() {
        let mut tg = Command::new("sh");
        tg.args(["-c", r#"echo warming; echo '{"session": true}'"#]);
        assert!(status_of(tg, Duration::from_secs(60)).session);
        let mut tg = Command::new("sh");
        tg.args(["-c", "echo 'KeyringError: locked' >&2; exit 3"]);
        assert_eq!(status_of(tg, Duration::from_secs(60)).error.as_deref(), Some("KeyringError: locked"));
    }
}
