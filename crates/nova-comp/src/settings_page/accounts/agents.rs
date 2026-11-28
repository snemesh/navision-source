// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's «Агенты» ([`Agents`]): the rows and pages are
//! `crate::agent::agent_rows` and `crate::agent::subscriptions`, here the
//! thread that reads and changes them and the page's actions.

use super::{in_terminal, terminal};
use crate::agent::agent_rows::{self, Target};
use crate::agent::logins::Page as LoginsPage;
use crate::agent::subscriptions::{self as subs, Change, Clis, Found};
use crate::frame::clock::Redraw;
use crate::settings_page::Page;
use crate::state::NovaState;
use nova_agent::accounts::Accounts as List;
use nova_agent::Provider;
use nova_settings::agents::{Adding, AgentPage};
use nova_settings::{AgentsAction, AgentsModel, FieldId, SectionModel};
use nova_system::SystemState;
use smithay::reexports::calloop::{generic::Generic, Interest, Mode, PostAction};
use std::os::fd::OwnedFd;
use std::sync::mpsc;

pub(in crate::settings_page) struct Agents;

impl Page for Agents {
    fn model(&self, state: &NovaState, _system: &SystemState) -> SectionModel {
        state.agents_model().into()
    }
    /// Signed in since the last look? The list and the servers are followed while it shows.
    fn shown(&self, state: &mut NovaState) {
        state.look_subscriptions(None);
        state.follow_subscriptions(true);
        state.follow_logins(LoginsPage::Agents, true);
        state.check_assistants();
        state.show_servers();
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.follow_subscriptions(false);
        state.follow_logins(LoginsPage::Agents, false);
        state.leave_servers();
        let s = state.assistants.subscriptions_mut();
        (s.confirm, s.error, s.effort_menu, s.adding, s.add_menu) = (None, None, None, None, false);
        if matches!(state.voice.fields().focus, Some(FieldId::AcpName | FieldId::AcpCommand | FieldId::SubName)) {
            state.voice.fields().blur();
        }
    }
}

impl NovaState {
    /// Every row of «Агенты» with what it stands for.
    pub(in crate::settings_page) fn agent_rows(&self) -> Vec<(Target, nova_settings::agents::AgentRow)> {
        let status = |p| self.assistants.status_of(p);
        agent_rows::rows(self.assistants.subscriptions().rows(), self.servers.rows(), &status, self.assistant_provider())
    }

    /// What «Агенты» shows.
    fn agents_model(&self) -> AgentsModel {
        let s = self.assistants.subscriptions();
        let rows = self.agent_rows();
        let page = s.page.and_then(|i| rows.get(i).map(|(t, _)| (i, t))).map(|(i, target)| {
            let cli = target.cli();
            let listed = cli.map(|p| self.assistants.models_of(p).to_vec()).unwrap_or_default();
            let more = cli.map(|p| self.assistants.more_of(p).to_vec()).unwrap_or_default();
            let prefs = cli.map(|p| self.settings.role_models().models.of(p)).unwrap_or_default();
            let name = matches!(target, Target::Login(_)).then(|| self.voice.field_view(FieldId::SubName));
            // The CLI's own version and updater: on a login's page, the CLI installed.
            let own = match target {
                Target::Login((p, _)) => self.assistants.status_of(*p).filter(|st| st.program.is_some()).map(|_| *p),
                _ => None,
            };
            let version = own.and_then(|p| self.assistants.version_of(p).map(String::from));
            let update = own.and_then(|p| p.adapter()).is_some_and(|a| a.update_args().is_some());
            AgentPage { effort_menu: s.effort_menu, add_menu: s.add_menu, name, version, update, ..agent_rows::page(i, target, &listed, &more, &prefs) }
        });
        let voice = &self.voice;
        let adding = s.adding.map(|acp| Adding { acp, name: voice.field_view(FieldId::AcpName), command: voice.field_view(FieldId::AcpCommand) });
        AgentsModel {
            rows: rows.into_iter().map(|(_, r)| r).collect(),
            addable: subs::addable().iter().map(|p| p.label().to_string()).collect(),
            confirm: s.confirm,
            error: s.error.clone(),
            page,
            adding,
        }
    }

    /// The CLI of the open page and its listed models.
    fn page_cli(&self) -> Option<(Provider, Vec<nova_agent::detect::Model>)> {
        let i = self.assistants.subscriptions().page?;
        let p = self.agent_rows().get(i)?.0.cli()?;
        Some((p, self.assistants.models_of(p).to_vec()))
    }

    /// The models' choice of the open page changed: saved, read by the
    /// Помощник window and `nova-agentd` from their next look.
    fn change_models(&mut self, f: impl FnOnce(&mut nova_agent::model_prefs::ModelPrefs, Provider, &[nova_agent::detect::Model])) {
        let Some((p, listed)) = self.page_cli() else { return };
        f(&mut self.settings.role_models_mut().models, p, &listed);
        self.settings.save();
    }
}

