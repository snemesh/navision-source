// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Skills and Connections tabs: what the Dispatcher can load or reach, by who else gets it, and how to add more.
use super::*;
use nova_settings::dispatcher::REACHES;

pub(super) fn skills(c: &mut Ctx, v: &DispatcherModel, x: f32, mut y: f32, w: f32, m: &mut dyn Measure) {
    y = paragraph(c, x, y, w, "Навык — папка с SKILL.md: инструкция, которую агент загружает сам, когда задача подходит. \
        Здесь видно, кому какой навык достаётся. Устанавливает тот же установщик, что «Настроить» в Помощнике.", m);
    if v.skill_form {
        y = c.group_title(x, y, "Новый навык");
        y = reach(c, v, x, y, w, m);
        y = field(c, v, Input::SkillName, (x, y, w), 1, "", m);
        y = field(c, v, Input::SkillText, (x, y, w), 8, "", m);
        flow(c, (x, y, w), "skill-save", &[("Создать навык", A::SaveSkill), ("Отмена", A::ClosePanel)], true, Size::M, m);
        return;
    }
    if let Some(sheet) = &v.tools.skill_sheet {
        y = c.group_title(x, y, "Добавить навык");
        y = paragraph(c, x, y - 4.0, w, "Чужой навык — чужой код: перед установкой покажу, что внутри.", m);
        y = field(c, v, Input::SkillSource, (x, y, w), 1, "", m) - 6.0;
        y = flow(c, (x, y, w), "skill-stage", &[("Проверить", A::StageSkill), ("Отмена", A::ClosePanel)], true, Size::S, m);
        y = reach(c, v, x, y, w, m);
        if !sheet.busy.is_empty() { y = paragraph(c, x, y, w, &sheet.busy, m); }
        if !sheet.staged.is_empty() {
            let mut g = Group::new(c, "dispatcher-staged", x, y, w);
            for (i, line) in sheet.staged.iter().enumerate() {
                let (icon, colors) = tone(c, line.tone);
                let ok = line.tone != Tone::Bad && sheet.may_install;
                let at = long_row(c, &mut g, &format!("dispatcher-staged-{i}"), (&line.title, &line.sub), Some((icon, colors)),
                    if ok { 110.0 } else { 0.0 }, m);
                if ok {
                    c.button_row(&format!("dispatcher-staged-go-{i}"), at.x + at.w, at.y, Size::S,
                        &[(Tint::Accent(c.accent()[1]), "Установить", A::InstallSkill(i).into())], m);
                }
            }
            y = g.end(c) + 10.0;
            for line in &sheet.findings { y = paragraph(c, x, y - 8.0, w, line, m); }
        }
    } else {
        y = flow(c, (x, y, w), "skill-acts", &[("Добавить навык…", A::AddSkill), ("Создать новый", A::NewSkill),
            ("Проверить доступность", A::CheckSkills)], true, Size::S, m);
    }
    if v.tools.skill_groups.is_empty() { y = paragraph(c, x, y, w, "Список навыков загружается…", m); }
    for (gi, group) in v.tools.skill_groups.iter().enumerate() {
        let title = if group.hint.is_empty() { group.title.clone() } else { format!("{} · {}", group.title, group.hint) };
        y = c.group_title(x, y, &title);
        let mut g = Group::new(c, format!("dispatcher-skills-{gi}"), x, y, w);
        if group.rows.is_empty() { g.row(c, Row::new(&format!("dispatcher-skills-{gi}-empty"), "Пока пусто", "", Trail::None), m); }
        for row in &group.rows {
            let mut tags = vec![];
            if row.fresh { tags.push("новый · со следующего запуска"); }
            tags.push(match (row.claude, row.codex) { (true, true) => "Claude и Codex", (true, false) => "только Claude",
                (false, true) => "только Codex", (false, false) => "CLI его не видят" });
            let sub = [row.description.as_str(), row.origin.as_str(), &tags.join(" · ")].iter().filter(|s| !s.is_empty())
                .copied().collect::<Vec<_>>().join("\n");
            let id = format!("dispatcher-skill-{gi}-{}", row.index);
            let at = long_row(c, &mut g, &id, (&row.name, &sub), None, 90.0, m);
            let label = if row.editable { "Открыть" } else { "Показать" };
            c.button_row(&format!("{id}-open"), at.x + at.w, at.y, Size::S, &[(Tint::Clear, label, A::EditSkill(row.index).into())], m);
        }
        y = g.end(c) + 14.0;
    }
    if !v.tools.availability.is_empty() { y = paragraph(c, x, y, w, &v.tools.availability, m); }
    y = c.group_title(x, y, "Ещё папки навыков только для Диспетчера");
    y = roots(c, x, y, w, &v.roots, m);
    y = field(c, v, Input::RootPath, (x, y, w), 1, "", m) - 6.0;
    y = flow(c, (x, y, w), "roots-add", &[("Добавить папку", A::AddRoot)], false, Size::S, m);
    tabs::save_row(c, v, x, y, w, m);
}

