// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reply routing preserves each scope's unsaved text, tells the service's state, and ignores obsolete results.
use super::*;
use nova_agent::wire::Message;
use saving::rules_text;

impl Page {
    pub fn receive(&mut self, mut reply: worker::Reply) {
        self.pending = self.pending.saturating_sub(1);
        // The consent is the page's, not a scope's, and an older service's refusal of it is no older service.
        if user_desk::is_desk(&reply) {
            let result = std::mem::replace(&mut reply.result, Ok(Answer::Done(String::new())));
            return self.desk_received(result);
        }
        let loading = matches!(reply.kind, Kind::Projects | Kind::LoadRules | Kind::LoadProject);
        let mut result = std::mem::replace(&mut reply.result, Ok(Answer::Done(String::new())));
        let project_save = matches!(reply.kind, Kind::SaveProject | Kind::SaveKnowledge);
        if project_save {
            result = result.and_then(|answer| confirmed_project_save(&reply.scope, answer));
            if result.is_err() {
                if let Some(draft) = self.drafts.get_mut(&reply.scope) { draft.project_save = None; }
            }
        }
        let answer = match result {
            Ok(answer) => answer,
            // The client turns the service's refusal into an error: an older build that does not know the request.
            Err(error) if service::unknown_request(&error) => {
                self.service = Service::Old(Default::default());
                self.job(Kind::Service, Work::Service);
                return self.keep_shown(&reply.scope);
            }
            Err(error) if loading => { self.service = Service::Down(error); return self.keep_shown(&reply.scope) }
            Err(error) if matches!(reply.kind, Kind::Found) => return self.soul_found(&reply.scope, Err(error)),
            Err(error) => {
                // A soul not saved: the window shows the saved one again, not the choice that did not go.
                if matches!(reply.kind, Kind::SaveSoul) { if let Some(d) = self.drafts.get_mut(&reply.scope) { d.soul_loaded(); } }
                if let Some(d) = self.drafts.get_mut(&reply.scope) { d.error = error; d.extras.busy.clear(); }
                return
            }
        };
        let mut after = After::default();
        match answer {
            Answer::Agent(message, lines) => self.agent(&reply, *message, lines, &mut after),
            Answer::Drafts(kept) => {
                for (key, draft) in &mut self.drafts {
                    if let Some(k) = kept.get(key) { draft.restore = Some(k.clone()); restore(draft); }
                }
                self.kept = kept;
            }
            Answer::Found(found) => return self.soul_found(&reply.scope, Ok(found)),
            Answer::Service(update) => if matches!(self.service, Service::Old(_)) { self.service = Service::Old(update) },
            Answer::Done(note) => if let Some(d) = self.drafts.get_mut(&reply.scope) { if !note.is_empty() { d.note = note; } },
            Answer::Placed(file, said) => if let Some(d) = self.drafts.get_mut(&reply.scope) {
                d.note = said; d.skill_form = false; d.extras.fresh.push(file);
                d.extras.sheet = false; d.extras.staged = None; d.extras.busy.clear(); after.sources = true;
            },
            other => if let Some(d) = self.drafts.get_mut(&reply.scope) {
                if !matches!(reply.kind, Kind::Knowledge | Kind::Facts | Kind::Skills | Kind::Sources) { d.error.clear(); }
                other_answer(d, other)
            },
        }
        if project_save { self.project_saved(&reply); }
        if after.keep { self.keep_scope(&reply.scope); }
        if reply.scope == self.key() {
            if after.scan { self.scan(); }
            if after.facts { self.knowledge_facts(); }
            if after.sources && self.tab == TAB_SKILLS { self.sources(); }
            if after.ledger { self.ledger(); }
        }
    }

    fn agent(&mut self, reply: &worker::Reply, message: Message, lines: Vec<String>, after: &mut After) {
        if let Message::Projects { projects } = message {
            self.projects = projects;
            let current = self.scopes[self.scope].0.clone();
            self.scopes.truncate(2);
            self.scopes.extend(self.projects.iter().map(|p| (Scope::Project { id: p.id.clone() }, format!("Проект «{}»", p.name))));
            self.scope = self.scopes.iter().position(|(s, _)| *s == current).unwrap_or(0);
            self.ensure();
            return;
        }
        if let Message::Error { message } = &message {
            if service::unknown_request(message) {
                self.service = Service::Old(Default::default());
                self.job(Kind::Service, Work::Service);
                return self.keep_shown(&reply.scope);
            }
        }
        let Some(draft) = self.drafts.get_mut(&reply.scope) else { return };
        if !matches!(reply.kind, Kind::SaveRules | Kind::SaveSoul | Kind::SaveProject | Kind::SaveKnowledge) { draft.error.clear(); }
        match message {
            message @ Message::DispatcherSettings { .. } => {
                if matches!(reply.kind, Kind::LoadRules | Kind::BuiltIn) { self.service = Service::Ready; }
                settings(draft, reply, message, lines, after);
            }
            Message::Ok if matches!(reply.kind, Kind::GoalSaved) => {
                draft.note = "Решение записано в журнале.".into(); after.ledger = true;
                if reply.seq == draft.seq { draft.set(Input::GoalReason, ""); }
            }
            Message::Ok => (),
            Message::Error { message } => {
                if loading(reply.kind) { self.service = Service::Down(message); } else { draft.error = message; }
            }
            _ => draft.error = "Служба ответила не тем, что ждало окно. Нажмите «Обновить».".into(),
        }
    }

