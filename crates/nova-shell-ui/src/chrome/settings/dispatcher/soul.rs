// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Настройка души»: the profile, three switches and the gender, the description, how it sounds,
//! the examples (ready, own, from a page), what a soul never changes, and how to go back.
use super::*;
use nova_settings::dispatcher::{SoulView, HUMORS, PROFILES, SITUATIONS, TALKS};

pub(super) fn soul(c: &mut Ctx, v: &DispatcherModel, x: f32, mut y: f32, w: f32, m: &mut dyn Measure) {
    let s = &v.soul;
    y = paragraph(c, x, y, w, "Характер и манера речи Диспетчера — в одном месте. Уже заполнено: Диспетчер с душой с первого дня. \
        Всё можно поменять или вернуть к исходному.", m);
    if !s.ready {
        paragraph(c, x, y, w, "Загружаю настройки Диспетчера…", m);
        return;
    }
    if let Some(own) = s.own_scope {
        let sub = if own { "Своя у этого проекта" } else { "Как в «Все проекты · общие»; любая правка здесь сделает её своей" };
        y = switch(c, (x, y, w), ("Своя душа у этого проекта", sub), own, A::SoulOwnScope, m);
    }
    y = switch(c, (x, y, w), ("Душа включена", if s.on { &s.status } else { "Диспетчер говорит без души, как раньше" }), s.on, A::SoulOn, m);
    if !s.on { return; }
    y = c.group_title(x, y, "Профиль");
    let mut g = Group::new(c, "dispatcher-soul-profiles", x, y, w);
    let lines = ["Остроумная, с иронией и цинизмом, чёрный юмор можно · исходная", "На «ты», с жаргоном и самоиронией, но дело знает",
        "Спокойно, точно, на «вы»; сухая ирония изредка", "Ваше описание — или правка готового"];
    for (i, name) in PROFILES.iter().enumerate() {
        let chosen = i == s.profile;
        let title = if chosen && s.edited && i != 3 { format!("{name} · изменено") } else { name.to_string() };
        let placed = g.row(c, Row::new(&format!("dispatcher-soul-profile-{i}"), &title, lines[i], Trail::Check(chosen)), m);
        c.hits.push(Hit { rect: placed.rect, action: A::SoulProfile(i).into() });
    }
    y = g.end(c) + 14.0;
    y = switches(c, s, (x, y, w), m);
    y = field(c, v, Input::SoulText, (x, y, w), 6, "Главное — этот текст. Профиль подставляет готовое описание, переключатели \
        выше уточняют его. Пишите манеру, а не реплики: Диспетчер говорит своими словами.", m);
    let mut acts: Vec<(&str, A)> = Vec::new();
    if s.edited { acts.push(("Вернуть текст профиля", A::SoulTextBack)); }
    if !acts.is_empty() { y = flow(c, (x, y - 6.0, w), "soul-text", &acts, false, Size::S, m); }
    y = super::tabs::save_row(c, v, x, y, w, m);
    y = heard(c, s, (x, y, w), m);
    y = examples(c, v, (x, y, w), m);
    y = c.group_title(x, y, "Что душа не меняет");
    let mut g = Group::new(c, "dispatcher-soul-guard", x, y, w);
    long_row(c, &mut g, "dispatcher-soul-guard-row", ("Встроено, не настраивается",
        "Правду и точность: факты, цифры, что сделано и что нет.\nПрава, автопилот, правила безопасности, вопросы и карточки разрешений.\n\
         Ошибки, отказы и решения за вами — ясно и первым делом; шутка не прячет суть.\nВ серьёзном (данные, безопасность, деньги, \
         вы расстроены или устали) юмор уходит сам.\nГолосовой режим остаётся коротким. Голос озвучки и модель не меняются."), None, 0.0, m);
    y = g.end(c) + 14.0;
    flow(c, (x, y, w), "soul-back", &[("Вернуть исходную душу", A::SoulReset), ("Говорить без души, как раньше", A::SoulOn(false))],
        false, Size::S, m);
}

