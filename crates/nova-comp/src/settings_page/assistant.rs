// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Помощник: the subscription, each role's model and effort,
//! autonomy, the language it speaks and full access (`crate::agent::assistant`, `crate::agent::full_access`),
//! «Охрана» and «Продолжать после лимита» (kept beside the roles' models, read by `nova-agentd`). Beside
//! it the sections of the Помощник's own window: «Роли» ([`Roles`]): each
//! role's agent and fallback (`nova_agent::role_agents`), model and effort,
//! from the agents «Агенты» lists; «Лимиты», «Поведение» and
//! «Безопасность», whose controls are this page's; «Итог чата»
//! ([`Summary`]): the user's own text of «Итог», typed into a field of
//! Settings (`nova_voice_shell`'s fields, as «Манера речи») and kept in
//! `role_models.summary_prompt` as the field lets go — only a change of
//! the user's: blank, or the built-in text as it is, keeps none. «Внешний
//! вид» ([`look`]): how the window reads the conversation.

use super::Page;
use crate::agent::agent_rows::Target;
use crate::agent::assistant::ModelRole;
use crate::state::NovaState;
use nova_agent::{
    role_agents::{AgentRef, AgentRole},
    Provider,
};
use nova_settings::roles::{Choice, RoleRow};
use nova_settings::assistant_pages::LimitRow;
use nova_settings::{BehaviorModel, FieldId, LimitsModel, SecurityModel, SummaryModel};
use nova_settings::{RolePick, RolesAction, RolesModel, SectionModel};
use nova_shell_ui::settings::{AssistantAction, AssistantModel, RoleModel};
use nova_system::SystemState;

pub(super) struct Assistant;

impl Page for Assistant {
    fn model(&self, state: &NovaState, _system: &nova_system::SystemState) -> SectionModel {
        let names = |(list, chosen): (Vec<(Option<String>, String)>, usize)| (list.into_iter().map(|(_, label)| label).collect::<Vec<String>>(), chosen);
        let roles = ModelRole::ALL
            .into_iter()
            .map(|r| {
                let ((models, model), (efforts, effort)) = (names(state.assistant_models(r)), names(state.assistant_efforts(r)));
                RoleModel { models, model, efforts, effort }
            })
            .collect();
        AssistantModel {
            assistant: state.settings.assistant(),
            assistants: state.assistant_rows().into_iter().map(|(name, line, ready)| (name.to_owned(), line, ready)).collect(),
            roles,
            role_menu: state.shell.role_menu(),
            autonomy: state.settings.autonomy(),
            follow: usize::from(state.settings.role_models().queue_follow),
            lang: state.settings.role_models().lang().map_or(0, |l| nova_words::lang::ALL.iter().position(|&a| a == l).unwrap_or(0)),
            full_access: state.shell.full_access().view(),
            guard: !state.settings.role_models().guard_off,
            limit_resume: !state.settings.role_models().limit_resume_off,
            notices: state.settings.agent_notices(),
            servers: state.servers.rows().to_vec(),
            testing: state.testing_model(),
        }
        .into()
    }
    /// Signed in or installed since the last look?
    fn shown(&self, state: &mut NovaState) {
        state.check_testing_accounts();
        state.check_assistants();
        state.show_servers();
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.shell.set_role_menu(None);
        state.leave_servers();
    }
}

