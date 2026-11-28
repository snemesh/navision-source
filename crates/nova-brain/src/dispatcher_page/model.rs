// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Projection of the form into the registry's owned render model, without I/O or diff work.
use super::*;
use crate::dispatcher_settings::Application;
use nova_settings::dispatcher::{DispatcherAction as A, DispatcherModel, Inspect, Line, Part, Tone};

impl Page {
    pub fn model(&self) -> DispatcherModel {
        let d = self.draft();
        let project = matches!(self.scope(), Scope::Project { .. });
        let fields = Input::ALL.iter().map(|input| {
            let field = &d.fields[input.index()]; let caret = field.caret();
            let anchor = field.selection().map_or(caret, |r| if r.start == caret { r.end } else { r.start });
            nova_settings::Field { text: field.text().into(), caret, anchor, focused: d.focus == Some(*input),
                placeholder: input.placeholder().into(), ..Default::default() }
        }).collect();
        let changes = d.changes();
        let (skill_groups, skill_sheet) = extend::skill_view(&self.scope(), &d.extras);
        let unsaved = changes.iter().map(|c| format!("{} ({})", c.what, c.how)).collect::<Vec<_>>().join(", ");
        let saved = match d.backend.snapshot() {
            Some(s) if changes.is_empty() && !d.last_reason.is_empty() =>
                format!("Все изменения сохранены · ревизия {} · причина: «{}»", s.record.revision, d.last_reason),
            Some(s) if changes.is_empty() && s.record.revision > 0 => format!("Все изменения сохранены · ревизия {}", s.record.revision),
            _ => String::new(),
        };
        DispatcherModel {
            scopes: self.scopes.iter().map(|(_, name)| name.clone()).collect(), scope: self.scope, scope_menu: self.menu, tab: self.tab,
            project, busy: self.pending > 0, about: about(&self.scope()).into(), state: self.state(),
            banner: self.service.banner(self.asking_restart).map(Box::new), locked: !self.writable(Input::Rules),
            note: d.note.clone(), error: d.error.clone(), inherit: d.inherit, inherited: self.inherited(), auto: d.auto, fields,
            recipe: self.recipe(), unsaved, saved, roots: d.roots.clone(),
            knowledge: d.facts.clone(), found_at: d.found_at.clone(),
            tools: Box::new(nova_settings::dispatcher::Tools { skill_groups, skill_sheet,
                availability: [d.availability.as_str()].into_iter().chain(d.extras.notes.iter().map(String::as_str))
                    .filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n"),
            connections: extend::connection_rows(&d.extras), connections_note: d.extras.connections_note.clone(),
            server_form: d.extras.server_form, server_user: d.extras.server_user, skill_reach: d.extras.reach }),
            ledger: d.goals.clone(), selected_goal: d.selected, goal_status: d.status,
            panel_title: d.panel.0.clone(), panel_lines: d.panel.1.clone(), skill_form: d.skill_form,
            next_history: d.backend.history.next_role().is_some() || d.backend.history.next_project().is_some(),
            project_history: d.backend.history.project.is_some(),
            soul: Box::new(self.soul_view()),
            built_in: Box::new(d.built_in_view()),
            desk: Box::new(self.desk_view()),
        }
    }

    /// What the running Dispatcher has, never claimed without the service's word.
    fn state(&self) -> Line {
        let d = self.draft();
        let Some(snapshot) = d.backend.snapshot().filter(|_| self.service.usable()) else {
            return match &self.service {
                Service::Loading => Line { tone: Tone::Off, title: "Загружаю настройки…".into(), sub: String::new() },
                _ => Line { tone: Tone::Bad, title: "Настройки недоступны".into(), sub: "служба Помощника не может их выдать — подробности ниже".into() },
            };
        };
        let revision = snapshot.record.revision;
        if revision == 0 && snapshot.running.is_empty() {
            return Line { tone: Tone::Off, title: "Свои правила пока не заданы".into(), sub: "Диспетчер работает по встроенной роли NovaOS".into() };
        }
        if snapshot.running.is_empty() {
            return Line { tone: Tone::Ok, title: "Сохранено — Диспетчер получит это при запуске".into(),
                sub: format!("ревизия {revision} · сейчас не запущен") };
        }
        let states: Vec<_> = snapshot.running.iter().map(|r| d.backend.application(r.revision.as_ref())).collect();
        if states.iter().all(|s| *s == Application::Running) {
            Line { tone: Tone::Ok, title: "Работает с этими правилами".into(), sub: format!("ревизия {revision} · подтверждено при его запуске") }
        } else if states.contains(&Application::Unknown) {
            Line { tone: Tone::Off, title: "Применение неизвестно".into(), sub: "служба не сообщила, с какими правилами запущен Диспетчер".into() }
        } else {
            Line { tone: Tone::Warn, title: "Сохранено — применится при следующем запуске".into(),
                sub: format!("сохранена ревизия {revision} · работающий Диспетчер на прежней") }
        }
    }

