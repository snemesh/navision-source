// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Controller state for the pending dispatcher settings view; no paint or disk access.
use nova_agent::dispatcher_settings::{Command, Revision, Scope, Settings, Snapshot};
pub use nova_agent::wire::{Message, Request};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Application { Unknown, Running, SavedForNextStart }

pub struct Controller {
    scope: Scope,
    snapshot: Option<Snapshot>,
    pub draft: Settings,
    pub error: Option<String>,
    pub history: crate::dispatcher_settings_history::History,
    pub project: Option<nova_agent::projects::Project>,
    /// The service runs an older release that has no dispatcher settings.
    older_service: bool,
}

/// What the page says when nova-agentd is older than this window: an update
/// installs both, but the service waits for its agents before it restarts
/// (scripts/apply-release), so for a while the window can be the newer one.
pub const OLDER_SERVICE: &str = "Служба агентов ещё работает на прежней версии NovaOS и не знает настроек Диспетчера. \
    Они откроются, когда она перезапустится: после перезагрузки или командой \
    /usr/lib/novaos/current/scripts/nova-agentd restart, когда агенты закончат текущую работу (чаты продолжатся с того же места).";

/// An older nova-agentd answers a request it does not know with serde's
/// «unknown variant `dispatcher_settings`» (server.rs: «bad request: …»).
fn from_older_service(message: &str) -> bool {
    message.contains("unknown variant `dispatcher_settings`")
}

impl Controller {
    pub fn new(scope: Scope) -> Self {
        Self { scope, snapshot: None, draft: Settings::default(), error: None,
            history: Default::default(), project: None, older_service: false }
    }

    pub fn load(&self) -> Request {
        Request::DispatcherSettings { command: Box::new(Command::Get { scope: self.scope.clone() }) }
    }

    pub fn save(&self, reason: String) -> Result<Request, String> {
        if self.older_service { return Err(OLDER_SERVICE.into()); }
        let snapshot = self.snapshot.as_ref().ok_or("Сначала загрузите настройки.")?;
        if reason.trim().is_empty() { return Err("Укажите причину изменения.".into()); }
        Ok(Request::DispatcherSettings { command: Box::new(Command::Save {
            scope: self.scope.clone(), expected_revision: snapshot.record.revision, settings: self.draft.clone(), reason,
        }) })
    }

    pub fn receive(&mut self, message: Message) -> bool {
        match message {
            Message::DispatcherSettings { mut snapshot } if snapshot.record.scope == self.scope => {
                if let Some(page) = snapshot.history.take() {
                    self.history.role = Some(page);
                    self.error = None;
                    return true;
                }
                let project_response = snapshot.project.is_some();
                if let Some(project) = snapshot.project.as_mut() {
                    if let Some(page) = project.history.take() {
                        self.history.project = Some(page);
                        self.error = None;
                        return true;
                    }
                    self.project = Some(project.project.clone());
                }
                if project_response {
                    if let Some(current) = self.snapshot.as_mut() { current.project = snapshot.project; }
                    self.error = None;
                    return true;
                }
                self.draft = snapshot.record.settings.clone();
                // The built-in text comes only when asked for: a later Get or Save keeps the one already here.
                if snapshot.built_in.is_none() { snapshot.built_in = self.snapshot.as_ref().and_then(|s| s.built_in.clone()); }
                self.snapshot = Some(*snapshot);
                self.older_service = false;
                self.error = None;
                true
            }
            Message::Error { message } if from_older_service(&message) => {
                self.older_service = true;
                self.error = Some(OLDER_SERVICE.into());
                true
            }
            Message::Error { message } => { self.error = Some(message); true }
            _ => false,
        }
    }

    pub fn snapshot(&self) -> Option<&Snapshot> { self.snapshot.as_ref() }