    /// The shown scope's text goes to disk while the service cannot take it.
    fn keep_shown(&mut self, scope: &str) { if scope == self.key() { self.keep(); } }
}

fn confirmed_project_save(scope: &str, answer: Answer) -> Result<Answer, String> {
    if let Answer::Agent(message, _) = &answer {
        match message.as_ref() {
            Message::DispatcherSettings { snapshot } if snapshot.history.is_none()
                && snapshot.project.as_ref().is_some_and(|project| project.history.is_none())
                && super::key(&snapshot.record.scope) == scope => return Ok(answer),
            Message::Error { message } => return Err(message.clone()),
            _ => (),
        }
    }
    Err("Служба не подтвердила сохранение проекта. Обновите снимок перед повтором.".into())
}

fn loading(kind: Kind) -> bool { matches!(kind, Kind::Projects | Kind::LoadRules | Kind::LoadProject) }

#[derive(Default)]
struct After { scan: bool, facts: bool, sources: bool, ledger: bool, keep: bool }

fn settings(draft: &mut Draft, reply: &worker::Reply, message: Message, lines: Vec<String>, after: &mut After) {
    let (role_dirty, instructions_dirty, knowledge_dirty) = (draft.role_dirty(), draft.instructions_dirty(), draft.knowledge_dirty());
    let built_dirty = draft.built_in_dirty();
    draft.backend.receive(message);
    match reply.kind {
        Kind::History(project) => {
            draft.panel = (if project { "История инструкций проекта" } else { "История правил Диспетчера" }.into(),
                if lines.is_empty() { vec!["История пока пуста".into()] } else { lines });
        }
        // The built-in text comes with the saved settings, as a Get's.
        Kind::LoadRules | Kind::SaveRules | Kind::BuiltIn => {
            let saving = matches!(reply.kind, Kind::SaveRules);
            if reply.seq == draft.seq && (saving || !role_dirty) {
                if let Some(snapshot) = draft.backend.snapshot() {
                    let saved = snapshot.record.settings.clone();
                    draft.set(Input::Rules, &rules_text(&saved)); draft.inherit = saved.inherit_defaults; draft.roots = saved.skill_roots;
                }
            }
            draft.soul_loaded();
            if reply.seq == draft.seq && (saving || !built_dirty) { draft.built_in_loaded(); }
            if let Some(text) = draft.backend.snapshot().map(|s| rules_text(&s.record.settings)) {
                let dirty = !saving && draft.text(Input::Rules) != text;
                base::loaded(&mut draft.bases.rules, &text, dirty);
            }
            if saving { saved(draft, reply, after); } else { restore(draft); }
            after.sources = true;
        }
        Kind::SaveSoul => {
            // Said in place by the soul's status row: a line appearing above moved the profiles under the pointer (check-live 16.11).
            draft.soul_loaded();
            if reply.seq == draft.seq && !draft.text(Input::Reason).is_empty() && draft.changes().is_empty() { draft.set(Input::Reason, ""); }
        }
        Kind::LoadProject | Kind::SaveProject | Kind::SaveKnowledge => {
            if let Some(project) = draft.backend.project.as_ref().filter(|_| reply.seq == draft.seq) {
                let instructions = (matches!(reply.kind, Kind::SaveProject)
                    || matches!(reply.kind, Kind::LoadProject) && !instructions_dirty).then(|| project.instructions.clone());
                if matches!(reply.kind, Kind::SaveKnowledge) || matches!(reply.kind, Kind::LoadProject) && !knowledge_dirty {
                    draft.auto = project.knowledge_auto.unwrap_or(project.knowledge.is_empty()); draft.paths = project.knowledge.clone();
                }
                if let Some(text) = instructions { draft.set(Input::ProjectInstructions, &text); }
            }
            if let Some(text) = draft.backend.project.as_ref().map(|p| p.instructions.clone()) {
                let dirty = !matches!(reply.kind, Kind::SaveProject) && draft.text(Input::ProjectInstructions) != text;
                base::loaded(&mut draft.bases.project, &text, dirty);
            }
            if matches!(reply.kind, Kind::LoadProject) { restore(draft); } else { saved(draft, reply, after); }
            after.scan = draft.auto; after.facts = !draft.auto; after.sources = true;
        }
        _ => (),
    }
}