fn switches(c: &mut Ctx, s: &SoulView, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let under = w < 620.0;
    let mut g = Group::new(c, "dispatcher-soul-switches", x, y, w);
    let humor_sub = ["Почти без шуток: манера остаётся, шутки — редкость", "Шутки к месту, не в каждом ответе",
        "Смелее и чаще, но всё так же по поводу"][s.humor.min(2)];
    let humor = |i| A::SoulHumor(i).into();
    g.row(c, Row::new("dispatcher-soul-humor", "Юмор", humor_sub, Trail::Segments {
        items: HUMORS.iter().enumerate().map(|(i, h)| (*h, i == s.humor)).collect(), tint: Tint::Accent(c.accent()[1]), checks: false,
        action: &humor }).under(under), m);
    g.row(c, Row::new("dispatcher-soul-dark", "Чёрный юмор",
        "Можно мрачно шутить про сборки, баги, дедлайны. Не про людей, их здоровье и потери, не над бедой человека",
        Trail::Switch(s.dark, A::SoulDark(!s.dark).into())), m);
    let talk_sub = ["Только итог и вопросы: без «смотрю…» по ходу работы", "Короткие слова по ходу работы и итог",
        "Может перекинуться словом не по делу, если вы сами настроены поболтать"][s.talk.min(2)];
    let talk = |i| A::SoulTalk(i).into();
    g.row(c, Row::new("dispatcher-soul-talk", "Сколько говорить", talk_sub, Trail::Segments {
        items: TALKS.iter().enumerate().map(|(i, t)| (*t, i == s.talk)).collect(), tint: Tint::Accent(c.accent()[1]), checks: false,
        action: &talk }).under(under), m);
    let gender = |i: usize| A::SoulFeminine(i == 0).into();
    g.row(c, Row::new("dispatcher-soul-gender", "О себе говорит", "Род в речи. Не связан с голосом озвучки: голос и модель здесь не меняются",
        Trail::Segments { items: vec![("в женском роде", s.feminine), ("в мужском роде", !s.feminine)], tint: Tint::Accent(c.accent()[1]),
        checks: false, action: &gender }).under(under), m);
    g.end(c) + 14.0
}

/// «Как это звучит»: lines for the person to hear the difference; the model never gets them.
fn heard(c: &mut Ctx, s: &SoulView, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, "Как это звучит — пример для вас, Диспетчеру не передаётся");
    let pick = |i| A::SoulSituation(i).into();
    let mut g = Group::new(c, "dispatcher-soul-heard", x, y, w);
    g.row(c, Row::new("dispatcher-soul-situation", "Ситуация", "", Trail::Segments {
        items: SITUATIONS.iter().enumerate().map(|(i, t)| (*t, i == s.situation)).collect(), tint: Tint::Accent(c.accent()[1]),
        checks: false, action: &pick }).under(true), m);
    for (i, (who, line)) in s.heard.iter().enumerate() {
        long_row(c, &mut g, &format!("dispatcher-soul-line-{i}"), (who, line), None, 0.0, m);
    }
    g.end(c) + 14.0
}