    /// A missing startup acknowledgement is unknown, never claimed as applied.
    pub fn application(&self, running: Option<&Revision>) -> Application {
        if self.snapshot.as_ref().is_some_and(|snapshot| snapshot.running_unavailable) { return Application::Unknown; }
        match (&self.snapshot, running) {
            (Some(saved), Some(running)) if match self.scope {
                Scope::Defaults => saved.saved.own == running.defaults,
                _ => &saved.saved == running,
            } => Application::Running,
            (Some(_), Some(_)) => Application::SavedForNextStart,
            _ => Application::Unknown,
        }
    }

    pub fn load_project(&self) -> Request {
        Request::DispatcherSettings { command: Box::new(Command::ProjectGet { scope: self.scope.clone() }) }
    }

    pub fn knowledge(&self, auto: bool, paths: Vec<String>, reason: String) -> Result<Request, String> {
        self.edit_project(nova_agent::dispatcher_settings::project::Edit::Knowledge { auto, paths }, reason)
    }

    pub fn instructions(&self, text: String, reason: String) -> Result<Request, String> {
        self.edit_project(nova_agent::dispatcher_settings::project::Edit::Instructions { text }, reason)
    }

    fn edit_project(&self, edit: nova_agent::dispatcher_settings::project::Edit, reason: String) -> Result<Request, String> {
        if self.older_service { return Err(OLDER_SERVICE.into()); }
        let project = self.project.as_ref().ok_or("Сначала загрузите снимок проекта.")?;
        if reason.trim().is_empty() { return Err("Укажите причину изменения проекта.".into()); }
        Ok(Request::DispatcherSettings { command: Box::new(Command::ProjectSave {
            scope: self.scope.clone(), expected_revision: project.revision, edit, reason,
        }) })
    }

    pub fn history_page(&self, project: bool, after_revision: u64, max_bytes: Option<usize>) -> Request {
        let scope = self.scope.clone();
        let command = if project { Command::ProjectHistory { scope, after_revision, max_bytes } }
            else { Command::History { scope, after_revision, max_bytes } };
        Request::DispatcherSettings { command: Box::new(command) }
    }

    pub fn reopen_goal(id: u64, reason: String) -> Result<Request, String> {
        if reason.trim().is_empty() { return Err("Укажите причину возврата цели в работу.".into()); }
        Ok(Request::Goal { id, change: nova_agent::ledger::Change {
            status: Some(nova_agent::ledger::Status::Open), note: Some(reason), ..Default::default()
        } })
    }
}

