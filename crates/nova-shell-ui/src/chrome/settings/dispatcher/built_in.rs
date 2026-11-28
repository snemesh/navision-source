// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Встроенные»: what the build gives the Dispatcher before the person's rules, the person's edits over it, a choice
//! where a newer build rewrote an edited sentence, and the way back to the build's own text.
use super::*;
use nova_settings::dispatcher::BuiltInView;

pub(super) fn built_in(c: &mut Ctx, v: &DispatcherModel, x: f32, mut y: f32, w: f32, m: &mut dyn Measure) {
    let b = &v.built_in;
    if b.read_only {
        let mut g = Group::new(c, "dispatcher-builtin-shared", x, y, w);
        long_row(c, &mut g, "dispatcher-builtin-shared-row", ("Общий для всех проектов",
            "Здесь он только для чтения. Правка в «Все проекты · общие» дойдёт до Диспетчеров всех проектов"), None, 0.0, m);
        y = g.end(c) + 8.0;
        y = flow(c, (x, y, w), "builtin-to-defaults", &[("Править для всех проектов", A::Scope(0))], false, Size::S, m);
    } else {
        y = paragraph(c, x, y, w, "Это текст, который NovaOS даёт Диспетчеру перед вашими правилами и душой. Его строит сама NovaOS \
            при каждом запуске. Ваши правки хранятся отдельно и ложатся поверх, базовый текст можно вернуть в любой момент.", m);
    }
    if !b.ready {
        paragraph(c, x, y, w, "Загружаю текст у службы Помощника…", m);
        return;
    }
    y = conflicts(c, b, (x, y, w), m);
    if b.asking_reset { y = reset(c, v, (x, y, w), m); }
    y = about(c, b, (x, y, w), m);
    let explain = if b.read_only { "Что получает Диспетчер проекта, по-английски, как его читает модель. Строка — одно предложение." }
        else { "Что получает Диспетчер, по-английски, как его читает модель. Строка — одно предложение, новая строка — новое \
            предложение, пустая строка его убирает. Строку «This machine: …» подставляет служба." };
    y = field(c, v, Input::BuiltIn, (x, y, w), 16, explain, m);
    if !b.edits.is_empty() { y = edits(c, b, (x, y, w), m); }
    if !b.read_only { super::tabs::save_row(c, v, x, y, w, m); }
}

/// The base this build makes, how many edits lie over it, the variant shown, and what the build changed elsewhere.
fn about(c: &mut Ctx, b: &BuiltInView, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, "dispatcher-builtin-about", x, y, w);
    long_row(c, &mut g, "dispatcher-builtin-base", ("Базовый текст сборки",
        &format!("{} · строит NovaOS при каждом запуске Диспетчера", b.size)), None, 0.0, m);
    if !b.read_only {
        let (title, sub) = match b.edits.len() {
            0 => ("Ваших правок нет".to_string(), "Поправьте любое предложение в поле ниже"),
            n => (format!("Ваши правки: {n}"), "Хранятся отдельно и ложатся поверх базы"),
        };
        long_row(c, &mut g, "dispatcher-builtin-edits", (&title, sub), None, 0.0, m);
    }
    if b.elsewhere > 0 {
        let title = format!("Сборка поменяла ещё {} {}", b.elsewhere, nova_words::plural(b.elsewhere, ["место", "места", "мест"]));
        long_row(c, &mut g, "dispatcher-builtin-elsewhere", (&title, "Там вы не правили: это уже действует"), None, 0.0, m);
    }
    let under = w < 720.0;
    let autopilot = |i: usize| A::BuiltInVariant { autopilot: i == 1, hands: b.hands }.into();
    g.row(c, Row::new("dispatcher-builtin-autopilot", "Вариант: автопилот", "Часть предложений — только при нём", Trail::Segments {
        items: vec![("выключен", !b.autopilot), ("включён", b.autopilot)], tint: Tint::Accent(c.accent()[1]), checks: false,
        action: &autopilot }).under(under), m);
    let hands = |i: usize| A::BuiltInVariant { autopilot: b.autopilot, hands: i == 1 }.into();
    g.row(c, Row::new("dispatcher-builtin-hands", "Вариант: полный доступ", "«Без вопросов»: сам запускает команды", Trail::Segments {
        items: vec![("выключен", !b.hands), ("включён", b.hands)], tint: Tint::Accent(c.accent()[1]), checks: false,
        action: &hands }).under(under), m);
    let y = g.end(c) + 8.0;
    let mut acts: Vec<(&str, A)> = vec![("Сравнить с базой", A::CompareBase)];
    if b.elsewhere > 0 { acts.push(("Что поменяла сборка", A::BuildChanges)); }
    if !b.read_only && !b.edits.is_empty() { acts.push(("Вернуть базовые правила…", A::ResetBuiltIn(false))); }
    flow(c, (x, y, w), "builtin-about-act", &acts, false, Size::S, m)
}

