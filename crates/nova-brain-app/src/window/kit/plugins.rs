// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Плагины» of «Настроить» in the window: its presses (a plugin's switch,
//! the views, install, the two-press removals, marketplaces), Enter in its
//! fields, claude.ai opened in the browser, and what each control is to a
//! screen reader or an agent.

use super::super::BrainWindow;
use crate::ui::kit::plugins::PluginAction;
use crate::words::kit::plugins as w;
use nova_app::access::{Role, Spec};
use nova_brain::kit::form::Field;
use nova_brain::kit::plugins::View;
use nova_brain::BrainApp;

/// Where claude.ai manages what it syncs to Claude Code: its settings.
pub(super) const ACCOUNT: &str = "https://claude.ai/settings";

/// `url` in the user's browser; a failure is said in the window's status.
pub(super) fn open_url(app: &mut BrainApp, url: &str) {
    if let Err(err) = nova_launch::spawn_reaped(std::process::Command::new("xdg-open").arg(url)) {
        tracing::warn!(%err, url, "cannot open the browser");
        app.status = Some(err.to_string());
    }
}

impl BrainWindow {
    pub(super) fn kit_plugins(&mut self, a: &PluginAction) {
        let app = &mut self.app;
        let armed = app.projects.kit.plugins.armed.take();
        match a {
            PluginAction::Turn(id, on) => app.turn_plugin(id, *on),
            PluginAction::View(v) => {
                app.projects.kit.plugins.view = *v;
                app.projects.kit.scroll = 0.0;
                if *v == View::Catalog {
                    app.want_catalog();
                }
            }
            PluginAction::Install(id) => app.install_plugin(id),
            PluginAction::Uninstall(id) if armed.as_deref() == Some(id) => app.uninstall_plugin(id),
            PluginAction::Uninstall(id) => app.projects.kit.plugins.armed = Some(id.clone()),
            PluginAction::Account => open_url(app, ACCOUNT),
            PluginAction::AddMarket => {
                let source = app.projects.kit.form.text(Field::Market).to_string();
                app.add_market(&source);
            }
            PluginAction::UpdateMarket(name) => app.update_market(name),
            PluginAction::RemoveMarket(name) if armed.as_deref() == Some(format!("market:{name}").as_str()) => app.remove_market(name),
            PluginAction::RemoveMarket(name) => app.projects.kit.plugins.armed = Some(format!("market:{name}")),
        }
    }

    /// Enter in `field` while the tab is shown: a marketplace's address adds it.
    pub(super) fn kit_plugins_enter(&mut self, field: Field) {
        match field {
            Field::Market => self.kit_plugins(&PluginAction::AddMarket),
            Field::Search => self.app.projects.kit.scroll = 0.0,
            _ => {}
        }
    }
}

pub(super) fn spec(app: &BrainApp, a: &PluginAction) -> Spec {
    let p = &app.projects.kit.plugins;
    match a {
        PluginAction::Turn(id, on) => Spec::called(Role::Toggle, w::turn(short(id))).checked(!on),
        PluginAction::View(v) => Spec::called(Role::Toggle, view_name(*v)).checked(p.view == *v),
        PluginAction::Install(id) => Spec::called(Role::Button, w::install_named(short(id))),
        PluginAction::Uninstall(id) => Spec::called(Role::Button, w::remove_named(short(id))),
        PluginAction::Account => Spec::named(Role::Button, w::on_account()),
        PluginAction::AddMarket => Spec::named(Role::Button, w::add_market()),
        PluginAction::UpdateMarket(name) => Spec::called(Role::Button, w::update_named(name)),
        PluginAction::RemoveMarket(name) => Spec::called(Role::Button, w::remove_named(name)),
    }
}

fn short(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

fn view_name(v: View) -> &'static str {
    match v {
        View::Installed => w::installed_view(),
        View::Catalog => w::catalog(),
        View::Markets => w::markets_view(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{tests::window, Launch};
    use super::*;

    #[test]
    fn a_switch_that_turns_it_off_is_on() {
        let (w, _) = window("kit-plugin-spec", &Launch::default());
        assert_eq!(spec(&w.app, &PluginAction::Turn("review@market".into(), false)).checked, Some(true));
    }

    #[test]
    fn removal_takes_a_second_press() {
        let (mut w, _) = window("kit-plugin-remove", &Launch::default());
        w.kit_plugins(&PluginAction::Uninstall("review@market".into()));
        assert_eq!(w.app.projects.kit.plugins.armed.as_deref(), Some("review@market"), "asked first");
        w.kit_plugins(&PluginAction::View(View::Markets));
        assert_eq!(w.app.projects.kit.plugins.armed, None, "another press forgets it");
        w.kit_plugins(&PluginAction::RemoveMarket("t".into()));
        assert_eq!(w.app.projects.kit.plugins.armed.as_deref(), Some("market:t"));
    }
}
