// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether Telegram is connected for the agents, as Settings → Аккаунты
//! says it: `tg status --json` (`nova_agent::telegram`), the same program
//! the Помощник connects it with, so there is one connection whoever asks.
//! Asked on a thread when the page shows and when the Settings window comes
//! forward while it shows (the person may have connected it in the
//! Помощник meanwhile); nothing runs while the page is closed. The page's
//! glue is `settings_page::accounts`; this is the state it keeps.

use nova_settings::accounts::Telegram;
use smithay::reexports::calloop::RegistrationToken;
use std::sync::mpsc;

/// What tg said last, and an ask under way.
#[derive(Default)]
pub struct Tg {
    said: Telegram,
    rx: Option<mpsc::Receiver<Telegram>>,
    token: Option<RegistrationToken>,
    /// Asked again while an ask was under way: once more after it.
    again: bool,
}

impl Tg {
    pub fn said(&self) -> Telegram {
        self.said.clone()
    }
}

/// What tg's answer means for the page; `None`: tg is not installed.
pub fn said(status: Option<nova_agent::telegram::Status>) -> Telegram {
    let Some(s) = status else { return Telegram::Missing };
    match (s.session, s.user) {
        (true, Some(u)) if !u.name.is_empty() => Telegram::SignedIn(u.name),
        (true, Some(u)) if !u.username.is_empty() => Telegram::SignedIn(format!("@{}", u.username)),
        (true, _) => Telegram::SignedIn(String::new()),
        (false, _) => match s.error {
            Some(why) if !why.trim().is_empty() => Telegram::Silent(why),
            _ => Telegram::SignedOut,
        },
    }
}

impl Tg {
    /// An ask is under way: one more is asked for after it.
    pub fn asking(&mut self) -> bool {
        if self.rx.is_some() {
            self.again = true;
        }
        self.rx.is_some()
    }

    /// The ask started: its channel and wake-up source.
    pub fn start(&mut self, rx: mpsc::Receiver<Telegram>, token: Option<RegistrationToken>) {
        (self.rx, self.token) = (Some(rx), token);
    }

    /// What tg said, if it has: then the wake-up source to remove and
    /// whether to ask once more.
    pub fn take(&mut self) -> Option<(Option<RegistrationToken>, bool)> {
        let said = match self.rx.as_ref()?.try_recv() {
            Ok(said) => said,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Telegram::Silent("tg status: no answer".into()),
        };
        self.said = said;
        self.rx = None;
        Some((self.token.take(), std::mem::take(&mut self.again)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::telegram::{Account, Status};

    #[test]
    fn tg_s_answer_reads_as_the_row() {
        assert_eq!(said(None), Telegram::Missing);
        assert_eq!(said(Some(Status::default())), Telegram::SignedOut);
        let user = |name: &str, username: &str| Some(Account { name: name.into(), username: username.into(), device: String::new() });
        assert_eq!(said(Some(Status { session: true, user: user("владелец", "demo"), ..Default::default() })), Telegram::SignedIn("владелец".into()));
        assert_eq!(said(Some(Status { session: true, user: user("", "demo"), ..Default::default() })), Telegram::SignedIn("@demo".into()));
        assert_eq!(said(Some(Status { error: Some("нет связки ключей".into()), ..Default::default() })), Telegram::Silent("нет связки ключей".into()));
    }
}