pub(super) fn act(state: &mut NovaState, a: AssistantAction) {
    match a {
        AssistantAction::Subscription(i) => {
            state.settings.set_assistant(i.min(nova_agent::providers::all().len() - 1));
            state.settings.save();
        }
        AssistantAction::RoleMenu(role, pick) => state.shell.set_role_menu((state.shell.role_menu() != Some((role, pick))).then_some((role, pick))),
        AssistantAction::PickRole(role, pick, i) => {
            if let Some(role) = ModelRole::ALL.get(role) {
                state.set_assistant_choice(*role, pick, i);
            }
            state.shell.set_role_menu(None);
        }
        AssistantAction::CloseRoleMenu => state.shell.set_role_menu(None),
        AssistantAction::Autonomy(i) => {
            state.settings.set_autonomy(i.min(1));
            state.settings.save();
        }
        // The Помощник window reads it when the file changes.
        AssistantAction::Follow(i) => {
            state.settings.role_models_mut().queue_follow = i == 1;
            state.settings.save();
        }
        // nova-agentd reads it at each session's next step, the Помощник window when the file changes.
        AssistantAction::Lang(i) => {
            if let Some(lang) = nova_words::lang::ALL.get(i) {
                state.settings.role_models_mut().lang = Some(lang.code().into());
                state.settings.save();
            }
        }
        AssistantAction::TestingWorkspace(n) => {
            state.settings.testing_mut().workspace = n.clamp(1, nova_settings::testing::MAX_WORKSPACE);
            state.settings.save();
            state.place_testing_windows();
        }
        AssistantAction::TestingAccount(i) => {
            let m = state.testing_model();
            if let Some(user) = m.accounts.get(i) {
                state.settings.testing_mut().user = if i == 0 { String::new() } else { user.clone() };
                state.settings.save();
            }
        }
        AssistantAction::FullAccess(on) => state.set_full_access(on),
        AssistantAction::Guard(on) => {
            state.settings.role_models_mut().guard_off = !on;
            state.settings.save();
        }
        // nova-agentd reads it when a turn is stopped by the limit, and again when it is due.
        AssistantAction::LimitResume(on) => {
            state.settings.role_models_mut().limit_resume_off = !on;
            state.settings.save();
        }
        // nova-agentd hears it at once (its `settings_watch`) and keeps or lets go the chats.
        AssistantAction::ClaudeRemote(on) => {
            state.settings.role_models_mut().remote_off = !on;
            state.settings.save();
        }
        // The page is the Помощник window's: it comes forward there.
        AssistantAction::Agents => state.open_brain(&["--agents".into()]),
        AssistantAction::Server(i) => {
            if let Some(row) = state.servers.rows().get(i) {
                let name = row.name.clone();
                state.open_brain(&["--server".into(), name]);
            }
        }
        AssistantAction::AddServer => state.open_brain(&["--add-server".into()]),
        AssistantAction::Reclaim => state.open_brain(&["--reclaim".into()]),
        AssistantAction::SummaryReset => state.summary_reset(),
        AssistantAction::SummaryBuiltIn => state.summary_built_in(),
    }
}

/// «Лимиты»: each subscription that heard its limits, from «Агенты»' rows.
pub(super) struct Limits;

impl Page for Limits {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        use nova_settings::agents::AgentKind;
        let rows = state.agent_rows().into_iter().map(|(_, r)| r).filter(|r| r.kind == AgentKind::Subscription && !r.limits.is_empty());
        let rows = rows.map(|r| LimitRow { title: r.title, line: r.line, limits: r.limits }).collect();
        LimitsModel { rows, resume: !state.settings.role_models().limit_resume_off }.into()
    }
    fn shown(&self, state: &mut NovaState) {
        state.look_subscriptions(None);
    }
}

/// «Поведение»: Помощник's autonomy, follow-ups, language and banners.
pub(super) struct Behavior;

impl Page for Behavior {
    fn shown(&self, state: &mut NovaState) { state.check_testing_accounts(); }
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        let m = state.settings.role_models();
        BehaviorModel {
            autonomy: state.settings.autonomy(),
            follow: usize::from(m.queue_follow),
            lang: m.lang().map_or(0, |l| nova_words::lang::ALL.iter().position(|&a| a == l).unwrap_or(0)),
            notices: state.settings.agent_notices(),
            claude_remote: !m.remote_off,
            testing: state.testing_model(),
        }
        .into()
    }
}

/// «Безопасность»: full access and «Охрана».
pub(super) struct Security;

impl Page for Security {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        SecurityModel { full_access: state.shell.full_access().view(), guard: !state.settings.role_models().guard_off }.into()
    }
}

pub(super) struct Roles;

/// A role's title and what it is, in [`ModelRole::EVERY`]' order.
const ROLES: [(&str, &str); 7] = [
    ("Чаты", "Новые чаты и командная строка"),
    ("Голос", "Отвечает вслух и раздаёт задачи"),
    ("Диспетчер", "Ведёт задачи и проекты"),
    ("Задачи голоса", "Работа, которую раздаёт голос"),
    ("Подзадачи", "Помощники агента внутри задачи"),
    ("Служебная модель", "Итоги чатов и их названия"),
    ("Быстрый голос", "Живая фраза, пока голос думает"),
];
/// The quick voice's last agent: it says nothing ([`nova_agent::roles::RoleModels::quick_off`]).
const QUICK_OFF: &str = "Выключен";

impl Page for Roles {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        state.roles_model().into()
    }
    /// The agents and their models as they are now.
    fn shown(&self, state: &mut NovaState) {
        state.look_subscriptions(None);
        state.check_testing_accounts();
        state.check_assistants();
        state.show_servers();
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.shell.set_role_menu(None);
        state.leave_servers();
    }
}