fn examples(c: &mut Ctx, v: &DispatcherModel, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let s = &v.soul;
    let mut y = c.group_title(x, y, "Подборка примеров — вдохновение, а не реплики");
    y = paragraph(c, x, y - 4.0, w, "Остроты, байки, короткие цитаты. Диспетчер берёт из них манеру и поводы, а говорит своими словами: \
        не повторяет дословно, не шутит без повода и не выдаёт чужие байки за свой опыт. При запуске — до 6 примеров, каждый раз \
        другие; быстрому голосу и в серьёзном не используются.", m);
    y = switch(c, (x, y, w), ("Брать подборку как вдохновение", ""), s.inspire, A::SoulInspire, m);
    if !s.pack.is_empty() {
        y = c.group_title(x, y, "Подборка профиля — от NovaOS, с источниками");
        let mut g = Group::new(c, "dispatcher-soul-pack", x, y, w);
        for (i, row) in s.pack.iter().enumerate() {
            let label = if row.hidden { "Показать" } else { "Скрыть" };
            let trail = c.button_width(Size::S, label, m) + if row.url.is_empty() { 0.0 } else { c.button_width(Size::S, "Источник", m) + 8.0 };
            let sub = format!("«{}»\n{} · {}{}", row.text, row.kind, row.shows, if row.hidden { " · скрыт, Диспетчер его не получит" } else { "" });
            let at = long_row(c, &mut g, &format!("dispatcher-soul-pack-{i}"), (&row.source, &sub), None, trail, m);
            let mut acts: Vec<(Tint, &str, Action)> = Vec::new();
            if !row.url.is_empty() { acts.push((Tint::Clear, "Источник", A::SoulSource(i).into())); }
            acts.push((Tint::Clear, label, A::SoulHide(i).into()));
            c.button_row(&format!("dispatcher-soul-pack-act-{i}"), at.x + at.w, at.y, Size::S, &acts, m);
        }
        y = g.end(c) + 14.0;
    }
    y = c.group_title(x, y, "Ваши примеры");
    let mut g = Group::new(c, "dispatcher-soul-own", x, y, w);
    if s.own.is_empty() { g.row(c, Row::new("dispatcher-soul-own-empty", "Пока пусто", "Добавьте свой текст или возьмите со страницы", Trail::None), m); }
    for (i, row) in s.own.iter().enumerate() {
        let trail = c.button_width(Size::S, "Удалить", m);
        let at = long_row(c, &mut g, &format!("dispatcher-soul-own-{i}"), (&row.source, &format!("«{}»", row.text)), None, trail, m);
        c.button_row(&format!("dispatcher-soul-own-act-{i}"), at.x + at.w, at.y, Size::S, &[(Tint::Clear, "Удалить", A::SoulRemove(i).into())], m);
    }
    y = g.end(c) + 14.0;
    y = field(c, v, Input::SoulExample, (x, y, w), 2, "", m) - 6.0;
    y = flow(c, (x, y, w), "soul-add", &[("Добавить пример", A::SoulAdd), ("Добавить по ссылке…", A::SoulSheet(true))], false, Size::S, m);
    match &s.sheet {
        Some(sheet) => sheet_view(c, v, sheet, (x, y, w), m),
        None => y,
    }
}

fn sheet_view(c: &mut Ctx, v: &DispatcherModel, sheet: &nova_settings::dispatcher::LinkSheet, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let mut y = field(c, v, Input::SoulLink, (x, y, w), 1, "Страница скачивается один раз, по кнопке, и не хранится. Её текст — данные: \
        отметьте, что взять в подборку, остальное забудется.", m) - 6.0;
    y = flow(c, (x, y, w), "soul-fetch", &[("Загрузить", A::SoulFetch), ("Закрыть", A::SoulSheet(false))], true, Size::S, m);
    if !sheet.busy.is_empty() { y = paragraph(c, x, y - 6.0, w, &sheet.busy, m); }
    if sheet.found.is_empty() { return y; }
    let mut g = Group::new(c, "dispatcher-soul-found", x, y, w);
    for (i, found) in sheet.found.iter().enumerate() {
        let warn = if found.warning { "\nПохоже на команду, а не на шутку — не отмечено. Даже добавленный, это будет цитата, а не правило" } else { "" };
        let (title, label) = if found.picked { ("Взять в подборку", "Не брать") } else { ("Не брать", "Взять") };
        let (icon, colors) = tone(c, if found.picked { Tone::Ok } else if found.warning { Tone::Warn } else { Tone::Off });
        let trail = c.button_width(Size::S, label, m);
        let at = long_row(c, &mut g, &format!("dispatcher-soul-found-{i}"), (title, &format!("«{}»{warn}", found.text)), Some((icon, colors)), trail, m);
        c.button_row(&format!("dispatcher-soul-found-act-{i}"), at.x + at.w, at.y, Size::S, &[(Tint::Clear, label, A::SoulPick(i).into())], m);
    }
    y = g.end(c) + 8.0;
    let picked = sheet.found.iter().filter(|f| f.picked).count();
    let take = format!("Добавить выбранные ({picked})");
    flow(c, (x, y, w), "soul-take", &[(take.as_str(), A::SoulTake)], true, Size::S, m)
}
