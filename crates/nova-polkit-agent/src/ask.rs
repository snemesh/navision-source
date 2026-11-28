// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--ask`: an agent asks the user for something only the user decides
//! («Не беспокоить», a shortcut, Wi‑Fi off). The compositor starts this
//! process for one request and waits for it to end: the user's answer is
//! its exit status. The window is the password dialog without a password
//! (`Words::ask`), and the agent's hands keep off it as off the password
//! window (the compositor knows this process's pid). No polkit, no helper.

use nova_polkit::{
    actions::Text,
    asker, driver,
    prompt::{Answers, Prompt, View, Words},
    request,
};
use nova_polkit_agent::window::{self, mailbox::Mailbox, mailbox::WindowPrompt};
use std::process::ExitCode;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// The user allowed it.
pub const ALLOWED: u8 = 0;
/// The user declined it, or closed the window.
pub const DECLINED: u8 = 1;

/// What is asked: what the agent wants (`what`: «включить «Не беспокоить»»),
/// one line of what follows from it, and the process the request came from.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Ask {
    pub what: String,
    pub detail: String,
    pub pid: Option<u32>,
}

impl Ask {
    /// The window's words: «Claude Code» хочет …, or «Агент» when the
    /// agent's program is not found above `pid`.
    pub fn view(&self) -> View {
        let who = self.pid.and_then(asker::agent_of).unwrap_or(asker::Asker { name: "Агент".into(), plural: false });
        let subtitle = format!("«{}» {} {}", who.name, who.wants(), self.what);
        let text = Text { subtitle, detail: (!self.detail.is_empty()).then(|| self.detail.clone()), command: None };
        let user = request::user_name(request::my_uid()).unwrap_or_else(|| "user".into());
        View { id: 1, text, words: Words::ask(), user, action_id: String::new() }
    }
}

/// Shows `view` until it is answered: whether the user allowed it.
pub fn shown(view: View) -> bool {
    let mailbox = Arc::new(Mailbox::default());
    let (tx, rx) = driver::channel();
    WindowPrompt(mailbox.clone()).open(view, Answers::new(1, tx));
    let allowed = Arc::new(AtomicBool::new(false));
    {
        let (mailbox, allowed) = (mailbox.clone(), allowed.clone());
        std::thread::spawn(move || {
            // «Разрешить» answers (with an empty secret); «Отмена», Esc and
            // closing the window dismiss. Anything typed is dropped unread.
            let yes = matches!(rx.recv(), Ok(driver::Input::Answer { .. }));
            allowed.store(yes, Ordering::SeqCst);
            mailbox.stop();
        });
    }
    window::serve(mailbox);
    allowed.load(Ordering::SeqCst)
}

/// Asks, and says the answer as the exit status.
pub fn run(ask: &Ask) -> ExitCode {
    let yes = shown(ask.view());
    tracing::info!(what = ask.what, yes, "an agent's ask was answered");
    ExitCode::from(if yes { ALLOWED } else { DECLINED })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_not_found_is_called_an_agent() {
        let ask = Ask { what: "выключить Wi‑Fi".into(), detail: String::new(), pid: Some(u32::MAX) };
        let v = ask.view();
        assert_eq!(v.text.subtitle, "«Агент» хочет выключить Wi‑Fi");
        assert_eq!(v.text.detail, None, "no detail line when none is given");
        assert!(!v.words.password());
    }
}