impl NovaState {
    /// The agents `role` may run on: every one, but the service model only
    /// on a subscription of a CLI that sums up from a copy of a chat (its
    /// names and «Итог» run on no server).
    fn agents_of(&self, role: ModelRole) -> Vec<(AgentRef, String)> {
        for_role(role, self.role_agents())
    }

    /// Every agent a role may run on, by its name in «Агенты».
    fn role_agents(&self) -> Vec<(AgentRef, String)> {
        let servers = self.servers.rows();
        let of = |t: Target| match t {
            Target::Login((p, id)) => Some(AgentRef::login(p, id)),
            Target::Acp(p) => Some(AgentRef::login(p, None)),
            Target::Server(name) => {
                let cli = servers.iter().find(|s| s.name == name).map(|s| s.cli.as_str()).filter(|c| !c.is_empty())?;
                Some(AgentRef::server(Provider::named(cli), name))
            }
        };
        self.agent_rows().into_iter().filter_map(|(t, row)| Some((of(t)?, row.title))).collect()
    }

    /// What «Роли» shows.
    fn roles_model(&self) -> RolesModel {
        let chosen = &self.settings.role_models().agents;
        let list = |role: ModelRole, first: &str, at: Option<&AgentRef>| {
            let agents = self.agents_of(role);
            let mut items = vec![first.to_string()];
            items.extend(agents.iter().map(|(_, name)| name.clone()));
            let chosen = match at {
                None => 0,
                Some(a) => match agents.iter().position(|(b, _)| {
                    if b == a { return true }
                    a.provider == b.provider && a.profile.as_ref().zip(b.profile.as_ref()).is_some_and(|(old, new)| {
                        self.servers.rows().iter().any(|s| &s.name == new && s.aliases.contains(old))
                    })
                }) {
                    Some(i) => i + 1,
                    // An agent removed since: said so, until another is chosen.
                    None => {
                        items.push("Агент убран".into());
                        items.len() - 1
                    }
                },
            };
            Choice { items, chosen, fixed: false }
        };
        let names = |(l, chosen): (Vec<(Option<String>, String)>, usize)| Choice { items: l.into_iter().map(|(_, n)| n).collect(), chosen, fixed: false };
        let rows = ModelRole::EVERY
            .into_iter()
            .zip(ROLES)
            .map(|(role, (title, sub))| {
                let own = role.agent().and_then(|a| chosen.of(a));
                let (agent, fallback) = match role {
                    ModelRole::Subtasks => (Choice::fixed("Как у задачи"), Choice::fixed("—")),
                    // Its subscription cannot work now: the chat's runs.
                    ModelRole::Naming => (list(role, "Как у чата", own.map(|r| &r.agent)), Choice::fixed(if own.is_some() { "Агент чата" } else { "—" })),
                    // Off: nothing runs, nothing to fall back to.
                    ModelRole::Quick if self.settings.role_models().quick_off => {
                        (with_off(list(role, "По умолчанию", None), self.agents_of(role).len(), true), Choice::fixed("—"))
                    }
                    _ => {
                        let fallback = match own {
                            Some(r) => list(role, "Нет", r.fallback.as_ref()),
                            None => Choice::fixed("—"),
                        };
                        let first = if role == ModelRole::Dispatcher { "Как у голоса" } else { "По умолчанию" };
                        let mut agent = list(role, first, own.map(|r| &r.agent));
                        if role == ModelRole::Quick {
                            agent = with_off(agent, self.agents_of(role).len(), false);
                        }
                        (agent, fallback)
                    }
                };
                let server = self.role_agent(role).is_some_and(|a| a.profile.is_some());
                let off = role == ModelRole::Quick && self.settings.role_models().quick_off;
                let model = match (off, server) {
                    (true, _) => Choice::fixed("—"),
                    (_, true) => Choice::fixed("Модель сервера"),
                    _ => names(self.assistant_models(role)),
                };
                let effort = if server || off { Choice::fixed("—") } else { names(self.assistant_efforts(role)) };
                RoleRow { title: title.into(), sub: sub.into(), agent, model, effort, fallback }
            })
            .collect();
        RolesModel { rows, menu: self.shell.role_menu() }
    }
}

