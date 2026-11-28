// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Form actions use the same agentd requests as MCP; clipboard remains the host's.
use super::*;
use nova_agent::{ledger::{Change, Status}, wire::Request};
use nova_settings::dispatcher::{DispatcherAction as A, Inspect};

impl Page {
    pub fn action(&mut self, action: A) {
        let result = self.try_action(action);
        if let Err(error) = result { self.draft_mut().error = error; }
    }
    fn try_action(&mut self, action: A) -> Result<(), String> {
        match action {
            A::ScopeMenu => self.menu = !self.menu,
            A::DeskConsent(on) => self.desk_consent(on),
            A::Scope(i) if i < self.scopes.len() => {
                self.keep(); self.scope = i; self.menu = false; self.ensure(); self.draft_mut().focus = None; self.refresh();
            }
            A::Scope(_) => (),
            A::Tab(i) => { self.keep(); self.tab = i.min(TAB_LEDGER); self.draft_mut().focus = None; self.draft_mut().panel = Default::default();
                self.draft_mut().note.clear();
                if self.tab == TAB_LEDGER { self.ledger(); }
                if self.tab == TAB_SKILLS { self.sources(); }
                if self.tab == TAB_KNOWLEDGE { self.knowledge_facts(); }
                if self.tab == TAB_BUILT_IN { self.ask_built_in(); }
                if self.tab == TAB_CONNECTIONS || (self.tab == TAB_KNOWLEDGE && self.draft().extras.connections.is_empty()) { self.connections(); }
            }
            A::Caret(input, byte) => {
                // Leaving a field is a moment to keep its text on disk; typing itself writes nothing.
                if self.draft().focus.is_some_and(|f| f != input) { self.keep(); }
                self.pointer(input, byte, nova_edit::Gesture::Place);
            }
            A::Inherit(value) => { self.draft_mut().inherit = value; self.changed(); }
            A::Auto(value) => { self.draft_mut().auto = value; self.changed(); if value { self.scan(); } else { self.knowledge_facts(); } }
            A::ManualFromFound => {
                let d = self.draft_mut(); d.paths = d.found.clone(); d.auto = false; self.changed(); self.knowledge_facts();
            }
            A::OpenPath(i) => {
                let d = self.draft();
                let path = d.facts_of.get(i).ok_or("Путь не найден.")?;
                let folder = d.backend.project.as_ref().and_then(|p| p.folder()).map(std::path::Path::new);
                let full = folder.filter(|_| !std::path::Path::new(path).is_absolute()).map_or_else(|| path.clone(), |f| f.join(path).display().to_string());
                let program = if std::path::Path::new(&full).is_dir() { "nova-files" } else { "nova-editor" };
                self.job(Kind::Opened, Work::Open(program.into(), vec![full]));
            }
            A::Save => self.save_all()?,
            A::Discard => self.discard(),
            A::Reason(which) => self.reason(which),
            A::Retry => { self.asking_restart = false; self.service = Service::Loading; self.open(); }
            A::RestartService(false) => { self.asking_restart = true; self.job(Kind::Service, Work::Service); }
            A::RestartService(true) => { self.asking_restart = false; self.restart = true; self.keep();
                self.draft_mut().note = "Служба перезапускается. Когда она вернётся, нажмите «Проверить снова».".into(); }
            A::AddRoot | A::AddKnowledge => {
                let (input, root) = if action == A::AddRoot { (Input::RootPath, true) } else { (Input::KnowledgePath, false) };
                let path = self.draft().text(input).trim().to_string();
                if path.is_empty() { return Err("Введите путь.".into()); }
                if root && !std::path::Path::new(&path).is_absolute() { return Err("Папка навыков должна иметь абсолютный путь.".into()); }
                let d = self.draft_mut(); let paths = if root { &mut d.roots } else { &mut d.paths };
                if !paths.contains(&path) { paths.push(path); } d.set(input, ""); self.changed();
                // The list shows the added path once the disk is asked about it.
                if !root { self.knowledge_facts(); }
            }
            A::RemoveRoot(i) => { if i < self.draft().roots.len() { self.draft_mut().roots.remove(i); self.changed(); } }
            // The row pressed is the path it shows, not the list's i-th one: the two differ until the facts come.
            A::RemoveKnowledge(i) => {
                let Some(path) = self.draft().facts_of.get(i).cloned() else { return Ok(()) };
                let d = self.draft_mut();
                if let Some(at) = d.paths.iter().position(|p| *p == path) { d.paths.remove(at); self.changed(); self.knowledge_facts(); }
            }
            A::SaveRules | A::SaveProject | A::SaveKnowledge => self.save_all()?,
            A::Inspect(Inspect::Manager) => {
                let text = self.draft().backend.snapshot().ok_or("Дождитесь загрузки правил.")?.built_in_manager.clone();
                self.draft_mut().panel = ("Встроенная роль менеджера NovaOS · только чтение".into(), text.lines().map(String::from).collect());
            }
            A::Inspect(Inspect::Defaults) => self.job(Kind::Inspect, Work::Defaults),
            A::Inspect(Inspect::Effective) => {
                let d = self.draft();
                let manager = d.backend.snapshot().map(|s| s.built_in_manager.clone()).filter(|t| !t.is_empty());
                self.job(Kind::Inspect, Work::Preview { scope: self.scope(), instructions: d.text(Input::Rules).into(),
                    additions: manager, inherit: d.inherit, project: d.text(Input::ProjectInstructions).into() });
            }
            A::History(project) => {
                self.draft_mut().backend.history = Default::default();
                let request = self.draft().backend.history_page(project, 0, None);
                self.job(Kind::History(project), Work::Agent(request));
            }
            A::NextHistory => {
                let project = self.draft().backend.history.project.is_some();
                let history = &self.draft().backend.history;
                let after = if project { history.next_project() } else { history.next_role() }.ok_or("Это последняя страница.")?;
                self.job(Kind::History(project), Work::Agent(self.draft().backend.history_page(project, after, None)));
            }
            A::SelectGoal(id) => {
                let goal = self.draft().goals.iter().find(|g| g.id == id).cloned().ok_or("Цель не найдена.")?;
                if goal.hidden { return Err("Содержимое цели скрыто службой.".into()); }
                let d = self.draft_mut(); d.selected = Some(id); d.set(Input::Goal, &goal.goal); d.set(Input::Criterion, &goal.criterion);
                d.set(Input::GoalReason, ""); d.status = status_index(&goal.status);
            }
            A::Status(i) => { self.draft_mut().status = i.min(3); self.changed(); }
            A::SaveGoal | A::ReopenGoal => {
                let d = self.draft(); let id = d.selected.ok_or("Выберите цель.")?;
                let why = d.text(Input::GoalReason).trim().to_string(); if why.is_empty() { return Err("Укажите причину решения.".into()); }
                let status = if action == A::ReopenGoal { Status::Open } else { *statuses().get(d.status).ok_or("Выберите статус цели.")? };
                let change = Change { goal: Some(d.text(Input::Goal).into()), done_when: Some(d.text(Input::Criterion).into()),
                    status: Some(status), note: Some(why) };
                self.job(Kind::GoalSaved, Work::Agent(Request::Goal { id, change }));
            }
            A::OpenChat(id) => self.job(Kind::Opened, Work::Open("nova-brain".into(), vec!["--session".into(), id.to_string()])),
            A::Refresh => { self.refresh(); if self.tab == TAB_KNOWLEDGE { self.scan(); self.knowledge_facts(); } }
            A::CheckSkills => {
                let d = self.draft();
                self.job(Kind::Sources, Work::Sources { project: d.backend.project.clone(), roots: d.roots.clone() });
                self.draft_mut().availability = "Готовлю навыки так, как при запуске…".into();
            }
            A::NewSkill => { let d = self.draft_mut(); d.skill_form = true; d.extras.sheet = false; }
            A::SaveSkill => self.create_skill()?,
            A::EditSkill(i) => self.open_skill(i)?,
            A::ClosePanel => {
                self.asking_restart = false; let d = self.draft_mut(); d.panel = Default::default(); d.skill_form = false;
                d.built.asking_reset = false;
                d.extras.sheet = false; d.extras.staged = None; d.extras.server_form = false;
            }
            A::AddSkill | A::SkillReach(_) | A::StageSkill | A::InstallSkill(_) | A::ServerForm | A::ServerUser(_) | A::AddServer
            | A::Turn(..) | A::OpenKit => self.extension(action)?,
            A::SoulProfile(_) | A::SoulHumor(_) | A::SoulDark(_) | A::SoulTalk(_) | A::SoulFeminine(_) | A::SoulOn(_) | A::SoulInspire(_)
            | A::SoulOwnScope(_) | A::SoulReset | A::SoulTextBack | A::SoulHide(_) | A::SoulRemove(_) | A::SoulAdd | A::SoulFetch
            | A::SoulPick(_) | A::SoulTake | A::SoulSheet(_) | A::SoulSituation(_) | A::SoulSource(_) => self.soul_action(action)?,
            A::BuiltInVariant { .. } | A::KeepMine(_) | A::TakeBuild(_) | A::UndoEdit(_) | A::ResetBuiltIn(_) | A::CompareBase
            | A::BuildChanges => self.built_in_action(action)?,
        }
        Ok(())
    }
    // The note stays while typing: a line vanishing under the pointer moved the buttons it was aimed at.
    pub fn changed(&mut self) {
        let d = self.draft_mut(); d.seq += 1; d.error.clear();
        if d.focus == Some(Input::BuiltIn) { d.count_edits(); }
    }
    /// Whether `input` takes typing now: the rules wait for the saved settings, so a draft is never typed over blind.
    pub fn writable(&self, input: Input) -> bool {
        let d = self.draft();
        match input {
            Input::Rules | Input::Additions | Input::Reason | Input::SoulText => d.backend.snapshot().is_some() && self.service.usable(),
            Input::ProjectInstructions | Input::KnowledgePath => d.backend.project.is_some() && self.service.usable(),
            // A project's built-in text is read here; it is edited for all projects at once.
            Input::BuiltIn => d.base().is_some() && !matches!(self.scope(), Scope::Project { .. }) && self.service.usable(),
            _ => true,
        }
    }
    pub fn key_press(&mut self, key: nova_edit::Key, mods: nova_edit::Mods, text: Option<&str>) -> Option<nova_edit::Clip> {
        let input = self.draft().focus?;
        if !self.writable(input) {
            // Read-only: selection and copy still work, nothing changes the text.
            let command = nova_edit::command(key, mods)?;
            let d = self.draft_mut(); let field = &mut d.fields[input.index()]; let before = field.text().to_string();
            let clip = field.apply(&command, &nova_edit::Lines::plain(field.text()));
            if field.text() != before { *field = nova_edit::Field::new(&before); return None; }
            return clip.filter(|c| matches!(c, nova_edit::Clip::Copy(_)));
        }
        if key == nova_edit::Key::Enter && input == Input::SkillSource { self.action(A::StageSkill); return None; }
        if key == nova_edit::Key::Enter && input == Input::Reason { self.save_all().unwrap_or_else(|e| self.draft_mut().error = e); return None; }
        if key == nova_edit::Key::Enter && input == Input::SoulLink { self.action(A::SoulFetch); return None; }
        if key == nova_edit::Key::Enter && matches!(input, Input::Rules | Input::Additions | Input::ProjectInstructions | Input::SoulText
            | Input::SoulExample | Input::BuiltIn
            | Input::Goal | Input::Criterion | Input::GoalReason | Input::SkillText) {
            self.draft_mut().fields[input.index()].type_text("\n"); self.changed(); return None;
        }
        let d = self.draft_mut(); let field = &mut d.fields[input.index()]; let before = field.revision();
        let clip = if let Some(command) = nova_edit::command(key, mods) { field.apply(&command, &nova_edit::Lines::plain(field.text())) }
            else { if let Some(text) = text { field.type_text(text); } None };
        if self.draft().fields[input.index()].revision() != before { self.changed(); } clip
    }
    pub fn paste(&mut self, text: &str) {
        if let Some(input) = self.draft().focus.filter(|i| self.writable(*i)) { self.draft_mut().fields[input.index()].paste(text); self.changed(); }
    }
    /// Disk facts of the manual list (the found list brings its own).
    pub(super) fn knowledge_facts(&mut self) {
        let d = self.draft();
        if d.auto || d.backend.project.is_none() { return; }
        let folder = d.backend.project.as_ref().and_then(|p| p.folder()).map(String::from);
        self.job(Kind::Facts, Work::Facts(folder, d.paths.clone()));
    }

    pub(super) fn scan(&mut self) {
        if let Some(project) = self.draft().backend.project.clone() { self.job(Kind::Knowledge, Work::Knowledge(project)); }
    }
}
pub(super) fn statuses() -> [Status; 4] { [Status::Open, Status::Unclear, Status::Reached, Status::Dropped] }
pub(super) fn status_index(label: &str) -> usize {
    ["В работе", "Уточнение", "Достигнута", "Отменена"].iter().position(|s| *s == label).unwrap_or(4)
}