/// Each place a newer build rewrote: what the person edited, what the build has there, theirs, and the choice.
fn conflicts(c: &mut Ctx, b: &BuiltInView, (x, mut y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    for (i, k) in b.conflicts.iter().enumerate() {
        let (icon, colors) = tone(c, Tone::Warn);
        let mut g = Group::new(c, format!("dispatcher-builtin-conflict-{i}"), x, y, w);
        long_row(c, &mut g, &format!("dispatcher-builtin-conflict-head-{i}"), ("Сборка переписала место правки",
            "Новая сборка изменила предложение, которое вы правили. Пока вы не выбрали, на этом месте Диспетчер получает \
             текст сборки. Остальные ваши правки работают."), Some((icon, colors)), 0.0, m);
        long_row(c, &mut g, &format!("dispatcher-builtin-conflict-was-{i}"), ("Было — вы правили это", &k.was), None, 0.0, m);
        long_row(c, &mut g, &format!("dispatcher-builtin-conflict-build-{i}"), ("Стало в этой сборке", &k.build), None, 0.0, m);
        long_row(c, &mut g, &format!("dispatcher-builtin-conflict-mine-{i}"), ("Ваша правка", &k.mine), None, 0.0, m);
        y = g.end(c) + 8.0;
        let mut acts: Vec<(&str, A)> = Vec::new();
        if k.placeable { acts.push(("Оставить мою правку", A::KeepMine(i))); }
        acts.push(("Взять текст сборки", A::TakeBuild(i)));
        y = flow(c, (x, y, w), &format!("builtin-conflict-act-{i}"), &acts, k.placeable, Size::S, m) + 4.0;
    }
    y
}

/// «Вернуть базовые правила?»: what goes, what stays in the history, the reason, the named button.
fn reset(c: &mut Ctx, v: &DispatcherModel, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let (icon, colors) = tone(c, Tone::Warn);
    let mut g = Group::new(c, "dispatcher-builtin-reset-ask", x, y, w);
    let n = v.built_in.edits.len();
    long_row(c, &mut g, "dispatcher-builtin-reset-row", ("Вернуть базовые правила этой сборки?", &format!(
        "Ваши правки ({n}) уйдут из текста, который получает Диспетчер. В истории правил они останутся. \
         Диспетчер получит базовый текст при следующем запуске.")), Some((icon, colors)), 0.0, m);
    let y = g.end(c) + 8.0;
    let y = field(c, v, Input::Reason, (x, y, w), 1, "", m) - 6.0;
    flow(c, (x, y, w), "builtin-reset", &[("Вернуть базовые правила", A::ResetBuiltIn(true)), ("Отмена", A::ClosePanel)], true, Size::S, m)
}

/// The edits over the base, each with what stood and what stands, and a way to take it back out.
fn edits(c: &mut Ctx, b: &BuiltInView, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, "Ваши правки поверх базы");
    let mut g = Group::new(c, "dispatcher-builtin-edit-list", x, y, w);
    for (i, e) in b.edits.iter().enumerate() {
        let was = e.was.iter().map(|s| format!("− {s}"));
        let now = e.now.iter().map(|s| format!("+ {s}"));
        let sub: Vec<String> = was.chain(now).collect();
        let at = long_row(c, &mut g, &format!("dispatcher-builtin-edit-{i}"), (&e.title, &sub.join("\n")), None, 120.0, m);
        if !b.read_only {
            c.button_row(&format!("dispatcher-builtin-undo-{i}"), at.x + at.w, at.y, Size::S, &[(Tint::Clear, "Убрать правку", A::UndoEdit(i).into())], m);
        }
    }
    g.end(c) + 14.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::testkit::*;
    use nova_settings::dispatcher::{Conflict, EditRow, TAB_BUILT_IN};

    #[test]
    fn the_built_in_tab_draws_in_both_themes_with_its_choices_pressable() {
        let theme = theme();
        let view = BuiltInView { ready: true, size: "3 230 слов · 102 предложения".into(), asking_reset: true, elsewhere: 4,
            edits: vec![EditRow { title: "Предложение 9".into(), was: vec!["Say so once.".into()], now: vec!["Say how long.".into()] }],
            conflicts: vec![Conflict { was: "Say so once.".into(), build: "Say so once, in a few words.".into(), mine: "Say how long.".into(),
                placeable: true }], ..Default::default() };
        let mut fields = vec![nova_settings::Field::default(); Input::ALL.len()];
        fields[Input::BuiltIn.index()].text = "You are the voice of NovaOS.\nSay how long.".into();
        for mode in [Mode::Light, Mode::Dark] {
            let model = DispatcherModel { tab: TAB_BUILT_IN, scopes: vec!["Системный Диспетчер".into()], fields: fields.clone(),
                built_in: Box::new(view.clone()), unsaved: "встроенные правила (правок: 1)".into(), ..Default::default() };
            let shown = model.into();
            let mut input = input(&theme, &[]);
            input.mode = mode; input.output = (1000.0, 4000.0);
            input.zone = RectF::new(0.0, 0.0, 1000.0, 4000.0); input.settings = Some(&shown);
            let scene = build(&input, &mut Mono);
            let text = texts(&scene).join("\n");
            for word in ["Базовый текст сборки", "Сборка переписала место правки", "Стало в этой сборке", "Ваши правки поверх базы",
                "Вернуть базовые правила этой сборки?", "Сборка поменяла ещё 4 места", "− Say so once.", "+ Say how long."] {
                assert!(text.contains(word), "{word} in {mode:?}: {text}");
            }
            let hits = crate::chrome::access::app_hits(&scene);
            for action in ["KeepMine(0)", "TakeBuild(0)", "UndoEdit(0)", "ResetBuiltIn(true)", "BuildChanges", "CompareBase",
                "BuiltInVariant", "Caret(BuiltIn,"] {
                assert!(hits.iter().any(|h| h.action.contains(action)), "{action} pressable");
            }
        }
    }
}