/// The quick voice's agents with [`QUICK_OFF`] after the `agents` (and
/// before «Агент убран», which is never chosen by number); chosen when `off`.
fn with_off(mut agent: Choice, agents: usize, off: bool) -> Choice {
    agent.items.insert((agents + 1).min(agent.items.len()), QUICK_OFF.into());
    if off {
        agent.chosen = agents + 1;
    } else if agent.chosen > agents {
        agent.chosen += 1;
    }
    agent
}

/// Whether item `at` of the quick voice's agents (of [`with_off`]) turns
/// it off (`Some(true)`), on (an agent or the default) or neither («Агент убран»).
fn off_picked(at: usize, agents: usize) -> Option<bool> {
    match at {
        _ if at == agents + 1 => Some(true),
        _ if at <= agents => Some(false),
        _ => None,
    }
}

/// Of `agents`, those `role` may run on ([`NovaState::agents_of`]).
fn for_role(role: ModelRole, mut agents: Vec<(AgentRef, String)>) -> Vec<(AgentRef, String)> {
    if role == ModelRole::Naming {
        agents.retain(|(a, _)| a.profile.is_none() && nova_agent::providers::get(a.provider).is_some_and(|c| c.forks()));
    }
    agents
}

pub(super) fn roles(state: &mut NovaState, a: RolesAction) {
    match a {
        RolesAction::Menu(i, pick) => state.shell.set_role_menu((state.shell.role_menu() != Some((i, pick))).then_some((i, pick))),
        RolesAction::Pick(i, pick, at) => {
            state.shell.set_role_menu(None);
            let Some(role) = ModelRole::EVERY.get(i).copied() else { return };
            match (pick, role.agent()) {
                (RolePick::Model | RolePick::Effort, _) => state.set_assistant_choice(role, pick, at),
                // The service model falls back to the chat's agent, not to a choice.
                (RolePick::Fallback, Some(AgentRole::Naming)) => {}
                (RolePick::Agent | RolePick::Fallback, Some(of)) => {
                    // The first item is none; one past the agents (one removed) changes nothing.
                    let agents = state.agents_of(role);
                    if let Some(off) = (role == ModelRole::Quick && pick == RolePick::Agent).then(|| off_picked(at, agents.len())).flatten() {
                        state.settings.role_models_mut().quick_off = off;
                        if off {
                            state.settings.save();
                            return;
                        }
                    }
                    let to = match at.checked_sub(1) {
                        None => None,
                        Some(n) => match agents.into_iter().nth(n) {
                            Some((a, _)) => Some(a),
                            None => return,
                        },
                    };
                    let chosen = &mut state.settings.role_models_mut().agents;
                    if pick == RolePick::Agent {
                        chosen.set(of, to);
                    } else {
                        chosen.set_fallback(of, to);
                    }
                    state.settings.save();
                }
                (RolePick::Agent | RolePick::Fallback, None) => {}
            }
        }
        RolesAction::CloseMenu => state.shell.set_role_menu(None),
    }
}

/// «Итог чата»: the field of the user's own text.
pub(super) struct Summary;

impl Page for Summary {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        SummaryModel { prompt: state.voice.field_view(FieldId::SummaryPrompt), own: state.settings.role_models().summary_prompt.is_some() }.into()
    }
    fn shown(&self, state: &mut NovaState) {
        state.summary_load();
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.summary_let_go();
    }
}

/// What is kept of the field's `text`: none when blank or the built-in text.
fn own(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text != nova_agent::summary::DEFAULT_PROMPT.trim()).then(|| text.to_string())
}

impl NovaState {
    /// The field shows what is kept, unless it is being typed in.
    fn summary_load(&mut self) {
        let fields = self.voice.fields();
        if fields.focus != Some(FieldId::SummaryPrompt) {
            let kept = self.settings.role_models().summary_prompt.clone().unwrap_or_default();
            self.voice.fields().set(FieldId::SummaryPrompt, &kept);
        }
    }

    /// The field's text as typed so far, kept in memory (the file is
    /// written when the field lets go).
    pub(crate) fn summary_edited(&mut self) {
        let text = self.voice.fields().text(FieldId::SummaryPrompt).to_string();
        self.settings.role_models_mut().summary_prompt = own(&text);
    }

    /// The field has let go: its text is kept in `settings.json`.
    pub(crate) fn summary_keep(&mut self) {
        self.summary_edited();
        self.settings.save();
    }

    /// The field lets go if it has the keyboard, and its text is kept.
    pub(crate) fn summary_let_go(&mut self) {
        if self.voice.fields().focus == Some(FieldId::SummaryPrompt) {
            self.voice.fields().blur();
            self.summary_keep();
        }
    }