/// Blocking transport adapter: call only from a worker.
pub fn request_at(socket: &std::path::Path, request: &Request) -> Message {
    nova_agent::client::Client::connect(socket, None).and_then(|(mut client, _)| client.request(request))
        .unwrap_or_else(|e| Message::Error { message: format!("Настройки диспетчера: {e}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::dispatcher_settings::Catalog;
    #[test]
    fn saved_is_not_running_and_a_reason_is_required() {
        let scope = Scope::System;
        let mut controller = Controller::new(scope.clone());
        assert!(controller.save("reason".into()).is_err());
        let snapshot = Catalog::default().snapshot(&scope);
        controller.receive(Message::DispatcherSettings { snapshot: Box::new(snapshot) });
        assert!(controller.save(" ".into()).is_err());
        assert_eq!(controller.application(None), Application::Unknown);
        assert_eq!(controller.application(Some(&Revision::default())), Application::Running);
        assert_eq!(controller.application(Some(&Revision { own: 1, defaults: 0 })), Application::SavedForNextStart);
        assert!(controller.save("user request".into()).is_ok());
        let mut unavailable = Catalog::default().snapshot(&scope);
        unavailable.running_unavailable = true;
        controller.receive(Message::DispatcherSettings { snapshot: Box::new(unavailable) });
        assert_eq!(controller.application(Some(&Revision::default())), Application::Unknown);
    }

    #[test]
    fn an_older_service_is_named_instead_of_its_parse_error() {
        let scope = Scope::System;
        let mut controller = Controller::new(scope.clone());
        // What nova-agentd 5a857b4a (the public release of 2026-11-01) answers, cut.
        controller.receive(Message::Error { message: "bad request: unknown variant `dispatcher_settings`, expected one of `list`".into() });
        assert_eq!(controller.error.as_deref(), Some(OLDER_SERVICE));
        assert_eq!(controller.save("reason".into()).unwrap_err(), OLDER_SERVICE);
        assert_eq!(controller.instructions("x".into(), "reason".into()).unwrap_err(), OLDER_SERVICE);
        controller.receive(Message::Error { message: "disk full".into() });
        assert_eq!(controller.error.as_deref(), Some("disk full"));
        // Once the restarted service answers, the page works again.
        controller.receive(Message::DispatcherSettings { snapshot: Box::new(Catalog::default().snapshot(&scope)) });
        assert!(controller.error.is_none());
        assert!(controller.save("reason".into()).is_ok());
    }

    #[test]
    fn manual_knowledge_and_reopening_keep_the_explicit_user_decisions() {
        let project = nova_agent::projects::Project {
            instructions: "All agents".into(),
            roles: nova_agent::projects::Roles {
                dispatcher: Some(nova_agent::projects::AgentChoice::new(nova_agent::Provider::CODEX)), ..Default::default()
            }, ..Default::default()
        };
        let scope = Scope::Project { id: "p1".into() };
        let mut controller = Controller::new(scope.clone());
        let mut snapshot = Catalog::default().snapshot(&scope);
        snapshot.project = Some(nova_agent::dispatcher_settings::project::Snapshot { project: project.clone(), history: None });
        controller.receive(Message::DispatcherSettings { snapshot: Box::new(snapshot) });
        let Request::DispatcherSettings { command } = controller.knowledge(false, Vec::new(), "manual only".into()).unwrap()
            else { panic!() };
        let Command::ProjectSave { expected_revision, edit, .. } = *command else { panic!() };
        assert_eq!(expected_revision, project.revision);
        assert_eq!(edit, nova_agent::dispatcher_settings::project::Edit::Knowledge { auto: false, paths: Vec::new() });
        assert_eq!(controller.project.as_ref().unwrap().roles, project.roles);
        assert!(Controller::reopen_goal(2, " ".into()).is_err());
        let Request::Goal { id, change } = Controller::reopen_goal(2, "New evidence".into()).unwrap() else { panic!() };
        assert_eq!(id, 2);
        assert_eq!(change.status, Some(nova_agent::ledger::Status::Open));
        assert_eq!(change.note.as_deref(), Some("New evidence"));
    }

    #[test]
    fn audit_pages_and_project_reloads_do_not_overwrite_the_unsaved_role_draft() {
        let scope = Scope::Project { id: "p1".into() };
        let mut controller = Controller::new(scope.clone());
        controller.receive(Message::DispatcherSettings { snapshot: Box::new(Catalog::default().snapshot(&scope)) });
        controller.draft.instructions = "unsaved role edit".into();
        let mut page = Catalog::default().snapshot(&scope).history_shell();
        page.history = Some(nova_agent::dispatcher_settings::history::Page { items: Vec::new(), next_revision: Some(4) });
        controller.receive(Message::DispatcherSettings { snapshot: Box::new(page) });
        assert_eq!(controller.history.next_role(), Some(4));
        assert_eq!(controller.draft.instructions, "unsaved role edit");
        let mut project = Catalog::default().snapshot(&scope);
        project.project = Some(nova_agent::dispatcher_settings::project::Snapshot {
            project: nova_agent::projects::Project { id: "p1".into(), revision: 6, ..Default::default() }, history: None,
        });
        controller.receive(Message::DispatcherSettings { snapshot: Box::new(project) });
        assert_eq!(controller.draft.instructions, "unsaved role edit");
        let Request::DispatcherSettings { command } = controller.instructions("all agents".into(), "reason".into()).unwrap()
            else { panic!() };
        assert!(matches!(*command, Command::ProjectSave { expected_revision: 6, .. }));
    }

}
