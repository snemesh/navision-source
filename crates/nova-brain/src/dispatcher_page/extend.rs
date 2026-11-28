// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Skills and connections of the form: who gets each skill, adding one through the kit's installer, MCP servers per project.
use super::*;
use nova_settings::dispatcher::{ConnRow, DispatcherAction as A, Line, SkillGroup, SkillSheet, SkillView, Tone};
use std::sync::Arc;
use worker::{connections::{Connection, Kind as ConnKind, State}, skills::{Reach, SkillRow, Staged}};

/// What the two tabs hold for a scope.
#[derive(Default)]
pub struct Extras {
    pub skills: Vec<SkillRow>,
    pub notes: Vec<String>,
    /// Installed or created in this window: the running Dispatcher sees them after its next start.
    pub fresh: Vec<std::path::PathBuf>,
    pub sheet: bool,
    pub busy: String,
    pub staged: Option<Arc<Staged>>,
    pub reach: usize,
    pub connections: Vec<Connection>,
    pub connections_note: String,
    pub server_form: bool,
    pub server_user: bool,
}

pub(super) fn reach(i: usize) -> Reach { [Reach::Dispatcher, Reach::Project, Reach::Mine].get(i).copied().unwrap_or(Reach::Dispatcher) }

impl Page {
    pub(super) fn extension(&mut self, action: A) -> Result<(), String> {
        let scope = self.scope();
        let project = self.draft().backend.project.clone();
        let folder = project.as_ref().and_then(|p| p.folder()).map(String::from);
        match action {
            A::AddSkill => { let x = &mut self.draft_mut().extras; x.sheet = true; x.staged = None; x.busy.clear(); }
            A::SkillReach(i) => {
                if i == 1 && project.is_none() { return Err("«Всем агентам проекта» — только у проекта.".into()); }
                self.draft_mut().extras.reach = i.min(2);
            }
            A::StageSkill => {
                let source = self.draft().text(Input::SkillSource).trim().to_string();
                if source.is_empty() { return Err("Укажите, откуда взять навык: папку, архив, git-адрес или owner/repo@skill.".into()); }
                let cwd = folder.unwrap_or_else(|| nova_paths::xdg::home().display().to_string());
                let x = &mut self.draft_mut().extras; x.staged = None; x.busy = format!("Получаю и проверяю: {source}…");
                self.job(Kind::Staged, Work::Stage(source, cwd));
            }
            A::InstallSkill(i) => {
                let staged = self.draft().extras.staged.clone().ok_or("Сначала нажмите «Проверить».")?;
                let reach = reach(self.draft().extras.reach);
                self.draft_mut().extras.busy = "Устанавливаю…".into();
                self.job(Kind::Placed, Work::Place { staged, index: i, reach, scope, project });
            }
            A::ServerForm => self.draft_mut().extras.server_form = true,
            A::ServerUser(user) => self.draft_mut().extras.server_user = user,
            A::AddServer => {
                let d = self.draft();
                let (name, how) = (d.text(Input::ServerName).trim().to_string(), d.text(Input::ServerTarget).trim().to_string());
                if name.is_empty() || how.is_empty() { return Err("Нужны имя сервера и команда или адрес.".into()); }
                let user = d.extras.server_user || folder.is_none();
                self.job(Kind::Connections, Work::AddServer { folder: folder.clone(), name, how, user });
            }
            A::Turn(i, on) => {
                let name = self.draft().extras.connections.get(i).map(|c| c.name.clone()).ok_or("Подключение не найдено.")?;
                let folder = folder.ok_or("Включать и выключать серверы можно у проекта.")?;
                self.job(Kind::Connections, Work::Turn { folder, name, on });
            }
            A::OpenKit => self.job(Kind::Opened, Work::Open("nova-brain".into(), vec!["--kit".into(), "servers".into()])),
            _ => (),
        }
        Ok(())
    }

    pub(super) fn connections(&mut self) {
        let folder = self.draft().backend.project.as_ref().and_then(|p| p.folder()).map(String::from);
        self.job(Kind::Connections, Work::Connections(folder));
    }

    /// «Создать навык»: a template where it is meant to go, opened in the Editor.
    pub(super) fn create_skill(&mut self) -> Result<(), String> {
        let name = self.draft().text(Input::SkillName).trim().to_string();
        if name.is_empty() { return Err("Назовите навык: латинские буквы, цифры и дефис.".into()); }
        let (scope, project, reach) = (self.scope(), self.draft().backend.project.clone(), reach(self.draft().extras.reach));
        self.job(Kind::SkillSaved, Work::CreateSkill { name, reach, scope, project });
        Ok(())
    }