    /// «Сбросить»: the user's text goes, the built-in one runs.
    pub(super) fn summary_reset(&mut self) {
        self.voice.fields().blur();
        self.voice.fields().clear(FieldId::SummaryPrompt);
        self.settings.role_models_mut().summary_prompt = None;
        self.settings.save();
    }

    /// «Взять встроенный за основу»: the built-in text into the field, the
    /// caret at its start; it is kept once it is changed.
    pub(super) fn summary_built_in(&mut self) {
        let fields = self.voice.fields();
        fields.set(FieldId::SummaryPrompt, nova_agent::summary::DEFAULT_PROMPT);
        fields.press(FieldId::SummaryPrompt, 0);
    }
}


/// The Помощник's «Внешний вид» (`nova_settings::assistant_look`): the
/// conversation's font, size and density, the code font, the window's
/// zoom. Kept in `settings.json`; the Помощник window follows the file.
/// Only the state adapter stays here; the narrow store backend is `look_data`.
pub(crate) mod look {
    use super::Page;
    use crate::state::NovaState;
    use nova_settings::assistant_look::size_at;
    use nova_settings::{AssistantLookAction, SectionModel};
    use nova_system::SystemState;

    pub(crate) struct AssistantLook;

    impl Page for AssistantLook {
        fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
            super::super::look_data::model(&state.settings, state.shell.term_fonts().list().to_vec()).into()
        }
        /// The installed monospace fonts, asked for once (as Терминал does).
        fn shown(&self, state: &mut NovaState) {
            state.terminal_fonts_wanted();
        }
    }

    pub(crate) fn act(state: &mut NovaState, a: AssistantLookAction) {
        if !super::super::look_data::apply(&mut state.settings, state.shell.term_fonts().list(), a) {
            return;
        }
        state.settings.save();
    }

    /// The text size slider held at `value` (0 to 1): shown in Settings at
    /// once, kept when let go ([`slide_end`]).
    pub(crate) fn slide(state: &mut NovaState, value: f32) {
        state.settings.assistant_look_mut().size = Some(size_at(value));
    }

    /// The slider let go: the size goes to the file, and so to the window.
    pub(crate) fn slide_end(state: &mut NovaState) {
        state.settings.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_model_is_offered_only_subscriptions_that_copy_a_chat() {
        let agents = vec![
            (AgentRef::login(Provider::CLAUDE, None), "Claude".to_string()),
            (AgentRef::login(Provider::CLAUDE, Some(2)), "Claude · Рабочая".to_string()),
            (AgentRef::login(Provider::CODEX, None), "Codex".to_string()),
            (AgentRef::server(Provider::CLAUDE, "Local agent"), "Local agent".to_string()),
        ];
        let names = |role| for_role(role, agents.clone()).into_iter().map(|(_, n)| n).collect::<Vec<_>>();
        assert_eq!(names(ModelRole::Naming), ["Claude", "Claude · Рабочая"], "no server, no CLI that cannot copy a chat");
        assert_eq!(names(ModelRole::Chats).len(), 4, "the other roles: every agent");
    }

    #[test]
    fn the_quick_voice_turns_off_by_its_last_agent_and_on_by_any_other() {
        let list = Choice { items: vec!["По умолчанию".into(), "Claude".into(), "Codex".into()], chosen: 1, fixed: false };
        let on = with_off(list.clone(), 2, false);
        assert_eq!((on.items[3].as_str(), on.chosen), (QUICK_OFF, 1), "after the agents, the agent still chosen");
        assert_eq!(with_off(list.clone(), 2, true).chosen, 3, "off shows «Выключен»");
        let gone = Choice { items: vec!["По умолчанию".into(), "Claude".into(), "Агент убран".into()], chosen: 2, fixed: false };
        let gone = with_off(gone, 1, false);
        assert_eq!((gone.items[2].as_str(), gone.label()), (QUICK_OFF, "Агент убран"), "a removed agent stays last and chosen");
        assert_eq!((off_picked(3, 2), off_picked(0, 2), off_picked(2, 2), off_picked(4, 2)), (Some(true), Some(false), Some(false), None));
    }

    #[test]
    fn only_a_change_of_the_users_is_kept() {
        assert_eq!(super::own("  \n "), None);
        assert_eq!(super::own(nova_agent::summary::DEFAULT_PROMPT), None, "the built-in text as it is");
        assert_eq!(super::own(" Только список. "), Some("Только список.".into()));
    }
}
