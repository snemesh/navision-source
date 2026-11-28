// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Atomic project membership checks for the isolated phone door's narrow operations.
use super::Hub;
use crate::server::Client;
use nova_agent::wire::{Message, Request};
use nova_phone::{Project, Session};
use std::{sync::mpsc::Sender, time::Instant};

impl Hub {
    #[cfg(any(test, feature = "phone-owner"))]
    pub fn phone_created(&self,id:u64)->Option<i64> {self.sessions.get(&id).map(|s|s.info.created)}
    /// Isolated D1 fixture: journal one ordinary user item through the actual slot broadcast path.
    #[cfg(test)]
    pub fn phone_test_record(&mut self,id:u64,text:&str)->bool {
        let Some(slot)=self.sessions.get_mut(&id) else {return false};
        slot.record(nova_agent::wire::Item::User { relayed: false, aloud: None,delivery:None,text:text.into(),attachments:vec![],source:None,aside:None,reaction:None});true
    }
    /// Isolated D1 fixture: an ordinary question card pending on session `id` (as a real QUESTION_TOOL approval).
    #[cfg(test)]
    pub fn phone_test_question(&mut self,id:u64,prompt:&str,now:Instant) {
        let event=nova_agent::Event::Approval(nova_agent::Approval {id:format!("d1-question-{id}"),reason:None,
            tool:nova_agent::Tool::Other {name:nova_agent::QUESTION_TOOL.into(),input:serde_json::json!({
                "questions":[{"question":prompt,"options":[{"label":"Yes"},{"label":"No"}]}]})}});
        let generation=self.sessions[&id].generation;self.on_event(id,generation,event,now);
    }
    /// Isolated D1 fixture: the agent of session `id` says `text` and ends its turn, as its CLI would.
    #[cfg(test)]
    pub fn phone_test_said(&mut self, id: u64, text: &str, now: Instant) {
        let generation = self.sessions[&id].generation;
        self.on_event(id, generation, nova_agent::Event::Text { id: "phone-talk".into(), delta: text.into() }, now);
        self.on_event(id, generation, nova_agent::Event::TurnFinished { ok: true, error: None }, now);
    }
    /// Isolated D1 fixture: authenticated phone subscribers and deferred Attach waiters still held by session `id`.
    #[cfg(test)]
    pub fn phone_subscribers(&self,id:u64)->usize {
        self.sessions.get(&id).map_or(0,|s|s.subscribers.iter().filter(|c|c.phone.is_some()).count()
            +s.waiting.iter().filter(|(c,..)|c.phone.is_some()).count())
    }
    pub fn phone_persist(&self, path: std::path::PathBuf, line: String, done: Box<dyn FnOnce() + Send>) {
        self.store.append_extension(path, line);
        self.store.after(done);
    }
    pub fn phone_disk(&self, work: Box<dyn FnOnce() + Send>) { self.store.after(work); }
    pub fn phone_member(&self, project: &str, id: u64) -> bool {
        self.sessions.get(&id).is_some_and(|s| self.project_of(&s.info) == Some(project))
    }
    /// The granted projects with their sessions, as `Overview` and `Targets` name them: never a chat's voice
    /// (`Role::Companion`), which is the task's and is named only by the answer of `Intent::Companion`, as the window
    /// keeps it out of its lists (`keep_companions_out`).
    pub fn phone_overview(&self, allowed: &[String]) -> Vec<Project> {
        use nova_agent::wire::Role;
        self.catalog.iter().filter(|p| allowed.contains(&p.id)).map(|p| Project {
            id: p.id.clone(), name: p.name.clone(),
            sessions: self.sessions.values().filter(|s| s.info.role != Role::Companion && self.project_of(&s.info) == Some(p.id.as_str()))
                .map(|s| Session {
                    id: s.info.id, title: s.info.title.clone(), dispatcher: s.info.role == Role::Dispatcher,
                    state: serde_json::to_value(s.info.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
                }).collect(),
        }).collect()
    }

    /// The phone's media: a Say whose files the owner copied itself (`files::store`), never paths from the phone;
    /// the same project scope as `phone`, the delivery identity carried as the user's door carries it.
    #[cfg(any(test, feature = "phone-owner"))]
    #[allow(clippy::too_many_arguments)] // Mirrors `Msg::Say` plus the phone's client and project; a struct would only rename them.
    pub fn phone_files(&mut self, client: &Client, project: &str, id: u64, text: String, files: Vec<crate::files::Stored>,
        reply: Sender<Message>, now: Instant) {
        if !self.sessions.get(&id).is_some_and(|s| self.project_of(&s.info) == Some(project)) {
            let _ = reply.send(Message::Error { message: "phone project scope refused".into() });
            return;
        }
        if let Some(permit) = &client.phone { self.phone_scopes.insert(client.id, (id, project.into(), permit.clone())); }
        let mut brought = super::brought::Brought::new(None, None); brought.delivery = client.delivery.clone(); self.carry(id, brought);
        self.say_with(id, &text, files, Default::default(), reply, now);
    }

    pub fn phone(&mut self, client: &Client, project: &str, req: Request, reply: Sender<Message>, now: Instant) {
        let id = match &req {
            Request::Attach { id, .. } | Request::Detach { id } => *id,
            Request::Say { id, attachments, .. } if attachments.is_empty() => *id,
            // The phone's talk at the owner (plan R8): the same talk requests a window sends.
            Request::Talk { id, .. } | Request::Unheard { id, .. } | Request::QuickSaid { id, .. } => *id,
            _ => { let _ = reply.send(Message::Error { message: "unsupported phone operation".into() }); return; }
        };
        if !self.sessions.get(&id).is_some_and(|s| self.project_of(&s.info) == Some(project)) {
            let _ = reply.send(Message::Error { message: "phone project scope refused".into() });
            return;
        }
        if let Some(permit) = &client.phone {
            self.phone_scopes.insert(client.id, (id, project.into(), permit.clone()));
        }
        self.handle(client, req, reply, now);
    }

    pub fn phone_flush(&self, reply: Sender<()>) {
        self.store.after(move || { let _ = reply.send(()); });
    }
}

impl Hub {
    pub fn phone_read_scope(&mut self, client: u64, project: String, permit: crate::phone::authority::Permit) {
        self.phone_scopes.insert(client, (0, project, permit));
    }
    /// Invalidate socket capability before changing membership, including inherited membership.
    pub(super) fn phone_scope_changing(&mut self, session: u64) {
        let previous = self.sessions.get(&session).and_then(|s| self.project_of(&s.info));
        let clients: Vec<_> = self.phone_scopes.iter().filter(|(_, (id, project, _))| {
            *id == session || self.is_task_of(*id, session) || (*id == 0 && (project.is_empty() || previous == Some(project.as_str())))
        })
            .map(|(client, (_, _, permit))| (*client, permit.clone())).collect();
        for (client, permit) in clients { permit.invalidate(); self.drop_client(client); }
    }
    pub(super) fn phone_catalog_changing(&mut self, catalog: &nova_agent::projects::Catalog) {
        let clients: Vec<_> = self.phone_scopes.iter().filter(|(_, (id, project, _))| {
            self.sessions.get(id).and_then(|s| nova_agent::projects::member::project_of(&s.info,
                |p| self.sessions.get(&p).map(|s| &s.info), &catalog.projects)).map(|p| &p.id) != Some(project)
        }).map(|(client, (_, _, permit))| (*client, permit.clone())).collect();
        for (client, permit) in clients { permit.invalidate(); self.drop_client(client); }
    }
    pub(super) fn phone_cwd_changing(&mut self, id: u64, cwd: &str) {
        let Some(slot) = self.sessions.get(&id) else { return };
        let mut next = slot.info.clone(); next.cwd = cwd.into();
        if self.project_of(&next) != self.project_of(&slot.info) { self.phone_scope_changing(id); }
    }
}

#[cfg(test)]
#[path = "phone_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "phone_scope_tests.rs"]
mod scope_tests;
