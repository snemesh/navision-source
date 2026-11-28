// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Помощник's settings → Контекст: the user's limit and «Автосжатие»
//! (kept in `role_models.context`, read by `nova-agentd` as each agent
//! starts, `nova_agent::window`), the window each role works in now —
//! the least of its model's and the limit — and the window of each of the
//! user's own model servers, as it said it or set by hand.

use super::Page;
use crate::agent::assistant::ModelRole;
use crate::state::NovaState;
use nova_agent::window::{self, Model};
use nova_settings::context::{RoleWindow, ServerWindow};
use nova_settings::{ContextAction, ContextModel, SectionModel};
use nova_system::SystemState;

pub(super) struct Context;

/// The roles whose window is shown, with their names.
const ROLES: [(ModelRole, &str); 3] = [(ModelRole::Chats, "Чаты"), (ModelRole::Dispatcher, "Диспетчер"), (ModelRole::Tasks, "Задачи")];
const AS_MODEL: &str = "Как у модели";
const AS_SERVER: &str = "Как скажет сервер";

impl Page for Context {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        state.context_model().into()
    }
    fn shown(&self, state: &mut NovaState) {
        state.check_assistants();
        state.show_servers();
        let models = ROLES.iter().map(|(r, _)| (state.role_provider(*r), state.role_model_id(*r))).collect();
        state.look_windows(models);
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.assistants.windows_mut().menu = None;
        state.leave_servers();
    }
}

/// Tokens as Settings writes them: «200 тыс.», «1 млн», «1,5 млн».
fn tokens(n: u64) -> String {
    match n {
        n if n >= 1_000_000 => {
            let m = n as f64 / 1e6;
            let s = if m.fract().abs() < 0.05 { format!("{m:.0}") } else { format!("{m:.1}").replace('.', ",") };
            format!("{s} млн")
        }
        // A server's window in powers of two reads as people call it: 131 072 is «128 тыс.».
        n if n >= 1_024 && n % 1_024 == 0 => format!("{} тыс.", n / 1_024),
        n if n >= 1_000 => format!("{} тыс.", n / 1_000),
        n => n.to_string(),
    }
}

/// What a role works in, in words: its model's window (`model`, none: not
/// known), the user's `limit`, on its own server or not.
fn line(model: Option<Model>, limit: Option<u64>, own: bool) -> String {
    let Some(w) = window::effective(model.map(|m| m.tokens), limit, own) else {
        return match limit {
            Some(l) => format!("Не больше {} · окно модели узнаем с первым ответом", tokens(l)),
            None => "Как у модели · окно узнаем с первым ответом".into(),
        };
    };
    let held = model.map_or(0, |m| m.tokens);
    match () {
        _ if w.guessed => format!("{} · сервер не сказал окно, считаю осторожно", tokens(w.tokens)),
        _ if w.limited => format!("{} из {}", tokens(w.tokens), tokens(held)),
        _ if limit.is_some_and(|l| l > held) => format!("{} · модель держит меньше предела", tokens(w.tokens)),
        _ => format!("{} · окно модели", tokens(w.tokens)),
    }
}

/// The limit's items: «Как у модели» and the presets, a preset past what
/// the chats' model holds saying so.
fn limits(chats: Option<u64>) -> Vec<String> {
    let mut items = vec![AS_MODEL.to_string()];
    items.extend(window::PRESETS.iter().map(|&p| match window::beyond(p, chats) {
        true => format!("{} · модель держит {}", tokens(p), tokens(chats.unwrap_or(0))),
        false => tokens(p),
    }));
    items
}

impl NovaState {
    /// Контекст shown: read the windows of the roles' models on a thread.
    fn look_windows(&mut self, models: Vec<(nova_agent::Provider, Option<String>)>) {
        if self.assistants.windows().reading() {
            return;
        }
        let (wake, token) = self.loop_waker("windows");
        if let Err(Some(token)) = self.assistants.windows_mut().read(models, wake, token) {
            self.loop_handle.remove(token);
        }
    }

    /// Take in what the thread read.
    pub fn windows_tick(&mut self) {
        let (token, got) = self.assistants.windows_mut().take();
        if let Some(token) = token {
            self.loop_handle.remove(token);
        }
        if got {
            self.frame.redraw(crate::frame::clock::Redraw::Agents);
        }
    }

    /// The model id `role` runs (none: its default).
    pub(super) fn role_model_id(&self, role: ModelRole) -> Option<String> {
        let (list, at) = self.assistant_models(role);
        list.into_iter().nth(at).and_then(|(id, _)| id)
    }

    /// The window `role`'s model holds as known now, and whether it runs on the user's own server.
    fn role_window(&self, role: ModelRole) -> (Option<Model>, bool) {
        let prefs = &self.settings.role_models().context;
        match self.role_agent(role).and_then(|a| a.profile) {
            Some(name) => {
                let served = self.servers.rows().iter().find(|s| s.name == name).and_then(|s| s.window);
                (window::of_server(served, prefs.servers.get(&name).copied()), true)
            }
            None => (self.assistants.windows().of(self.role_provider(role), self.role_model_id(role).as_deref()), false),
        }
    }

