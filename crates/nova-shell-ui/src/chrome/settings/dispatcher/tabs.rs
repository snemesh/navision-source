// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rules, Knowledge and Ledger tabs, and the one save row they share.
use super::*;
use nova_settings::dispatcher::{Inspect, REASONS};

pub(super) fn rules(c: &mut Ctx, v: &DispatcherModel, x: f32, mut y: f32, w: f32, m: &mut dyn Measure) {
    if v.project {
        let sub = if v.inherited > 0 { format!("Общие правила всех проектов ({} знаков) идут перед правилами проекта", v.inherited) }
            else { "Общих правил пока нет; когда появятся, пойдут перед правилами проекта".into() };
        y = switch(c, (x, y, w), ("Учитывать общие правила", &sub), v.inherit, A::Inherit, m);
    }
    let whose = if v.project { "только Диспетчеру этого проекта" } else if v.scope == 1 { "Диспетчеру вне проектов" }
        else { "Диспетчерам всех проектов" };
    let explain = format!("Как вести работу: что проверять, когда спрашивать вас, как делить задачи, чем подтверждать готовность. \
        Дописываются к встроенной роли NovaOS и достаются {whose}. Исполнителям задач не передаются.");
    y = field(c, v, Input::Rules, (x, y, w), 7, &explain, m);
    if v.project {
        y = field(c, v, Input::ProjectInstructions, (x, y, w), 3,
            "Соглашения проекта для всех его агентов, включая Диспетчера: язык, стиль кода, запреты.", m);
    }
    y = save_row(c, v, x, y, w, m);
    y = c.group_title(x, y, "Что получит Диспетчер при запуске — по порядку");
    let mut g = Group::new(c, "dispatcher-recipe", x, y, w);
    for (i, part) in v.recipe.iter().enumerate() {
        let size = part.size.map(|n| format!(" · {n} знаков")).unwrap_or_default();
        let sub = format!("{}{size}", part.sub);
        let trail = part.action.as_ref().map_or(0.0, |(label, _)| c.button_width(Size::S, label, m));
        let at = long_row(c, &mut g, &format!("dispatcher-part-{i}"), (&format!("{}. {}", i + 1, part.title), &sub), None, trail, m);
        if let Some((label, action)) = &part.action {
            c.button_row(&format!("dispatcher-part-act-{i}"), at.x + at.w, at.y, Size::S, &[(Tint::Clear, label, (*action).into())], m);
        }
    }
    y = g.end(c) + 8.0;
    flow(c, (x, y, w), "rules-more", &[("Показать итоговый текст", A::Inspect(Inspect::Effective)), ("История правил", A::History(false)),
        if v.project { ("История инструкций проекта", A::History(true)) } else { ("Обновить", A::Refresh) }], false, Size::S, m);
}

/// What is unsaved, the reason (with an example and ready beginnings), and the two buttons.
pub(super) fn save_row(c: &mut Ctx, v: &DispatcherModel, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    if v.unsaved.is_empty() {
        if v.saved.is_empty() { return y; }
        let (icon, colors) = tone(c, Tone::Ok);
        let mut g = Group::new(c, "dispatcher-saved", x, y, w);
        g.row(c, Row::new("dispatcher-saved-row", &v.saved, "", Trail::None).icon(icon, colors), m);
        return g.end(c) + 18.0;
    }
    let (icon, colors) = tone(c, Tone::Warn);
    let mut g = Group::new(c, "dispatcher-unsaved", x, y, w);
    let what = format!("Не сохранено: {}", v.unsaved);
    let sub = if v.locked { "Хранится на этом компьютере, пока служба не сможет это сохранить" } else { "Причина попадёт в историю правок" };
    long_row(c, &mut g, "dispatcher-unsaved-row", (&what, sub), Some((icon, colors)), 0.0, m);
    let mut y = g.end(c) + 10.0;
    y = field(c, v, Input::Reason, (x, y, w), 1, "", m) - 6.0;
    let mut chips: Vec<(&str, A)> = vec![("✦ Подставить по изменениям", A::Reason(usize::MAX))];
    chips.extend(REASONS.iter().enumerate().map(|(i, r)| (r.trim_end_matches([' ', ':']), A::Reason(i))));
    y = flow(c, (x, y, w), "reason-chips", &chips, false, Size::S, m);
    if v.locked { return paragraph(c, x, y, w, "Сохранить можно, когда служба загрузит настройки (см. выше).", m); }
    flow(c, (x, y, w), "save", &[("Сохранить", A::Save), ("Отменить правки", A::Discard)], true, Size::M, m) + 12.0
}