/// «Обновить»'s terminal is gone when its process `pid` exits (`exit`, its
/// pidfd, turns readable): then, while «Агенты» shows, the CLIs are asked
/// again (version, models). Not on any window closing (#1872): another one
/// closing mid-update read the old version, and after it every close
/// started the CLIs again. Nothing wakes the loop before the exit; without
/// pidfds the page reads them anew when it shows again.
fn watch_update(state: &mut NovaState, pid: u32, exit: OwnedFd) {
    let source = Generic::new(exit, Interest::READ, Mode::Level);
    let inserted = state.loop_handle.insert_source(source, |_, _, state: &mut NovaState| {
        if state.settings_shows(nova_settings::SectionId::Agents) {
            state.check_assistants();
        }
        Ok(PostAction::Remove)
    });
    if let Err(err) = inserted {
        tracing::warn!(error = %err.error, pid, "agents: not watching the updater's terminal");
    }
}

pub(in crate::settings_page) fn agents(state: &mut NovaState, a: AgentsAction) {
    state.assistants.subscriptions_mut().error = None;
    let target = |state: &NovaState, i: usize| state.agent_rows().into_iter().nth(i).map(|(t, _)| t);
    let model_id = |state: &NovaState, i: usize| state.agents_model().page.and_then(|p| p.models.get(i).map(|m| m.id.clone()));
    match a {
        AgentsAction::Open(i) => {
            let s = state.assistants.subscriptions_mut();
            (s.page, s.effort_menu, s.adding, s.confirm, s.add_menu) = (Some(i), None, None, None, false);
            // A login's page opens with its name in the field.
            let login = match target(state, i) {
                Some(Target::Login(l)) => Some(l),
                _ => None,
            };
            let name = login.and_then(|l| state.assistants.subscriptions().rows().iter().find(|(r, _)| *r == l).map(|(_, r)| r.name.clone()));
            state.assistants.subscriptions_mut().naming = login;
            let fields = state.voice.fields();
            fields.blur();
            fields.set(FieldId::SubName, &name.unwrap_or_default());
        }
        AgentsAction::Rename(i) => state.rename_login(i),
        AgentsAction::Back => {
            let s = state.assistants.subscriptions_mut();
            (s.page, s.effort_menu, s.confirm, s.add_menu) = (None, None, None, false);
            state.voice.fields().blur();
        }
        AgentsAction::SignIn(i) => match target(state, i) {
            Some(Target::Login(l)) => {
                if let Some(script) = subs::sign_in_script(l) {
                    in_terminal(state, &script);
                }
            }
            Some(Target::Acp(p)) => {
                if let Some(hint) = p.adapter().and_then(|a| a.login_hint()) {
                    in_terminal(state, hint);
                }
            }
            _ => {}
        },
        // On the program whose version the page says, while it is installed.
        AgentsAction::Update(i) => {
            if let Some(Target::Login((p, _))) = target(state, i) {
                let program = state.assistants.status_of(p).and_then(|st| st.program);
                let script = p.adapter().zip(program).and_then(|(a, program)| nova_agent::providers::update::script(a, &program));
                if let Some((pid, Some(exit))) = script.and_then(|script| terminal(state, &script)) {
                    watch_update(state, pid, exit);
                }
            }
        }
        AgentsAction::MakeMain(i) => {
            if let Some(Target::Login(l)) = target(state, i) {
                state.look_subscriptions(Some(Change::MakeMain(l)));
            }
        }
        AgentsAction::Remove(i) => state.assistants.subscriptions_mut().confirm = Some(i),
        AgentsAction::CancelRemove => state.assistants.subscriptions_mut().confirm = None,
        AgentsAction::ConfirmRemove(i) => {
            let s = state.assistants.subscriptions_mut();
            (s.confirm, s.page) = (None, None);
            state.voice.fields().blur();
            if let Some(Target::Login((_, Some(id)))) = target(state, i) {
                state.look_subscriptions(Some(Change::Remove(id)));
            }
        }
        AgentsAction::EditServer(i) => {
            if let Some(Target::Server(name)) = target(state, i) {
                state.open_brain(&["--server".into(), name]);
            }
        }
        AgentsAction::Add => {
            let s = state.assistants.subscriptions_mut();
            s.adding = if s.adding.is_some() { None } else { Some(false) };
        }
        AgentsAction::CloseAdd => {
            state.assistants.subscriptions_mut().adding = None;
            state.voice.fields().blur();
        }
        AgentsAction::AddSubscription(i) => {
            state.assistants.subscriptions_mut().adding = None;
            if let Some(&p) = subs::addable().get(i) {
                state.look_subscriptions(Some(Change::Add(p)));
            }
        }
        AgentsAction::AddServer => {
            state.assistants.subscriptions_mut().adding = None;
            state.open_brain(&["--add-server".into()]);
        }
        AgentsAction::AddAcp => {
            state.assistants.subscriptions_mut().adding = Some(true);
            state.voice.fields().press(FieldId::AcpName, 0);
        }
        AgentsAction::SaveAcp => state.save_acp(),
        AgentsAction::EffortMenu(i) => {
            let s = state.assistants.subscriptions_mut();
            s.effort_menu = (s.effort_menu != Some(i)).then_some(i);
        }
        AgentsAction::Effort(i, e) => {
            state.assistants.subscriptions_mut().effort_menu = None;
            if let Some(id) = model_id(state, i) {
                state.change_models(|m, p, listed| m.set_effort(p, &id, agent_rows::effort_at(p, listed, e)));
            }
        }
        AgentsAction::Show(i, on) => {
            if let Some(id) = model_id(state, i) {
                state.change_models(|m, p, _| m.set_hidden(p, &id, !on));
            }
        }
        AgentsAction::AddMenu => {
            let s = state.assistants.subscriptions_mut();
            (s.add_menu, s.effort_menu) = (!s.add_menu, None);
        }
        // One the CLI takes beyond its list, as its adapter knows them.
        AgentsAction::AddModel(i) => {
            state.assistants.subscriptions_mut().add_menu = false;
            let id = state.agents_model().page.and_then(|p| p.addable.get(i).map(|(id, _)| id.clone()));
            if let Some(id) = id {
                state.change_models(|m, p, _| {
                    m.add(p, &id);
                });
            }
        }
        AgentsAction::RemoveModel(i) => {
            if let Some(id) = model_id(state, i) {
                state.change_models(|m, p, _| m.remove(p, &id));
            }
        }
    }
}