    fn context_model(&self) -> ContextModel {
        let prefs = &self.settings.role_models().context;
        let roles: Vec<RoleWindow> = ROLES
            .iter()
            .map(|(role, name)| {
                let (list, at) = self.assistant_models(*role);
                let label = list.get(at).map(|(_, l)| l.clone()).unwrap_or_default();
                let (model, own) = self.role_window(*role);
                RoleWindow { title: format!("{name} · {label}"), line: line(model, prefs.limit, own) }
            })
            .collect();
        let chats = self.role_window(ModelRole::Chats);
        let limit = prefs.limit.and_then(|l| window::PRESETS.iter().position(|&p| p == l)).map_or(0, |i| i + 1);
        let servers = self
            .servers
            .rows()
            .iter()
            .map(|s| {
                let set = prefs.servers.get(&s.name).copied();
                // Set here or on the profile's form: the least holds ([`window::of_server`]).
                let least = [set, s.set].into_iter().flatten().min();
                let line = match (s.window, least) {
                    (Some(w), Some(u)) if u < w => format!("Задано вами {} · сервер держит {}", tokens(u), tokens(w)),
                    (Some(w), _) => format!("{} · сказал сервер", tokens(w)),
                    (None, Some(u)) => format!("Задано вами {} · сервер окна не сказал", tokens(u)),
                    (None, None) => format!("Окно неизвестно · считаю {}", tokens(window::UNTOLD_SERVER)),
                };
                let mut items = vec![AS_SERVER.to_string()];
                items.extend(window::SERVER_PRESETS.iter().map(|&t| tokens(t)));
                let chosen = set.and_then(|u| window::SERVER_PRESETS.iter().position(|&t| t == u)).map_or(0, |i| i + 1);
                ServerWindow { name: s.name.clone(), line, items, chosen }
            })
            .collect();
        let limit_note = "Сколько разговора держит чат или задача; окно каждой роли — ниже".to_string();
        let menu = self.assistants.windows().menu;
        ContextModel { limits: limits(chats.0.map(|m| m.tokens)), limit, limit_note, auto: !prefs.auto_off, roles, servers, menu }
    }
}

pub(super) fn act(state: &mut NovaState, a: ContextAction) {
    match a {
        ContextAction::Menu(menu) => {
            let w = state.assistants.windows_mut();
            w.menu = (w.menu != Some(menu)).then_some(menu);
        }
        ContextAction::CloseMenu => state.assistants.windows_mut().menu = None,
        ContextAction::Limit(at) => {
            state.assistants.windows_mut().menu = None;
            state.settings.role_models_mut().context.limit = at.checked_sub(1).and_then(|i| window::PRESETS.get(i).copied());
            state.settings.save();
        }
        ContextAction::Auto(on) => {
            state.settings.role_models_mut().context.auto_off = !on;
            state.settings.save();
        }
        ContextAction::Server(i, at) => {
            state.assistants.windows_mut().menu = None;
            let Some(name) = state.servers.rows().get(i).map(|s| s.name.clone()) else { return };
            let servers = &mut state.settings.role_models_mut().context.servers;
            match at.checked_sub(1).and_then(|i| window::SERVER_PRESETS.get(i).copied()) {
                Some(tokens) => servers.insert(name, tokens),
                None => servers.remove(&name),
            };
            state.settings.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::window::Source;

    fn held(tokens: u64) -> Option<Model> {
        Some(Model { tokens, from: Source::Cli })
    }

    #[test]
    fn each_role_says_the_window_it_works_in() {
        assert_eq!(line(held(1_000_000), Some(600_000), false), "600 тыс. из 1 млн");
        assert_eq!(line(held(200_000), Some(600_000), false), "200 тыс. · модель держит меньше предела");
        assert_eq!(line(held(1_000_000), None, false), "1 млн · окно модели");
        assert_eq!(line(None, Some(600_000), false), "Не больше 600 тыс. · окно модели узнаем с первым ответом");
        assert_eq!(line(Some(Model { tokens: 131_072, from: Source::Server }), Some(800_000), true), "128 тыс. · модель держит меньше предела");
        assert_eq!(line(Some(Model { tokens: 131_072, from: Source::Server }), None, true), "128 тыс. · окно модели");
        assert_eq!(line(None, Some(800_000), true), "32 тыс. · сервер не сказал окно, считаю осторожно");
    }

    #[test]
    fn presets_past_the_chats_model_say_what_it_holds() {
        let items = limits(Some(200_000));
        assert_eq!(items[0], AS_MODEL);
        assert_eq!(items[1], "200 тыс.");
        assert_eq!(items[3], "600 тыс. · модель держит 200 тыс.");
        assert_eq!(limits(None)[4], "800 тыс.", "not known: offered as they are");
        assert_eq!(tokens(1_500_000), "1,5 млн");
        assert_eq!(tokens(475_000), "475 тыс.");
        assert_eq!((tokens(131_072), tokens(65_536), tokens(32_768)), ("128 тыс.".into(), "64 тыс.".into(), "32 тыс.".into()));
    }
}