/// A save went through: its reason is remembered for «сохранено» and cleared (unless typing went on), the draft forgotten.
fn saved(draft: &mut Draft, reply: &worker::Reply, after: &mut After) {
    let all_saved = draft.changes().is_empty();
    draft.note = if all_saved { "Сохранено. Работающий Диспетчер получит это при следующем запуске; текущая работа продолжается." }
        else { "Часть изменений сохранена." }.into();
    if reply.seq == draft.seq && !draft.text(Input::Reason).is_empty() && all_saved {
        draft.last_reason = draft.text(Input::Reason).to_string();
        draft.set(Input::Reason, "");
    }
    after.keep = true;
}

/// A kept draft goes over the saved text once that text is here, and is said to be unsaved.
fn restore(draft: &mut Draft) {
    let Some(kept) = draft.restore.clone() else { return };
    let mut used = false;
    if let (Some(rules), Some(snapshot)) = (&kept.rules, draft.backend.snapshot()) {
        if *rules != rules_text(&snapshot.record.settings) && !draft.rules_dirty() {
            draft.set(Input::Rules, rules);
            // Written over the text it was kept with, not over the one here now.
            draft.bases.rules = kept.rules_base.clone().or_else(|| draft.bases.rules.take());
        }
        used = true;
    }
    if let (Some(text), Some(project)) = (&kept.project, draft.backend.project.as_ref()) {
        if *text != project.instructions && !draft.instructions_dirty() {
            draft.set(Input::ProjectInstructions, text);
            draft.bases.project = kept.project_base.clone().or_else(|| draft.bases.project.take());
        }
        used = true;
    }
    let rules_waits = kept.rules.is_some() && draft.backend.snapshot().is_none();
    let project_waits = kept.project.is_some() && draft.backend.project.is_none();
    if used && !rules_waits && !project_waits {
        draft.restore = None;
        if draft.rules_dirty() || draft.instructions_dirty() {
            draft.note = format!("Восстановлен несохранённый текст от {}. Сохраните его или нажмите «Отменить правки».", worker::when(kept.at_ms));
        }
    } else if rules_waits && draft.backend.snapshot().is_none() && draft.text(Input::Rules).is_empty() {
        // Shown read-only until the saved settings come: the user sees their text is still here.
        if let Some(rules) = &kept.rules { draft.set(Input::Rules, rules); }
    }
}

fn other_answer(draft: &mut Draft, answer: Answer) {
    match answer {
        Answer::Ledger(goals) => {
            let dirty = draft.selected.and_then(|id| draft.goals.iter().find(|g| g.id == id)).is_some_and(|goal|
                draft.text(Input::Goal) != goal.goal || draft.text(Input::Criterion) != goal.criterion
                || draft.status != actions::status_index(&goal.status));
            draft.goals = goals;
            if let Some(goal) = draft.selected.and_then(|id| draft.goals.iter().find(|g| g.id == id).cloned()) {
                if !dirty { draft.set(Input::Goal, &goal.goal); draft.set(Input::Criterion, &goal.criterion);
                    draft.status = actions::status_index(&goal.status); }
            }
        }
        Answer::Sources(_, availability) => draft.availability = availability,
        Answer::Skills(rows, notes) => { draft.extras.skills = rows; draft.extras.notes = notes; }
        Answer::Staged(staged) => {
            draft.extras.busy = if staged.skills.is_empty() { "В источнике нет навыков (папок с SKILL.md).".into() }
                else { format!("Найдено в {}: {}. Выберите, кому навык, и нажмите «Установить».", staged.origin, staged.skills.len()) };
            draft.extras.staged = Some(staged);
        }
        Answer::Connections(list, said) => { draft.extras.connections = list; draft.extras.connections_note = said; draft.extras.server_form = false; }
        Answer::Knowledge(revision, found, facts) => {
            if draft.auto && draft.backend.project.as_ref().is_some_and(|p| p.revision == revision) {
                draft.facts_of = found.clone(); draft.found = found; draft.facts = facts; draft.found_at = worker::when(saving::now_ms());
            }
        }
        Answer::Facts(paths, facts) => if !draft.auto && paths == draft.paths { draft.facts = facts; draft.facts_of = paths },
        Answer::Text(title, lines) => draft.panel = (title, lines),
        _ => (),
    }
}