    /// «Открыть» on a skill: its SKILL.md in the Editor; the built-in one is shown read-only.
    pub(super) fn open_skill(&mut self, i: usize) -> Result<(), String> {
        let row = self.draft().extras.skills.get(i).ok_or("Навык не найден.")?;
        if !row.editable { self.action(A::Inspect(nova_settings::dispatcher::Inspect::Manager)); return Ok(()); }
        let path = row.path.display().to_string();
        self.job(Kind::Opened, Work::Open("nova-editor".into(), vec![path]));
        Ok(())
    }
}

/// The skill rows as groups by who gets them, the sheet as the form shows it.
pub(super) fn skill_view(scope: &Scope, x: &Extras) -> (Vec<SkillGroup>, Option<SkillSheet>) {
    let own = nova_paths::xdg::tilde(worker::skills::dispatcher_dir(scope));
    let groups = [
        (Reach::Dispatcher, "Только Диспетчеру", own),
        (Reach::Project, "Всем агентам проекта", ".claude/skills папки проекта и папки из списка ниже".into()),
        (Reach::Mine, "Вам везде", "~/.claude/skills · ~/.agents/skills".into()),
        (Reach::Builtin, "Встроенные NovaOS", "меняются с обновлением".into()),
    ];
    let groups = groups.into_iter().filter(|(r, ..)| !(matches!(scope, Scope::Defaults | Scope::System) && *r == Reach::Project)
        || x.skills.iter().any(|s| s.reach == *r))
        .map(|(r, title, hint)| SkillGroup { title: title.into(), hint, rows: x.skills.iter().enumerate().filter(|(_, s)| s.reach == r)
            .map(|(index, s)| SkillView { name: s.name.clone(), description: s.description.clone(),
                origin: nova_paths::xdg::tilde(s.path.parent().unwrap_or(&s.path)), claude: s.claude, codex: s.codex,
                editable: s.editable, fresh: x.fresh.iter().any(|f| s.path.starts_with(f)), index }).collect() }).collect();
    let sheet = x.sheet.then(|| {
        let staged = x.staged.as_ref().map(|st| st.skills.iter().map(|s| {
            let (tone, verdict) = match s.verdict {
                nova_vet::Verdict::Safe => (Tone::Ok, "проверка: безопасно"),
                nova_vet::Verdict::Questions => (Tone::Warn, "проверка: есть что посмотреть — ниже"),
                nova_vet::Verdict::Danger => (Tone::Bad, "проверка: опасно — ставьте через «Настроить», там подробный разбор"),
            };
            Line { tone, title: s.name.clone(), sub: format!("{} · {verdict}", s.description) }
        }).collect()).unwrap_or_default();
        let findings = x.staged.as_ref().map(|st| st.skills.iter().flat_map(|s| s.findings.iter().map(move |f| format!("{}: {f}", s.name)))
            .collect()).unwrap_or_default();
        SkillSheet { reach: x.reach, busy: x.busy.clone(), staged, findings, may_install: x.staged.is_some() }
    });
    (groups, sheet)
}

pub(super) fn connection_rows(x: &Extras) -> Vec<ConnRow> {
    x.connections.iter().map(|c| {
        let tone = match &c.state { State::Ready => Tone::Ok, State::NeedsLogin | State::NotSetUp | State::Approval => Tone::Warn,
            State::Failed(_) => Tone::Bad, State::Unknown => Tone::Off };
        let tag = match &c.kind {
            ConnKind::Builtin => "Встроенный".to_string(), ConnKind::ClaudeAi => "Коннектор claude.ai".into(),
            ConnKind::Telegram => "Коннектор NovaOS".into(), ConnKind::Plugin(p) => format!("Плагин {p}"),
            ConnKind::Mcp { scope } => match scope {
                Some(crate::kit::servers::Scope::User) => "MCP · везде".into(),
                Some(crate::kit::servers::Scope::Project) => "MCP · .mcp.json проекта".into(),
                Some(crate::kit::servers::Scope::Local) => "MCP · только эта папка".into(), None => "MCP".into(),
            },
        };
        let codex = match c.codex { Some(true) => " · Codex тоже", Some(false) => " · Codex: нет", None => "" };
        ConnRow { name: c.name.clone(), detail: format!("{}{codex}", c.detail), tone, tag, here: c.here, knowledge: c.knowledge_like }
    }).collect()
}