pub(super) fn knowledge(c: &mut Ctx, v: &DispatcherModel, x: f32, mut y: f32, w: f32, m: &mut dyn Measure) {
    if !v.project {
        let y = paragraph(c, x, y, w, "Знания бывают только у проекта: выберите проект в «Чей Диспетчер». Внешние базы (MCP) — во вкладке «Подключения».", m);
        flow(c, (x, y, w), "to-connections", &[("Подключения →", A::Tab(nova_settings::dispatcher::TAB_CONNECTIONS))], false, Size::S, m);
        return;
    }
    y = paragraph(c, x, y, w, "Что Диспетчер и агенты проекта читают, чтобы понимать проект. NovaOS не копирует и не индексирует эти файлы: \
        при запуске агент получает список путей и открывает нужное сам. Он же дополняет эти файлы, когда узнаёт новое.", m);
    let sub = if v.auto { "Автоматически: README, CLAUDE.md, AGENTS.md, ARCHITECTURE.md, docs/, adr/ и навыки проекта в корне" }
        else { "Вручную: только пути из списка ниже. Пустой список — Диспетчер не получит файлов знаний" };
    let pick = |i: usize| A::Auto(i == 0).into();
    let mut g = Group::new(c, "dispatcher-knowledge-mode", x, y, w);
    g.row(c, Row::new("dispatcher-knowledge-mode-row", "Как выбирать файлы", sub, Trail::Segments {
        items: vec![("Автоматически", v.auto), ("Вручную", !v.auto)], tint: Tint::Accent(c.accent()[1]), checks: false, action: &pick,
    }).under(w < 620.0), m);
    y = g.end(c) + 14.0;
    y = c.group_title(x, y, "Файлы проекта");
    y = paths(c, x, y, w, &v.knowledge, !v.auto, m);
    if v.auto {
        let when = if v.found_at.is_empty() { "Найдено при открытии вкладки".into() } else { format!("Найдено {}", v.found_at) };
        y = paragraph(c, x, y - 6.0, w, &format!("{when}. В простое ничего не сканируется."), m);
        y = flow(c, (x, y, w), "knowledge-auto", &[("Найти заново", A::Refresh), ("Взять эти пути в ручной список", A::ManualFromFound)],
            false, Size::S, m);
    } else {
        y = field(c, v, Input::KnowledgePath, (x, y, w), 1, "", m) - 6.0;
        y = flow(c, (x, y, w), "knowledge-add", &[("Добавить", A::AddKnowledge)], false, Size::S, m);
    }
    y = save_row(c, v, x, y, w, m);
    y = c.group_title(x, y, "Внешние базы знаний");
    let mut g = Group::new(c, "dispatcher-knowledge-external", x, y, w);
    let bases: Vec<_> = v.tools.connections.iter().filter(|r| r.knowledge).collect();
    for (i, row) in bases.iter().enumerate() {
        let (icon, colors) = tone(c, row.tone);
        long_row(c, &mut g, &format!("dispatcher-kb-{i}"), (&row.name, &row.detail), Some((icon, colors)), 0.0, m);
    }
    let at = long_row(c, &mut g, "dispatcher-kb-more", ("Базы как MCP-серверы и коннекторы",
        "Диспетчер ищет в них сам, своими инструментами. Подключаются во вкладке «Подключения»"), None, 130.0, m);
    let go = A::Tab(nova_settings::dispatcher::TAB_CONNECTIONS).into();
    c.button_row("dispatcher-kb-go", at.x + at.w, at.y, Size::S, &[(Tint::Clear, "Подключения →", go)], m);
    g.end(c);
}

pub(super) fn ledger(c: &mut Ctx, v: &DispatcherModel, x: f32, mut y: f32, w: f32, m: &mut dyn Measure) {
    y = paragraph(c, x, y, w, "Цели, которые ведёт Диспетчер: что делаем, как поймём, что готово, и что решили по пути.", m);
    y = flow(c, (x, y, w), "ledger-refresh", &[("Обновить журнал", A::Refresh)], false, Size::S, m);
    if let Some(id) = v.selected_goal {
        y = field(c, v, Input::Goal, (x, y, w), 3, "", m);
        y = field(c, v, Input::Criterion, (x, y, w), 3, "", m);
        let mut g = Group::new(c, "dispatcher-goal-status", x, y, w);
        let action = |i| A::Status(i).into();
        g.row(c, Row::new("dispatcher-status", "Статус цели", "", Trail::Segments {
            items: ["В работе", "Уточнение", "Достигнута", "Отменена"].iter().enumerate().map(|(i, s)| (*s, i == v.goal_status)).collect(),
            tint: Tint::Accent(c.accent()[1]), checks: false, action: &action,
        }).under(true), m);
        y = g.end(c) + 12.0;
        y = field(c, v, Input::GoalReason, (x, y, w), 2, "", m);
        y = flow(c, (x, y, w), "goal-save", &[("Сохранить цель", A::SaveGoal), ("Вернуть в работу", A::ReopenGoal), ("Открыть чат", A::OpenChat(id)),
            ("Закрыть", A::ClosePanel)], true, Size::S, m);
        if let Some(goal) = v.ledger.iter().find(|g| g.id == id) {
            for line in &goal.history { y = paragraph(c, x, y - 8.0, w, line, m); }
        }
    }
    if v.ledger.is_empty() { paragraph(c, x, y, w, "В этой области пока нет записанных целей.", m); return; }
    let mut g = Group::new(c, "dispatcher-ledger", x, y, w);
    for entry in &v.ledger {
        let tone_of = match entry.status.as_str() { "Достигнута" => Tone::Ok, "Уточнение" => Tone::Warn, "Отменена" => Tone::Off, _ => Tone::Off };
        let (icon, colors) = tone(c, tone_of);
        let sub = if entry.criterion.is_empty() { entry.status.clone() } else { format!("{} · готово, когда: {}", entry.status, entry.criterion) };
        g.row(c, Row::new(&format!("dispatcher-goal-{}", entry.id), &entry.title, &sub, Trail::Link(A::SelectGoal(entry.id).into()))
            .icon(icon, colors), m);
    }
    g.end(c);
}