impl NovaState {
    /// «Добавить» of «Своя команда ACP»: the agent goes into `agents.json`
    /// on a thread and joins this compositor's agents at once; the
    /// service of the Помощник takes it at its next start.
    fn save_acp(&mut self) {
        let fields = &self.voice.fields();
        let (name, line) = (fields.text(FieldId::AcpName).trim().to_string(), fields.text(FieldId::AcpCommand).trim().to_string());
        let spec = match acp_spec(&name, &line) {
            Ok(spec) => spec,
            Err(why) => {
                self.assistants.subscriptions_mut().error = Some(why);
                return;
            }
        };
        let saved = spec.clone();
        let spawned = nova_panic::spawn("nova-acp-save", move || {
            let path = nova_agent::providers::acp::spec::path();
            let mut list = nova_agent::providers::acp::spec::read(&path);
            list.push(saved);
            if let Err(err) = nova_agent::providers::acp::spec::save(&path, &list) {
                tracing::warn!(%err, "agents: the ACP agent is not saved");
            }
        });
        if spawned.is_err() {
            self.assistants.subscriptions_mut().error = Some("Не удалось сохранить агента".into());
            return;
        }
        let label = spec.label().to_string();
        if let Err(err) = nova_agent::providers::register(Box::new(nova_agent::providers::acp::AcpAgent::new(spec))) {
            tracing::warn!(%err, "agents: the ACP agent is not registered here");
        }
        let fields = self.voice.fields();
        fields.clear(FieldId::AcpName);
        fields.clear(FieldId::AcpCommand);
        fields.blur();
        let s = self.assistants.subscriptions_mut();
        s.adding = None;
        s.error = Some(format!("«{label}» добавлен. В чатах он появится после перезапуска службы Помощника."));
        self.check_assistants();
    }

    /// «Сохранить» (or Enter) on a login's page: the typed name, on a thread
    /// with the look that follows it.
    fn rename_login(&mut self, i: usize) {
        let Some((Target::Login(login), _)) = self.agent_rows().into_iter().nth(i) else { return };
        // The list changed under the page (a subscription removed
        // elsewhere): the field holds another login's name.
        if self.assistants.subscriptions().naming != Some(login) {
            let s = self.assistants.subscriptions_mut();
            (s.page, s.error) = (None, Some("Список подписок изменился: откройте подписку ещё раз".into()));
            self.voice.fields().blur();
            return;
        }
        let name = self.voice.fields().text(FieldId::SubName).trim().to_string();
        self.voice.fields().blur();
        self.look_subscriptions(Some(Change::Rename(login, name)));
    }

    /// Enter in a field of «Агенты».
    pub(crate) fn agents_enter(&mut self, id: FieldId) {
        match id {
            FieldId::AcpName => self.voice.fields().press(FieldId::AcpCommand, usize::MAX),
            FieldId::SubName => {
                let row = self.assistants.subscriptions().page;
                if let Some(i) = row {
                    self.rename_login(i);
                }
            }
            _ => self.save_acp(),
        }
    }
}

