// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «MCP-серверы» of «Настроить» in the window: its presses (sign in and
//! cancel, reconnect, on and off, the two-press removal, the form), Enter
//! in the form's fields, claude.ai and the sign-in's address opened in the
//! browser, and what each control is to a screen reader or an agent.

use super::super::BrainWindow;
use super::plugins::open_url;
use crate::ui::kit::servers::{scope_name, ServerAction};
use crate::words::kit::servers as w;
use nova_app::access::{Role, Spec};
use nova_brain::kit::form::Field;
use nova_brain::BrainApp;

/// Where claude.ai's connectors (Gmail, Calendar…) are set up.
const CONNECTORS: &str = "https://claude.ai/settings/connectors";

impl BrainWindow {
    pub(super) fn kit_servers(&mut self, a: &ServerAction) {
        let app = &mut self.app;
        let armed = app.projects.kit.servers.armed.take();
        match a {
            ServerAction::Login(name) => app.server_login(name),
            ServerAction::CancelLogin => app.server_login_cancel(),
            ServerAction::OpenAddress => {
                if let Some(at) = app.projects.kit.servers.signing().and_then(|s| s.address.clone()) {
                    open_url(app, &at);
                }
            }
            ServerAction::Reconnect(name) => app.server_reconnect(name),
            ServerAction::Turn(name, on) => app.server_turn(name, *on),
            ServerAction::Remove(name) if armed.as_deref() == Some(name) => app.server_remove(name),
            ServerAction::Remove(name) => app.projects.kit.servers.armed = Some(name.clone()),
            ServerAction::Account => open_url(app, CONNECTORS),
            ServerAction::Refresh => app.kit_servers_check(),
            ServerAction::Adding(open) => {
                app.projects.kit.servers.adding = *open;
                app.projects.kit.form.focus_on(open.then_some(Field::ServerName));
            }
            ServerAction::Scope(s) => app.projects.kit.servers.scope = *s,
            ServerAction::Sse(on) => app.projects.kit.servers.sse = *on,
            ServerAction::Add => app.server_add(),
        }
    }

    /// Enter in `field` while the tab is shown: the form goes to its next field, the last adds.
    pub(super) fn kit_servers_enter(&mut self, field: Field) {
        let form = &mut self.app.projects.kit.form;
        match field {
            Field::ServerName => form.focus_on(Some(Field::ServerHow)),
            Field::ServerHow | Field::ServerEnv => self.app.server_add(),
            _ => {}
        }
    }
}

pub(super) fn spec(app: &BrainApp, a: &ServerAction) -> Spec {
    let s = &app.projects.kit.servers;
    match a {
        ServerAction::Login(name) => Spec::called(Role::Button, w::sign_in_named(name)),
        ServerAction::CancelLogin => Spec::named(Role::Button, w::cancel()),
        ServerAction::OpenAddress => Spec::named(Role::Button, w::open_address()),
        ServerAction::Reconnect(name) => Spec::called(Role::Button, w::reconnect_named(name)),
        ServerAction::Turn(name, on) => Spec::called(Role::Toggle, w::turn_named(name)).checked(!on),
        ServerAction::Remove(name) => Spec::called(Role::Button, w::remove_named(name)),
        ServerAction::Account => Spec::named(Role::Button, w::account_connectors()),
        ServerAction::Refresh => Spec::named(Role::Button, w::refresh()),
        ServerAction::Adding(_) => Spec::named(Role::Button, w::add_server()).checked(s.adding),
        ServerAction::Scope(scope) => Spec::named(Role::Toggle, scope_name(*scope)).checked(s.scope == *scope),
        ServerAction::Sse(_) => Spec::named(Role::Toggle, w::sse()).checked(s.sse),
        ServerAction::Add => Spec::named(Role::Button, w::add()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{tests::window, Launch};
    use super::*;

    #[test]
    fn removal_takes_a_second_press_and_the_form_takes_the_keyboard() {
        let (mut w, _) = window("kit-server-act", &Launch::default());
        w.kit_servers(&ServerAction::Remove("db".into()));
        assert_eq!(w.app.projects.kit.servers.armed.as_deref(), Some("db"), "asked first");
        w.kit_servers(&ServerAction::Adding(true));
        assert_eq!(w.app.projects.kit.servers.armed, None);
        assert_eq!(w.app.projects.kit.form.focus(), Some(Field::ServerName));
        w.kit_servers_enter(Field::ServerName);
        assert_eq!(w.app.projects.kit.form.focus(), Some(Field::ServerHow), "Enter goes on to the command");
        assert_eq!(spec(&w.app, &ServerAction::Turn("x".into(), false)).checked, Some(true));
    }
}