    /// The general rules' size, as the project's effective text holds them (it starts with them when inherited).
    fn inherited(&self) -> usize {
        let d = self.draft();
        d.backend.snapshot().map_or(0, |s| {
            // In знаки, as the switch says, without the blank line that joins them to the project's own.
            let own = saving::rules_text(&s.record.settings).chars().count();
            let joint = if own > 0 { 2 } else { 0 };
            saving::rules_text(&s.effective).chars().count().saturating_sub(own + joint)
        })
    }

    fn recipe(&self) -> Vec<Part> {
        let d = self.draft();
        let project = matches!(self.scope(), Scope::Project { .. });
        let edits = d.saved_wording().edits.len();
        let mut parts = vec![Part { title: "Встроенные правила NovaOS".into(),
            sub: match edits { 0 => "Базовый текст этой сборки".into(), n => format!("Базовый текст этой сборки и ваши правки: {n}") },
            size: d.base().map(|b| b.chars().count()), action: Some(("Встроенные →".into(), A::Tab(TAB_BUILT_IN))) },
            Part { title: "Встроенная роль менеджера NovaOS".into(),
            sub: "Как вести цели, задачи и журнал. Меняется только с обновлением NovaOS".into(),
            size: d.backend.snapshot().map(|s| s.built_in_manager.chars().count()).filter(|n| *n > 0),
            action: Some(("Показать".into(), A::Inspect(Inspect::Manager))) }];
        if project {
            parts.push(Part { title: "Общие правила всех проектов".into(),
                sub: if d.inherit { "Учитываются — выключатель выше" } else { "Не учитываются — выключатель выше" }.into(),
                size: d.inherit.then(|| self.inherited()), action: Some(("Показать".into(), A::Inspect(Inspect::Defaults))) });
        }
        parts.push(Part { title: "Правила Диспетчера".into(), sub: "Поле выше".into(),
            size: Some(d.text(Input::Rules).chars().count()), action: None });
        if project {
            parts.push(Part { title: "Инструкции проекта".into(), sub: "Их же получают все агенты проекта".into(),
                size: Some(d.text(Input::ProjectInstructions).chars().count()), action: None });
            let count = if d.auto { d.found.len() } else { d.paths.len() };
            parts.push(Part { title: format!("Знания: {count} {}", sources_word(count)), sub: "Список путей; Диспетчер читает их сам, когда нужно".into(),
                size: None, action: Some(("Знания →".into(), A::Tab(TAB_KNOWLEDGE))) });
        }
        parts.push(Part { title: "Навыки и подключения".into(), sub: "Загружаются по необходимости".into(), size: None,
            action: Some(("Навыки →".into(), A::Tab(TAB_SKILLS))) });
        parts
    }
}

fn about(scope: &Scope) -> &'static str {
    match scope {
        Scope::Defaults => "Общие правила для Диспетчеров всех проектов. Проект может их дополнить.",
        Scope::System => "Диспетчер вне проектов: окно Помощника, система, общие задачи. Общие правила проектов его не касаются.",
        Scope::Project { .. } => "Диспетчер этого проекта. Общие правила учитываются, пока включено ниже.",
    }
}

fn sources_word(n: usize) -> &'static str { nova_words::plural(n, ["источник", "источника", "источников"]) }