fn reach(c: &mut Ctx, v: &DispatcherModel, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let subs = ["Исполнители задач его не увидят", "В .claude/skills папки проекта — попадёт в git", "~/.claude/skills — все проекты и чаты"];
    let mut g = Group::new(c, "dispatcher-reach", x, y, w);
    for (i, (title, sub)) in REACHES.iter().zip(subs).enumerate() {
        if i == 1 && !v.project { continue; }
        let at = g.row(c, Row::new(&format!("dispatcher-reach-{i}"), title, sub, Trail::Check(v.tools.skill_reach == i)), m);
        c.hits.push(Hit { rect: at.rect, action: A::SkillReach(i).into() });
    }
    g.end(c) + 14.0
}

pub(super) fn connections(c: &mut Ctx, v: &DispatcherModel, x: f32, mut y: f32, w: f32, m: &mut dyn Measure) {
    y = paragraph(c, x, y, w, "Подключения — инструменты и данные извне: MCP-серверы и коннекторы. Диспетчер получает то же, что его CLI. \
        Входы, которые уже есть (Claude, Codex, Telegram, claude.ai), здесь не повторяются: видно только, есть ли вход.", m);
    let title = if v.project { "Доступно Диспетчеру этого проекта" } else { "Доступно Диспетчеру" };
    y = c.group_title(x, y, title);
    let mut g = Group::new(c, "dispatcher-connections", x, y, w);
    if v.tools.connections.is_empty() { g.row(c, Row::new("dispatcher-conn-empty", "Список подключений загружается…", "", Trail::None), m); }
    for (i, row) in v.tools.connections.iter().enumerate() {
        let (icon, colors) = tone(c, row.tone);
        let sub = if row.tag.is_empty() { row.detail.clone() } else { format!("{} · {}", row.tag, row.detail) };
        let turn = match row.here { Some(on) if v.project => Some((if on { "Выключить в проекте" } else { "Включить в проекте" }, A::Turn(i, !on))),
            _ => None };
        let width = turn.map_or(0.0, |(t, _)| c.button_width(Size::S, t, m));
        let at = long_row(c, &mut g, &format!("dispatcher-conn-{i}"), (&row.name, &sub), Some((icon, colors)), width, m);
        if let Some((label, action)) = turn {
            c.button_row(&format!("dispatcher-conn-turn-{i}"), at.x + at.w, at.y, Size::S, &[(Tint::Clear, label, action.into())], m);
        }
    }
    y = g.end(c) + 10.0;
    if !v.tools.connections_note.is_empty() { y = paragraph(c, x, y, w, &v.tools.connections_note, m); }
    if v.tools.server_form {
        y = c.group_title(x, y, "Добавить MCP-сервер");
        y = field(c, v, Input::ServerName, (x, y, w), 1, "", m);
        y = field(c, v, Input::ServerTarget, (x, y, w), 1, "Команда, которая запускает сервер, или его адрес. Переменные и заголовки — в «Настроить».", m);
        let pick = |i: usize| A::ServerUser(i == 1).into();
        let mut g = Group::new(c, "dispatcher-server-scope", x, y, w);
        let whose = if v.tools.server_user { "Во всех проектах и чатах" } else { "Только в этом проекте" };
        g.row(c, Row::new("dispatcher-server-scope-row", "Где действует", whose,
            Trail::Segments { items: vec![("Этот проект", !v.tools.server_user), ("Мне везде", v.tools.server_user)], tint: Tint::Accent(c.accent()[1]),
                checks: false, action: &pick }).under(w < 620.0), m);
        y = g.end(c) + 12.0;
        flow(c, (x, y, w), "server-add", &[("Добавить", A::AddServer), ("Отмена", A::ClosePanel)], true, Size::M, m);
    } else {
        flow(c, (x, y, w), "conn-acts", &[("Добавить MCP-сервер…", A::ServerForm), ("Все подключения в «Настроить»", A::OpenKit)], true, Size::S, m);
    }
}