/// An ACP agent of `name`, run as `line` (a program and its arguments,
/// split at spaces: no shell), or why not.
fn acp_spec(name: &str, line: &str) -> Result<nova_agent::providers::acp::AgentSpec, String> {
    let mut words = line.split_whitespace().map(String::from);
    let command = words.next().ok_or("Напишите команду агента")?;
    let id: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().trim_matches('-').to_string();
    let id = if id.is_empty() { command.rsplit('/').next().unwrap_or("acp").to_lowercase() } else { id };
    if nova_agent::providers::find(&id).is_some() {
        return Err(format!("Агент «{id}» уже есть"));
    }
    let spec = nova_agent::providers::acp::AgentSpec { id, label: name.to_string(), command, args: words.collect(), ..Default::default() };
    match spec.invalid() {
        Some(why) => Err(format!("Агент не добавлен: {why}")),
        None => Ok(spec),
    }
}

impl NovaState {
    /// Make `change`, if any, then look at every subscription again, on a
    /// thread; one under way: after it.
    pub(in crate::settings_page) fn look_subscriptions(&mut self, change: Option<Change>) {
        let s = self.assistants.subscriptions_mut();
        if s.rx.is_some() && change.is_none() {
            s.again = true;
            return;
        }
        let (wake, token) = self.loop_waker("subscriptions");
        let (tx, rx) = mpsc::channel();
        let spawned = nova_panic::spawn("nova-subscriptions", move || {
            let list = List::user();
            let send = |found: Found| {
                let _ = tx.send(found);
                wake();
            };
            let (mut error, mut sign_in) = (None, None);
            if let Some(change) = change {
                match subs::change(&list, &change) {
                    Ok(Some(added)) => match added.ensure() {
                        Ok(_) => sign_in = Some((added.provider, Some(added.id))),
                        Err(err) => error = Some(err),
                    },
                    Ok(None) => {}
                    Err(err) => error = Some(err),
                }
            }
            let first = |rows| send(Found { rows, error: error.clone(), sign_in: None });
            match subs::read(&list, &Clis, &first) {
                Ok(rows) => send(Found { rows, error, sign_in }),
                Err(err) => send(Found { error: Some(err), ..Found::default() }),
            }
        });
        if spawned.is_err() {
            if let Some(token) = token {
                self.loop_handle.remove(token);
            }
            return;
        }
        let s = self.assistants.subscriptions_mut();
        // A look under way is left to end on its own: its rows come first.
        s.rx = Some(rx);
        s.token = token;
    }

    /// Follow the list's file while «Подписки» shows: a change from
    /// elsewhere (`nova-ctl`, another window) shows at once.
    fn follow_subscriptions(&mut self, on: bool) {
        if !on {
            if let Some((_, _, Some(token))) = self.assistants.subscriptions_mut().follow.take() {
                self.loop_handle.remove(token);
            }
            return;
        }
        if self.assistants.subscriptions_mut().follow.is_some() {
            return;
        }
        let (wake, token) = self.loop_waker("subscriptions file");
        let (tx, rx) = mpsc::channel();
        let watcher = nova_watch::Watcher::new(move |_| {
            let _ = tx.send(());
            wake();
        });
        match watcher {
            Ok(w) => {
                use nova_watch::Watch;
                w.watch(vec![nova_watch::Target::file(nova_agent::accounts::default_path())]);
                self.assistants.subscriptions_mut().follow = Some((w, rx, token));
            }
            Err(err) => {
                tracing::warn!(%err, "subscriptions: the list's file is not followed");
                if let Some(token) = token {
                    self.loop_handle.remove(token);
                }
            }
        }
    }

    /// Take in what the thread found; a subscription just added signs in.
    pub fn subscriptions_tick(&mut self) {
        if self.assistants.subscriptions_mut().follow.as_ref().is_some_and(|(_, rx, _)| rx.try_iter().count() > 0) {
            self.look_subscriptions(None);
        }
        let s = self.assistants.subscriptions_mut();
        let Some(rx) = &s.rx else { return };
        let (mut done, mut got, mut sign_in) = (false, false, None);
        loop {
            match rx.try_recv() {
                Ok(found) => {
                    (s.rows, s.error, got) = (found.rows, found.error, true);
                    sign_in = found.sign_in.or(sign_in);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if done {
            s.rx = None;
            if let Some(token) = s.token.take() {
                self.loop_handle.remove(token);
            }
            if std::mem::take(&mut self.assistants.subscriptions_mut().again) {
                self.look_subscriptions(None);
            }
        }
        if let Some(script) = sign_in.and_then(subs::sign_in_script) {
            in_terminal(self, &script);
        }
        if got {
            // The subscriptions listed now are the ones whose logins are followed.
            self.watch_logins();
            self.frame.redraw(Redraw::Agents);
        }
    }
}

