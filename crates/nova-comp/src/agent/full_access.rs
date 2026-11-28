// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Помощник's «Полный доступ к системе» (`nova_root::full`):
//! the switch turns it on or off by one command through `nova-sudo`, so
//! the user allows it with the password in NovaOS's dialog, which shows
//! the command whole. The command waits for the dialog on a thread of its
//! own; what came of it (the flag looked at again) comes back through the
//! event loop. Agents pick it up from their next start.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use smithay::reexports::calloop::channel;

/// Whether full access is on, and a change under way.
pub struct FullAccess {
    on: bool,
    pending: bool,
    news: Option<channel::Sender<Turned>>,
}

/// What a change came to: full access as it is now, and why it did not
/// change, if it did not.
pub struct Turned {
    on: bool,
    why: Option<String>,
}

impl FullAccess {
    /// As the flag says now: one look at `/etc`, at start.
    pub fn new() -> FullAccess {
        FullAccess { on: nova_root::full::on(), pending: false, news: None }
    }

    pub fn view(&self) -> nova_shell_ui::FullAccess {
        nova_shell_ui::FullAccess { on: self.on, pending: self.pending }
    }
}

impl NovaState {
    /// The switch: turn full access `on` or off.
    pub fn set_full_access(&mut self, on: bool) {
        let access = &self.shell.full_access();
        if access.pending || access.on == on {
            return;
        }
        let user = std::env::var("USER").unwrap_or_default();
        let Some(sender) = self.full_access_channel() else { return };
        let spawned = nova_panic::spawn("nova-full-access", move || {
            let why = nova_root::full::switch(on, &user, &nova_launch::sibling(nova_root::SUDO)).err();
            let _ = sender.send(Turned { on: nova_root::full::on(), why });
        });
        match spawned {
            Ok(_) => {
                self.shell.full_access_mut().pending = true;
                self.frame.redraw(Redraw::Settings);
            }
            Err(err) => tracing::warn!(%err, "full access: cannot start the command"),
        }
    }

    fn full_access_turned(&mut self, turned: Turned) {
        let access = self.shell.full_access_mut();
        let was = access.on;
        (access.on, access.pending) = (turned.on, false);
        self.frame.redraw(Redraw::Settings);
        if let Some(why) = &turned.why {
            tracing::warn!(%why, on = turned.on, "full access: the command failed");
        }
        if let Some(text) = said(was, &turned) {
            self.toast(text);
        }
    }

    fn full_access_channel(&mut self) -> Option<channel::Sender<Turned>> {
        if self.shell.full_access().news.is_none() {
            let (sender, news) = channel::channel();
            let inserted = self.loop_handle.insert_source(news, |event, _, state| {
                if let channel::Event::Msg(turned) = event {
                    state.full_access_turned(turned);
                }
            });
            match inserted {
                Ok(_) => self.shell.full_access_mut().news = Some(sender),
                Err(err) => tracing::warn!(error = %err.error, "full access cannot be changed"),
            }
        }
        self.shell.full_access().news.clone()
    }
}

/// What the user is told when a change ends: it changed, or why not.
fn said(was: bool, turned: &Turned) -> Option<String> {
    match (&turned.why, was == turned.on) {
        (Some(why), true) => Some(format!("Полный доступ не изменён: {why}")),
        (_, true) => None,
        (_, false) if turned.on => Some("Полный доступ включён — у агентов с их следующего запуска".into()),
        (_, false) => Some("Полный доступ выключен — у агентов с их следующего запуска".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_hears_what_changed_or_why_not() {
        let turned = |on, why: Option<&str>| Turned { on, why: why.map(str::to_owned) };
        assert!(said(false, &turned(true, None)).unwrap().contains("включён"));
        assert!(said(true, &turned(false, None)).unwrap().contains("выключен"));
        assert_eq!(said(false, &turned(false, Some("отказано"))).unwrap(), "Полный доступ не изменён: отказано", "the dialog said no");
        assert!(said(false, &turned(true, Some("odd"))).unwrap().contains("включён"), "what the flag says wins");
        assert_eq!(said(true, &turned(true, None)), None);
    }
}
